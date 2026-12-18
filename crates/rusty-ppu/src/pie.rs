//! Vector loops for the ESP32-P4 (PIE extension, 128-bit registers: eight pixels at a time).
//!
//! LLVM's assembler does not know these instructions: they are emitted as pre-encoded words.
//! Encodings of version **xespv 2.2**, the one of chips from revision 3.0 onwards (earlier
//! chips use other codes for the same instructions). Sources: `llvm/test/MC/RISCV/xespv2p2-valid.s` and
//! `RISCVInstrInfoESPV.td` in the `release/esp_22.x` branch of github.com/espressif/llvm-project.
//! The tests at the bottom compare them with the examples in that file.
//!
//! Registers q0-q7 are unknown to the compiler, so they cannot be declared as clobbered: each
//! `asm!` block loads them itself and leaves nothing behind for the next one. Interrupts do not
//! save them: whoever uses PIE in an interrupt handler, or switches tasks in the middle of a
//! block, must save them.

#![cfg_attr(not(target_arch = "riscv32"), allow(dead_code))]

/// Registers allowed as operands: x8-x15 and x24-x31. The fourth bit is implied.
const fn gpr(x: u32) -> u32 {
    assert!((x >= 8 && x <= 15) || (x >= 24 && x <= 31), "registro non ammesso da PIE");
    (x >> 4) << 18 | (x & 7) << 15
}

/// General-purpose registers used below, with their number.
const A0: u32 = 10;
const A1: u32 = 11;
const A2: u32 = 12;
const A3: u32 = 13;
const A4: u32 = 14;
const A5: u32 = 15;
const T3: u32 = 28;
const T4: u32 = 29;
const T5: u32 = 30;

/// Offset of the 128-bit loads, in bytes, added to `rs1` *after* the access.
const fn step16(bytes: i32) -> u32 {
    assert!(bytes % 16 == 0 && bytes >= -2048 && bytes <= 2032);
    let i = (bytes / 16) as u32 & 0xFF;
    (i >> 3) << 26 | (i & 7) << 7
}
/// `esp.vld.128.ip q, (rs1), step`
const fn vld(q: u32, rs1: u32, step: i32) -> u32 {
    0x0310_001F | q << 10 | gpr(rs1) | step16(step)
}
/// `esp.vst.128.ip q, (rs1), step`
const fn vst(q: u32, rs1: u32, step: i32) -> u32 {
    0x8310_001F | q << 10 | gpr(rs1) | step16(step)
}
/// `esp.vldbc.16.ip q, (rs1), 0`: repeats a 16-bit value in all eight lanes.
const fn vldbc16(q: u32, rs1: u32) -> u32 {
    0x0390_001F | q << 10 | gpr(rs1)
}
const fn zxy(base: u32, z: u32, x: u32, y: u32) -> u32 {
    base | z << 7 | x << 29 | y << 26
}
/// `esp.vcmp.eq.s16 z, x, y`: 0xFFFF where they are equal, 0 elsewhere.
const fn vcmpeq16(z: u32, x: u32, y: u32) -> u32 {
    zxy(0x0341_801F, z, x, y)
}
const fn andq(z: u32, x: u32, y: u32) -> u32 {
    zxy(0x0180_001F, z, x, y)
}
const fn orq(z: u32, x: u32, y: u32) -> u32 {
    zxy(0x0100_001F, z, x, y)
}
const fn notq(z: u32, x: u32) -> u32 {
    zxy(0x0184_001F, z, x, 0)
}
/// `esp.src.q.qup z, w, y`: `z = {y:w} >> (SAR_BYTES * 8)`, then `w = y`.
const fn srcqup(z: u32, w: u32, y: u32) -> u32 {
    0x8004_401B | z << 7 | y << 26 | (w >> 2) << 19 | (w & 3) << 24
}
/// `esp.movx.w.sar.bytes rs1`
const fn set_sar_bytes(rs1: u32) -> u32 {
    0x98C0_201B | gpr(rs1)
}

