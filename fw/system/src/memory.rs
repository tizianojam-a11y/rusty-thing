//! Le impostazioni: chiunque le cambia, un task le salva con calma.
//!
//! Scrivere la flash costa millisecondi, ma il programma gira dalla PSRAM: intanto schermo, touch e
//! rete continuano, perché questo task cede il passo a tutti.

use core::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(feature = "usb-boot")]
use crate::{keep, storage};
#[cfg(not(feature = "usb-boot"))]
use crate::programs;
use crate::programs::Turn;
use critical_section::Mutex;
#[cfg(not(feature = "usb-boot"))]
use esp_hal::flash::{Config, Flash};
use esp_hal::peripherals::FLASH;
use log::{error, info, warn};
use rusty_bsp::settings::Region;
use rusty_hosted::peer::Bond;
use rusty_rt as rt;
use rusty_abi::Error;
use rusty_settings::{vault, Journal, SavedNetwork, Settings};

static CURRENT: Mutex<Cell<Settings>> = Mutex::new(Cell::new(Settings::DEFAULT));
/// L'ultima modifica non è ancora sulla flash.
static PENDING: AtomicBool = AtomicBool::new(false);
static SAVER: Mutex<Cell<Option<rt::Task>>> = Mutex::new(Cell::new(None));
/// Chi trascina un cursore cambia un valore decine di volte al secondo: si salva quando ha finito.
const CALM: u64 = 500_000;

/// La flash non si tocca: le impostazioni vengono dalla microSD, e il suo task deve già girare.
#[cfg(feature = "usb-boot")]
pub fn open(_: FLASH<'static>) -> Option<Journal<Region>> {
    let journal = Journal::open(keep::region()).ok()?;
    critical_section::with(|cs| CURRENT.borrow(cs).set(*journal.saved()));
    Some(journal)
}

/// Legge le impostazioni salvate, all'avvio. Senza flash si va avanti con quelle di partenza.
#[cfg(not(feature = "usb-boot"))]
pub fn open(flash: FLASH<'static>) -> Option<Journal<Region>> {
    let t = rt::now();
    let flash = Flash::new(flash, Config::default()).inspect_err(|e| error!("flash: {e:?}")).ok().map(|mut f| {
        programs::map(&mut f);
        f
    });
    let Some(region) = flash.and_then(Region::find) else {
        error!("impostazioni: la flash non ha la partizione nvs, non si salva niente");
        return None;
    };
    match Journal::open(region) {
        Ok(j) => {
            critical_section::with(|cs| CURRENT.borrow(cs).set(*j.saved()));
            info!("impostazioni: lette in {} us, rete salvata: {}", rt::now() - t, j.saved().network.is_some());
            Some(j)
        }
        Err(e) => {
            error!("impostazioni: {e:?}");
            None
        }
    }
}

pub fn current() -> Settings {
    critical_section::with(|cs| CURRENT.borrow(cs).get())
}

/// Il fuso orario scelto.
pub fn zone() -> rusty_time::Zone {
    rusty_time::Zone::from_number(current().zone)
}

/// Cambia le impostazioni. Arrivano sulla flash dopo mezzo secondo senza altre modifiche.
pub fn change(f: impl FnOnce(&mut Settings)) {
    let saver = critical_section::with(|cs| {
        let cell = CURRENT.borrow(cs);
        let mut s = cell.get();
        f(&mut s);
        cell.set(s);
        PENDING.store(true, Ordering::Relaxed);
        SAVER.borrow(cs).get()
    });
    if let Some(saver) = saver {
        saver.unpark();
    }
}

/// C'è qualcosa di non ancora salvato: non è il momento di riavviare.
pub fn pending() -> bool {
    #[cfg(feature = "usb-boot")]
    if keep::busy() || OWED.load(Ordering::Relaxed) {
        return true;
    }
    PENDING.load(Ordering::Relaxed)
}

/// La copia sulla microSD è rimasta indietro.
#[cfg(feature = "usb-boot")]
static OWED: AtomicBool = AtomicBool::new(false);

/// Porta tutto sulla microSD. `false`: sta ancora scrivendo la volta prima.
#[cfg(feature = "usb-boot")]
fn settle(journal: &mut Journal<Region>) -> bool {
    if OWED.load(Ordering::Relaxed) {
        if !keep::post(journal.store()) {
            return false;
        }
        OWED.store(false, Ordering::Relaxed);
        storage::nudge();
    }
    true
}

