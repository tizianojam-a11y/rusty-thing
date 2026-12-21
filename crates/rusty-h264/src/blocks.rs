//! Copie, medie e mezzi campioni di blocchi interi con le istruzioni vettoriali dell'ESP32-P4 ([`crate::pie`]): il ciclo
//! delle righe sta dentro, e ogni riga va dritta al suo posto con una scrittura sola (16 byte, o 8), senza passare da una
//! riga d'appoggio in memoria.
//!
//! Le uscite cominciano a un multiplo della larghezza `W`, 8 o 16: è così per ogni blocco largo almeno 8 di un
//! macroblocco, e per i buffer. Gli ingressi stanno dove capita.

#![cfg(all(target_arch = "riscv32", feature = "pie"))]

use crate::{
    edges::{Row, code::*},
    pie::*,
};

/// `esp.vst.l.64.xp q, rs1, rs2`: gli 8 byte bassi, poi `rs1 += rs2`. L'esempio di `xespv2p2-valid.s` è sotto.
pub(crate) const fn stl(q: u32, rs1: u32, rs2: u32) -> u32 {
    0x4208_601B | q << 10 | (rs1 & 7) << 15 | (rs2 & 7) << 20
}
const _: () = assert!(stl(0, A4, A2) == 0x424B_601B);

/// La scrittura di una riga larga `w` da q0 ad a4, che poi avanza di a5.
const fn st(w: usize) -> u32 {
    if w == 16 { stx(0, A4, A5) } else { stl(0, A4, A5) }
}

/// Vero se le funzioni di questo modulo possono scrivere un blocco largo `w` in `out` a righe di `os`.
#[inline(always)]
pub fn fits(w: usize, out: &[u8], os: usize) -> bool {
    (w == 8 || w == 16) && out.as_ptr() as usize % w == 0 && os % w == 0
}

/// Copia `h` righe (pari).
///
/// # Safety
/// Di ogni riga di `src` si leggono i blocchi allineati attorno a `.. + 16` (fino a 31 byte dall'inizio); ogni riga di `dst`
/// tiene `W` byte, allineati a `W`. ESP32-P4 dalla revisione 3.0 con l'unità vettoriale accesa.
#[inline(always)]
pub unsafe fn copy<const W: usize>(src: *const u8, ss: usize, dst: *mut u8, ds: usize, h: usize) {
    // SAFETY: come promesso da chi chiama.
    unsafe {
        core::arch::asm!(
            "2:",
            ".4byte {l0}, {l1}, {s}, {st}",
            "addi {n}, {n}, -2",
            ".4byte {l0}, {l1}, {s}, {st}",
            "bnez {n}, 2b",
            n = inout(reg) h => _,
            l0 = const usar_xp(0, A0, A2), l1 = const usar_xp(1, A0, A1), s = const src_q(0, 0, 1), st = const st(W),
            inout("a0") src => _,
            in("a1") ss.wrapping_sub(16),
            in("a2") 16usize,
            inout("a4") dst => _,
            in("a5") ds,
            options(nostack),
        );
    }
}

/// `dst` è la media, arrotondata in su, delle `h` righe di `a` (allineate, ogni 16 byte) e di `b`:
/// `(a | b) − ((a ^ b) >> 1)`.
///
/// # Safety
/// Come [`copy`], per `b` e `dst`; di `a` si leggono `16·h` byte.
#[inline(always)]
pub unsafe fn avg<const W: usize>(a: *const u8, b: *const u8, bs: usize, dst: *mut u8, ds: usize, h: usize) {
    static LOW: Row = Row([0x7F; 16]);
    // SAFETY: come promesso da chi chiama, e la costante.
    unsafe {
        core::arch::asm!(
            "li a5, 1",
            ".4byte {sar}, {k}",
            "mv a5, {ds}",
            "mv a3, {a}",
            "2:",
            ".4byte {l0}, {l1}, {s}, {la}",
            "addi {n}, {n}, -1",
            ".4byte {xor}, {or}, {shr}, {and}, {sub}, {st}",
            "bnez {n}, 2b",
            ds = in(reg) ds,
            a = in(reg) a,
            n = inout(reg) h => _,
            sar = const set_sar(A5), k = const ld0(7, A3),
            l0 = const usar_xp(0, A0, A2), l1 = const usar_xp(1, A0, A1), s = const src_q(0, 0, 1), la = const ld16(1, A3),
            xor = const xorq(2, 0, 1), or = const orq(0, 0, 1), shr = const shr32(2, 2), and = const andq(2, 2, 7),
            sub = const sub(0, 0, 2), st = const st(W),
            inout("a0") b => _,
            in("a1") bs.wrapping_sub(16),
            in("a2") 16usize,
            inout("a3") &raw const LOW => _,
            inout("a4") dst => _,
            out("a5") _,
            options(nostack),
        );
    }
}

