//! I bordi dei blocchi (8.7.2) sedici campioni alla volta, con le istruzioni vettoriali dell'ESP32-P4 ([`crate::pie`]).
//!
//! Tutto in 8 bit, senza passare a 16. `|a − b| = max − min`; le medie con l'arrotondamento in su sono
//! `(a | b) − ((a ^ b) >> 1)` e in giù `(a & b) + ((a ^ b) >> 1)`; lo scarto `(4·(q0 − p0) + (p1 − q1) + 4) >> 3` esce da
//! quattro medie, spostato di 161, e se ne prendono la parte positiva e la negativa con due sottrazioni che si fermano a 0.
//! È il modo di x264 e di ffmpeg per i processori con le medie; qui le medie si fanno a mano.
//!
//! Ogni bordo si filtra come se fosse orizzontale: quelli verticali passano da una copia girata ([`turn_in`], [`turn_out`]).
//! Il codice di ogni filtro è un elenco di istruzioni codificate: sulla scheda lo esegue la CPU, nei test sul PC lo esegue
//! un piccolo interprete, e il risultato dev'essere quello della formula scritta in Rust per ogni campione.

use core::cell::Cell;

/// Sedici campioni: una riga attraverso il bordo.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Row(pub [u8; 16]);

impl Row {
    /// Quattro campioni di fila, a partire da `4 · at`: una parola.
    #[inline(always)]
    pub fn put(&mut self, at: usize, v: u32) {
        assert!(at < 4);
        // SAFETY: parola `at` di quattro, allineata come `Row`.
        unsafe { self.0.as_mut_ptr().cast::<u32>().add(at).write(v) };
    }

    #[inline(always)]
    pub fn get(&self, at: usize) -> u32 {
        assert!(at < 4);
        // SAFETY: come in `put`.
        unsafe { self.0.as_ptr().cast::<u32>().add(at).read() }
    }

    /// Lo stesso campione dappertutto.
    #[inline(always)]
    pub fn fill(&mut self, v: u8) {
        (0..4).for_each(|k| self.put(k, v as u32 * 0x0101_0101));
    }
}

/// I parametri di un bordo, nell'ordine in cui il filtro li legge.
#[repr(C, align(16))]
pub struct Edge {
    pub alpha: Row,
    pub beta: Row,
    /// 255 dove il bordo va filtrato, 0 dove la sua forza è 0.
    pub on: Row,
    /// La luma vuole `tC0`, il croma `tC0 + 1`.
    pub tc: Row,
    k: [Row; 4],
    room: [Row; 3],
}

impl Edge {
    pub const fn new() -> Self {
        let zero = Row([0; 16]);
        Self { alpha: zero, beta: zero, on: zero, tc: zero, k: [Row([0x7F; 16]), Row([3; 16]), Row([1; 16]), Row([0xA1; 16])], room: [zero; 3] }
    }
}

/// Riempie `ROWS` righe da 16 byte di zeri, o di uni: per poche righe `memset` costa più della scrittura.
///
/// # Safety
/// Da `p`, allineato a 16, si scrivono `16 · ROWS` byte.
#[inline(always)]
pub unsafe fn fill<const ROWS: usize>(p: *mut u8, ones: bool) {
    #[cfg(all(target_arch = "riscv32", feature = "pie"))]
    // SAFETY: come promesso; q0 e q1 il compilatore non li conosce.
    unsafe {
        use crate::pie::{A0, vst16, zero_q};
        if ones {
            core::arch::asm!(
                ".4byte {z}, {not}", ".rept {n}", ".4byte {st}", ".endr",
                z = const zero_q(0), not = const code::not(1, 0), st = const vst16(1, A0), n = const ROWS,
                inout("a0") p => _, options(nostack),
            );
        } else {
            core::arch::asm!(
                ".4byte {z}", ".rept {n}", ".4byte {st}", ".endr",
                z = const zero_q(0), st = const vst16(0, A0), n = const ROWS,
                inout("a0") p => _, options(nostack),
            );
        }
    }
    #[cfg(not(all(target_arch = "riscv32", feature = "pie")))]
    // SAFETY: come promesso.
    unsafe {
        p.write_bytes(if ones { 0xFF } else { 0 }, 16 * ROWS)
    }
}

