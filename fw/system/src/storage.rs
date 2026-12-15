//! Il task della microSD: riconosce la scheda e racconta che cosa c'è. Non ci scrive.

use core::{cell::Cell, sync::atomic::{AtomicBool, AtomicU32, Ordering}};
use critical_section::Mutex;
use log::{info, warn};
use rusty_fs::{BLOCK, Disk, Fault, Format, Volume, identify, parts};
use rusty_rt as rt;
use rusty_sd::Sd;
use rusty_ui::storage::{self, Action, Card, Health, Label, SHOWN, State};

/// Memoria per i conti: più è grande, meno richieste servono. Sta in PSRAM.
pub const SPACE: usize = if cfg!(feature = "sd-test") { 1 << 20 } else { 64 * 1024 };

/// La prova di velocità si ferma finché è vero.
#[cfg_attr(not(feature = "speed-test"), allow(dead_code))]
pub static PAUSED: AtomicBool = AtomicBool::new(false);

/// Ogni quanto si controlla se la scheda c'è ancora, o se ne è arrivata una. Solo a pagina aperta: il
/// connettore non ha un contatto che lo dica, e chiedere costa.
const CHECK: u64 = 1_000_000;

/// Che cosa vuole chi sta davanti allo schermo.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Wish {
    /// La pagina della memoria è aperta.
    watched: bool,
    /// Ha chiesto di togliere la scheda.
    out: bool,
}

static WISH: Mutex<Cell<Wish>> = Mutex::new(Cell::new(Wish { watched: false, out: false }));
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

/// Si può chiamare a ogni quadro dello schermo.
pub fn watch(on: bool) {
    wish(|w| w.watched = on);
}

pub fn obey(action: Action) {
    wish(|w| w.out = action == Action::Remove);
}

fn wanted() -> Wish {
    critical_section::with(|cs| WISH.borrow(cs).get())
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

pub fn run(mut card: Sd, screen: rt::Task, space: &'static mut [u8]) -> ! {
    critical_section::with(|cs| TASK.borrow(cs).set(Some(rt::Task::current())));
    if cfg!(feature = "sd-test") {
        measure(&mut card, screen, space);
    }
    // Una volta all'avvio, perché la scheda sia già pronta per chi la usa.
    let mut inside = look(&mut card, screen, space);
    loop {
        let Wish { watched, out } = wanted();
        if out && inside {
            // Non c'è niente da chiudere: si legge soltanto. Da qui nessuno la usa più.
            tell(State::Out, screen);
        }
        if !watched {
            rt::park();
            continue;
        }
        if inside && !card.is_there() {
            info!("microSD: non c'è più");
            inside = false;
            // Tolta: ciò che si era chiesto è fatto, e la prossima che entra si usa.
            wish(|w| w.out = false);
        }
        if !inside || !wanted().out && matches!(state(), State::Out) {
            inside = look(&mut card, screen, space);
        }
        rt::park_until(rt::now() + CHECK);
    }
}

/// Riconosce la scheda e racconta che cosa c'è. `true` se c'è una scheda che risponde.
fn look(card: &mut Sd, screen: rt::Task, space: &mut [u8]) -> bool {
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
    tell(survey(card, space).map_or(State::Faulty, State::In), screen);
    true
}

/// I volumi, e quanto sono pieni.
fn survey(card: &mut Sd, space: &mut [u8]) -> Option<Card> {
    let mut found = Card { size: card.blocks() * BLOCK as u64, volumes: [None; SHOWN], more: 0 };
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
        let volume = match Volume::open(&mut *card, part) {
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

/// Legge i primi 16 MB a pezzi di varie misure, e controlla che tornino sempre uguali.
fn measure(card: &mut Sd, screen: rt::Task, space: &mut [u8]) -> ! {
    rt::sleep(3_000_000);
    while !look(card, screen, space) {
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
