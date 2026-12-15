//! Cadere e rialzarsi. Un errore che ferma il sistema lascia scritto il perché in una memoria che resta, e la scheda
//! riparte. Un blocco muto lo chiude il watchdog del chip.
//!
//! La memoria è la RAM a basso consumo (LP): un riavvio non la tocca, togliere la corrente la perde. Non ci si scrive
//! nessuna parola di rete né dati dell'utente: solo il messaggio del programma.

use core::{
    fmt,
    sync::atomic::{AtomicBool, Ordering},
};
use esp_hal::{
    ram,
    rtc_cntl::{Rwdt, SocResetReason},
    system::{reset_reason, software_reset},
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

/// Si sta cadendo: ciò che va nel log va anche nella memoria che resta.
static FALLING: AtomicBool = AtomicBool::new(false);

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
        let Some(w) = TEXT.get(n / 4) else { break };
        let shift = n % 4 * 8;
        w.store(w.load(Ordering::Relaxed) & !(0xFF << shift) | (b as u32) << shift, Ordering::Relaxed);
        n += 1;
    }
    LENGTH.store(n as u32, Ordering::Relaxed);
}

/// Comincia la caduta. Torna `false` se un altro stava già cadendo.
pub(crate) fn fall() -> bool {
    if FALLING.swap(true, Ordering::SeqCst) {
        return false;
    }
    LENGTH.store(0, Ordering::Relaxed);
    FALLS.store(FALLS.load(Ordering::Relaxed).saturating_add(1) | TOLD, Ordering::Relaxed);
    true
}

/// Il log passa di qui: durante una caduta si conserva.
pub(crate) fn overhear(args: &fmt::Arguments) {
    struct Into;
    impl fmt::Write for Into {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            add(s);
            Ok(())
        }
    }
    // Le righe di soli segni non dicono niente.
    if FALLING.load(Ordering::Relaxed) && args.as_str().is_none_or(|s| !s.is_empty() && !s.contains("===")) {
        let _ = fmt::Write::write_fmt(&mut Into, format_args!("{args} "));
    }
}

/// La fine di ogni panico: `esp-backtrace` la chiama (feature `custom-halt`) dopo aver scritto tutto.
#[unsafe(no_mangle)]
extern "Rust" fn custom_halt() -> ! {
    // Il PC ha ancora da leggere le ultime righe.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(100) {}
    software_reset()
}

/// Il watchdog del chip: se nessuno lo nutre per `patience`, riavvia tutto. Non dipende dai processori né dal loro
/// orologio (TRM ESP32-P4, capitolo "Watchdog Timers", RWDT).
pub struct Keeper(Rwdt);

impl Keeper {
    pub fn new(mut dog: Rwdt, patience: Duration) -> Self {
        dog.enable();
        dog.set_timeout(esp_hal::rtc_cntl::RwdtStage::Stage0, patience);
        dog.feed();
        Self(dog)
    }

    pub fn feed(&mut self) {
        self.0.feed();
    }
}