/// La memoria di lavoro del filtro di un'immagine: ogni parte si scrive prima di leggerla, e non si azzera mai (azzerarla a
/// ogni bordo costava il 2% del tempo sulla scheda).
pub struct Work {
    pub edge: Edge,
    /// Le 20 colonne attorno ai bordi verticali di un macroblocco, girate: vedi `deblock::luma_edges`.
    pub turned: [[Row; 4]; 5],
    /// Quattro righe dei due colori attorno a un bordo.
    pub rows: [Row; 4],
}

impl Work {
    pub const fn new() -> Self {
        let zero = Row([0; 16]);
        Self { edge: Edge::new(), turned: [[zero; 4]; 5], rows: [zero; 4] }
    }
}

/// Mette `v` in quattro campioni di fila, a partire da `4 · at`.
#[inline(always)]
pub fn four(row: &mut Row, at: usize, v: u8) {
    row.put(at, v as u32 * 0x0101_0101);
}

#[cfg(any(test, all(target_arch = "riscv32", feature = "pie")))]
#[allow(dead_code)]
pub(crate) mod code {
    use crate::pie::{A0, A1, A2, A3, A4, A5, andq, orq, set_sar, shr32, vst0, vst16, xorq, zxy};

    const fn r(x: u32) -> u32 {
        assert!(x >= 8 && x <= 15, "registro non ammesso");
        x & 7
    }
    /// `esp.vld.128.ip q, rs1, 16` e `…, 0`.
    pub const fn ld16(q: u32, rs1: u32) -> u32 {
        ld0(q, rs1) | 1 << 7
    }
    pub const fn ld0(q: u32, rs1: u32) -> u32 {
        0x0310_001F | q << 10 | r(rs1) << 15
    }
    /// `esp.vld.128.xp q, rs1, rs2` e `esp.vst.128.xp q, rs1, rs2`: poi `rs1 += rs2`.
    pub const fn ldx(q: u32, rs1: u32, rs2: u32) -> u32 {
        0x4000_621B | q << 10 | r(rs1) << 15 | r(rs2) << 20
    }
    pub const fn stx(q: u32, rs1: u32, rs2: u32) -> u32 {
        0x4200_621B | q << 10 | r(rs1) << 15 | r(rs2) << 20
    }
    /// Somme e differenze in 8 bit senza segno: che si riavvolgono, e (`sat`) che si fermano a 255 e a 0.
    pub const fn add(v: u32, x: u32, y: u32) -> u32 {
        0x0280_231B | v << 20 | x << 29 | y << 26
    }
    pub const fn sub(v: u32, x: u32, y: u32) -> u32 {
        0x0280_271B | v << 20 | x << 29 | y << 26
    }
    pub const fn adds(v: u32, x: u32, y: u32) -> u32 {
        add(v, x, y) | 1 << 16
    }
    pub const fn subs(v: u32, x: u32, y: u32) -> u32 {
        sub(v, x, y) | 1 << 16
    }
    /// `esp.vmax.u8`, `esp.vmin.u8`, `esp.vcmp.lt.u8` (255 dove `x < y`), `esp.notq`.
    pub const fn max(z: u32, x: u32, y: u32) -> u32 {
        zxy(0x0340_181F, z, x, y)
    }
    pub const fn min(z: u32, x: u32, y: u32) -> u32 {
        zxy(0x0340_981F, z, x, y)
    }
    pub const fn lt(z: u32, x: u32, y: u32) -> u32 {
        zxy(0x0342_001F, z, x, y)
    }
    pub const fn not(z: u32, x: u32) -> u32 {
        zxy(0x0184_001F, z, x, 0)
    }
    /// Le tre istruzioni normali che servono: `addi rd, rs1, imm`, `slli rd, rs1, n`, `add rd, rs1, rs2`.
    pub const fn addi(rd: u32, rs1: u32, imm: u32) -> u32 {
        0x13 | rd << 7 | rs1 << 15 | imm << 20
    }
    pub const fn slli(rd: u32, rs1: u32, n: u32) -> u32 {
        0x1013 | rd << 7 | rs1 << 15 | n << 20
    }
    pub const fn addr(rd: u32, rs1: u32, rs2: u32) -> u32 {
        0x33 | rd << 7 | rs1 << 15 | rs2 << 20
    }