/// `esp.vzipt.8 x, y, w`, sul posto: i byte dei tre registri uno per ciascuno, `x0 y0 w0 x1 y1 w1 …`, i primi 16 in x. Solo
/// con `w` da 0 a 3: il terzo bit sta altrove.
const fn zipt8(x: u32, y: u32, w: u32) -> u32 {
    assert!(w < 4);
    0x0040_211B | x << 29 | y << 26 | w << 24
}
const _: () = assert!(zipt8(0, 1, 1) == 0x0540_211B);

/// Vero se [`weave`] può comporre questa riga: gruppi interi da 32 punti, tutto allineato a 16.
pub(crate) fn weaves(out: &[u8], luma: &[u8], chroma: &[u8]) -> bool {
    let at = |s: &[u8]| s.as_ptr() as usize % 16;
    !luma.is_empty() && luma.len() % 32 == 0 && out.len() == luma.len() / 2 * 3 && chroma.len() == luma.len() / 2 && at(out) + at(luma) + at(chroma) == 0
}

/// Una riga del formato del PPA ([`crate::packed`]): `C0 Y0 Y1 C1 Y2 Y3 …`, cioè il colore, i punti pari e i dispari
/// intrecciati, 32 punti con otto istruzioni.
pub(crate) fn weave(out: &mut [u8], luma: &[u8], chroma: &[u8]) {
    assert!(weaves(out, luma, chroma));
    // SAFETY: per l'asserzione ogni giro legge 32 byte di `luma` e 16 di `chroma` e ne scrive 48, tutti dentro e allineati;
    // per la scheda come in [`copy`].
    unsafe {
        core::arch::asm!(
            "2:",
            ".4byte {c}, {l0}, {l1}, {unzip}",
            "addi {n}, {n}, -1",
            ".4byte {zip}, {s0}, {s1}, {s2}",
            "bnez {n}, 2b",
            n = inout(reg) luma.len() / 32 => _,
            c = const ld16(0, A0), l0 = const ld16(1, A1), l1 = const ld16(2, A1), unzip = const unzip8(1, 2),
            zip = const zipt8(0, 1, 2), s0 = const vst16(0, A4), s1 = const vst16(1, A4), s2 = const vst16(2, A4),
            inout("a0") chroma.as_ptr() => _,
            inout("a1") luma.as_ptr() => _,
            inout("a4") out.as_mut_ptr() => _,
            options(nostack),
        );
    }
}

/// Prova [`weave`] contro la copia a parole: quante righe sono diverse.
pub fn check_weave(rounds: usize) -> usize {
    let mut seed = 0x9E37_79B9u32;
    let (mut src, mut out) = ([Row([0; 16]); 12], [Row([0; 16]); 12]);
    let mut want = [0u32; 48];
    let mut bad = 0;
    for _ in 0..rounds {
        for b in src.iter_mut().flat_map(|r| &mut r.0) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *b = (seed >> 24) as u8;
        }
        // SAFETY: `Row` e `u32` sono byte senza buchi: 192 ciascuno.
        let (s, o, w) = unsafe {
            (
                core::slice::from_raw_parts(src.as_ptr().cast::<u8>(), 192),
                core::slice::from_raw_parts_mut(out.as_mut_ptr().cast::<u8>(), 192),
                core::slice::from_raw_parts_mut(want.as_mut_ptr().cast::<u8>(), 192),
            )
        };
        weave(o, &s[..128], &s[128..]);
        crate::packed::pack_words(w, &s[..128], &s[128..]);
        bad += (o != w) as usize;
    }
    bad
}

/// Le costanti di [`crate::pie::six`], qui con quelle che restano nei registri per prime.
static K: [u16; 5] = [1023, 21, 0x07FF, 0xFF60, 255];

