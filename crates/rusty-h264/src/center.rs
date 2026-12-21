//! Il centro `j` della luma (8-245) con le istruzioni vettoriali dell'ESP32-P4 ([`crate::pie`]): il filtro a 6 tappe in
//! verticale sulle somme orizzontali non arrotondate, tutto in 16 bit.
//!
//! Le somme orizzontali stanno fra −2550 e 10710: 16 bit bastano. La seconda passata in 16 bit non ci starebbe, e si fa a
//! tappe come in x264: con `a = m0 + m5`, `b = m1 + m4`, `c = m2 + m3`,
//! `(a − 5b + 20c + 512) >> 10 = (((((a − b) >> 2) − b + c) >> 2) + c + 32) >> 6`, esatto perché una divisione in giù dentro
//! un'altra è una divisione sola. Un solo passaggio esce dai 16 bit, `… − b + c` (fino a ±33150): lì la somma si ferma al
//! limite, e il risultato finale è comunque 0 o 255, come il vero.
//!
//! Lo spostamento a destra col segno si fa con quello a 32 bit senza segno, spostando i numeri di 32768 e togliendo con una
//! maschera i bit che arrivano dalla corsia accanto.

/// Le somme orizzontali di 21 righe da 16.
#[repr(C, align(16))]
pub struct Mid(pub [i16; 21 * 16]);

/// Un quadrato di 16 righe da 16 campioni.
#[repr(C, align(16))]
pub struct Square(pub [u8; 256]);

#[cfg(all(target_arch = "riscv32", feature = "pie"))]
mod code {
    use super::{Mid, Square};
    use crate::{blocks::stl, pie::*};

    /// `esp.vld.128.ip q, rs1, imm`, con `imm` multiplo di 16.
    const fn ldi(q: u32, rs1: u32, imm: i32) -> u32 {
        let n = (imm / 16) as u32 & 0xFF;
        0x0310_001F | q << 10 | (rs1 & 7) << 15 | (n & 7) << 7 | (n >> 3) << 26
    }
    /// `esp.vsub.u16`, e `esp.vadd.s16` che si ferma ai limiti.
    const fn sub16(v: u32, x: u32, y: u32) -> u32 {
        0x0284_271B | v << 20 | x << 29 | y << 26
    }
    const fn adds16(v: u32, x: u32, y: u32) -> u32 {
        0x0287_231B | v << 20 | x << 29 | y << 26
    }
    // Gli esempi di `xespv2p2-valid.s`.
    const _: () = {
        assert!(ldi(0, A3, 1920) == 0x3F12_801F);
        assert!(sub16(3, 2, 5) == 0x56B4_271B);
        assert!(adds16(2, 4, 5) == 0x96A7_231B);
    };

    /// `1023` e `−5115`: `S + 20·T + 5·(1023 − U) − 5115` è il filtro senza arrotondamento.
    static ACROSS: [u16; 2] = [1023, 0xEC05];
    static DOWN: [u16; 4] = [0x2000, 0x3FFF, 0x8000, 0xE020];