    /// Un filtro: l'elenco delle istruzioni, per i test, e la funzione che le esegue sulla scheda.
    ///
    /// La funzione vuole in `p` la prima riga che tocca, allineata a 16 byte come `step`, e tutte le righe leggibili e
    /// scrivibili; un ESP32-P4 dalla revisione 3.0 con l'unità vettoriale accesa.
    macro_rules! kernel {
        (@ $op:expr) => { ".4byte {}" };
        ($name:ident, $code:ident, [$($op:expr),* $(,)?]) => {
            #[cfg(test)]
            pub const $code: &[u32] = &[$($op),*];
            #[cfg(all(target_arch = "riscv32", feature = "pie"))]
            #[inline(never)]
            pub unsafe fn $name(p: *mut u8, step: usize, e: &mut super::Edge) {
                let room = e.room.as_mut_ptr();
                // SAFETY: legge e scrive le righe promesse da chi chiama, i parametri di `e` in ordine e il suo spazio di
                // lavoro. I registri q0-q7 il compilatore non li conosce: ogni blocco li carica da sé.
                unsafe {
                    core::arch::asm!(
                        $(kernel!(@ $op)),*,
                        $(const $op),*,
                        inout("a0") p => _,
                        in("a1") step,
                        inout("a2") &raw const e.alpha => _,
                        inout("a3") room => _,
                        inout("a4") room => _,
                        out("a5") _,
                        options(nostack),
                    );
                }
            }
        };
    }

    // Registri: q0..q3 = p1 p0 q0 q1, q4 = dove si filtra. a0 punta alla prima riga, a1 il passo, a2 i parametri, a3 e a4
    // lo spazio di lavoro. SAR resta 1: tutti gli spostamenti sono di un bit, e la maschera 0x7F toglie quello che
    // arriva dal campione accanto.
    kernel!(luma, LUMA, [
        addi(A5, 0, 1), set_sar(A5), addr(A5, A0, A1),
        ldx(0, A5, A1), ldx(1, A5, A1), ldx(2, A5, A1), ldx(3, A5, A1),
        // |p0 − q0| < alpha, |p1 − p0| < beta, |q1 − q0| < beta.
        ld16(4, A2), max(5, 1, 2), min(6, 1, 2), sub(5, 5, 6), lt(4, 5, 4),
        ld16(7, A2), max(5, 0, 1), min(6, 0, 1), sub(5, 5, 6), lt(5, 5, 7), andq(4, 4, 5),
        max(5, 3, 2), min(6, 3, 2), sub(5, 5, 6), lt(5, 5, 7), andq(4, 4, 5),
        ld16(5, A2), andq(4, 4, 5),
        // |p2 − p0| < beta, |q2 − q0| < beta: lì si muove anche il secondo campione, e tC cresce di uno.
        ld0(5, A0), max(6, 5, 1), min(5, 5, 1), sub(6, 6, 5), lt(6, 6, 7), andq(6, 6, 4), vst0(6, A4),
        ld0(5, A5), max(6, 5, 2), min(5, 5, 2), sub(6, 6, 5), lt(6, 6, 7), andq(6, 6, 4),
        // Spazio di lavoro: il limite di q1, il limite di p1, tC.
        ld16(7, A2), andq(7, 7, 4), sub(4, 7, 6), andq(5, 7, 6), ld0(6, A4), vst16(5, A4),
        andq(5, 7, 6), sub(4, 4, 6), vst16(5, A4), vst0(4, A4),
        // Lo scarto + 161, in q4.
        ld16(6, A2), ld16(7, A2),
        not(4, 3), xorq(5, 4, 0), orq(4, 4, 0), shr32(5, 5), andq(5, 5, 6), sub(4, 4, 5),
        xorq(5, 4, 7), orq(4, 4, 7), shr32(5, 5), andq(5, 5, 6), sub(4, 4, 5),
        ld16(3, A2), xorq(5, 1, 2), andq(5, 5, 3),
        xorq(0, 4, 5), orq(4, 4, 5), shr32(0, 0), andq(0, 0, 6), sub(4, 4, 0),
        not(7, 1), xorq(0, 7, 2), orq(7, 7, 2), shr32(0, 0), andq(0, 0, 6), sub(7, 7, 0),
        adds(4, 4, 7),
        // La parte negativa in q0, la positiva in q4, al più tC.
        ld16(5, A2), subs(0, 5, 4), subs(4, 4, 5), ld0(7, A4), min(0, 0, 7), min(4, 4, 7),
        // La media di p0 e q0 com'erano, in q5; poi p0 e q0 nuovi.
        xorq(3, 1, 2), orq(5, 1, 2), shr32(3, 3), andq(3, 3, 6), sub(5, 5, 3),
        subs(1, 1, 0), adds(1, 1, 4), subs(2, 2, 4), adds(2, 2, 0),
        slli(A4, A1, 1), addr(A4, A0, A4), stx(1, A4, A1), stx(2, A4, A1),
        // q1 = (q2 + media) >> 1, a non più di tC0 da com'era.
        ld0(0, A5), xorq(1, 0, 5), andq(0, 0, 5), shr32(1, 1), andq(1, 1, 6), add(0, 0, 1),
        ld0(1, A4), ld16(2, A3), subs(4, 1, 2), adds(1, 1, 2), max(0, 0, 4), min(0, 0, 1), vst0(0, A4),
        // p1 allo stesso modo.
        ldx(0, A0, A1), xorq(1, 0, 5), andq(0, 0, 5), shr32(1, 1), andq(1, 1, 6), add(0, 0, 1),
        ld0(1, A0), ld16(2, A3), subs(4, 1, 2), adds(1, 1, 2), max(0, 0, 4), min(0, 0, 1), vst0(0, A0),
    ]);

