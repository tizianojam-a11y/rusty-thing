//! Che cosa sa fare davvero il livello utente di questo chip. Da lanciare prima di `rt::start`, a un core solo.
//!
//! I numeri dei CSR vengono da ESP-IDF, `components/riscv/include/riscv/{csr,csr_clic,csr_pie,csr_hwlp}.h`; la PMP e
//! `mret` dalla specifica RISC-V dei privilegi.

use core::arch::{asm, naked_asm};
use log::info;

/// Legge o scrive un CSR scelto quando si compila.
macro_rules! csr {
    (read $n:expr) => {{
        let v: u32;
        // SAFETY: la lettura di questi registri non ha effetti.
        #[allow(unused_unsafe)]
        unsafe {
            asm!("csrr {}, {}", out(reg) v, const $n)
        };
        v
    }};
    (write $n:expr, $v:expr) => {
        // SAFETY: chi chiama sa che cosa cambia; qui gira un core solo.
        unsafe { asm!("csrw {}, {}", const $n, in(reg) $v) }
    };
}

/// Come [`csr!`], per una fila di registri con l'indice noto solo girando.
macro_rules! bank {
    ($base:expr, $i:expr, [$($n:literal)*], |$csr:ident| $body:expr) => {
        match $i { $($n => { const $csr: u32 = $base + $n; $body })* _ => unreachable!() }
    };
}
macro_rules! bank16 {
    ($base:expr, $i:expr, |$c:ident| $b:expr) => { bank!($base, $i, [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15], |$c| $b) };
}

const R: u32 = 1;
const W: u32 = 2;
const X: u32 = 4;
const TOR: u32 = 1 << 3;
const NAPOT: u32 = 3 << 3;

fn pmp(i: usize, addr: u32, cfg: u32) {
    bank16!(0x3B0, i, |A| csr!(write A, addr));
    let shift = i % 4 * 8;
    bank!(0x3A0, i / 4, [0 1 2 3], |C| {
        let v = csr!(read C) & !(0xFF << shift) | cfg << shift;
        csr!(write C, v)
    });
}

/// Che cosa è successo: causa, indirizzo, valore e `a0` all'uscita.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Out {
    cause: u32,
    pc: u32,
    value: u32,
    a0: u32,
    cycles: u32,
}

/// Esegue `f(arg)` nel livello utente finché qualcosa non lo interrompe, con la pila `sp`.
///
/// # Safety
/// Interruzioni mascherate (`mintthresh`), un core solo, `f` nel formato di una funzione senza ritorno.
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
unsafe extern "C" fn enter(f: usize, arg: u32, sp: u32, out: *mut Out) {
    naked_asm!(
        "
        .option push
        .option norvc
        .option norelax
        addi sp, sp, -64
        sw ra, 0(sp)
        sw s0, 4(sp)
        sw s1, 8(sp)
        .irp n, 18,19,20,21,22,23,24,25,26,27
        sw x\\n, 4*\\n-60(sp)
        .endr
        sw gp, 52(sp)
        sw tp, 56(sp)
        csrr s0, mtvec
        sw s0, 60(sp)
        la t0, 1f
        ori t0, t0, 3
        csrw mtvec, t0
        csrw mscratch, sp
        csrw mepc, a0
        li t0, 3 << 11 | 1 << 7
        csrc mstatus, t0
        csrr t0, mcause
        li t1, 3 << 28
        not t1, t1
        and t0, t0, t1
        csrw mcause, t0
        mv a0, a1
        mv sp, a2
        mv s1, a3
        csrr s0, mcycle
        mret
        .balign 64
    1:  csrrw sp, mscratch, sp
        csrr t0, mcycle
        sub t0, t0, s0
        csrr t1, mcause
        csrr t2, mepc
        csrr t3, mtval
        sw t1, 0(s1)
        sw t2, 4(s1)
        sw t3, 8(s1)
        sw a0, 12(s1)
        sw t0, 16(s1)
        li t0, 3 << 11
        csrs mstatus, t0
        lw t0, 60(sp)
        csrw mtvec, t0
        lw ra, 0(sp)
        lw s0, 4(sp)
        lw s1, 8(sp)
        .irp n, 18,19,20,21,22,23,24,25,26,27
        lw x\\n, 4*\\n-60(sp)
        .endr
        lw gp, 52(sp)
        lw tp, 56(sp)
        addi sp, sp, 64
        ret
        .option pop
        "
    )
}