/// Una rete in cui si è entrati: da ora ci si rientra da soli.
pub fn remember(name: &[u8], password: &[u8]) {
    change(|s| s.network = SavedNetwork::new(name, password));
}

/// Il gamepad abbinato, o nessuno.
pub fn remember_gamepad(bond: Option<Bond>) {
    change(|s| s.gamepad = bond.map(|b| b.to_bytes()));
}

/// La cassaforte delle app sta in fondo alla flash, dove il programma non arriva mai: caricarne uno nuovo non la tocca.
const VAULT: u32 = 16 * rusty_settings::SECTOR;

/// Una richiesta alla cassaforte, dal task dello schermo.
struct Post {
    key: heapless::String<{ vault::KEY }>,
    /// Byte da affidare, in `data`; `None` per riavere ciò che c'è.
    keep: Option<usize>,
    data: &'static mut [u8],
    room: &'static mut vault::Room,
    answer: Result<usize, Error>,
}

static POST: Mutex<RefCell<Option<Post>>> = Mutex::new(RefCell::new(None));
/// La richiesta è del task che salva.
static ASKED: AtomicBool = AtomicBool::new(false);

/// Memoria per lavorare: un settore, e il più che si può affidare.
pub const ROOM: usize = size_of::<vault::Room>() + vault::MOST;

/// La dà, allineata a 4.
pub fn give(space: &'static mut [u8]) {
    let (room, data) = space.split_at_mut(size_of::<vault::Room>());
    // SAFETY: byte visti come parole: ogni contenuto va bene, e `align_to_mut` pensa all'allineamento.
    let room = unsafe { room.align_to_mut::<vault::Room>() }.1.first_mut().expect("memoria allineata");
    let data = &mut data[..vault::MOST];
    critical_section::with(|cs| *POST.borrow_ref_mut(cs) = Some(Post { key: heapless::String::new(), keep: None, data, room, answer: Ok(0) }));
}

/// Passa una richiesta e aspetta. La memoria intanto è fuori da [`POST`]: la tocca uno solo.
fn vault(key: &str, keep: Option<&[u8]>, take: impl FnOnce(&[u8])) -> Result<usize, Error> {
    let saver = critical_section::with(|cs| SAVER.borrow(cs).get()).ok_or(Error::Device)?;
    let mut post = critical_section::with(|cs| POST.borrow_ref_mut(cs).take()).ok_or(Error::Busy)?;
    post.key.clear();
    let fits = keep.is_none_or(|k| k.len() <= post.data.len()) && post.key.push_str(key).is_ok();
    if fits {
        if let Some(k) = keep {
            post.data[..k.len()].copy_from_slice(k);
        }
        post.keep = keep.map(<[u8]>::len);
        critical_section::with(|cs| *POST.borrow_ref_mut(cs) = Some(post));
        ASKED.store(true, Ordering::Release);
        while ASKED.load(Ordering::Acquire) {
            saver.unpark();
            rt::sleep(2_000);
        }
        post = critical_section::with(|cs| POST.borrow_ref_mut(cs).take()).ok_or(Error::Device)?;
    } else {
        post.answer = Err(Error::Full);
    }
    let answer = post.answer;
    if let (Ok(n), None) = (answer, keep) {
        take(&post.data[..n]);
    }
    // Qui passano password: non restano in memoria.
    post.data.fill(0);
    critical_section::with(|cs| *POST.borrow_ref_mut(cs) = Some(post));
    answer
}

/// Affida `what` a nome dell'app `id`.
pub fn keep(id: &str, what: &[u8]) -> Result<(), Error> {
    vault(id, Some(what), |_| ()).map(|_| ())
}

/// Dà a `take` ciò che l'app `id` aveva affidato.
pub fn kept(id: &str, take: impl FnOnce(&[u8])) -> Result<usize, Error> {
    vault(id, None, take)
}