    kernel!(chroma, CHROMA, [
        addi(A5, 0, 1), set_sar(A5), addr(A5, A0, A1),
        ldx(0, A0, A1), ldx(1, A0, A1), ldx(2, A0, A1), ld0(3, A0),
        ld16(4, A2), max(5, 1, 2), min(6, 1, 2), sub(5, 5, 6), lt(4, 5, 4),
        ld16(7, A2), max(5, 0, 1), min(6, 0, 1), sub(5, 5, 6), lt(5, 5, 7), andq(4, 4, 5),
        max(5, 3, 2), min(6, 3, 2), sub(5, 5, 6), lt(5, 5, 7), andq(4, 4, 5),
        ld16(5, A2), andq(4, 4, 5),
        ld16(7, A2), andq(7, 7, 4), vst0(7, A4),
        ld16(6, A2), ld16(7, A2),
        not(4, 3), xorq(5, 4, 0), orq(4, 4, 0), shr32(5, 5), andq(5, 5, 6), sub(4, 4, 5),
        xorq(5, 4, 7), orq(4, 4, 7), shr32(5, 5), andq(5, 5, 6), sub(4, 4, 5),
        ld16(3, A2), xorq(5, 1, 2), andq(5, 5, 3),
        xorq(0, 4, 5), orq(4, 4, 5), shr32(0, 0), andq(0, 0, 6), sub(4, 4, 0),
        not(7, 1), xorq(0, 7, 2), orq(7, 7, 2), shr32(0, 0), andq(0, 0, 6), sub(7, 7, 0),
        adds(4, 4, 7),
        ld16(5, A2), subs(0, 5, 4), subs(4, 4, 5), ld0(7, A4), min(0, 0, 7), min(4, 4, 7),
        subs(1, 1, 0), adds(1, 1, 4), subs(2, 2, 4), adds(2, 2, 0),
        stx(1, A5, A1), vst0(2, A5),
    ]);

    // Forza 4: p0 = (2·p1 + p0 + q1 + 2) >> 2, la media in su di p1 e della media in giù di p0 e q1; q0 allo specchio.
    kernel!(chroma_strong, CHROMA_STRONG, [
        addi(A5, 0, 1), set_sar(A5), addr(A5, A0, A1),
        ldx(0, A0, A1), ldx(1, A0, A1), ldx(2, A0, A1), ld0(3, A0),
        ld16(4, A2), max(5, 1, 2), min(6, 1, 2), sub(5, 5, 6), lt(4, 5, 4),
        ld16(7, A2), max(5, 0, 1), min(6, 0, 1), sub(5, 5, 6), lt(5, 5, 7), andq(4, 4, 5),
        max(5, 3, 2), min(6, 3, 2), sub(5, 5, 6), lt(5, 5, 7), andq(4, 4, 5),
        ld16(5, A2), andq(4, 4, 5), addi(A2, A2, 16), ld16(6, A2),
        xorq(5, 1, 3), andq(7, 1, 3), shr32(5, 5), andq(5, 5, 6), add(7, 7, 5),
        xorq(5, 7, 0), orq(7, 7, 0), shr32(5, 5), andq(5, 5, 6), sub(7, 7, 5),
        xorq(7, 7, 1), andq(7, 7, 4), xorq(1, 1, 7),
        xorq(5, 2, 0), andq(7, 2, 0), shr32(5, 5), andq(5, 5, 6), add(7, 7, 5),
        xorq(5, 7, 3), orq(7, 7, 3), shr32(5, 5), andq(5, 5, 6), sub(7, 7, 5),
        xorq(7, 7, 2), andq(7, 7, 4), xorq(2, 2, 7),
        stx(1, A5, A1), vst0(2, A5),
    ]);
}

