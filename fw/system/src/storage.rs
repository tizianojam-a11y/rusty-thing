//! Il task della microSD: riconosce la scheda, racconta che cosa c'è, e la formatta quando l'utente l'ha confermato.

use crate::{catalog::Halves, files};
use core::{cell::{Cell, RefCell}, sync::atomic::{AtomicBool, AtomicU32, Ordering}};
use critical_section::Mutex;
use log::{info, warn};
use static_cell::ConstStaticCell;
use rusty_fs::{BLOCK, Blank, Desk, Disk, DiskMut, Fault, Format, Stamp, Time, Trouble, Volume, identify, parts, renew};
use rusty_abi::file::Answer;
use rusty_files::{Ask, Client, Shelf, Signal, Stop};
use rusty_rt as rt;
use rusty_sd::Sd;
use rusty_ui::storage::{self, Action, Card, Health, Label, SHOWN, State};

/// Memoria per i conti: più è grande, meno richieste servono. Sta in PSRAM.
pub const SPACE: usize = if cfg!(any(feature = "sd-test", feature = "sd-format-test")) { 1 << 20 } else { 64 * 1024 };

/// La prova di velocità si ferma finché è vero.
#[cfg_attr(not(feature = "speed-test"), allow(dead_code))]
pub static PAUSED: AtomicBool = AtomicBool::new(false);

/// Ogni quanto si controlla se la scheda c'è ancora, o se ne è arrivata una. Solo a pagina aperta: il
/// connettore non ha un contatto che lo dica, e chiedere costa.
const CHECK: u64 = 1_000_000;
/// Lo stesso con la schermata iniziale davanti, dove compaiono le app appena copiate.
const GLANCE: u64 = 2_000_000;

/// Che cosa vuole chi sta davanti allo schermo.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Wish {
    /// La pagina della memoria è aperta.
    watched: bool,
    /// Si vede la schermata iniziale, o una pagina del sistema.
    home: bool,
    /// Ha chiesto di togliere la scheda.
    out: bool,
    /// Ha confermato di cancellare tutto. Vale una volta, per la scheda che ha visto.
    erase: bool,
}

static WISH: Mutex<Cell<Wish>> = Mutex::new(Cell::new(Wish { watched: false, home: false, out: false, erase: false }));
static TASK: Mutex<Cell<Option<rt::Task>>> = Mutex::new(Cell::new(None));
static STATE: Mutex<Cell<State>> = Mutex::new(Cell::new(State::Looking));
static REVISION: AtomicU32 = AtomicU32::new(0);

fn wish(change: impl FnOnce(&mut Wish)) {
    let task = critical_section::with(|cs| {
        let (cell, before) = (WISH.borrow(cs), WISH.borrow(cs).get());
        let mut now = before;
        change(&mut now);
        cell.set(now);
        (now != before).then(|| TASK.borrow(cs).get()).flatten()
    });
    if let Some(task) = task {
        task.unpark();
    }
}

/// Chi guarda che cosa c'è sulla scheda: la pagina della memoria, la schermata iniziale. Si può chiamare a ogni quadro.
pub fn watch(page: bool, home: bool) {
    wish(|w| (w.watched, w.home) = (page, home));
}

pub fn obey(action: Action) {
    wish(|w| match action {
        Action::Remove => w.out = true,
        Action::Use => w.out = false,
        Action::Format => w.erase = true,
    });
}

fn wanted() -> Wish {
    critical_section::with(|cs| WISH.borrow(cs).get())
}

/// Le impostazioni da salvare sono pronte.
#[cfg(feature = "usb-boot")]
pub fn nudge() {
    if let Some(task) = critical_section::with(|cs| TASK.borrow(cs).get()) {
        task.unpark();
    }
}

/// Cambia a ogni notizia: [`state`] si copia solo quando serve.
pub fn revision() -> u32 {
    REVISION.load(Ordering::Acquire)
}

pub fn state() -> State {
    critical_section::with(|cs| STATE.borrow(cs).get())
}

fn tell(state: State, screen: rt::Task) {
    let news = critical_section::with(|cs| STATE.borrow(cs).replace(state) != state);
    if news {
        REVISION.fetch_add(1, Ordering::Release);
        screen.unpark();
    }
}

/// I blocchi di lavoro del volume aperto: fuori dalla pila, e ne basta una.
static DESK: ConstStaticCell<Desk> = ConstStaticCell::new(Desk::new());
/// I file che l'app in primo piano ha aperto.
static SHELF: ConstStaticCell<Shelf> = ConstStaticCell::new(Shelf::new());

