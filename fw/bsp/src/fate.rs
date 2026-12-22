//! Cadere e rialzarsi. Un errore che ferma il sistema lascia scritto il perché in una memoria che resta, e la scheda
//! riparte. Un blocco muto lo chiude il watchdog del chip.
//!
//! La memoria è la RAM a basso consumo (LP): un riavvio non la tocca, togliere la corrente la perde. Non ci si scrive
//! nessuna parola di rete né dati dell'utente: solo il messaggio del programma.

use crate::usb_log;
use core::{
    fmt::{self, Write},
    panic::PanicInfo,
    sync::atomic::{AtomicBool, Ordering},
};
use esp_hal::{
    ram,
    peripherals::RTC_TIMER,
    rtc_cntl::{Rtc, Rwdt, RwdtStage, SocResetReason},
    system::reset_reason,
    time::{Duration, Instant},
};
use portable_atomic::AtomicU32;
use rusty_kernel::watch::{Boot, boot};

const WORDS: usize = 64;
/// Dice che il resto l'abbiamo scritto noi: all'accensione la memoria contiene qualunque cosa.
const MARK: u32 = 0x7457_A110;

// Solo letture e scritture semplici: qui un disturbo può arrivare a metà, e ogni contenuto deve andar bene.
#[ram(unstable(rtc_fast, persistent))]
static STATE: AtomicU32 = AtomicU32::new(0);
/// Quante cadute di fila.
#[ram(unstable(rtc_fast, persistent))]
static FALLS: AtomicU32 = AtomicU32::new(0);
/// Il messaggio, e quanti byte sono.
#[ram(unstable(rtc_fast, persistent))]
static LENGTH: AtomicU32 = AtomicU32::new(0);
#[ram(unstable(rtc_fast, persistent))]
static TEXT: [AtomicU32; WORDS] = [const { AtomicU32::new(0) }; WORDS];

/// Si sta cadendo: da qui si esce solo col riavvio.
static FALLING: AtomicBool = AtomicBool::new(false);
/// Questo avvio viene da una caduta: [`Reason`] dice quale.
static FELL: AtomicBool = AtomicBool::new(false);

/// Questo avvio viene da una caduta. Vale dopo [`begin`].
pub fn fell() -> bool {
    FELL.load(Ordering::Relaxed)
}

/// Che cosa era successo prima di questo avvio.
#[derive(Clone, Copy, Debug)]
pub struct Past {
    pub boot: Boot,
    /// È ripartita per un errore, non perché l'ha voluto qualcuno.
    pub fell: bool,
    pub falls: u32,
}

/// Il messaggio dell'ultima caduta.
pub struct Reason;

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut bytes = [0; WORDS * 4];
        for (to, w) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(&TEXT) {
            *to = w.load(Ordering::Relaxed).to_le_bytes();
        }
        let n = (LENGTH.load(Ordering::Relaxed) as usize).min(bytes.len());
        // Può essere tagliato a metà di una lettera.
        bytes[..n].utf8_chunks().try_for_each(|c| f.write_str(c.valid()))
    }
}

/// Da chiamare una volta, all'inizio. Il messaggio resta leggibile con [`Reason`] fino alla prossima caduta.
pub fn begin() -> Past {
    let reason = reset_reason();
    if STATE.load(Ordering::Relaxed) != MARK || matches!(reason, None | Some(SocResetReason::ChipPowerOn)) {
        FALLS.store(0, Ordering::Relaxed);
        LENGTH.store(0, Ordering::Relaxed);
        STATE.store(MARK, Ordering::Relaxed);
        return Past { boot: Boot::Normal, fell: false, falls: 0 };
    }
    let mute = matches!(reason, Some(SocResetReason::CoreRtcWdt | SocResetReason::SysRtcWdt | SocResetReason::Cpu0RtcWdt));
    // Bit alto: la caduta l'ha segnata chi è caduto, e qui si ripulisce.
    let falls = FALLS.load(Ordering::Relaxed);
    let (told, mut falls) = (falls & TOLD != 0, falls & !TOLD);
    if mute && !told {
        falls = falls.saturating_add(1);
        LENGTH.store(0, Ordering::Relaxed);
        add("blocco muto: l'ha riavviata il watchdog del chip");
    }
    // Il tasto, o un programma nuovo: si ricomincia da capo.
    let fell = mute || told;
    if !fell {
        falls = 0;
        LENGTH.store(0, Ordering::Relaxed);
    }
    FALLS.store(falls, Ordering::Relaxed);
    FELL.store(fell, Ordering::Relaxed);
    Past { boot: boot(falls), fell, falls }
}