#[cfg(all(target_arch = "riscv32", feature = "pie"))]
pub use code::{chroma, chroma_strong, luma};

/// Gli stessi filtri dalla formula, un campione alla volta.
#[cfg(not(all(target_arch = "riscv32", feature = "pie")))]
mod plain {
    use super::{Edge, slow};

    /// # Safety
    /// Le 6 righe da 16 campioni da `p`, a distanza `step`, si leggono e si scrivono.
    pub unsafe fn luma(p: *mut u8, step: usize, e: &mut Edge) {
        // SAFETY: lo promette chi chiama.
        slow(unsafe { core::slice::from_raw_parts_mut(p, 5 * step + 16) }, 3 * step, step, e, false, false);
    }
    /// # Safety
    /// Come [`luma`], 4 righe.
    pub unsafe fn chroma(p: *mut u8, step: usize, e: &mut Edge) {
        // SAFETY: lo promette chi chiama.
        slow(unsafe { core::slice::from_raw_parts_mut(p, 3 * step + 16) }, 2 * step, step, e, true, false);
    }
    /// # Safety
    /// Come [`chroma`].
    pub unsafe fn chroma_strong(p: *mut u8, step: usize, e: &mut Edge) {
        // SAFETY: lo promette chi chiama.
        slow(unsafe { core::slice::from_raw_parts_mut(p, 3 * step + 16) }, 2 * step, step, e, true, true);
    }
}
#[cfg(not(all(target_arch = "riscv32", feature = "pie")))]
pub use plain::{chroma, chroma_strong, luma};

/// Un bordo dalla formula: `at` è il primo campione di q0.
#[allow(dead_code)]
fn slow(s: &mut [u8], at: usize, step: usize, e: &Edge, chroma: bool, strong: bool) {
    for i in (0..16).filter(|&i| e.on.0[i] != 0) {
        let tc0 = e.tc.0[i] as i32 - chroma as i32;
        crate::deblock::line(s, at + i, step, if strong { 4 } else { 1 }, e.alpha.0[i] as i32, e.beta.0[i] as i32, tc0, chroma);
    }
}

/// Quattro colonne per sedici righe, girate: `out[c].0[r]` è il campione (c, r). `row(r)` legge i quattro della riga `r`, il
/// primo nel byte basso.
#[inline(always)]
pub fn turn_in(row: impl Fn(usize) -> u32, out: &mut [Row; 4]) {
    #[cfg(all(target_arch = "riscv32", feature = "pie"))]
    {
        let words: *mut u32 = out.as_mut_ptr().cast();
        for r in 0..16 {
            // SAFETY: `out` tiene 16 parole.
            unsafe { words.add(r).write(row(r)) };
        }
        use crate::pie::{A0, A1, unzip8, vst16};
        // SAFETY: legge e riscrive i 64 byte di `out`, allineati a 16.
        unsafe {
            core::arch::asm!(
                ".4byte {}", ".4byte {}", ".4byte {}", ".4byte {}",
                ".4byte {}", ".4byte {}", ".4byte {}", ".4byte {}",
                ".4byte {}", ".4byte {}", ".4byte {}", ".4byte {}",
                const code::ld16(0, A0), const code::ld16(1, A0), const code::ld16(2, A0), const code::ld16(3, A0),
                const unzip8(0, 1), const unzip8(2, 3), const unzip8(0, 2), const unzip8(1, 3),
                const vst16(0, A1), const vst16(1, A1), const vst16(2, A1), const vst16(3, A1),
                inout("a0") words => _,
                inout("a1") words => _,
                options(nostack),
            );
        }
    }
    #[cfg(not(all(target_arch = "riscv32", feature = "pie")))]
    for r in 0..16 {
        let v = row(r).to_le_bytes();
        (0..4).for_each(|c| out[c].0[r] = v[c]);
    }
}

