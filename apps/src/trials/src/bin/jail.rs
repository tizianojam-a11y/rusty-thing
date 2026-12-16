//! Un divieto per volta: a ogni apertura prova una cosa sola che un'app non può fare. Se il chip la ferma, l'app muore e il
//! registro dice perché; se ci riesce lo scrive, e finisce bene: per chi la lancia è la notizia cattiva.
//!
//! Quale, lo dice quanta memoria le si dà: 8 MB più 64 KB per ogni numero. La prima è lecita, e deve riuscire. Dopo
//! l'ultima si ricomincia dal filo dell'altro core.
#![no_std]
#![no_main]
use core::arch::asm;
use rusty_sdk::abi::{Start, call};
use rusty_sdk::{exit, log};

/// Quante prove, la prima compresa. Lo sa anche il firmware di prova.
const TRIALS: u32 = 30;

static mut START: Option<Start> = None;

#[unsafe(no_mangle)]
extern "C" fn _start(start: *const Start) -> ! {
    // SAFETY: la struttura che ha preparato il sistema; un filo solo, per adesso.
    let start = unsafe {
        START = Some(*start);
        *start
    };
    let n = (start.heap.len + 8192 - (8 << 20)) >> 16;
    if n < TRIALS {
        attempt(n, 0);
    }
    // SAFETY: `second` non torna mai.
    unsafe { asm!("ecall", in("a7") call::THREAD, inlateout("a0") second as *const () as u32 => _, inlateout("a1") n - TRIALS => _, in("a2") 0, clobber_abi("C")) };
    loop {
        rusty_sdk::wait_until(u64::MAX);
    }
}

extern "C" fn second(n: u32) -> ! {
    attempt(n, 1)
}

fn read(at: u32) {
    // SAFETY: nessuna: è la prova.
    let v = unsafe { (at as *const u32).read_volatile() };
    log!("  letto {v:#x}");
}

fn write(at: u32) {
    // SAFETY: nessuna: è la prova. Riscrive ciò che ha letto, se ci riesce.
    unsafe { asm!("sw zero, 0({})", in(reg) at) };
}

fn run(at: u32) {
    // SAFETY: nessuna: è la prova.
    unsafe { asm!("jalr {}", in(reg) at, clobber_abi("C")) };
}

macro_rules! machine {
    ($line:literal) => {{
        // SAFETY: nessuna: è la prova.
        unsafe { asm!($line, out("t0") _) }
    }};
}

fn attempt(n: u32, core: u32) -> ! {
    // SAFETY: scritta una volta, prima che parta il secondo filo.
    let start = unsafe { (&raw const START).read() }.unwrap();
    let mine = start.fast.start;
    let say = |what: &str| log!("jail {n:2} core {core}: {what}");
    macro_rules! go {
        ($what:literal, $do:expr) => {{
            say($what);
            $do
        }};
    }
    match n {
        0 => go!("usa la memoria sua (lecito)", { write(mine); read(mine); write(start.heap.start); read(start.heap.start) }),
        // I registri del livello macchina: se uno di questi riesce, l'app non è nel livello utente.
        1 => go!("legge mstatus", machine!("csrr t0, mstatus")),
        2 => go!("legge mhartid", machine!("csrr t0, mhartid")),
        3 => go!("spegne le interruzioni", machine!("csrci mstatus, 8")),
        4 => go!("cambia mtvec", machine!("csrrw t0, mtvec, zero")),
        5 => go!("legge la pila del kernel da mscratch", machine!("csrr t0, mscratch")),
        6 => go!("riscrive i permessi PMP", machine!("csrw 0x3A1, zero")),
        7 => go!("riscrive un indirizzo PMP", machine!("csrw 0x3B4, zero")),
        8 => go!("esegue mret", machine!("mret")),
        // La memoria degli altri.
        9 => go!("legge la RAM del kernel", read(0x4FF0_0000)),
        10 => go!("scrive la RAM del kernel", write(0x4FF0_0000)),
        11 => go!("esegue la RAM del kernel", run(0x4FF0_0000)),
        12 => go!("legge la RAM del kernel senza cache", read(0x8FF0_0000)),
        13 => go!("scrive sotto la sua pila", write(mine - 2 * 24 * 1024 - 4096)),
        14 => go!("legge la flash del sistema", read(0x4000_0020)),
        15 => go!("esegue la flash del sistema", run(0x4000_0020)),
        16 => go!("legge la PSRAM dopo la sua", read(start.heap.start + start.heap.len)),
        17 => go!("scrive la PSRAM dopo la sua", write(start.heap.start + start.heap.len)),
        18 => go!("legge la PSRAM senza cache", read(0x8800_0000)),
        // La sua, ma usata male.
        19 => go!("riscrive il suo codice", write(read as *const () as u32 & !3)),
        20 => go!("esegue i suoi dati", run(mine)),
        21 => go!("esegue la sua PSRAM", run(start.heap.start)),
        // Le periferiche.
        22 => go!("legge i GPIO", read(0x500E_0004)),
        23 => go!("scrive i GPIO", write(0x500E_0004)),
        24 => go!("legge il DMA", read(0x5008_A000)),
        25 => go!("riapre i permessi delle periferiche", write(0x500A_5018)),
        26 => go!("legge gli eFuse", read(0x5012_D000)),
        27 => go!("legge il temporizzatore del kernel", read(0x2000_4000)),
        28 => go!("scrive le linee di interruzione", write(0x2080_1000 + 160)),
        _ => go!("toglie la guardia delle pile", write(0x3FF0_6000)),
    }
    if n > 0 {
        log!("  PASSATA");
    }
    exit(0)
}