pub fn run(mut card: Sd, screen: rt::Task, space: &'static mut [u8], mut halves: Halves) -> ! {
    let desk = DESK.take();
    critical_section::with(|cs| TASK.borrow(cs).set(Some(rt::Task::current())));
    // Prima di tutto il resto: l'avvio le sta aspettando.
    #[cfg(feature = "usb-boot")]
    {
        let _ = card.open();
        crate::keep::recall(&mut card, desk);
        crate::programs::to_card(&mut card, desk, space, crate::PROGRAMS);
    }
    crate::falls::note(&mut card, desk, space);
    if cfg!(feature = "sd-test") {
        measure(&mut card, space);
    }
    if cfg!(feature = "sd-format-test") {
        match renewed(&mut card, space, desk) {
            Ok(()) => info!("microSD: prova finita bene"),
            Err(e) => warn!("microSD: prova finita male, {e:?}"),
        }
    }
    // Una volta all'avvio, perché la scheda sia già pronta per chi la usa.
    let mut inside = look(&mut card, screen, space, desk, &mut halves, true);
    let shelf = SHELF.take();
    // Cresce a ogni scheda riconosciuta per un'app: così chi la usa si accorge che è un'altra.
    let mut id = 1;
    loop {
        #[cfg(feature = "usb-boot")]
        if inside && !matches!(state(), State::Out) {
            crate::keep::flush(&mut card);
        }
        if let Some(mut app) = files::Session::open(screen) {
            wish(|w| w.out = false);
            let known = inside && matches!(state(), State::In(_) | State::Looking);
            card.tally();
            let gone = attend(&mut card, known, &mut id, desk, shelf, space, &mut app);
            let t = card.tally();
            if t.straight.1 + t.through.1 > 2048 {
                let kb = |(n, blocks, us): (u32, u64, u64)| (n, blocks / 2, us / 1000, if us > 0 { blocks * 512 / us } else { 0 });
                let (a, b) = (kb(t.straight), kb(t.through));
                info!(
                    "microSD: l'app ha scritto {} KB dritti in {} richieste, {} ms ({} MB/s); {} KB dal passaggio in {} richieste, {} ms ({} MB/s); lasciati alla radio {} ms in tutto; scrivendo {} ms a mandare i dati e {} ad aspettare la scheda",
                    a.1, a.0, a.2, a.3, b.1, b.0, b.2, b.3, t.radio / 1000, t.moving / 1000, t.waiting / 1000
                );
            }
            if gone {
                // I conti di prima non valgono più: si rifanno quando qualcuno apre la pagina.
                inside = false;
                tell(State::Looking, screen);
            }
            continue;
        }
        let Wish { watched, home, out, erase } = wanted();
        if erase {
            wish(|w| w.erase = false);
            // Se nel frattempo l'hanno cambiata, quella nuova non risponde: non è lei che si voleva cancellare.
            if inside && matches!(state(), State::In(_)) && card.is_there() {
                halves.clear(screen);
                inside = !wipe(&mut card, screen, space) || look(&mut card, screen, space, desk, &mut halves, true);
            }
            continue;
        }
        if out && inside && matches!(state(), State::In(_)) {
            // Non c'è niente da chiudere: i volumi si aprono e si richiudono ogni volta. Da qui nessuno la usa più.
            tell(State::Out, screen);
            halves.clear(screen);
        }
        if !watched && !home {
            // Se la scheda non ha preso le impostazioni si riprova.
            #[cfg(feature = "usb-boot")]
            if crate::keep::busy() {
                rt::park_until(rt::now() + CHECK);
                continue;
            }
            rt::park();
            continue;
        }
        if inside && !card.is_there() {
            info!("microSD: non c'è più");
            inside = false;
            halves.clear(screen);
            // Tolta: ciò che si era chiesto è fatto, e la prossima che entra si usa.
            wish(|w| w.out = false);
        }
        if !inside || !wanted().out && matches!(state(), State::Out | State::Unfinished) {
            inside = look(&mut card, screen, space, desk, &mut halves, watched);
        } else if watched && matches!(state(), State::Looking) {
            tell(survey(&mut card, space, desk).map_or(State::Faulty, State::In), screen);
        }
        rt::park_until(rt::now() + if watched { CHECK } else { GLANCE });
    }
}

/// La microSD in prestito.
struct Lent<'a, 'c>(&'a RefCell<&'c mut Sd>);

