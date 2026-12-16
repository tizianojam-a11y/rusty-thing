//! La guardia delle pile: un comparatore del chip confronta il puntatore di pila con il fondo di chi
//! sta girando, a ogni ciclo e senza rallentare nulla, e chiede un'interruzione quando lo supera.
//!
//! È il "stack pointer monitor" del blocco ASSIST_DEBUG (PAC `esp32p4` 0.5.0). Alternative scartate:
//! i punti di controllo sui dati rallentano ogni accesso alla memoria da 1 a 3 cicli (misurato), e la
//! PMP nel livello macchina vale solo se bloccata fino al riavvio.
//!
//! Chi scopre lo sforamento non ha più pila: il gestore passa subito a una di emergenza.

use core::{arch::naked_asm, sync::atomic::AtomicU32};
use esp_hal::{
    interrupt::{DirectBindableCpuInterrupt, Priority, enable_direct},
    peripherals::Interrupt,
};

use crate::Stack;

/// Byte sopra il fondo in cui la guardia scatta già: lasciano al core il tempo di accorgersene.
pub const MARGIN: usize = 64;

/// Indirizzo del blocco (PAC, `lib.rs`); [`init`] controlla che sia ancora quello.
const BASE: usize = 0x3FF0_6000;
/// I registri del core 1 stanno 0x80 più avanti di quelli del core 0.
pub(crate) const NEXT_CORE: usize = 0x80;
const ENABLE: usize = 0x00;
const RAW: usize = 0x04;
const RELEASE: usize = 0x08;
const CLEAR: usize = 0x0C;
/// Il limite inferiore del puntatore di pila.
pub const SP_MIN: usize = BASE + 0x38;
const SP_PC: usize = 0x40;
/// Registrazione del contatore di programma: i bit 0 e 1 servono a [`SP_PC`] (ESP-IDF,
/// `esp_system/debug_assist.c`).
const RECORD: usize = 0x44;
/// "Puntatore sotto il minimo": stesso bit nei quattro registri qui sopra.
const SPILL: u32 = 1 << 8;

/// Pila su cui si scrive il messaggio di panico: ne serve un paio di KB.
static EMERGENCY: Stack<4096> = Stack::new();
/// Diverso da zero quando un core la sta usando.
static TAKEN: AtomicU32 = AtomicU32::new(0);

fn register(core: usize, offset: usize) -> *mut u32 {
    (BASE + core * NEXT_CORE + offset) as *mut u32
}

/// Accende la guardia del core che chiama. Il limite resta 0, cioè nessuno, fino al primo cambio.
pub fn init(core: usize) {
    assert_eq!(esp32p4::ASSIST_DEBUG::PTR as usize, BASE);
    // Il blocco nasce senza clock (ESP-IDF, `assist_debug_ll.h`): senza, non scatta e non lo dice.
    // SAFETY: registro sempre mappato; la sezione critica evita modifiche a metà dell'altro core.
    critical_section::with(|_| unsafe { &*esp32p4::HP_SYS_CLKRST::PTR }.soc_clk_ctrl0().modify(|_, w| w.busmon_cpu_clk_en().set_bit()));
    // SAFETY: registri sempre mappati, e quelli di questo core li scrive solo lui.
    unsafe {
        register(core, RECORD).write_volatile(3);
        (SP_MIN as *mut u32).byte_add(core * NEXT_CORE).write_volatile(0);
        register(core, CLEAR).write_volatile(SPILL);
        register(core, ENABLE).write_volatile(SPILL);
        register(core, RELEASE).write_volatile(SPILL);
    }
    let handler = [spilled::<0>, spilled::<1>][core];
    enable_direct(Interrupt::ASSIST_DEBUG, Priority::max(), DirectBindableCpuInterrupt::Interrupt1, handler);
}

/// Dove si trovava il programma quando la guardia è scattata.
pub fn culprit(core: usize) -> u32 {
    // SAFETY: registro di sola lettura, sempre mappato.
    unsafe { register(core, SP_PC).read_volatile() }
}

/// L'interruzione è una per i due core: chi non ha colpa si ferma qui e lascia scrivere l'altro.
/// Arriva solo a interruzioni accese, quindi nessuno dei due tiene il lock del kernel o del log.
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
unsafe extern "C" fn spilled<const CORE: usize>() {
    naked_asm!(
        "
        li   t0, {raw}
        lw   t0, 0(t0)
        andi t0, t0, {spill}
    1:  beqz t0, 1b
        j    {rescue}
        ",
        raw = const BASE + CORE * NEXT_CORE + RAW, spill = const SPILL, rescue = sym rescue,
    )
}

/// Passa alla pila di emergenza e scrive il messaggio. Non torna, quindi non salva niente; `s0` però
/// resta com'era, così la traccia del panico arriva fino a chi ha consumato la pila.
///
/// Se anche l'altro core è qui si ferma: il messaggio lo scrive il primo.
///
/// # Safety
/// Si arriva qui solo da un gestore di interruzione che ha scoperto lo sforamento. La pila di emergenza è una sola: la
/// protegge `taken`, che lascia passare un core e basta.
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
pub unsafe extern "C" fn rescue() -> ! {
    naked_asm!(
        "
        csrci mstatus, 8
        la   t0, {taken}
        li   t1, 1
        amoswap.w.aq t1, t1, (t0)
    1:  bnez t1, 1b
        mv   a0, sp
        la   sp, {stack} + {size}
        call {report}
        ",
        taken = sym TAKEN, stack = sym EMERGENCY, size = const size_of::<Stack<4096>>(), report = sym crate::report_overflow,
    )
}