/// Il contrario di [`turn_in`]: `row(r, v)` scrive i quattro campioni della riga `r`.
#[inline(always)]
pub fn turn_out(row: impl Fn(usize, u32), rows: &[Row; 4]) {
    #[cfg(all(target_arch = "riscv32", feature = "pie"))]
    {
        use crate::pie::{A0, A1, vst16, zip8};
        let mut flat = core::mem::MaybeUninit::<[Row; 4]>::uninit();
        // SAFETY: legge i 64 byte di `rows` e scrive i 64 di `flat`, allineati a 16.
        let flat = unsafe {
            core::arch::asm!(
                ".4byte {}", ".4byte {}", ".4byte {}", ".4byte {}",
                ".4byte {}", ".4byte {}", ".4byte {}", ".4byte {}",
                ".4byte {}", ".4byte {}", ".4byte {}", ".4byte {}",
                const code::ld16(0, A0), const code::ld16(1, A0), const code::ld16(2, A0), const code::ld16(3, A0),
                const zip8(0, 2), const zip8(1, 3), const zip8(0, 1), const zip8(2, 3),
                const vst16(0, A1), const vst16(1, A1), const vst16(2, A1), const vst16(3, A1),
                inout("a0") rows.as_ptr() => _,
                inout("a1") flat.as_mut_ptr() => _,
                options(nostack),
            );
            flat.assume_init_ref()
        };
        for r in 0..16 {
            row(r, flat[r / 4].get(r % 4));
        }
    }
    #[cfg(not(all(target_arch = "riscv32", feature = "pie")))]
    for r in 0..16 {
        row(r, u32::from_le_bytes([rows[0].0[r], rows[1].0[r], rows[2].0[r], rows[3].0[r]]));
    }
}

/// Prova i filtri di questa scheda contro la formula, e le copie girate andata e ritorno. Dice quanti casi sono andati
/// storti per filtro (luma, croma, croma forte, copie).
pub fn check(rounds: usize) -> [usize; 4] {
    let mut bad = [0; 4];
    let mut seed = 0x2545_F491u32;
    for n in 0..rounds {
        let mut rows = [Row([0; 16]); 6];
        let mut e = Edge::new();
        case(&mut seed, &mut rows, &mut e);
        let k = n % 3;
        let mut want = rows;
        let count = if k == 0 { 6 } else { 4 };
        // SAFETY: `Row` sono 16 byte senza buchi.
        let flat = unsafe { core::slice::from_raw_parts_mut(want.as_mut_ptr().cast::<u8>(), 16 * count) };
        slow(flat, if k == 0 { 48 } else { 32 }, 16, &e, k > 0, k == 2);
        let p = rows.as_mut_ptr().cast();
        // SAFETY: 6 righe allineate, 16 byte l'una.
        unsafe {
            match k {
                0 => luma(p, 16, &mut e),
                1 => chroma(p, 16, &mut e),
                _ => chroma_strong(p, 16, &mut e),
            }
        }
        bad[k] += rows.iter().zip(&want).any(|(a, b)| a.0 != b.0) as usize;
        let mut four = [rows[0], rows[1], rows[2], rows[3]];
        let image = [const { Cell::new(0) }; 16];
        turn_out(|r, v| image[r].set(v), &four);
        let right = (0..16).all(|r| (0..4).all(|c| image[r].get().to_le_bytes()[c] == four[c].0[r]));
        let old = four;
        turn_in(|r| image[r].get(), &mut four);
        bad[3] += (!right || four.iter().zip(&old).any(|(a, b)| a.0 != b.0)) as usize;
    }
    bad
}