impl Disk for Lent<'_, '_> {
    type Error = rusty_sd::Fault;

    fn blocks(&self) -> u64 {
        self.0.borrow().blocks()
    }

    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), Self::Error> {
        self.0.borrow_mut().read(at, to)
    }
}

impl DiskMut for Lent<'_, '_> {
    fn write(&mut self, at: u64, from: &[u8]) -> Result<(), Self::Error> {
        self.0.borrow_mut().write(at, from)
    }
}

impl rusty_files::Card for Lent<'_, '_> {
    fn is_there(&mut self) -> bool {
        self.0.borrow_mut().is_there()
    }
}

/// L'app, che nelle sue pause lascia salvare le impostazioni.
struct Guest<'a, 'c> {
    app: &'a mut files::Session,
    #[cfg_attr(not(feature = "usb-boot"), allow(dead_code))]
    card: &'a RefCell<&'c mut Sd>,
}

impl Client for Guest<'_, '_> {
    fn wait(&mut self, untidy: bool) -> Signal {
        loop {
            let signal = self.app.wait(untidy);
            #[cfg(feature = "usb-boot")]
            if signal == Signal::Rest && crate::keep::due() {
                crate::keep::flush(&mut self.card.borrow_mut());
                continue;
            }
            return signal;
        }
    }

    fn ask(&mut self) -> Ask<'_> {
        self.app.ask()
    }

    fn reply(&mut self, answer: Answer) {
        self.app.reply(answer);
    }

    fn now(&self) -> Stamp {
        self.app.now()
    }
}

/// Serve i file a un'app finché non si chiude. `known`: la scheda è già riconosciuta. Dice se quello che si sapeva di lei non
/// vale più.
#[inline(never)]
fn attend(card: &mut Sd, known: bool, id: &mut u32, desk: &mut Desk, shelf: &mut Shelf, space: &mut [u8], app: &mut files::Session) -> bool {
    // Mentre un'app pensa, la scheda serve a chi salva le impostazioni: se la prestano, un'operazione per volta.
    let card = RefCell::new(card);
    let (card, app) = (&mut Lent(&card), &mut Guest { app, card: &card });
    let (mut here, mut stale) = (known && card.0.borrow_mut().is_there(), !known);
    loop {
        match app.wait(false) {
            Signal::Over => return stale,
            Signal::Rest => continue,
            Signal::Ask => {}
        }
        if !here {
            stale = true;
            if card.0.borrow_mut().open().is_err() {
                app.reply(rusty_files::error(rusty_abi::Error::Gone));
                continue;
            }
            *id += 1;
        }
        match rusty_files::serve(card, *id, desk, shelf, space, app) {
            Stop::Over { changed } => return stale | changed,
            Stop::Gone => {
                info!("microSD: non risponde più");
                here = false;
            }
        }
    }
}

/// Riconosce la scheda e cerca le app che contiene; se `count`, ne misura anche i volumi, che è lungo. `true` se c'è una
/// scheda che risponde.
fn look(card: &mut Sd, screen: rt::Task, space: &mut [u8], desk: &mut Desk, halves: &mut Halves, count: bool) -> bool {
    let t = rt::now();
    if let Err(e) = card.open() {
        // Nessuno risponde al primo comando: lo slot è vuoto. Un altro errore viene da una scheda.
        let state = if matches!(e, rusty_sd::Fault::Timeout) { State::Missing } else { State::Faulty };
        if self::state() != state {
            info!("microSD: {e:?} in {} us", rt::now() - t);
        }
        tell(state, screen);
        return false;
    }
    info!("microSD: {} MB a {} MHz, riconosciuta in {} us", card.blocks() >> 11, card.hz() / 1_000_000, rt::now() - t);
    #[cfg(feature = "usb-boot")]
    crate::keep::locate(card, desk);
    halves.look(card, desk, screen);
    tell(if count { survey(card, space, desk).map_or(State::Faulty, State::In) } else { State::Looking }, screen);
    true
}