/// I mezzi campioni di `h` righe: il campione `k` è il filtro a 6 tappe di `p[k + j·step]`, come in [`crate::pie::six`]
/// (stessi conti). Righe d'ingresso a distanza `ss`.
///
/// # Safety
/// Per ogni riga e per `j` da 0 a 5 si leggono i blocchi allineati attorno a `p + j·step .. + 16`; il resto come [`copy`].
#[inline(always)]
pub unsafe fn half<const W: usize>(p: *const u8, step: usize, ss: usize, dst: *mut u8, ds: usize, h: usize) {
    if W == 8 {
        // Otto corsie bastano: le costanti stanno nei registri per tutto il ciclo.
        // SAFETY: come promesso da chi chiama, e le costanti.
        unsafe {
            core::arch::asm!(
                ".4byte {k5}", "addi a3, a3, 2",
                ".4byte {k6}", "addi a3, a3, 2",
                ".4byte {k7}", "addi a3, a3, 2",
                "li a5, 2",
                ".4byte {sar}",
                "2:",
                ".4byte {l0}, {l1}, {s0}, {z1}, {zip0}",
                ".4byte {l4}, {l1}, {s4}, {z1}, {zip4}",
                ".4byte {l2}, {l1}, {s2}, {z1}, {zip2}",
                ".4byte {l3}, {l1}, {s3}, {z1}, {zip3}, {t2}",
                ".4byte {l3}, {l1}, {s3}, {z1}, {zip3}, {u4}",
                ".4byte {l3}, {l1}, {s3}, {z1}, {zip3}, {a03}",
                "add a0, a0, {row}",
                ".4byte {sh32}, {a32}, {sh33}, {a03}",
                "li a5, 5",
                ".4byte {x45}, {sh34}, {a34}, {a03}, {a06}",
                ".4byte {sar}, {shr}, {and}",
                ".4byte {k3}", "addi a3, a3, 2",
                ".4byte {a03}, {z3}, {max}",
                "li a5, 2",
                ".4byte {k3}", "addi a3, a3, -2",
                ".4byte {min}, {sar}, {even}",
                "mv a5, {ds}",
                "addi {n}, {n}, -1",
                ".4byte {st}",
                "bnez {n}, 2b",
                row = in(reg) ss.wrapping_sub(6 * step),
                ds = in(reg) ds,
                n = inout(reg) h => _,
                k5 = const vldbc16(5, A3), k6 = const vldbc16(6, A3), k7 = const vldbc16(7, A3), k3 = const vldbc16(3, A3),
                sar = const set_sar(A5),
                l0 = const usar_xp(0, A0, A2), l2 = const usar_xp(2, A0, A2), l3 = const usar_xp(3, A0, A2),
                l4 = const usar_xp(4, A0, A2), l1 = const usar_xp(1, A0, A1),
                s0 = const src_q(0, 0, 1), s2 = const src_q(2, 2, 1), s3 = const src_q(3, 3, 1), s4 = const src_q(4, 4, 1),
                z1 = const zero_q(1), z3 = const zero_q(3),
                zip0 = const zip8(0, 1), zip2 = const zip8(2, 1), zip3 = const zip8(3, 1), zip4 = const zip8(4, 1),
                t2 = const add16(2, 2, 3), u4 = const add16(4, 4, 3), a03 = const add16(0, 0, 3),
                sh32 = const shl32(3, 2), a32 = const add16(3, 3, 2), sh33 = const shl32(3, 3),
                x45 = const xorq(4, 4, 5), sh34 = const shl32(3, 4), a34 = const add16(3, 3, 4), a06 = const add16(0, 0, 6),
                shr = const shr32(0, 0), and = const andq(0, 0, 7), max = const vmax16(0, 0, 3), min = const vmin16(0, 0, 3),
                even = const unzip8(0, 1), st = const st(8),
                inout("a0") p => _,
                in("a1") step.wrapping_sub(16),
                in("a2") 16usize,
                inout("a3") K.as_ptr() => _,
                inout("a4") dst => _,
                out("a5") _,
                options(nostack),
            );
        }
        return;
    }
    // SAFETY: come promesso da chi chiama, e le costanti.
    unsafe {
        core::arch::asm!(
            "2:",
            ".4byte {l00}, {l01}, {s0}, {z1}, {zip0}",
            ".4byte {l40}, {l41}, {s4}, {z5}, {zip4}",
            ".4byte {l20}, {l21}, {s2}, {z3}, {zip2}",
            ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {t2}, {t3}",
            ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {u4}, {u5}",
            ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {a0q}, {a1q}",
            "add a0, a0, {row}",
            "li a5, 2",
            ".4byte {sar}",
            ".4byte {sh62}, {ad62}, {sh66}, {ad06}",
            ".4byte {sh73}, {ad73}, {sh77}, {ad17}",
            ".4byte {k}, {x44}, {x55}",
            "addi a3, a3, 2",
            ".4byte {sh74}, {ad74}, {ad07}",
            "li a5, 5",
            ".4byte {sh75}, {ad75}, {ad17}",
            ".4byte {k}, {ad06}, {ad16}",
            "addi a3, a3, 2",
            ".4byte {sar}, {shr0}, {shr1}",
            ".4byte {k}, {and0}, {and1}",
            "addi a3, a3, 2",
            ".4byte {k}, {ad06}, {ad16}",
            "addi a3, a3, 2",
            ".4byte {z6}, {max0}, {max1}",
            "mv a5, {ds}",
            ".4byte {k}, {min0}, {min1}",
            "addi a3, a3, -8",
            "addi {n}, {n}, -1",
            ".4byte {unzip}, {st}",
            "bnez {n}, 2b",
            row = in(reg) ss.wrapping_sub(6 * step),
            ds = in(reg) ds,
            n = inout(reg) h => _,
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
            sar = const set_sar(A5),
            sh62 = const shl32(6, 2), ad62 = const add16(6, 6, 2), sh66 = const shl32(6, 6), ad06 = const add16(0, 0, 6),
            sh73 = const shl32(7, 3), ad73 = const add16(7, 7, 3), sh77 = const shl32(7, 7), ad17 = const add16(1, 1, 7),
            k = const vldbc16(6, A3),
            x44 = const xorq(4, 4, 6), x55 = const xorq(5, 5, 6),
            sh74 = const shl32(7, 4), ad74 = const add16(7, 7, 4), ad07 = const add16(0, 0, 7),
            sh75 = const shl32(7, 5), ad75 = const add16(7, 7, 5),
            ad16 = const add16(1, 1, 6),
            shr0 = const shr32(0, 0), shr1 = const shr32(1, 1),
            and0 = const andq(0, 0, 6), and1 = const andq(1, 1, 6),
            z6 = const zero_q(6), max0 = const vmax16(0, 0, 6), max1 = const vmax16(1, 1, 6),
            min0 = const vmin16(0, 0, 6), min1 = const vmin16(1, 1, 6),
            unzip = const unzip8(0, 1), st = const st(16),
            inout("a0") p => _,
            in("a1") step.wrapping_sub(16),
            in("a2") 16usize,
            inout("a3") K.as_ptr() => _,
            inout("a4") dst => _,
            out("a5") _,
            options(nostack),
        );
    }
}