const fn xorq(z: u32, x: u32, y: u32) -> u32 {
    zxy(0x0104_001F, z, x, y)
}
/// `esp.vunzip.16 x, y`, in place: `x` gets the low halves of the 32-bit words of x and y, `y` the high ones.
const fn unzip16(x: u32, y: u32) -> u32 {
    0x0286_201B | x << 29 | y << 26
}
/// `esp.vadd.u32 v, x, y, 0`: 32-bit add, carry discarded, no saturation.
const fn add32(v: u32, x: u32, y: u32) -> u32 {
    0x0280_A31B | v << 20 | x << 29 | y << 26
}
/// `esp.vadd.u16 v, x, y, 0`
const fn add16(v: u32, x: u32, y: u32) -> u32 {
    0x0284_231B | v << 20 | x << 29 | y << 26
}
/// `esp.vsr.u32 u, y, 0`: right by SAR bits, rounding down.
const fn shr32(u: u32, y: u32) -> u32 {
    0x8014_201B | u << 10 | y << 26
}
/// `esp.vsl.u32 u, y, 0`: left by SAR bits, no saturation.
const fn shl32(u: u32, y: u32) -> u32 {
    0x8004_201B | u << 10 | y << 26
}
/// `esp.movx.w.sar rs1`
const fn set_sar(rs1: u32) -> u32 {
    0x90C0_201B | gpr(rs1)
}
/// `esp.ldxq.32 u, w, rs1, to, from`: `u.u32[to] = *(rs1 + w.u16[from] * 4)`.
const fn gather(u: u32, w: u32, rs1: u32, to: u32, from: u32) -> u32 {
    0x4000_609B | u << 10 | (w >> 2) << 19 | (w & 3) << 24 | gpr(rs1) | to << 21 | (from >> 2) << 20 | (from & 3) << 8
}

/// `esp.lp.setup 0, rs1, end`: repeats the `body` instructions that follow `rs1` times, without jumps. All
/// must be 4 bytes long (`.option norvc`); the counter cannot be zero. Here `rs1` is any register.
/// Source: `RISCVInstrInfoESPLOOP.td` and `esp32p4-hwlp-valid.s`, same branch.
const fn repeat(rs1: u32, body: u32) -> u32 {
    0x0000_402B | rs1 << 15 | (body * 2) << 20
}

/// Turns on the vector unit and the hardware loops on the calling core.
///
/// # Safety
/// Only on an ESP32-P4 of revision 3.0 or later: on other chips the instructions of this module
/// mean something else.
#[cfg(target_arch = "riscv32")]
pub unsafe fn enable() {
    // SAFETY: CSR_PIE_STATE_REG = 0x7F2 and CSR_HWLP_STATE_REG = 0x7F1, value 1 = on, as done by
    // ESP-IDF (components/riscv/include/riscv/csr_pie.h, csr_hwlp.h, rv_utils.h).
    unsafe { core::arch::asm!("csrwi 0x7F2, 1", "csrwi 0x7F1, 1", options(nomem, nostack)) };
}

#[cfg(target_arch = "riscv32")]
mod kernels {
    use super::*;
    use crate::{
        AffineLine,
        direct::{DirectTile, KEY},
        plane::PlaneTiles,
    };
    use core::{arch::asm, mem::MaybeUninit};

    /// Like `direct::compose`, with the same contract.
    ///
    /// # Safety
    /// See `direct::compose`; in addition [`enable`] must already have been called on this core.
    pub unsafe fn compose(dst: &mut [[u16; 8]], src: &[*const DirectTile], in_y: usize, skip: usize, opaque: bool) {
        static KEY_WORD: u16 = KEY;
        if dst.is_empty() {
            return;
        }
        let row = in_y * 16;
        // Each iteration: pointer to the next tile, eight of its pixels, shift, merge with `dst`.
        // q0 current tile, q1 next tile, q2 new pixels, q3 background, q4/q5 masks, q7 key.
        macro_rules! run {
            ($count:literal, $($body:tt)*) => {
                // SAFETY: reads 16 aligned bytes for each pointer of `src` and writes the blocks
                // of `dst`, one per iteration; all general-purpose registers are declared.
                unsafe {
                    asm!(
                        ".4byte {key}", ".4byte {sar}",
                        "lw a4, 0(a1)", "addi a1, a1, 4", "add a4, a4, {row}", ".4byte {ld0}",
                        ".option push", ".option norvc", ".balign 4",
                        ".4byte {lp}", "8:",
                        $($body)*
                        "9:", ".if (9b - 8b) - 4 * {len}", ".error \"lunghezza del ciclo hardware sbagliata\"", ".endif",
                ".option pop",
                        lp = const repeat(T3, $count), len = const $count,
                        key = const vldbc16(7, A2), sar = const set_sar_bytes(13), ld0 = const vld(0, A4, 0),
                        ld1 = const vld(1, A4, 0), shift = const srcqup(2, 0, 1),
                        back = const vld(3, A0, 0), mask = const vcmpeq16(4, 2, 7), keep = const andq(3, 3, 4),
                        not = const notq(5, 4), new = const andq(2, 2, 5), merge = const orq(2, 2, 3),
                        store = const vst(2, A0, 16),
                        row = in(reg) row, in("t3") dst.len(),
                        inout("a0") dst.as_mut_ptr() => _, inout("a1") src.as_ptr() => _,
                        in("a2") &KEY_WORD, in("a3") skip * 2, out("a4") _,
                        options(nostack),
                    )
                }
            };
        }
        if opaque {
            run!(
                6,
                "lw a4, 0(a1)", "addi a1, a1, 4", "add a4, a4, {row}",
                ".4byte {ld1}", ".4byte {shift}", ".4byte {store}",
                "/* {back} {mask} {keep} {not} {new} {merge} */",
            );
        } else {
            run!(
                12,
                "lw a4, 0(a1)", "addi a1, a1, 4", "add a4, a4, {row}",
                ".4byte {ld1}", ".4byte {back}", ".4byte {shift}",
                ".4byte {mask}", ".4byte {not}", ".4byte {keep}", ".4byte {new}", ".4byte {merge}",
                ".4byte {store}",
            );
        }
    }