/// Un pezzetto di codice per il livello utente: finisce con `ecall`.
macro_rules! snippet {
    ($name:ident, $($line:expr),* $(; $k:ident = $v:expr)*) => {
        #[unsafe(naked)]
        #[unsafe(link_section = ".rwtext")]
        unsafe extern "C" fn $name() {
            naked_asm!(".option push", ".option norvc", $($line,)* "ecall", ".option pop" $(, $k = const $v)*)
        }
    };
}
snippet!(nothing, "nop");
snippet!(load, "lw a0, 0(a0)");
snippet!(store, "sw a0, 0(a0)");
// Riscrive il valore letto: chi ci riesce ha il permesso.
snippet!(rewrite, "lw a1, 0(a0)", "sw a1, 0(a0)");
snippet!(time, "csrr a0, time");
snippet!(float, "fcvt.s.w fa0, a0", "fadd.s fa0, fa0, fa0", "fcvt.w.s a0, fa0");
snippet!(vector, ".4byte {V}"; V = 0x0310_001F | 2 << 15 | 1 << 7);
// `esp.lp.setup 0, t0, +1 istruzione`, come in `regs`.
snippet!(hwloop, "li t0, 100", "li a0, 0", ".balign 4", ".4byte {L}", "addi a0, a0, 1", "nop"; L = 0x0000_402B | 5 << 15 | 2 << 20);
snippet!(jump, "jr a0");
// Mille letture da un indirizzo, per vedere se la PMP rallenta.
snippet!(reads, "li t0, 1000", "2: lw t1, 0(a0)", "lw t2, 4(a0)", "addi t0, t0, -1", "bnez t0, 2b");

fn run(f: unsafe extern "C" fn(), arg: u32, sp: u32) -> Out {
    let mut out = Out { cause: 0, pc: 0, value: 0, a0: 0, cycles: 0 };
    // SAFETY: si maschera ogni interruzione (0x347 = mintthresh), poi si rimette com'era.
    unsafe {
        let old: u32;
        asm!("csrrw {}, 0x347, {}", out(reg) old, in(reg) 0xFF);
        enter(f as usize, arg, sp, &mut out);
        asm!("csrw 0x347, {}", in(reg) old);
    }
    out
}

fn say(what: &str, o: Out) {
    let name = match o.cause & 0xFFF {
        1 => "esecuzione vietata",
        2 => "istruzione non ammessa",
        5 => "lettura vietata",
        7 => "scrittura vietata",
        8 => "ecall: riuscito",
        _ => "?",
    };
    info!("  {what}: {name} (causa {:#x}, pc {:#x}, valore {:#x}, a0 {:#x}, {} cicli)", o.cause, o.pc, o.value, o.a0, o.cycles);
}