/// Prova tutto contro le formule, un campione alla volta: quanti blocchi sono diversi per copia, media, mezzo campione da 8 e
/// da 16.
pub fn check(rounds: usize) -> [usize; 4] {
    let mut seed = 0x9E37_79B9u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 3) as usize
    };
    let mut src = [Row([0; 16]); 60];
    let mut a = [Row([0; 16]); 16];
    let mut bad = [0; 4];
    for n in 0..rounds {
        for r in src.iter_mut().chain(&mut a) {
            r.0.iter_mut().for_each(|b| *b = if n % 3 == 0 { [0, 255][next() % 2] } else { next() as u8 });
        }
        let mut out = [Row([0xA5; 16]); 32];
        // SAFETY: `Row` sono 16 byte senza buchi.
        let (d, a8, o) = unsafe {
            (
                core::slice::from_raw_parts(src.as_ptr().cast::<u8>(), 960),
                core::slice::from_raw_parts(a.as_ptr().cast::<u8>(), 256),
                core::slice::from_raw_parts_mut(out.as_mut_ptr().cast::<u8>(), 512),
            )
        };
        let (w, h, at, step) = ([8, 16][next() % 2], [4, 8, 16][next() % 3], next() % 11, [1, 40][next() % 2]);
        let kind = n % 3;
        let left = if w == 8 { 8 * (next() % 2) } else { 0 };
        let (p, q) = (d[at..].as_ptr(), o[left..].as_mut_ptr());
        // SAFETY: al più 21 righe da 40 byte più 11 di inizio e 31 di blocchi: meno di 960. L'uscita, 16 righe da 32.
        unsafe {
            match (kind, w) {
                (0, 8) => copy::<8>(p, 40, q, 32, h),
                (0, _) => copy::<16>(p, 40, q, 32, h),
                (1, 8) => avg::<8>(a8.as_ptr(), p, 40, q, 32, h),
                (1, _) => avg::<16>(a8.as_ptr(), p, 40, q, 32, h),
                (_, 8) => half::<8>(p, step, 40, q, 32, h),
                _ => half::<16>(p, step, 40, q, 32, h),
            }
        }
        let want = |r: usize, c: usize| {
            let v = |j: usize| d[at + r * 40 + c + j * step] as i32;
            match kind {
                0 => v(0) as u8,
                1 => ((v(0) + a8[r * 16 + c] as i32 + 1) >> 1) as u8,
                _ => ((v(0) - 5 * v(1) + 20 * v(2) + 20 * v(3) - 5 * v(4) + v(5) + 16) >> 5).clamp(0, 255) as u8,
            }
        };
        // Anche ciò che sta intorno: non si deve toccare.
        let right = (0..512).all(|i| {
            let (r, c) = (i / 32, i % 32);
            o[i] == if r < h && (left..left + w).contains(&c) { want(r, c - left) } else { 0xA5 }
        });
        bad[if kind == 2 && w == 16 { 3 } else { kind }] += !right as usize;
    }
    bad
}