    #[repr(C, align(16))]
    struct Vectors<const N: usize>([[u32; 4]; N]);
    #[repr(align(16))]
    struct Coords(MaybeUninit<[u16; crate::MAX_ROW]>);

    /// One row of an affine layer, except the tiles with priority.
    ///
    /// # Safety
    /// `row` aligned to 16, its length a multiple of 8 and at most `MAX_ROW`; `p` built by
    /// `PlaneTiles::convert`; [`enable`] already called on this core.
    pub unsafe fn plane_row(p: &PlaneTiles, line: &AffineLine, row: &mut [u16]) {
        let blocks = row.len() / 8;
        if blocks == 0 {
            return;
        }
        // First pass: the integer part of each pixel's coordinates, in 16 bits.
        let lanes = |c: i32, d: i32, from: i32| [0, 1, 2, 3].map(|k| c.wrapping_add(d.wrapping_mul(from + k)) as u32);
        let start = Vectors([
            lanes(line.u0, line.du, 0),
            lanes(line.u0, line.du, 4),
            lanes(line.v0, line.dv, 0),
            lanes(line.v0, line.dv, 4),
            [line.du.wrapping_mul(8) as u32; 4],
            [line.dv.wrapping_mul(8) as u32; 4],
        ]);
        let (mut x, mut y) = (Coords(MaybeUninit::uninit()), Coords(MaybeUninit::uninit()));
        // SAFETY: reads the six vectors of `start`; writes `blocks` blocks into `x` and into `y`, which
        // hold MAX_ROW / 8 of them. q0-q3 coordinates, q4-q5 scratch, q6-q7 steps.
        unsafe {
            asm!(
                ".4byte {l0}", ".4byte {l1}", ".4byte {l2}", ".4byte {l3}", ".4byte {l6}", ".4byte {l7}",
                ".option push", ".option norvc", ".balign 4",
                ".4byte {lp}", "8:",
                ".4byte {cu0}", ".4byte {cu1}", ".4byte {au0}", ".4byte {au1}", ".4byte {uz}", ".4byte {sx}",
                ".4byte {cv0}", ".4byte {cv1}", ".4byte {av0}", ".4byte {av1}", ".4byte {uz}", ".4byte {sy}",
                "9:", ".if (9b - 8b) - 4 * {len}", ".error \"lunghezza del ciclo hardware sbagliata\"", ".endif",
                ".option pop",
                lp = const repeat(T3, 12), len = const 12,
                l0 = const vld(0, A0, 16), l1 = const vld(1, A0, 16), l2 = const vld(2, A0, 16),
                l3 = const vld(3, A0, 16), l6 = const vld(6, A0, 16), l7 = const vld(7, A0, 16),
                cu0 = const orq(4, 0, 0), cu1 = const orq(5, 1, 1), au0 = const add32(0, 0, 6), au1 = const add32(1, 1, 6),
                cv0 = const orq(4, 2, 2), cv1 = const orq(5, 3, 3), av0 = const add32(2, 2, 7), av1 = const add32(3, 3, 7),
                uz = const unzip16(4, 5), sx = const vst(5, A1, 16), sy = const vst(5, A2, 16),
                in("t3") blocks,
                inout("a0") &start => _, inout("a1") x.0.as_mut_ptr() => _, inout("a2") y.0.as_mut_ptr() => _,
                options(nostack),
            );
        }

        // Second pass: coordinates -> map entry -> colour. The row of the tile is obtained as
        // `(y << 3) & mask`, i.e. `ty * 64`; for maps wider than 64 it is doubled.
        let pair = |v: usize| [(v << 16 | v) as u32; 4];
        let masks = Vectors([pair((1 << p.info.log2_w) - 1), pair((p.info.h - 1) << 6), pair(0x38), pair(7)]);
        match p.info.log2_w {
            // SAFETY: same contract as this function.
            6 => unsafe { fetch::<0>(p, &masks, &x, &y, row, blocks) },
            7 => unsafe { fetch::<1>(p, &masks, &x, &y, row, blocks) },
            8 => unsafe { fetch::<2>(p, &masks, &x, &y, row, blocks) },
            9 => unsafe { fetch::<3>(p, &masks, &x, &y, row, blocks) },
            _ => unsafe { fetch::<4>(p, &masks, &x, &y, row, blocks) },
        }
    }