const TOLD: u32 = 1 << 31;

/// È in piedi da abbastanza: la prossima caduta è la prima.
pub fn healthy() {
    FALLS.store(0, Ordering::Relaxed);
}

/// Aggiunge al messaggio. Senza lock: chi cade può averne uno in mano, o averlo l'altro core.
fn add(text: &str) {
    let mut n = LENGTH.load(Ordering::Relaxed) as usize;
    for &b in text.as_bytes() {
        // Sta tutto su una riga del log.
        let b = if b == b'\n' { b' ' } else { b };
        let Some(w) = TEXT.get(n / 4) else { break };
        let shift = n % 4 * 8;
        w.store(w.load(Ordering::Relaxed) & !(0xFF << shift) | (b as u32) << shift, Ordering::Relaxed);
        n += 1;
    }
    LENGTH.store(n as u32, Ordering::Relaxed);
}

/// La fine di ogni panico, da qualunque core: salva il perché, prova a scriverlo, riavvia.
///
/// L'ordine conta. Chi cade può avere in mano un lock, o averlo un altro che non lo lascerà più: perciò prima si arma
/// il watchdog, poi si salva il messaggio senza lock, e solo alla fine si prova il log. Se si resta lì, pazienza.
pub fn fall(info: &PanicInfo, trace: impl Iterator<Item = usize>) -> ! {
    struct Into;
    impl Write for Into {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            add(s);
            Ok(())
        }
    }
    if FALLING.swap(true, Ordering::SeqCst) {
        // È caduto anche l'altro core, o di nuovo questo mentre raccontava: vale il primo, e il watchdog è armato.
        loop {
            core::hint::spin_loop();
        }
    }
    // SAFETY: da qui non si torna, e il timer non si usa: serve solo per arrivare al watchdog.
    let mut dog = Rtc::new(unsafe { RTC_TIMER::steal() }).rwdt;
    let mut bite = |after| {
        dog.enable();
        dog.set_timeout(RwdtStage::Stage0, Duration::from_millis(after));
        dog.feed();
    };
    bite(1_000);
    LENGTH.store(0, Ordering::Relaxed);
    FALLS.store(FALLS.load(Ordering::Relaxed).saturating_add(1) | TOLD, Ordering::Relaxed);
    let _ = write!(Into, "{info}, da");
    trace.for_each(|pc| {
        let _ = write!(Into, " {pc:x}");
    });

    usb_log::direct();
    log::error!("{Reason}");
    wait(100);
    // Non `software_reset`: per prima cosa ferma il core 1, e se a cadere è stato lui si ferma da solo e basta
    // (`vendor/esp-hal/src/soc/esp32p4/cpu_control.rs`, `pre_system_reset`). Il watchdog riavvia tutto da chiunque.
    loop {
        // L'altro core può toccarlo nello stesso istante: nel dubbio si ripete.
        bite(5);
        wait(50);
    }
}

fn wait(millis: u64) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(millis) {}
}

/// Il watchdog del chip: se nessuno lo nutre per `patience`, riavvia tutto. Non dipende dai processori né dal loro
/// orologio (TRM ESP32-P4, capitolo "Watchdog Timers", RWDT).
pub struct Keeper(Rwdt);

impl Keeper {
    pub fn new(mut dog: Rwdt, patience: Duration) -> Self {
        dog.enable();
        dog.set_timeout(RwdtStage::Stage0, patience);
        dog.feed();
        Self(dog)
    }

    pub fn feed(&mut self) {
        // Chi sta cadendo l'ha armato per sé: nutrirlo lo terrebbe in vita a metà.
        if !FALLING.load(Ordering::Relaxed) {
            self.0.feed();
        }
    }
}