pub fn probe(psram: *mut u32) {
    static mut STACK: [u32; 256] = [0; 256];
    static mut WORD: [u32; 64] = [0x1234_5678; 64];
    let sp = (&raw mut STACK) as u32 + 1024;
    let word = (&raw mut WORD) as u32;
    info!("misa {:#x}, mtvec {:#x}, mstatus {:#x}, mcause {:#x}", csr!(read 0x301), csr!(read 0x305), csr!(read 0x300), csr!(read 0x342));
    info!("mcounteren {:#x}", csr!(read 0x306));
    for i in 0..16 {
        let (a, c) = bank16!(0x3B0, i, |A| (csr!(read A), bank!(0x3A0, i / 4, [0 1 2 3], |C| csr!(read C) >> (i % 4 * 8) & 0xFF)));
        let (pa, pc) = (bank16!(0xBD0, i, |A| csr!(read A)), bank16!(0xBC0, i, |A| csr!(read A)));
        info!("pmp {i}: addr {:#010x} cfg {c:#04x} | pma: addr {:#010x} cfg {pc:#010x}", a << 2, pa << 2);
    }
    // Quante voci ha davvero: 16-31 stanno in 0x3C0 e 0x3A4.
    for i in 0..16 {
        let a = bank16!(0x3C0, i, |A| csr!(read A));
        let c = bank!(0x3A4, i / 4, [0 1 2 3], |C| csr!(read C) >> (i % 4 * 8) & 0xFF);
        if a != 0 || c != 0 {
            info!("pmp {}: addr {:#010x} cfg {c:#04x}", i + 16, a << 2);
        }
    }
    csr!(write 0x3C5, 0xFFFF_FFFFu32);
    info!("pmp 21: scritto tutto uno, si rilegge {:#x}", csr!(read 0x3C5));
    csr!(write 0x3C5, 0u32);
    csr!(write 0x3B5, 0xFFFF_FFFFu32);
    info!("grana: pmpaddr5 spento si rilegge {:#x}", csr!(read 0x3B5));
    pmp(5, 0xFFFF_FFFF, NAPOT);
    info!("grana: pmpaddr5 NAPOT si rilegge {:#x}", csr!(read 0x3B5));
    pmp(5, 0, 0);
    pmp(5, 0xFFFF_FFFF, TOR);
    info!("grana: pmpaddr5 TOR si rilegge {:#x}", csr!(read 0x3B5));
    pmp(5, 0, 0);
    say("senza regioni", run(nothing, 0, sp));
    // Le voci 0-3 e 12-13 le blocca il programma d'avvio: le nostre stanno tra 4 e 11.
    pmp(4, u32::MAX >> 1, NAPOT | R | W | X);
    info!("con tutto permesso, nella voce 4:");
    say("PSRAM", run(load, psram as u32, sp));
    let doors = [
        ("CLINT msip", 0x2000_0000u32), ("CLINT mtimecmp", 0x2000_4000), ("CLINT mtimectl", 0x2000_4010), ("CLINT altro core", 0x2001_4000),
        ("CLIC config", 0x2080_0000), ("CLIC soglia", 0x2080_0008), ("CLIC linea 40", 0x2080_1000 + 160), ("CLIC altro core", 0x2081_1000 + 160),
        ("traccia", 0x3FF0_4000), ("guardia pile", 0x3FF0_6000), ("cache", 0x3FF1_0000), ("SPM", 0x3010_0000),
        ("GPIO", 0x500E_0004), ("interruzioni", 0x500D_6000), ("HP_SYS", 0x500E_5000), ("clock", 0x500E_6000), ("AXI DMA", 0x5008_A000),
        ("PMS", 0x500A_5018), ("PMS del DMA", 0x500A_6000), ("LP_SYS", 0x5011_0000), ("PMU", 0x5011_5000), ("eFuse", 0x5012_D000), ("PMS LP", 0x5012_E80C),
        ("ROM", 0x4FC0_0000), ("flash", 0x4000_0000), ("flash senza cache", 0x8000_0000), ("PSRAM senza cache", psram as u32 + 0x4000_0000), ("RAM senza cache", word + 0x4000_0000), ("RAM LP", 0x5010_8000),
    ];
    let knock = |why: &str| {
        info!("{why}:");
        for (name, at) in doors {
            let o = run(load, at, sp);
            let w = run(rewrite, at, sp);
            info!("  {name:>18} {at:#010x}: lettura {} ({:#x}), scrittura {}", if o.cause & 0xFFF == 8 { "SI" } else { "no" }, o.cause & 0xFFF, if w.cause & 0xFFF == 8 { "SI" } else { "no" });
        }
    };
    knock("porte aperte");
    // I permessi per periferica (PMS) del livello utente: indirizzi da ESP-IDF, `register/hw_ver3/soc/hp_peri_pms_reg.h` e
    // `hp2lp_peri_pms_reg.h`. Core 0: 0x18-0x24, e 0xC per la parte a basso consumo.
    for at in [0x500A_5018u32, 0x500A_501C, 0x500A_5020, 0x500A_5024, 0x5012_E80C] {
        // SAFETY: registri dei permessi del livello utente, che qui usa solo questa prova.
        unsafe {
            info!("pms {at:#x}: era {:#x}", (at as *const u32).read_volatile());
            (at as *mut u32).write_volatile(0);
        }
    }
    knock("con le PMS chiuse");
    // SAFETY: come sopra.
    unsafe { asm!("csrwi 0x7F2, 1", "csrwi 0x7F1, 1") };
    say("csr time", run(time, 0, sp));
    say("virgola mobile", run(float, 21, sp));
    say("vettoriale (vld)", run(vector, word & !15, sp));
    say("ciclo hardware", run(hwloop, 0, sp));
    let free = run(reads, word, sp).cycles;
    let free2 = run(reads, word, sp).cycles;
    // Codice copiato nella PSRAM: si può eseguire?
    unsafe extern "C" {
        fn Cache_WriteBack_Addr(caches: u32, addr: u32, size: u32);
        fn Cache_Invalidate_Addr(caches: u32, addr: u32, size: u32);
    }
    // SAFETY: `psram` è memoria libera data da chi chiama; `nothing` è lungo due parole. Dalla cache dati alla memoria,
    // poi via dalle cache delle istruzioni.
    unsafe {
        core::ptr::copy_nonoverlapping(nothing as *const u32, psram, 2);
        Cache_WriteBack_Addr(1 << 4, psram as u32, 128);
        asm!("fence.i");
        Cache_Invalidate_Addr(3, psram as u32, 128);
    }
    say("codice in PSRAM", run(jump, psram as u32, sp));
    // Ora solo il necessario: codice interno eseguibile, una parola di 256 byte leggibile e scrivibile.
    let top = |a: u32| a.div_ceil(128) * 128;
    let (data, code) = (top(word), (nothing as *const () as u32 & !127) - 1024);
    pmp(4, 0, 0);
    pmp(4, code >> 2, 0);
    pmp(5, code + 2048 >> 2, TOR | R | X);
    pmp(6, data >> 2, 0);
    pmp(7, data + 128 >> 2, TOR | R | W);
    pmp(8, u32::MAX >> 1, NAPOT);
    info!("con due regioni: codice {code:#x}+2048, dati {data:#x}+128");
    say("niente", run(nothing, 0, sp));
    say("lettura permessa", run(load, data, sp));
    say("ultima parola", run(load, data + 124, sp));
    say("parola dopo", run(load, data + 128, sp));
    say("parola prima", run(load, data - 4, sp));
    say("scrittura permessa", run(store, data, sp));
    say("scrittura nel codice", run(store, code, sp));
    say("esecuzione dei dati", run(jump, data, sp));
    say("periferica (GPIO)", run(load, 0x500E_0000 + 0x3C, sp));
    say("PSRAM", run(load, psram as u32, sp));
    let tight = run(reads, data, sp).cycles;
    let tight2 = run(reads, data, sp).cycles;
    info!("2000 letture: {free} e {free2} cicli con tutto aperto, {tight} e {tight2} con le regioni");
    // Il registro che scambia la pila solo se si viene dal livello utente.
    let (a, b, c): (u32, u32, u32);
    // SAFETY: si prova da qui, livello macchina: con MPP = macchina non deve scambiare niente.
    unsafe { asm!("csrrw {0}, mscratch, {3}", "csrrw {1}, 0x348, {4}", "csrrw {2}, mscratch, {0}", out(reg) a, lateout(reg) b, lateout(reg) c, in(reg) 0x1111, in(reg) 0x2222) };
    info!("mscratchcsw: prima {a:#x}, scambio {b:#x}, mscratch dopo {c:#x}");
    for i in 4..9 {
        pmp(i, 0, 0);
    }
}