    /// Il quadrato `w`x`h` (`w` 8 o 16) del centro; `p` è il campione due righe sopra e due colonne a sinistra del primo.
    ///
    /// # Safety
    /// Le `h` righe di `out`, a distanza `os`, tengono `w` byte allineati a 8.
    /// Per ogni riga `r` da 0 a `h + 4` si leggono i blocchi da 16 byte allineati attorno a `p + r·stride + j .. + 16`, per
    /// `j` da 0 a 5; `h` da 1 a 16. ESP32-P4 dalla revisione 3.0 con l'unità vettoriale accesa.
    pub unsafe fn center(p: *const u8, stride: usize, w: usize, h: usize, mid: &mut Mid, out: *mut u8, os: usize) {
        // SAFETY: legge le righe promesse e le due costanti, scrive `h + 5` righe di `mid`, che ne tiene 21.
        unsafe {
            core::arch::asm!(
                "li a5, 2",
                ".4byte {sar}",
                "2:",
                ".4byte {l00}, {l01}, {s0}, {z1}, {zip0}",
                ".4byte {l40}, {l41}, {s4}, {z5}, {zip4}",
                ".4byte {l20}, {l21}, {s2}, {z3}, {zip2}",
                ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {t2}, {t3}",
                ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {u4}, {u5}",
                ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {a0q}, {a1q}",
                "add a0, a0, {row}",
                "addi {n}, {n}, -1",
                ".4byte {sh62}, {ad62}, {sh66}, {ad06}",
                ".4byte {sh73}, {ad73}, {sh77}, {ad17}",
                ".4byte {k}, {x44}, {x55}",
                "addi a3, a3, 2",
                ".4byte {sh74}, {ad74}, {ad07}",
                ".4byte {sh75}, {ad75}, {ad17}",
                ".4byte {k}, {ad06}, {ad16}",
                "addi a3, a3, -2",
                ".4byte {st0}, {st1}",
                "bnez {n}, 2b",
                row = in(reg) stride.wrapping_sub(6),
                n = inout(reg) h + 5 => _,
                sar = const set_sar(A5),
                l00 = const usar_xp(0, A0, A2), l01 = const usar_xp(1, A0, A1), s0 = const src_q(0, 0, 1), z1 = const zero_q(1),
                zip0 = const zip8(0, 1),
                l40 = const usar_xp(4, A0, A2), l41 = const usar_xp(5, A0, A1), s4 = const src_q(4, 4, 5), z5 = const zero_q(5),
                zip4 = const zip8(4, 5),
                l20 = const usar_xp(2, A0, A2), l21 = const usar_xp(3, A0, A1), s2 = const src_q(2, 2, 3), z3 = const zero_q(3),
                zip2 = const zip8(2, 3),
                l60 = const usar_xp(6, A0, A2), l61 = const usar_xp(7, A0, A1), s6 = const src_q(6, 6, 7), z7 = const zero_q(7),
                zip6 = const zip8(6, 7),
                t2 = const add16(2, 2, 6), t3 = const add16(3, 3, 7),
                u4 = const add16(4, 4, 6), u5 = const add16(5, 5, 7),
                a0q = const add16(0, 0, 6), a1q = const add16(1, 1, 7),
                sh62 = const shl32(6, 2), ad62 = const add16(6, 6, 2), sh66 = const shl32(6, 6), ad06 = const add16(0, 0, 6),
                sh73 = const shl32(7, 3), ad73 = const add16(7, 7, 3), sh77 = const shl32(7, 7), ad17 = const add16(1, 1, 7),
                k = const vldbc16(6, A3),
                x44 = const xorq(4, 4, 6), x55 = const xorq(5, 5, 6),
                sh74 = const shl32(7, 4), ad74 = const add16(7, 7, 4), ad07 = const add16(0, 0, 7),
                sh75 = const shl32(7, 5), ad75 = const add16(7, 7, 5),
                ad16 = const add16(1, 1, 6),
                st0 = const vst16(0, A4), st1 = const vst16(1, A4),
                inout("a0") p => _,
                in("a1") 1usize.wrapping_sub(16),
                in("a2") 16usize,
                inout("a3") ACROSS.as_ptr() => _,
                inout("a4") mid.0.as_mut_ptr() => _,
                out("a5") _,
                options(nostack),
            );
        }
        for half in 0..w / 8 {
            // SAFETY: legge le `h + 5` righe di `mid` appena scritte (la metà `half`) e le quattro costanti, scrive 8 byte in
            // ognuna delle `h` righe di `out`, allineati a 8. Le costanti stanno nei registri da q4 a q7 per tutto il ciclo.
            unsafe {
                core::arch::asm!(
                    ".4byte {k4}", "addi a1, a1, 2",
                    ".4byte {k5}", "addi a1, a1, 2",
                    ".4byte {k6}", "addi a1, a1, 2",
                    ".4byte {k7}",
                    ".4byte {two}",
                    "2:",
                    // q0 = a, q1 = b + 8192, q2 = c.
                    ".4byte {m0}, {m5}, {a01}, {m1}, {m4}, {a12}, {m2}, {m3}, {a23}, {a14}",
                    // (a − b) >> 2, meno b.
                    ".4byte {s01}, {a04}, {x06}, {shr}, {and5}, {s01}",
                    // più c, senza uscire dai limiti; di nuovo >> 2 (più 8192), più c, più 32 − 8192.
                    ".4byte {sat}, {x06}, {shr}, {and5}, {a02}, {a07}",
                    ".4byte {z3}, {max}, {min}, {six}, {shr}, {two}, {even}, {st}",
                    "addi {n}, {n}, -1",
                    "bnez {n}, 2b",
                    n = inout(reg) h => _,
                    k4 = const vldbc16(4, A1), k5 = const vldbc16(5, A1), k6 = const vldbc16(6, A1), k7 = const vldbc16(7, A1),
                    two = const set_sar(A2), six = const set_sar(A3),
                    m0 = const ldi(0, A0, 160), m5 = const ldi(1, A0, -128), a01 = const add16(0, 0, 1),
                    m1 = const ldi(1, A0, 96), m4 = const ldi(2, A0, -64), a12 = const add16(1, 1, 2),
                    m2 = const ldi(2, A0, 32), m3 = const ldi(3, A0, -64), a23 = const add16(2, 2, 3),
                    a14 = const add16(1, 1, 4),
                    s01 = const sub16(0, 0, 1), a04 = const add16(0, 0, 4), x06 = const xorq(0, 0, 6),
                    shr = const shr32(0, 0), and5 = const andq(0, 0, 5),
                    sat = const adds16(0, 0, 2), a02 = const add16(0, 0, 2), a07 = const add16(0, 0, 7),
                    z3 = const zero_q(3), max = const vmax16(0, 0, 3), min = const vmin16(0, 0, 5),
                    even = const unzip8(0, 1), st = const stl(0, A4, A5),
                    inout("a0") mid.0.as_ptr().add(8 * half) => _,
                    inout("a1") DOWN.as_ptr() => _,
                    in("a2") 2usize,
                    in("a3") 6usize,
                    inout("a4") out.add(8 * half) => _,
                    in("a5") os,
                    options(nostack),
                );
            }
        }
    }