fn attend(journal: &mut Journal<Region>) {
    let Some(mut post) = critical_section::with(|cs| POST.borrow_ref_mut(cs).take()) else { return };
    let Post { key, keep, data, room, answer } = &mut post;
    let t = rt::now();
    let turn = Turn::take();
    let mut store = journal.store().tail(VAULT);
    let done = match *keep {
        Some(n) => vault::save(&mut store, key, &data[..n], room).map(|()| Some(n)),
        None => vault::load(&mut store, key, room).inspect(|n| {
            if let Some(n) = *n {
                // SAFETY: parole viste come byte; `load` non ne dice mai più di quante ce ne stanno.
                let from = unsafe { core::slice::from_raw_parts(room[vault::START..].as_ptr().cast::<u8>(), n) };
                data[..n].copy_from_slice(from);
            }
        }),
    };
    let done = match done {
        Ok(n) => n.ok_or(Error::NotFound),
        Err(vault::Error::Full) => Err(Error::Full),
        Err(e) => {
            error!("cassaforte: {e:?}");
            Err(Error::Device)
        }
    };
    drop(turn);
    room.fill(0);
    #[cfg(feature = "usb-boot")]
    if keep.is_some() && done.is_ok() {
        OWED.store(true, Ordering::Relaxed);
    }
    info!("cassaforte: {} in {} us", if keep.is_some() { "scritta" } else { "letta" }, rt::now() - t);
    *answer = done;
    critical_section::with(|cs| *POST.borrow_ref_mut(cs) = Some(post));
    ASKED.store(false, Ordering::Release);
}

/// Il task che salva.
pub fn run(mut journal: Journal<Region>) -> ! {
    critical_section::with(|cs| SAVER.borrow(cs).set(Some(rt::Task::current())));
    #[cfg(feature = "memory-test")]
    test(&mut journal);
    loop {
        if ASKED.load(Ordering::Acquire) {
            attend(&mut journal);
        }
        #[cfg(feature = "usb-boot")]
        if !settle(&mut journal) {
            rt::sleep(5_000);
            continue;
        }
        let wanted = current();
        if wanted == *journal.saved() {
            // Dentro la stessa sezione di `change`: una modifica arrivata adesso resta segnata.
            critical_section::with(|cs| {
                if CURRENT.borrow(cs).get() == wanted {
                    PENDING.store(false, Ordering::Relaxed);
                }
            });
            rt::park();
            continue;
        }
        rt::sleep(CALM);
        if wanted != current() {
            continue;
        }
        let t = rt::now();
        let turn = Turn::take();
        let saved = journal.save(&wanted);
        drop(turn);
        match saved {
            Ok(()) => {
                #[cfg(feature = "usb-boot")]
                OWED.store(true, Ordering::Relaxed);
                info!("impostazioni: salvate in {} us", rt::now() - t)
            }
            Err(e) => {
                warn!("impostazioni: non salvate, {e:?}");
                rt::sleep(10_000_000);
            }
        }
    }
}

/// Salva 40 volte, abbastanza da cancellare più di un settore, misurando quanto ritarda intanto un
/// task che si sveglia ogni millisecondo su ciascun core. La rete finta resta salvata: al riavvio
/// seguente la prova la deve ritrovare, e la dimentica.
#[cfg(feature = "memory-test")]
fn test(journal: &mut Journal<Region>) {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use esp_hal::system::Cpu;
    static LATE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
    static STACKS: [static_cell::ConstStaticCell<rt::Stack<2048>>; 2] = [const { static_cell::ConstStaticCell::new(rt::Stack::new()) }; 2];
    for (i, core) in [Cpu::ProCpu, Cpu::AppCpu].into_iter().enumerate() {
        rt::spawn("puntuale", 25, core, STACKS[i].take(), move || {
            loop {
                let due = rt::now() + 1000;
                rt::sleep_until(due);
                LATE[i].fetch_max((rt::now() - due) as u32, Relaxed);
            }
        });
    }
    let fake = SavedNetwork::new(b"rusty-prova-inesistente", b"prova-di-nulla");
    let found = journal.saved().network.is_some();
    if found && journal.saved().network != fake {
        // Non si tocca una rete vera.
        return warn!("prova memoria: c'è una rete dell'utente, prova annullata");
    }
    rt::sleep(6_000_000);
    info!("prova memoria: rete finta ritrovata: {found}");
    let late = || [LATE[0].swap(0, Relaxed), LATE[1].swap(0, Relaxed)];
    info!("prova memoria: ritardo massimo dei task a riposo {:?} us", late());
    let mut times = [0u32; 40];
    for (i, time) in times.iter_mut().enumerate() {
        let s = Settings { brightness: 41 + i as u8, network: if found { None } else { fake }, ..Settings::DEFAULT };
        let t = rt::now();
        if let Err(e) = journal.save(&s) {
            error!("prova memoria: {e:?}");
        }
        *time = (rt::now() - t) as u32;
    }
    info!("prova memoria: ritardo massimo mentre si salva {:?} us", late());
    info!("prova memoria: 40 salvataggi, us {times:?}");
    critical_section::with(|cs| CURRENT.borrow(cs).set(*journal.saved()));
    #[cfg(feature = "usb-boot")]
    OWED.store(true, Ordering::Relaxed);
}
