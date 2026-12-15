//! Il tempo del kernel: il contatore e il comparatore che il P4 ha dentro ogni core (CLINT).
//!
//! È il timer standard RISC-V: `mtime` è un contatore solo, comune ai due core, e gira alla
//! frequenza della CPU; `mtimecmp` è uno per core, e chiede l'interruzione 7 finché
//! `mtime >= mtimecmp`. Quindi un istante già passato scatta subito e non si può perdere.
//! Registri: blocco CLINT del PAC `esp32p4` 0.5.0.
//!
//! Perché non il systimer di esp-hal (misure in docs/bench/bench.md): leggerlo costa 202 cicli
//! contro 11, e riprogrammarlo col comparatore acceso su un istante già passato perde l'allarme.

use esp_hal::interrupt::{CpuInterrupt, InterruptKind, Priority};

/// Scatti per microsecondo: la CPU a 400 MHz. [`init`] controlla che sia così.
pub const TICKS_PER_US: u64 = 400;
pub const NEVER: u64 = u64::MAX;
/// L'interruzione del timer macchina nel CLIC.
const LINE: usize = 7;

#[inline(always)]
fn clint() -> &'static esp32p4::clint::RegisterBlock {
    // SAFETY: blocco sempre mappato; a questo indirizzo ogni core vede i propri registri.
    unsafe { &*esp32p4::CLINT::PTR }
}

/// Scatti dall'accensione della scheda: un riavvio non li azzera.
#[inline(always)]
pub fn ticks() -> u64 {
    // Leggere una metà fa fotografare l'altra (`mtime_sam`, acceso in `init`).
    clint().mtime().read().bits()
}

/// Quando questo core vuole essere interrotto. [`NEVER`] = mai.
#[inline(always)]
pub fn set(at: u64) {
    // SAFETY: registro di soli dati. Si chiama a interruzioni spente: il valore a metà tra le due
    // scritture da 32 bit può accendere la richiesta, che però si rispegne con la seconda.
    clint().mtimecmp().write(|w| unsafe { w.bits(at) });
}

/// Mette `handler` al posto del gestore vuoto dell'interruzione 7, nelle tabelle dei due core.
///
/// # Safety
/// `handler` deve essere un gestore grezzo, che salva ciò che tocca e torna con `mret`. Va chiamata
/// dal core 0 prima di avviare il core 1.
pub unsafe fn install(handler: unsafe extern "C" fn()) {
    unsafe extern "C" {
        // Tabelle dei vettori di esp-hal 1.3.0, `src/interrupt/riscv/clic.rs`.
        static mut _mtvt_table: [u32; 48];
        static mut _mtvt_table2: [u32; 48];
        // Funzioni della ROM, usate allo stesso modo da esp-hal (`src/soc/esp32p4/mod.rs`).
        fn Cache_WriteBack_Addr(caches: u32, addr: u32, size: u32);
        fn Cache_Invalidate_Addr(caches: u32, addr: u32, size: u32);
    }
    const ICACHES: u32 = 0b11;
    const DCACHE: u32 = 1 << 4;
    for table in [&raw mut _mtvt_table, &raw mut _mtvt_table2] {
        let table = table.cast::<u32>();
        // SAFETY: una parola dentro la tabella, che in questo momento nessun altro scrive. Poi la si
        // porta dalla cache dati alla memoria, da dove la CPU legge i vettori.
        critical_section::with(|_| unsafe {
            table.add(LINE).write_volatile(handler as usize as u32);
            core::arch::asm!("fence.i");
            Cache_WriteBack_Addr(DCACHE, table as u32, 48 * 4);
            Cache_Invalidate_Addr(ICACHES, table as u32, 48 * 4);
        });
    }
}

/// Accende il timer del core che chiama, alla priorità minima: come il cambio di contesto, non
/// interrompe i gestori dei driver.
pub fn init() {
    assert_eq!(esp_hal::clock::cpu_clock().as_mhz() as u64, TICKS_PER_US);
    set(NEVER);
    clint().mtimectl().modify(|_, w| w.mtime_en().set_bit().mtime_sam().sample_other());
    CpuInterrupt::Interrupt7.set_kind(InterruptKind::Level);
    CpuInterrupt::Interrupt7.set_priority(Priority::min());
    CpuInterrupt::Interrupt7.enable();
}