    /// Second pass of [`plane_row`]. `DOUBLE` is how many times to double `ty * 64`.
    ///
    /// # Safety
    /// The same contract as [`plane_row`]: vector unit on, `row` at least `blocks` blocks long, masks
    /// built from the sides of the map.
    unsafe fn fetch<const DOUBLE: u32>(p: &PlaneTiles, masks: &Vectors<4>, x: &Coords, y: &Coords, row: &mut [u16], blocks: usize) {
        static KEY_WORD: u16 = KEY;
        macro_rules! run {
            ($extra:literal, $($finish:tt)*) => {
                // SAFETY: the map indices are masked to its sides; the colour indices
                // come from the converted map, always inside the table. Reads and writes
                // `blocks` blocks. q4-q7 masks, q0-q3 scratch.
                unsafe {
                    asm!(
                        ".4byte {m4}", ".4byte {m5}", ".4byte {m6}", ".4byte {m7}", ".4byte {sar}",
                        ".option push", ".option norvc", ".balign 4",
                        ".4byte {lp}", "8:",
                        ".4byte {lx}", ".4byte {ly}",
                        ".4byte {tx}", ".4byte {y3}",
                        ".4byte {ix}", ".4byte {tx_m}",
                        ".4byte {ty_m}", ".4byte {iy}",
                        ".rept {double}", ".4byte {dbl}", ".endr",
                        ".4byte {inside}", ".4byte {cell}",
                        ".4byte {m00}", ".4byte {m01}", ".4byte {m02}", ".4byte {m03}",
                        ".4byte {m10}", ".4byte {m11}", ".4byte {m12}", ".4byte {m13}",
                        ".4byte {uz}", ".4byte {at}",
                        ".4byte {c00}", ".4byte {c01}", ".4byte {c02}", ".4byte {c03}",
                        ".4byte {c10}", ".4byte {c11}", ".4byte {c12}", ".4byte {c13}",
                        ".4byte {uz}",
                        $($finish)*
                        ".4byte {store}",
                        "9:", ".if (9b - 8b) - 4 * {len}", ".error \"lunghezza del ciclo hardware sbagliata\"", ".endif",
                ".option pop",
                        lp = const repeat(T5, 30 + DOUBLE + $extra), len = const 30 + DOUBLE + $extra,
                        m4 = const vld(4, A5, 16), m5 = const vld(5, A5, 16), m6 = const vld(6, A5, 16), m7 = const vld(7, A5, 16),
                        sar = const set_sar(T3),
                        lx = const vld(0, A1, 16), ly = const vld(1, A2, 16),
                        tx = const shr32(2, 0), y3 = const shl32(1, 1),
                        ix = const andq(0, 0, 7), tx_m = const andq(2, 2, 4),
                        ty_m = const andq(3, 1, 5), iy = const andq(1, 1, 6),
                        double = const DOUBLE, dbl = const add16(3, 3, 3),
                        inside = const orq(0, 0, 1), cell = const orq(2, 2, 3),
                        m00 = const gather(1, 2, A3, 0, 0), m01 = const gather(1, 2, A3, 1, 1),
                        m02 = const gather(1, 2, A3, 2, 2), m03 = const gather(1, 2, A3, 3, 3),
                        m10 = const gather(3, 2, A3, 0, 4), m11 = const gather(3, 2, A3, 1, 5),
                        m12 = const gather(3, 2, A3, 2, 6), m13 = const gather(3, 2, A3, 3, 7),
                        uz = const unzip16(1, 3), at = const xorq(0, 0, 1),
                        c00 = const gather(1, 0, A4, 0, 0), c01 = const gather(1, 0, A4, 1, 1),
                        c02 = const gather(1, 0, A4, 2, 2), c03 = const gather(1, 0, A4, 3, 3),
                        c10 = const gather(3, 0, A4, 0, 4), c11 = const gather(3, 0, A4, 1, 5),
                        c12 = const gather(3, 0, A4, 2, 6), c13 = const gather(3, 0, A4, 3, 7),
                        key = const vldbc16(2, T4), mask = const vcmpeq16(2, 1, 2), back = const vld(3, A0, 0),
                        keep = const andq(3, 3, 2), not = const notq(2, 2), new = const andq(1, 1, 2), merge = const orq(1, 1, 3),
                        store = const vst(1, A0, 16),
                        in("t5") blocks,
                        inout("a0") row.as_mut_ptr() => _, inout("a1") x.0.as_ptr() => _, inout("a2") y.0.as_ptr() => _,
                        in("a3") p.map.as_ptr(), in("a4") p.texels.as_ptr(), inout("a5") masks => _,
                        in("t3") 3u32, in("t4") &KEY_WORD,
                        options(nostack),
                    )
                }
            };
        }
        if p.info.opaque {
            run!(0, "/* {key} {mask} {back} {keep} {not} {new} {merge} */",);
        } else {
            run!(
                7,
                ".4byte {key}", ".4byte {back}", ".4byte {mask}", ".4byte {keep}", ".4byte {not}", ".4byte {new}", ".4byte {merge}",
            );
        }
    }