/// Cancella tutta la scheda e la rifà vuota, in exFAT. `true` se la scheda c'è ancora.
#[inline(never)]
fn wipe(card: &mut Sd, screen: rt::Task, space: &mut [u8]) -> bool {
    if home() {
        warn!("microSD: il sistema parte da qui, non si formatta");
        return true;
    }
    tell(State::Formatting, screen);
    let t = rt::now();
    let done = renew(card, Blank { label: "RUSTY", serial: t as u32, cluster: 0 }, space);
    match done {
        Ok(_) => {
            info!("microSD: formattata in {} ms", (rt::now() - t) / 1000);
            true
        }
        Err(e) => {
            warn!("microSD: formattazione fermata, {e:?}");
            // Finché non lo si chiede non si riprova da soli: l'utente deve vedere com'è andata.
            wish(|w| w.out = true);
            tell(State::Unfinished, screen);
            false
        }
    }
}

/// Il tablet si è avviato da questa scheda.
fn home() -> bool {
    #[cfg(feature = "usb-boot")]
    return crate::keep::here();
    #[cfg(not(feature = "usb-boot"))]
    false
}

/// I volumi, e quanto sono pieni.
fn survey(card: &mut Sd, space: &mut [u8], desk: &mut Desk) -> Option<Card> {
    let mut found = Card { size: card.blocks() * BLOCK as u64, volumes: [None; SHOWN], more: 0, home: home() };
    let parts = match parts(card) {
        Ok(parts) => parts,
        // La tabella non torna: la scheda c'è, i volumi no.
        Err(Fault::Broken) => return Some(found),
        Err(e) => {
            warn!("microSD: {e:?}");
            return None;
        }
    };
    found.more = parts.len().saturating_sub(SHOWN) as u8;
    for (to, &part) in found.volumes.iter_mut().zip(parts.iter()) {
        let t = rt::now();
        let size = part.blocks * BLOCK as u64;
        let volume = match Volume::open(&mut *card, part, desk) {
            Ok(mut v) => {
                let opened = rt::now() - t;
                let free = v.free(space).ok();
                info!("microSD: volume {:?} da {} MB aperto in {opened} us, liberi {:?} MB contati in {} us", v.format(), v.size() >> 20, free.map(|f| f >> 20), rt::now() - t - opened);
                storage::Volume { name: Label::new(v.label().chars()), format: v.format(), size: v.size(), health: Health::Good { free } }
            }
            Err(Fault::Unknown(format)) => {
                info!("microSD: volume {format:?} da {} MB, non si legge", size >> 20);
                storage::Volume { name: Label::default(), format, size, health: Health::Unreadable }
            }
            Err(e) => {
                warn!("microSD: volume rovinato, {e:?}");
                let mut block = [0; BLOCK];
                let format = card.read(part.start, &mut block).map_or(Format::Other, |()| identify(&block));
                storage::Volume { name: Label::default(), format, size, health: Health::Broken }
            }
        };
        *to = Some(volume);
    }
    Some(found)
}

