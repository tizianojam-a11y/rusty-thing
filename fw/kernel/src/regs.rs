//! Riempie tutti i registri di un task con valori suoi, lascia che lo interrompano, e controlla che
//! siano ancora quelli.

use core::arch::asm;

// Codifiche xespv 2.2, come in `rusty_rt::switch` e `rusty_ppu::pie`: registro di base a0 o a1.
const fn vld(q: u32) -> u32 {
    0x0310_001F | q << 10 | 2 << 15 | 1 << 7
}
const fn vst(q: u32) -> u32 {
    0x8310_001F | q << 10 | 3 << 15 | 1 << 7
}
const LD_QACC: [u32; 4] = [0x0011_021F, 0x0001_021F, 0x0811_021F, 0x0801_021F];
const ST_QACC: [u32; 4] = [0x1011_821F, 0x1001_821F, 0x1811_821F, 0x1801_821F];
const LD_XACC: u32 = 0x0011_0B1F;
const ST_XACC: u32 = 0x0011_859F;
const RD_SAR: u32 = 0x80C0_221B;
const WR_SAR: u32 = 0x90C2_201B;
const RD_SAR_BYTES: u32 = 0x88C0_221B;
const WR_SAR_BYTES: u32 = 0x98C2_201B;
/// `esp.lp.setup 0, t0, +1 istruzione`
const LOOP: u32 = 0x0000_402B | 5 << 15 | 2 << 20;
/// `esp.lp.setup 1, t1, +3 istruzioni` (il ciclo esterno: bit 7 = quale ciclo).
const OUTER: u32 = 0x0000_402B | 6 << 15 | 6 << 20 | 1 << 7;

#[repr(C, align(16))]
pub struct Image {
    /// q0-q7, i quattro pezzi di QACC, XACC (40 bit), SAR, SAR_BYTES.
    pie: [u32; 56],
    fp: [u32; 32],
    int: [u32; 8],
}

impl Image {
    pub const fn zero() -> Self {
        Self { pie: [0; 56], fp: [0; 32], int: [0; 8] }
    }

    fn fill(seed: &mut u32) -> Self {
        let mut next = || {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 17;
            *seed ^= *seed << 5;
            *seed
        };
        let mut i = Self::zero();
        i.pie.iter_mut().chain(&mut i.fp).chain(&mut i.int).for_each(|w| *w = next());
        i.pie[49] &= 0xFF;
        i.pie[50] &= 63;
        i.pie[51] &= 15;
        i.pie[52..].fill(0);
        i
    }
}

/// Stato dichiarato dalla CPU per FPU, PIE e cicli hardware.
pub fn states() -> (u32, u32, u32) {
    let (m, p, l): (u32, u32, u32);
    // SAFETY: sole letture.
    unsafe { asm!("csrr {}, mstatus", "csrr {}, 0x7F2", "csrr {}, 0x7F1", out(reg) m, out(reg) p, out(reg) l) };
    (m >> 13 & 3, p & 3, l & 3)
}

/// Carica i registri, gira per `spins` giri di un doppio ciclo hardware, rilegge. Restituisce quante
/// parole sono cambiate, contando anche il numero di giri fatti.
pub fn round(seed: &mut u32, spins: u32) -> u32 {
    let want = Image::fill(seed);
    let mut got = Image::zero();
    let mut turns = 0u32;
    // SAFETY: legge `want` e scrive `got`, di misura esatta; dichiara modificato tutto ciò che
    // tocca, tranne i registri vettoriali, che il compilatore non usa.
    unsafe {
        asm!(
            ".option push", ".option norvc", ".option norelax",
            ".4byte {l0}, {l1}, {l2}, {l3}, {l4}, {l5}, {l6}, {l7}",
            ".4byte {la0}, {la1}, {la2}, {la3}, {lx}",
            "lw a2, 0(a0)", ".4byte {wsar}",
            "lw a2, 4(a0)", ".4byte {wsarb}",
            "addi a0, a0, 24",
            ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
            "flw f\\n, 4*\\n(a0)",
            ".endr",
            "lw a3, 128(a0)", "lw a4, 132(a0)", "lw a5, 136(a0)", "lw a6, 140(a0)",
            "lw a7, 144(a0)", "lw t3, 148(a0)", "lw t4, 152(a0)", "lw t5, 156(a0)",
            // Due cicli annidati: `spins` volte 100 incrementi.
            "li t0, 100",
            ".balign 4",
            ".4byte {outer}",
            ".4byte {inner}",
            "addi t2, t2, 1",
            "addi t2, t2, 0",
            "sw a3, 352(a1)", "sw a4, 356(a1)", "sw a5, 360(a1)", "sw a6, 364(a1)",
            "sw a7, 368(a1)", "sw t3, 372(a1)", "sw t4, 376(a1)", "sw t5, 380(a1)",
            ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
            "fsw f\\n, 224+4*\\n(a1)",
            ".endr",
            ".4byte {s0}, {s1}, {s2}, {s3}, {s4}, {s5}, {s6}, {s7}",
            ".4byte {sa0}, {sa1}, {sa2}, {sa3}, {sx}",
            ".4byte {rsar}", "sw a2, 0(a1)",
            ".4byte {rsarb}", "sw a2, 4(a1)",
            ".option pop",
            l0 = const vld(0), l1 = const vld(1), l2 = const vld(2), l3 = const vld(3),
            l4 = const vld(4), l5 = const vld(5), l6 = const vld(6), l7 = const vld(7),
            s0 = const vst(0), s1 = const vst(1), s2 = const vst(2), s3 = const vst(3),
            s4 = const vst(4), s5 = const vst(5), s6 = const vst(6), s7 = const vst(7),
            la0 = const LD_QACC[0], la1 = const LD_QACC[1], la2 = const LD_QACC[2], la3 = const LD_QACC[3],
            sa0 = const ST_QACC[0], sa1 = const ST_QACC[1], sa2 = const ST_QACC[2], sa3 = const ST_QACC[3],
            lx = const LD_XACC, sx = const ST_XACC,
            rsar = const RD_SAR, wsar = const WR_SAR, rsarb = const RD_SAR_BYTES, wsarb = const WR_SAR_BYTES,
            outer = const OUTER, inner = const LOOP,
            inout("a0") want.pie.as_ptr() => _, inout("a1") got.pie.as_mut_ptr() => _,
            inout("t1") spins => _, inout("t2") turns,
            out("a2") _, out("a3") _, out("a4") _, out("a5") _, out("a6") _, out("a7") _,
            out("t0") _, out("t3") _, out("t4") _, out("t5") _,
            out("f0") _, out("f1") _, out("f2") _, out("f3") _, out("f4") _, out("f5") _, out("f6") _, out("f7") _,
            out("f8") _, out("f9") _, out("f10") _, out("f11") _, out("f12") _, out("f13") _, out("f14") _, out("f15") _,
            out("f16") _, out("f17") _, out("f18") _, out("f19") _, out("f20") _, out("f21") _, out("f22") _, out("f23") _,
            out("f24") _, out("f25") _, out("f26") _, out("f27") _, out("f28") _, out("f29") _, out("f30") _, out("f31") _,
            options(nostack),
        )
    };
    let diff = |a: &[u32], b: &[u32]| a.iter().zip(b).filter(|(a, b)| a != b).count() as u32;
    diff(&want.pie, &got.pie) << 16 | diff(&want.fp, &got.fp) << 8 | diff(&want.int, &got.int) | ((turns != spins * 100) as u32) << 31
}