    /// Fills blocks of eight pixels.
    ///
    /// # Safety
    /// `dst` aligned to 16 and [`enable`] already called on this core.
    pub unsafe fn fill(dst: &mut [[u16; 8]], color: u16) {
        let (groups, rest) = dst.as_chunks_mut::<4>();
        // SAFETY: writes 64 bytes per group, all inside `groups`, and 16 per block of `rest`.
        unsafe {
            asm!(
                ".4byte {bc}",
                "beqz {g}, 3f",
                "2:", ".4byte {st}", ".4byte {st}", ".4byte {st}", ".4byte {st}",
                "addi {g}, {g}, -1", "bnez {g}, 2b",
                "3:", "beqz {r}, 5f",
                "4:", ".4byte {st}", "addi {r}, {r}, -1", "bnez {r}, 4b",
                "5:",
                bc = const vldbc16(0, A2), st = const vst(0, A0, 16),
                g = inout(reg) groups.len() => _, r = inout(reg) rest.len() => _,
                inout("a0") groups.as_mut_ptr() => _, in("a2") &color,
                options(nostack),
            );
        }
    }
}
#[cfg(target_arch = "riscv32")]
pub(crate) use kernels::{compose, fill, plane_row};

#[cfg(test)]
mod tests {
    use super::*;

    /// Examples from `xespv2p2-valid.s` (bytes in the order of the file, here as words).
    #[test]
    fn encodings_match_espressif_tests() {
        assert_eq!(vld(0, 10, 16), 0x0311_009F);
        assert_eq!(vld(0, 13, 1920), 0x3F12_801F);
        assert_eq!(vst(0, 11, 16), 0x8311_809F);
        assert_eq!(vst(6, 10, -1088), 0xDF11_1A1F);
        assert_eq!(vldbc16(1, 12), 0x0392_041F);
        assert_eq!(vcmpeq16(6, 0, 3), 0x0F41_831F);
        assert_eq!(srcqup(5, 6, 0), 0x820C_429B);
        assert_eq!(unzip16(4, 6), 0x9A86_201B);
        // `esp.lp.setup 0, a1, 2048`: 512 instructions of 4 bytes.
        assert_eq!(repeat(11, 512), 0x4005_C02B);
        assert_eq!(gather(2, 1, 13, 1, 7), 0x4132_EB9B);
        assert_eq!(gather(4, 2, 13, 3, 3), 0x4262_F39B);
        // The examples in the file have saturation and rounding different from ours (zero).
        assert_eq!(add16(1, 5, 0) | 1 << 16, 0xA295_231B);
        assert_eq!(add32(2, 5, 0) | 0x0284_A31B, 0xA2A4_A31B);
        assert_eq!(shr32(1, 1) | 1 << 24, 0x8514_241B);
        assert_eq!(shl32(0, 4) | 1 << 24, 0x9104_201B);
    }
}