    /// Prova il centro vettoriale contro la formula: quanti quadrati sono diversi.
    pub fn check(rounds: usize) -> usize {
        let mut seed = 0x1234_5677u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed >> 3
        };
        let (mut mid, mut out) = (Mid([0; 336]), Square([0; 256]));
        let mut d = [0u8; 32 * 22];
        (0..rounds)
            .filter(|n| {
                // Un terzo di campioni estremi: solo loro arrivano ai limiti dei 16 bit.
                d.iter_mut().for_each(|b| *b = if n % 3 == 0 { [0, 255][next() as usize % 2] } else { next() as u8 });
                let (w, h, at) = (8 << (next() % 2), 4 << (next() % 3), next() as usize % 8);
                // SAFETY: 21 righe da 32 byte più una di margine; si parte entro i primi 8 byte della riga e si leggono i
                // blocchi allineati fino a 37 byte più in là, dentro `d`.
                unsafe { center(d.as_ptr().add(at), 32, w, h, &mut mid, out.0.as_mut_ptr(), 16) };
                (0..h).any(|r| (0..w).any(|c| out.0[16 * r + c] != super::one(&d, at + 32 * r + c, 32)))
            })
            .count()
    }
}
#[cfg(all(target_arch = "riscv32", feature = "pie"))]
pub use code::{center, check};

/// Un campione dalla formula; `at` è due righe sopra e due colonne a sinistra.
#[allow(dead_code)]
fn one(d: &[u8], at: usize, stride: usize) -> u8 {
    let tap = |v: [i32; 6]| v[0] - 5 * v[1] + 20 * v[2] + 20 * v[3] - 5 * v[4] + v[5];
    let row = |r: usize| tap(core::array::from_fn(|c| d[at + r * stride + c] as i32));
    ((tap(core::array::from_fn(row)) + 512) >> 10).clamp(0, 255) as u8
}

#[cfg(test)]
mod tests {
    /// I passaggi in 16 bit della seconda passata, uno per uno come li fa la scheda, contro la formula: agli estremi delle
    /// tre somme e in mezzo.
    #[test]
    fn a_tappe() {
        let shr = |v: i16| ((v as u16 ^ 0x8000) >> 2) as i16;
        let ends = |i: i32| match i {
            0..40 => -5100 + i,
            40..80 => 21420 - (i - 40),
            _ => -5100 + (i - 80) * 331,
        };
        for (a, b, c) in (0..160).flat_map(|a| (0..160).flat_map(move |b| (0..160).map(move |c| (ends(a), ends(b), ends(c))))) {
            let want = ((a - 5 * b + 20 * c + 512) >> 10).clamp(0, 255);
            let (a, b, c) = (a as i16, b as i16 + 0x2000, c as i16);
            let v = shr(a.wrapping_sub(b).wrapping_add(0x2000)).wrapping_sub(b);
            let v = shr(v.saturating_add(c)).wrapping_add(c).wrapping_add(0xE020u16 as i16);
            assert_eq!((v.clamp(0, 0x3FFF) >> 6) as i32, want, "{a} {b} {c}");
        }
    }
}