/// Un caso: campioni vicini fra loro come nelle immagini, o estremi; soglie dalle tabelle o a caso.
fn case(seed: &mut u32, rows: &mut [Row; 6], e: &mut Edge) {
    let mut next = || {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed >> 3
    };
    let spread = [2, 6, 20, 255][next() as usize % 4];
    for i in 0..16 {
        let base = next() % 256;
        for r in rows.iter_mut() {
            r.0[i] = (base + next() % (spread + 1)).saturating_sub(spread / 2).min(255) as u8;
        }
    }
    for part in 0..4 {
        let index = next() as usize % 52;
        let wild = next() % 8 == 0;
        let (a, b) = if wild { ((next() % 256) as u8, (next() % 256) as u8) } else { (crate::tables::ALPHA[index], crate::tables::BETA[index]) };
        four(&mut e.alpha, part, a);
        four(&mut e.beta, part, b);
        let strength = next() as usize % 4;
        four(&mut e.on, part, if strength > 0 { 255 } else { 0 });
        four(&mut e.tc, part, if strength > 0 { crate::tables::TC0[strength - 1][index] + (next() % 2) as u8 } else { 0 });
        // Il croma toglie 1: con lo zero la formula avrebbe un tC0 negativo, che non esiste.
        if e.tc.0[4 * part] == 0 {
            four(&mut e.tc, part, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pie::{self, A0, A1, A2, A3, A4, A5};
    use alloc::{collections::BTreeMap, vec::Vec};

    /// Le istruzioni che i filtri usano, con quello che fanno: un interprete, per provarle senza la scheda.
    #[derive(Clone, Copy)]
    enum Op {
        Two(fn(u8, u8) -> u8, usize, usize, usize),
        Shr(usize, usize),
        /// Registro, puntatore, di quanto si sposta (un numero, o un registro).
        Load(usize, usize, Result<u32, usize>),
        Store(usize, usize, Result<u32, usize>),
        Sar(usize),
    }

    fn all() -> BTreeMap<u32, Op> {
        let mut m = BTreeMap::new();
        let mut put = |w: u32, o: Op| assert!(m.insert(w, o).is_none(), "due istruzioni con la stessa codifica: {w:#x}");
        type Two = (fn(u32, u32, u32) -> u32, fn(u8, u8) -> u8);
        let two: [Two; 10] = [
            (code::add, u8::wrapping_add),
            (code::sub, u8::wrapping_sub),
            (code::adds, u8::saturating_add),
            (code::subs, u8::saturating_sub),
            (code::max, u8::max),
            (code::min, u8::min),
            (code::lt, |a, b| if a < b { 255 } else { 0 }),
            (pie::andq, |a, b| a & b),
            (pie::orq, |a, b| a | b),
            (pie::xorq, |a, b| a ^ b),
        ];
        for z in 0..8 {
            for x in 0..8 {
                for y in 0..8 {
                    for (w, f) in two {
                        put(w(z, x, y), Op::Two(f, z as usize, x as usize, y as usize));
                    }
                }
                put(code::not(z, x), Op::Two(|a, _| !a, z as usize, x as usize, 0));
                put(pie::shr32(z, x), Op::Shr(z as usize, x as usize));
            }
            for p in [A0, A1, A2, A3, A4, A5] {
                let (q, r) = (z as usize, p as usize);
                put(code::ld16(z, p), Op::Load(q, r, Ok(16)));
                put(code::ld0(z, p), Op::Load(q, r, Ok(0)));
                put(pie::vst16(z, p), Op::Store(q, r, Ok(16)));
                put(pie::vst0(z, p), Op::Store(q, r, Ok(0)));
                put(code::ldx(z, p, A1), Op::Load(q, r, Err(A1 as usize)));
                put(code::stx(z, p, A1), Op::Store(q, r, Err(A1 as usize)));
            }
        }
        for p in [A0, A1, A2, A3, A4, A5] {
            put(pie::set_sar(p), Op::Sar(p as usize));
        }
        m
    }

    /// Esegue `code` con la memoria `m`: le righe da 0, i parametri a `params`.
    fn run(ops: &BTreeMap<u32, Op>, code: &[u32], m: &mut [u8], step: u32, params: u32) {
        let mut x = [0u32; 32];
        let mut q = [[0xEEu8; 16]; 8];
        let mut sar = 0;
        x[A1 as usize] = step;
        x[A2 as usize] = params;
        x[A3 as usize] = params + 8 * 16;
        x[A4 as usize] = params + 8 * 16;
        for &w in code {
            match w & 0x7F {
                0x13 => {
                    let (rd, a, imm) = (w >> 7 & 31, x[(w >> 15 & 31) as usize], w >> 20);
                    x[rd as usize] = if w >> 12 & 7 == 1 { a << imm } else { a + imm };
                    continue;
                }
                0x33 => {
                    x[(w >> 7 & 31) as usize] = x[(w >> 15 & 31) as usize] + x[(w >> 20 & 31) as usize];
                    continue;
                }
                _ => {}
            }
            let go = |x: &mut [u32; 32], p: usize, by: Result<u32, usize>| {
                let at = x[p] as usize;
                assert_eq!(at % 16, 0);
                x[p] += by.unwrap_or_else(|r| x[r]);
                at
            };
            match *ops.get(&w).unwrap_or_else(|| panic!("istruzione sconosciuta {w:#x}")) {
                Op::Two(f, z, a, b) => q[z] = core::array::from_fn(|i| f(q[a][i], q[b][i])),
                Op::Shr(z, a) => {
                    for k in 0..4 {
                        let v = u32::from_le_bytes(q[a][4 * k..4 * k + 4].try_into().unwrap()) >> sar;
                        q[z][4 * k..4 * k + 4].copy_from_slice(&v.to_le_bytes());
                    }
                }
                Op::Load(r, p, by) => {
                    let at = go(&mut x, p, by);
                    q[r].copy_from_slice(&m[at..at + 16]);
                }
                Op::Store(r, p, by) => {
                    let at = go(&mut x, p, by);
                    m[at..at + 16].copy_from_slice(&q[r]);
                }
                Op::Sar(p) => sar = x[p],
            }
        }
    }

    /// Ogni filtro, eseguito dall'interprete, dà ciò che dà la formula.
    #[test]
    fn come_la_formula() {
        let ops = all();
        let mut seed = 0x1357_9BDFu32;
        for n in 0..60_000 {
            let mut rows = [Row([0; 16]); 6];
            let mut e = Edge::new();
            case(&mut seed, &mut rows, &mut e);
            let k = n % 3;
            let count = if k == 0 { 6 } else { 4 };
            let mut want: Vec<u8> = rows[..count].iter().flat_map(|r| r.0).collect();
            let mut m = want.clone();
            m.resize(96, 0);
            for r in [&e.alpha, &e.beta, &e.on, &e.tc].into_iter().chain(&e.k).chain(&e.room) {
                m.extend(r.0);
            }
            slow(&mut want, if k == 0 { 48 } else { 32 }, 16, &e, k > 0, k == 2);
            run(&ops, [code::LUMA, code::CHROMA, code::CHROMA_STRONG][k], &mut m, 16, 96);
            assert_eq!(m[..16 * count], want, "filtro {k}, caso {n}");
        }
    }

    #[test]
    fn girate() {
        assert_eq!(check(3000), [0; 4]);
        // Il campione (c, r) vale 16r + c.
        let mut out = [Row([0; 16]); 4];
        turn_in(|r| u32::from_le_bytes([0, 1, 2, 3].map(|c| (16 * r + c) as u8)), &mut out);
        assert_eq!((out[0].0[0], out[3].0[0], out[1].0[2]), (0, 3, 33));
    }

    /// Gli esempi di `xespv2p2-valid.s`.
    #[test]
    fn codifiche() {
        assert_eq!(code::add(0, 6, 0), 0xC280_231B);
        assert_eq!(code::sub(6, 6, 1), 0xC6E0_271B);
        assert_eq!(code::max(3, 3, 4), 0x7340_199F);
        assert_eq!(code::min(3, 6, 6), 0xDB40_999F);
        assert_eq!(code::lt(4, 4, 5), 0x9742_021F);
        assert_eq!(code::not(5, 2), 0x4184_029F);
        assert_eq!(code::ldx(6, A4, A0), 0x4023_7A1B);
        assert_eq!(code::stx(3, A3, A2), 0x4242_EE1B);
        // La saturazione è il bit 16: `esp.vadd.u16 q1, q5, q0, 1` e `esp.vsub.s8 q6, q3, q0, 1`.
        assert_eq!(0x0284_231Bu32 | 1 << 20 | 5 << 29 | 1 << 16, 0xA295_231B);
        assert_eq!(0x0282_271Bu32 | 6 << 20 | 3 << 29 | 1 << 16, 0x62E3_271B);
    }
}
