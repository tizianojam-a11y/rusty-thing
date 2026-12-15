//! A turno sul controller SDIO: la radio e la microSD stanno su due slot dello stesso motore.
//!
//! Il motore lo prende chi arriva, e chi legge un file lungo lo riprende appena lo lascia: la radio non
//! passava mai (Wi-Fi da 33 a meno di 4 Mbit/s, misurato). Perciò l'altro chiede [`give_way`] fra una
//! lettura e la prossima: se la radio ha da fare passa lei, ma non per sempre.

use core::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};
use critical_section::Mutex;
use esp_hal::peripherals::GPIO;
use rusty_rt as rt;

/// La radio sta lavorando, o vorrebbe.
static WORKING: AtomicBool = AtomicBool::new(false);
/// Chi ha usato il motore ha visto il chip chiamare mentre la radio dormiva.
static CALLED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct Turns {
    radio: Option<rt::Task>,
    guest: Option<rt::Task>,
    /// Quando la radio ha finito l'ultima volta.
    rested: u64,
}

static TURNS: Mutex<Cell<Turns>> = Mutex::new(Cell::new(Turns { radio: None, guest: None, rested: 0 }));
/// Dopo un silenzio così lungo le letture possono essere più grandi.
const QUIET: u64 = 100_000;

/// Il chip tiene bassa la linea D1 finché il suo avviso non viene letto. Sulla nostra scheda è il GPIO15.
pub(crate) fn calling() -> bool {
    GPIO::regs().in_().read().bits() & 1 << 15 == 0
}

/// La radio si sveglia. La chiama solo il suo task.
pub(crate) fn begin() {
    WORKING.store(true, Ordering::Release);
}

/// Se il chip ha chiamato mentre il motore serviva l'altro slot.
pub(crate) fn called() -> bool {
    CALLED.swap(false, Ordering::AcqRel)
}

/// La radio va a dormire: se qualcuno aspettava, tocca a lui.
pub(crate) fn rest() {
    if WORKING.swap(false, Ordering::AcqRel) {
        let guest = critical_section::with(|cs| {
            let cell = TURNS.borrow(cs);
            let t = cell.get();
            cell.set(Turns { radio: Some(rt::Task::current()), guest: None, rested: rt::now() });
            t.guest
        });
        if let Some(guest) = guest {
            guest.unpark();
        }
    }
}

/// L'ospite ha tenuto il motore per `spent` microsecondi. Se la radio ha da fare la lascia passare, al più
/// per il doppio di quel tempo: gli resta almeno un terzo. Dice se la radio tace da un po'.
pub fn give_way(spent: u64) -> bool {
    let until = rt::now() + 2 * spent;
    loop {
        let (radio, rested) = critical_section::with(|cs| {
            let cell = TURNS.borrow(cs);
            let t = cell.get();
            cell.set(Turns { guest: Some(rt::Task::current()), ..t });
            (t.radio, t.rested)
        });
        let working = WORKING.load(Ordering::Acquire);
        // L'avviso del chip è un fronte, e mentre il motore serve l'altro slot si può perdere: la linea no.
        let calls = calling();
        let now = rt::now();
        if !working && !calls || now >= until {
            // Chi ha finito non va più svegliato.
            critical_section::with(|cs| {
                let cell = TURNS.borrow(cs);
                cell.set(Turns { guest: None, ..cell.get() });
            });
            return !working && !calls && now - rested.min(now) > QUIET;
        }
        if !working && let Some(radio) = radio {
            CALLED.store(true, Ordering::Release);
            radio.unpark();
        }
        rt::park_until(until);
    }
}
