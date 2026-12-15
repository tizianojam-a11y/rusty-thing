//! Le impostazioni: chiunque le cambia, un task le salva con calma.
//!
//! Scrivere la flash costa millisecondi, ma il programma gira dalla PSRAM: intanto schermo, touch e
//! rete continuano, perché questo task cede il passo a tutti.

use core::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};
use critical_section::Mutex;
use esp_hal::{
    flash::{Config, Flash},
    peripherals::FLASH,
};
use log::{error, info, warn};
use rusty_bsp::settings::Region;
use rusty_hosted::peer::Bond;
use rusty_rt as rt;
use rusty_settings::{Journal, SavedNetwork, Settings};

static CURRENT: Mutex<Cell<Settings>> = Mutex::new(Cell::new(Settings::DEFAULT));
/// L'ultima modifica non è ancora sulla flash.
static PENDING: AtomicBool = AtomicBool::new(false);
static SAVER: Mutex<Cell<Option<rt::Task>>> = Mutex::new(Cell::new(None));
/// Chi trascina un cursore cambia un valore decine di volte al secondo: si salva quando ha finito.
const CALM: u64 = 500_000;

/// Legge le impostazioni salvate, all'avvio. Senza flash si va avanti con quelle di partenza.
pub fn open(flash: FLASH<'static>) -> Option<Journal<Region>> {
    let t = rt::now();
    let Some(region) = Flash::new(flash, Config::default()).ok().and_then(Region::find) else {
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
    PENDING.load(Ordering::Relaxed)
}

/// Una rete in cui si è entrati: da ora ci si rientra da soli.
pub fn remember(name: &[u8], password: &[u8]) {
    change(|s| s.network = SavedNetwork::new(name, password));
}

/// Il gamepad abbinato, o nessuno.
pub fn remember_gamepad(bond: Option<Bond>) {
    change(|s| s.gamepad = bond.map(|b| b.to_bytes()));
}

/// Il task che salva.
pub fn run(mut journal: Journal<Region>) -> ! {
    critical_section::with(|cs| SAVER.borrow(cs).set(Some(rt::Task::current())));
    #[cfg(feature = "memory-test")]
    test(&mut journal);
    loop {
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
        match journal.save(&wanted) {
            Ok(()) => info!("impostazioni: salvate in {} us", rt::now() - t),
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
}