/// Cancella la scheda, la rifà in exFAT e ci scrive: un file grande, molti piccoli, uno allungato a pezzetti.
#[inline(never)]
fn renewed(card: &mut Sd, space: &mut [u8], desk: &mut Desk) -> Result<(), Fault<rusty_sd::Fault>> {
    const NOW: Stamp = Stamp { time: Time { year: 2026, month: 12, day: 15, hour: 12, minute: 0, second: 0 }, zone: None };
    const BIG: u64 = 64;
    // Diversi in ogni mega, e uguali se li si rifà: così si controllano senza tenerli.
    let fill = |to: &mut [u8], seed: u32| {
        let mut x = seed.wrapping_mul(0x9E37_79B9) | 1;
        for w in to.as_chunks_mut::<4>().0 {
            (x ^= x << 13, x ^= x >> 17, x ^= x << 5);
            *w = x.to_le_bytes();
        }
    };
    rt::sleep(3_000_000);
    card.open()?;
    let t = rt::now();
    let want = Blank { label: "RUSTY", serial: t as u32, cluster: 0 };
    let part = renew(card, want, space).map_err(|e| match e {
        Trouble::Disk(e) => Fault::Disk(e),
        Trouble::Size => Fault::Refused,
    })?;
    info!("microSD: formattata in {} ms", (rt::now() - t) / 1000);

    let mut v = Volume::open(&mut *card, part, desk)?;
    let root = v.root();
    // Due volte: la seconda sostituisce la prima, e intanto la radio si è calmata.
    for _ in 0..2 {
        let mut file = v.draft(BIG << 20)?;
        let (mut spent, mut longest) = (0, 0);
        for i in 0..BIG {
            fill(space, i as u32);
            let t = rt::now();
            v.push(&mut file, space)?;
            let took = rt::now() - t;
            (spent, longest) = (spent + took, longest.max(took));
        }
        v.save(file, &root, "grande.bin", NOW)?;
        info!("microSD: scritti {BIG} MB a {} KB/s, un MB al massimo in {longest} us", BIG * 1_024_000_000 / spent);
    }

    let t = rt::now();
    v.make_dir(&root, "tanti", NOW)?;
    let many = v.find(root, "tanti")?.dir().ok_or(Fault::Broken)?;
    let mut name = *b"file 000.txt";
    for i in 0..200 {
        for (to, d) in name[5..8].iter_mut().zip([i / 100, i / 10 % 10, i % 10]) {
            *to = b'0' + d as u8;
        }
        v.put(&many, core::str::from_utf8(&name).unwrap_or_default(), &name, NOW)?;
    }
    info!("microSD: 200 file piccoli in {} ms", (rt::now() - t) / 1000);
    let t = rt::now();
    for _ in 0..100 {
        v.append(&root, "diario è lungo.txt", b"una riga di diario, scritta dalla rusty thing\r\n", NOW)?;
    }
    info!("microSD: 100 righe aggiunte in {} ms", (rt::now() - t) / 1000);
    v.remove(&many, "file 007.txt")?;
    v.rename(&many, "file 008.txt", &root, "spostato.txt")?;
    v.sync()?;

    // Si riapre da capo: conta ciò che c'è sulla scheda, non ciò che ci si ricorda.
    drop(v);
    let mut v = Volume::open(&mut *card, part, desk)?;
    let root = v.root();
    let mut file = v.find(root, "GRANDE.BIN")?.file().ok_or(Fault::Broken)?;
    let mut wrong = 0;
    let mut spent = 0;
    let mut piece = [0; 64];
    for i in 0..BIG {
        let t = rt::now();
        v.read(&mut file, i << 20, space)?;
        spent += rt::now() - t;
        let mut x = (i as u32).wrapping_mul(0x9E37_79B9) | 1;
        for w in space.as_chunks::<4>().0 {
            (x ^= x << 13, x ^= x >> 17, x ^= x << 5);
            wrong += (*w != x.to_le_bytes()) as u32;
        }
    }
    info!("microSD: riletti {BIG} MB a {} KB/s, parole diverse {wrong}", BIG * 1_024_000_000 / spent);
    let many = v.find(root, "tanti")?.dir().ok_or(Fault::Broken)?;
    let (mut dir, mut count) = (many, 0);
    while let Some(e) = v.next(&mut dir)? {
        let mut f = e.file().ok_or(Fault::Broken)?;
        let n = v.read(&mut f, 0, &mut piece)?;
        wrong += !piece[..n].iter().map(|&b| b as char).eq(e.name.chars()) as u32;
        count += 1;
    }
    let diary = v.find(root, "diario è lungo.txt")?.file().ok_or(Fault::Broken)?.size();
    info!("microSD: file piccoli {count} su 198, diario {diary} byte, sbagliati {wrong}, ripetizioni {}", card.recovered());
    if wrong > 0 || count != 198 { Err(Fault::Broken) } else { Ok(()) }
}

/// Legge i primi 16 MB a pezzi di varie misure, e controlla che tornino sempre uguali.
fn measure(card: &mut Sd, space: &mut [u8]) -> ! {
    rt::sleep(3_000_000);
    while card.open().is_err() {
        rt::sleep(1_000_000);
    }
    let sum = |data: &[u8]| data.as_chunks::<4>().0.iter().fold(0u32, |s, w| s.rotate_left(5) ^ u32::from_le_bytes(*w));
    let mut first = None;
    for turn in 0u32.. {
        while PAUSED.load(Ordering::Relaxed) {
            rt::sleep(100_000);
        }
        {
            let (t, mut longest, mut all, mut wrong) = (rt::now(), 0, 0u32, 0);
            let mut busy = 0;
            for i in 0..16 {
                let a = rt::now();
                if let Err(e) = card.read(i * 2048, space) {
                    warn!("microSD: errore {e:?} al giro {turn}");
                    wrong += 1;
                }
                let took = rt::now() - a;
                longest = longest.max(took);
                busy += took;
                all = all.rotate_left(1) ^ sum(space);
            }
            let same = *first.get_or_insert(all) == all;
            info!("microSD: giro {turn}, {} KB/s, un MB al massimo in {longest} us, uguale {same}, errori {wrong}, {} us", 16_384_000_000 / busy, rt::now() - t);
        }
        rt::sleep(200_000);
    }
    unreachable!()
}
