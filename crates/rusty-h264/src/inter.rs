//! Predizione inter: campioni frazionari (8.4.2.2) e predizione pesata (8.4.2.3).

use crate::{
    center::{Mid, Square},
    recon::clip,
};

/// Byte in più in fondo ai piani e alla finestra: il filtro vettoriale legge blocchi interi da 16 byte, anche oltre
/// l'ultimo campione che usa.
pub(crate) const MARGIN: usize = 32;

/// Una predizione da mescolare: 16 righe da 16 byte e il margine.
#[repr(C, align(16))]
pub struct Buf(pub [u8; 256 + MARGIN]);

/// Byte che cominciano a un multiplo di 16, come li vogliono le istruzioni vettoriali. Si usa come `[u8]`.
#[derive(Clone, Default)]
pub struct Bytes(alloc::vec::Vec<crate::edges::Row>);

impl Bytes {
    /// Almeno `len` zeri, fino al multiplo di 16.
    fn zeros(len: usize) -> Self {
        Self(alloc::vec![crate::edges::Row([0; 16]); len.div_ceil(16)])
    }
}

impl core::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: `Row` sono 16 byte senza buchi.
        unsafe { core::slice::from_raw_parts(self.0.as_ptr().cast(), self.0.len() * 16) }
    }
}

impl core::ops::DerefMut for Bytes {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: come sopra, e il prestito è esclusivo.
        unsafe { core::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), self.0.len() * 16) }
    }
}

/// Un piano di un'immagine: righe di `width` byte, e [`MARGIN`] byte in fondo.
#[derive(Clone)]
pub struct Plane {
    pub data: Bytes,
    pub width: usize,
    pub height: usize,
}

impl Plane {
    pub fn new(width: usize, height: usize) -> Self {
        Self { data: Bytes::zeros(width * height + MARGIN), width, height }
    }

    /// Le misure di questo piano, senza i campioni.
    pub(crate) fn hollow(&self) -> Self {
        Self { data: Bytes::default(), width: self.width, height: self.height }
    }
}

/// Memoria di lavoro della compensazione del moto. Ogni parte si scrive per intero prima di leggerla: non si azzera
/// mai (azzerarla a ogni blocco costava l'11% del tempo sulla scheda, misurato col profilatore).
pub struct Scratch {
    win: [u8; 21 * 21 + MARGIN],
    tmp: Square,
    mid: Mid,
    cen: Square,
}

impl Default for Scratch {
    fn default() -> Self {
        Self { win: [0; 21 * 21 + MARGIN], tmp: Square([0; 256]), mid: Mid([0; 21 * 16]), cen: Square([0; 256]) }
    }
}

/// Copia la finestra `w`x`h` da (x, y) in `win` (righe di `w`), coi bordi ripetuti se esce dall'immagine.
fn window(r: &Plane, x: i32, y: i32, w: usize, h: usize, win: &mut [u8]) {
    for row in 0..h {
        let from = &r.data[(y + row as i32).clamp(0, r.height as i32 - 1) as usize * r.width..][..r.width];
        let to = &mut win[row * w..][..w];
        // A sinistra il primo campione, in mezzo la riga, a destra l'ultimo.
        let left = (-x).clamp(0, w as i32) as usize;
        let inside = (r.width as i32 - x).clamp(left as i32, w as i32) as usize;
        to[..left].fill(from[0]);
        if inside > left {
            let at = (x + left as i32) as usize;
            to[left..inside].copy_from_slice(&from[at..at + inside - left]);
        }
        to[inside..].fill(from[r.width - 1]);
    }
}

/// Da dove si leggono i campioni: `data[at + r * stride + c]` è il campione (c, r) del blocco, per c e r da `-before`
/// a `w + after`. È l'immagine stessa quando il blocco col margine sta dentro (il caso comune: nessuna copia), se no una
/// finestra coi bordi ripetuti.
struct Src<'a> {
    data: &'a [u8],
    stride: usize,
    at: usize,
}

#[allow(clippy::too_many_arguments)]
fn source<'a>(r: &'a Plane, x: i32, y: i32, w: usize, h: usize, before: usize, after: usize, win: &'a mut [u8]) -> Src<'a> {
    let (b, a) = (before as i32, after as i32);
    if x - b >= 0 && y - b >= 0 && x + w as i32 + a <= r.width as i32 && y + h as i32 + a <= r.height as i32 {
        Src { data: &r.data, stride: r.width, at: y as usize * r.width + x as usize }
    } else {
        let (ww, wh) = (w + before + after, h + before + after);
        #[cfg(feature = "trace")]
        crate::count(0, (after == 1) as usize, false);
        window(r, x - b, y - b, ww, wh, win);
        Src { data: win, stride: ww, at: before * ww + before }
    }
}

/// Il filtro a 6 tappe (8-241), senza arrotondare.
#[inline(always)]
fn tap(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32) -> i32 {
    a + f - 5 * (b + e) + 20 * (c + d)
}

/// Quattro campioni in una parola, il primo nel byte basso. Con `unaligned` una sola lettura anche da un indirizzo non
/// multiplo di 4: il P4 la fa in hardware, 9 ns invece di 5 (docs/bench).
#[inline(always)]
fn ld(s: &[u8]) -> u32 {
    let s = &s[..4];
    #[cfg(all(feature = "unaligned", target_arch = "riscv32"))]
    {
        let v: u32;
        // SAFETY: `s` ha 4 byte da leggere; con `unaligned` la CPU accetta indirizzi non allineati.
        unsafe { core::arch::asm!("lw {0}, 0({1})", out(reg) v, in(reg) s.as_ptr(), options(pure, readonly, nostack, preserves_flags)) };
        v
    }
    #[cfg(not(all(feature = "unaligned", target_arch = "riscv32")))]
    u32::from_le_bytes([s[0], s[1], s[2], s[3]])
}

/// Scrive quattro byte, il primo dal byte basso, con una sola istruzione (vedi [`ld`]). Una copia a parole scritta in
/// Rust il compilatore la trasforma in una chiamata a `memcpy`, che per righe di 4-16 byte costa più della copia (era il
/// 10% sulla scheda).
#[inline(always)]
fn put(o: &mut [u8], v: u32) {
    let o = &mut o[..4];
    #[cfg(all(feature = "unaligned", target_arch = "riscv32"))]
    // SAFETY: `o` ha 4 byte da scrivere; con `unaligned` la CPU accetta indirizzi non allineati.
    unsafe {
        core::arch::asm!("sw {0}, 0({1})", in(reg) v, in(reg) o.as_mut_ptr(), options(nostack, preserves_flags))
    };
    #[cfg(not(all(feature = "unaligned", target_arch = "riscv32")))]
    o.copy_from_slice(&v.to_le_bytes());
}

/// La media arrotondata per eccesso, `(a + b + 1) >> 1`, di quattro coppie di byte insieme.
#[inline(always)]
fn avg4(a: u32, b: u32) -> u32 {
    (a | b) - (((a ^ b) >> 1) & 0x7F7F_7F7F)
}

/// `out` diventa la media byte per byte di sé e di `src` (lunghezze multiple di 4).
#[inline(always)]
fn avg_row(out: &mut [u8], src: &[u8]) {
    for (o, s) in out.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let v = avg4(ld(o), ld(s));
        put(o, v);
    }
}

/// Copia una riga a parole (lunghezze multiple di 4).
#[inline(always)]
pub(crate) fn copy_row(out: &mut [u8], src: &[u8]) {
    for (o, s) in out.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        put(o, ld(s));
    }
}

/// I blocchi larghi 8 e 16 con le istruzioni vettoriali: vedi [`crate::blocks`]. Qui si controlla che le letture restino nei
/// piani, che hanno un margine in fondo; per la scheda vale ciò che dice `fw/rt/src/switch.rs`: è un P4 dalla revisione 3.0,
/// con l'unità vettoriale accesa per ogni task.
#[cfg(all(feature = "pie", target_arch = "riscv32"))]
mod fast {
    use super::{MARGIN, Mid, Square, Src};
    use crate::{blocks, center};

    /// Chiama `$f::<8>` o `$f::<16>`.
    macro_rules! wide {
        ($w:expr, $f:path, $($a:expr),*) => {{
            use $f as f;
            if $w == 16 { f::<16>($($a),*) } else { f::<8>($($a),*) }
        }};
    }

    /// Il campione `(dx, dy)`; `last` è l'ultima riga che si legge, da `dy`, e `more` quanto oltre i primi 16 byte.
    #[inline(always)]
    fn from(s: &Src, dx: isize, dy: isize, last: usize, more: usize) -> *const u8 {
        let at = (s.at as isize + dy * s.stride as isize + dx) as usize;
        assert!(at + last * s.stride + more + MARGIN - 1 <= s.data.len());
        // SAFETY: dentro `s.data`, per l'asserzione.
        unsafe { s.data.as_ptr().add(at) }
    }

    #[inline(always)]
    fn room(w: usize, h: usize, out: &[u8], os: usize) {
        assert!(h >= 2 && h % 2 == 0 && h <= 16 && (h - 1) * os + w <= out.len());
    }

    #[inline(always)]
    pub fn copy(s: &Src, w: usize, h: usize, out: &mut [u8], os: usize) {
        room(w, h, out, os);
        // SAFETY: controllato qui e in `from`; chi chiama ha controllato `blocks::fits`.
        unsafe { wide!(w, blocks::copy, from(s, 0, 0, h - 1, 0), s.stride, out.as_mut_ptr(), os, h) }
    }

    #[inline(always)]
    fn across(s: &Src, dy: usize, w: usize, h: usize, out: &mut [u8], os: usize) {
        room(w, h, out, os);
        // SAFETY: come in `copy`.
        unsafe { wide!(w, blocks::half, from(s, -2, dy as isize, h - 1, 5), 1, s.stride, out.as_mut_ptr(), os, h) }
    }

    #[inline(always)]
    fn down(s: &Src, dx: usize, w: usize, h: usize, out: &mut [u8], os: usize) {
        room(w, h, out, os);
        // SAFETY: come in `copy`.
        unsafe { wide!(w, blocks::half, from(s, dx as isize, -2, h + 4, 0), s.stride, s.stride, out.as_mut_ptr(), os, h) }
    }

    #[inline(always)]
    fn middle(s: &Src, w: usize, h: usize, out: &mut [u8], os: usize, mid: &mut Mid) {
        room(w, h, out, os);
        // SAFETY: come in `copy`.
        unsafe { center::center(from(s, -2, -2, h + 4, 5), s.stride, w, h, mid, out.as_mut_ptr(), os) }
    }

    /// La luma ai quarti `(fx, fy)`, non tutti e due zero.
    pub fn luma(s: &Src, (fx, fy): (usize, usize), w: usize, h: usize, out: &mut [u8], os: usize, (tmp, cen, mid): (&mut Square, &mut Square, &mut Mid)) {
        // La media della prima predizione col campione pieno, o con la seconda.
        let full = |a: &Square, dx: usize, dy: usize, out: &mut [u8]| {
            room(w, h, out, os);
            // SAFETY: come in `copy`; `a` è allineato e tiene 16 righe.
            unsafe { wide!(w, blocks::avg, a.0.as_ptr(), from(s, dx as isize, dy as isize, h - 1, 0), s.stride, out.as_mut_ptr(), os, h) }
        };
        match (fx, fy) {
            (2, 0) => return across(s, 0, w, h, out, os),
            (0, 2) => return down(s, 0, w, h, out, os),
            (2, 2) => return middle(s, w, h, out, os, mid),
            (_, 0) => {
                across(s, 0, w, h, &mut tmp.0, 16);
                return full(tmp, fx / 2, 0, out);
            }
            (0, _) => {
                down(s, 0, w, h, &mut tmp.0, 16);
                return full(tmp, 0, fy / 2, out);
            }
            (2, _) => {
                middle(s, w, h, &mut cen.0, 16, mid);
                across(s, fy / 2, w, h, &mut tmp.0, 16);
            }
            (_, 2) => {
                middle(s, w, h, &mut cen.0, 16, mid);
                down(s, fx / 2, w, h, &mut tmp.0, 16);
            }
            _ => {
                across(s, fy / 2, w, h, &mut cen.0, 16);
                down(s, fx / 2, w, h, &mut tmp.0, 16);
            }
        }
        average(&cen.0, &tmp.0, w, h, out, os);
    }

    /// La media di due predizioni, a righe di 16 byte allineate.
    #[inline(always)]
    pub fn average(a: &[u8], b: &[u8], w: usize, h: usize, out: &mut [u8], os: usize) {
        room(w, h, out, os);
        assert!(a.len().min(b.len()) >= 16 * h && a.as_ptr() as usize % 16 == 0 && b.as_ptr() as usize % 16 == 0);
        // SAFETY: `b` è allineato: per ogni riga la seconda lettura del blocco è quella della riga dopo, e dell'ultima al più
        // 16 byte oltre la fine, che restano in memoria dell'app (dopo i buffer c'è il resto di `Slice`).
        unsafe { wide!(w, blocks::avg, a.as_ptr(), b.as_ptr(), 16, out.as_mut_ptr(), os, h) }
    }
}

/// Mezzo campione orizzontale `b` (riga spostata di `dy`), in `out` a righe di `os`.
fn half_h(s: &Src, dy: usize, w: usize, h: usize, out: &mut [u8], os: usize) {
    for rr in 0..h {
        let base = s.at + (rr + dy) * s.stride - 2;
        let row = &s.data[base..base + w + 5];
        for (o, v) in out[rr * os..rr * os + w].iter_mut().zip(row.windows(6)) {
            *o = clip((tap(v[0] as i32, v[1] as i32, v[2] as i32, v[3] as i32, v[4] as i32, v[5] as i32) + 16) >> 5);
        }
    }
}

/// Mezzo campione verticale `h` (colonna spostata di `dx`).
fn half_v(s: &Src, dx: usize, w: usize, h: usize, out: &mut [u8], os: usize) {
    for rr in 0..h {
        let base = s.at + dx + rr * s.stride - 2 * s.stride;
        let row = |k: usize| &s.data[base + k * s.stride..base + k * s.stride + w];
        let (r0, r1, r2, r3, r4, r5) = (row(0), row(1), row(2), row(3), row(4), row(5));
        for (c, o) in out[rr * os..rr * os + w].iter_mut().enumerate() {
            let v = tap(r0[c] as i32, r1[c] as i32, r2[c] as i32, r3[c] as i32, r4[c] as i32, r5[c] as i32);
            *o = clip((v + 16) >> 5);
        }
    }
}

/// Il centro `j` (8-245): il filtro verticale sulle somme orizzontali non arrotondate.
fn center(s: &Src, w: usize, h: usize, out: &mut [u8], os: usize, mid: &mut Mid) {
    let mid = &mut mid.0;
    for rr in 0..h + 5 {
        let base = s.at + rr * s.stride - 2 * s.stride - 2;
        let row = &s.data[base..base + w + 5];
        for (o, v) in mid[rr * 16..rr * 16 + w].iter_mut().zip(row.windows(6)) {
            *o = tap(v[0] as i32, v[1] as i32, v[2] as i32, v[3] as i32, v[4] as i32, v[5] as i32) as i16;
        }
    }
    for rr in 0..h {
        let m = &mid[rr * 16..rr * 16 + 6 * 16];
        for (c, o) in out[rr * os..rr * os + w].iter_mut().enumerate() {
            *o = clip((tap(m[c] as i32, m[16 + c] as i32, m[32 + c] as i32, m[48 + c] as i32, m[64 + c] as i32, m[80 + c] as i32) + 512) >> 10);
        }
    }
}

/// `out` diventa la media di sé e del campione pieno G spostato di (dx, dy).
#[allow(clippy::too_many_arguments)]
fn avg_full(s: &Src, dx: usize, dy: usize, w: usize, h: usize, out: &mut [u8], os: usize) {
    for rr in 0..h {
        let base = s.at + (rr + dy) * s.stride + dx;
        avg_row(&mut out[rr * os..rr * os + w], &s.data[base..base + w]);
    }
}

/// `out` diventa la media di sé e di `tmp` (righe di 16).
fn avg_tmp(tmp: &[u8; 256], w: usize, h: usize, out: &mut [u8], os: usize) {
    for rr in 0..h {
        avg_row(&mut out[rr * os..rr * os + w], &tmp[rr * 16..rr * 16 + w]);
    }
}

/// Luma (8.4.2.2.1): un blocco `w`x`h` dal piano `r` con il vettore `mv` in quarti di pixel, a partire da (x, y), in
/// `out` a righe di `os` byte. Ogni posizione della Tabella 8-12 ha il suo percorso: si calcola solo ciò che serve.
#[allow(clippy::too_many_arguments)]
pub fn luma(r: &Plane, x: i32, y: i32, mv: [i16; 2], w: usize, h: usize, out: &mut [u8], os: usize, sc: &mut Scratch) {
    let Scratch { win, tmp, mid, cen } = sc;
    let (xi, yi) = (x + (mv[0] as i32 >> 2), y + (mv[1] as i32 >> 2));
    #[cfg(feature = "profile")]
    let (xi, yi) = if crate::profile::off(128) { (16, 16) } else { (xi, yi) };
    let (fx, fy) = ((mv[0] & 3) as usize, (mv[1] & 3) as usize);
    if fx == 0 && fy == 0 {
        let s = source(r, xi, yi, w, h, 0, 0, win);
        #[cfg(all(feature = "pie", target_arch = "riscv32"))]
        if crate::blocks::fits(w, out, os) {
            return fast::copy(&s, w, h, out, os);
        }
        for rr in 0..h {
            let base = s.at + rr * s.stride;
            copy_row(&mut out[rr * os..rr * os + w], &s.data[base..base + w]);
        }
        return;
    }
    let s = source(r, xi, yi, w, h, 2, 3, win);
    #[cfg(all(feature = "pie", target_arch = "riscv32"))]
    if crate::blocks::fits(w, out, os) {
        return fast::luma(&s, (fx, fy), w, h, out, os, (tmp, cen, mid));
    }
    let _ = cen;
    let tmp = &mut tmp.0;
    match (fx, fy) {
        (2, 0) => half_h(&s, 0, w, h, out, os),
        (1 | 3, 0) => {
            half_h(&s, 0, w, h, out, os);
            avg_full(&s, fx / 2, 0, w, h, out, os);
        }
        (0, 2) => half_v(&s, 0, w, h, out, os),
        (0, _) => {
            half_v(&s, 0, w, h, out, os);
            avg_full(&s, 0, fy / 2, w, h, out, os);
        }
        (2, 2) => center(&s, w, h, out, os, mid),
        (2, _) => {
            center(&s, w, h, out, os, mid);
            half_h(&s, fy / 2, w, h, tmp, 16);
            avg_tmp(tmp, w, h, out, os);
        }
        (_, 2) => {
            center(&s, w, h, out, os, mid);
            half_v(&s, fx / 2, w, h, tmp, 16);
            avg_tmp(tmp, w, h, out, os);
        }
        _ => {
            half_h(&s, fy / 2, w, h, out, os);
            half_v(&s, fx / 2, w, h, tmp, 16);
            avg_tmp(tmp, w, h, out, os);
        }
    }
}

/// Croma 4:2:0 (8.4.2.2.2): vettore in ottavi di campione croma, blocco `w`x`h` da (x, y) in campioni croma, in `out` a
/// righe di `os` byte. Con una coordinata intera il filtro bilineare si riduce a due tappe, esattamente.
#[allow(clippy::too_many_arguments)]
pub fn chroma(r: &Plane, x: i32, y: i32, mv: [i16; 2], w: usize, h: usize, out: &mut [u8], os: usize, sc: &mut Scratch) {
    let (xi, yi) = (x + (mv[0] as i32 >> 3), y + (mv[1] as i32 >> 3));
    #[cfg(feature = "profile")]
    let (xi, yi) = if crate::profile::off(128) { (8, 8) } else { (xi, yi) };
    let (fx, fy) = ((mv[0] & 7) as u16, (mv[1] & 7) as u16);
    let s = source(r, xi, yi, w, h, 0, 1, &mut sc.win);
    let (d, st) = (s.data, s.stride);
    #[cfg(all(feature = "pie", target_arch = "riscv32"))]
    if crate::blocks::fits(w, out, os) && (fx, fy) == (0, 0) {
        return fast::copy(&s, w, h, out, os);
    }
    #[cfg(all(feature = "pie", target_arch = "riscv32"))]
    if w % 4 == 0 && (fx, fy) != (0, 0) {
        // Il blocco allineato più lontano che si legge finisce entro `at + h * st + 30`.
        assert!(s.at + h * st + 31 <= d.len() && h <= 8 && w <= 8);
        let straight = crate::blocks::fits(w, out, os);
        let (to, step) = if straight { (out.as_mut_ptr(), os) } else { (sc.tmp.0.as_mut_ptr(), 16) };
        assert!(!straight || (h - 1) * os + 8 <= out.len());
        // SAFETY: le asserzioni tengono le letture dentro `d` e le scritture dentro `out`; `tmp` tiene 16 righe; per la scheda
        // come in [`fast`].
        unsafe { crate::pie::bilinear(d.as_ptr().add(s.at), st, fx, fy, h, to, step) };
        if !straight {
            for (rr, line) in sc.tmp.0.chunks_exact(16).take(h).enumerate() {
                put(&mut out[rr * os..rr * os + 4], ld(line));
            }
        }
        return;
    }
    if w % 4 == 0 {
        // Due campioni per moltiplicazione, in mezze parole: pari e dispari. 64 * 255 + 32 sta in 16 bit.
        const M: u32 = 0x00FF_00FF;
        let (fx, fy) = (fx as u32, fy as u32);
        let (wa, wb, wc, wd) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
        for rr in 0..h {
            let t = s.at + rr * st;
            let o = &mut out[rr * os..rr * os + w];
            match (fx, fy) {
                (0, 0) => copy_row(o, &d[t..t + w]),
                (_, 0) | (0, _) => {
                    let (step, a, b) = if fy == 0 { (1, 8 - fx, fx) } else { (st, 8 - fy, fy) };
                    for (c, o) in o.chunks_exact_mut(4).enumerate() {
                        let (x, y) = (ld(&d[t + 4 * c..]), ld(&d[t + 4 * c + step..]));
                        let even = ((a * (x & M) + b * (y & M) + 0x0004_0004) >> 3) & M;
                        let odd = ((a * ((x >> 8) & M) + b * ((y >> 8) & M) + 0x0004_0004) >> 3) & M;
                        put(o, even | odd << 8);
                    }
                }
                _ => {
                    for (c, o) in o.chunks_exact_mut(4).enumerate() {
                        let i = t + 4 * c;
                        let (x, y, u, v) = (ld(&d[i..]), ld(&d[i + 1..]), ld(&d[i + st..]), ld(&d[i + st + 1..]));
                        let even = ((wa * (x & M) + wb * (y & M) + wc * (u & M) + wd * (v & M) + 0x0020_0020) >> 6) & M;
                        let odd = ((wa * ((x >> 8) & M) + wb * ((y >> 8) & M) + wc * ((u >> 8) & M) + wd * ((v >> 8) & M) + 0x0020_0020) >> 6) & M;
                        put(o, even | odd << 8);
                    }
                }
            }
        }
        return;
    }
    for rr in 0..h {
        let t = s.at + rr * st;
        let o = &mut out[rr * os..rr * os + w];
        match (fx, fy) {
            (0, 0) => o.copy_from_slice(&d[t..t + w]),
            (_, 0) => {
                for (c, o) in o.iter_mut().enumerate() {
                    *o = (((8 - fx) * d[t + c] as u16 + fx * d[t + c + 1] as u16 + 4) >> 3) as u8;
                }
            }
            (0, _) => {
                for (c, o) in o.iter_mut().enumerate() {
                    *o = (((8 - fy) * d[t + c] as u16 + fy * d[t + st + c] as u16 + 4) >> 3) as u8;
                }
            }
            _ => {
                let (wa, wb, wc, wd) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
                for (c, o) in o.iter_mut().enumerate() {
                    let v = wa * d[t + c] as u16 + wb * d[t + c + 1] as u16 + wc * d[t + st + c] as u16 + wd * d[t + st + c + 1] as u16;
                    *o = ((v + 32) >> 6) as u8;
                }
            }
        }
    }
}

/// Come si mescolano le predizioni.
#[derive(Clone, Copy, Debug)]
pub enum Mix {
    /// Senza pesi (8.4.2.3.1).
    Plain,
    /// Pesi (8.4.2.3.2): logWD, w0, w1, o0, o1.
    Weighted { log_wd: i32, w: [i32; 2], o: [i32; 2] },
}

#[allow(clippy::too_many_arguments)]
/// Mette in `dst` la predizione da una lista (`b` vuoto) o da due.
pub fn mix(m: Mix, a: Option<&[u8]>, b: Option<&[u8]>, w: usize, h: usize, dst: &mut [u8], at: usize, stride: usize) {
    #[cfg(all(feature = "pie", target_arch = "riscv32"))]
    if let (Mix::Plain, Some(a), Some(b)) = (m, a, b)
        && crate::blocks::fits(w, &dst[at..], stride)
    {
        return fast::average(a, b, w, h, &mut dst[at..], stride);
    }
    #[cfg(all(feature = "pie", target_arch = "riscv32"))]
    if w % 4 == 0 {
        // Solo coi pesi (la media semplice a parole costa meno): `(x·wa + y·wb + r) >> s` più `o`, tagliato, come sotto.
        let job = match (m, a, b) {
            (Mix::Weighted { log_wd, w: ww, o }, Some(a), Some(b)) => Some((a, b, ww[0], ww[1], 1 << log_wd, log_wd + 1, (o[0] + o[1] + 1) >> 1)),
            (Mix::Weighted { log_wd, w: ww, o }, a, b) => {
                let r = if log_wd >= 1 { 1 << (log_wd - 1) } else { 0 };
                match (a, b) {
                    (Some(a), _) => Some((a, a, ww[0], 0, r, log_wd, o[0])),
                    (_, Some(b)) => Some((b, b, ww[1], 0, r, log_wd, o[1])),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some((a, b, wa, wb, r, s, o)) = job
            && let Some(k) = crate::pie::weights(wa, wb, r, s, o)
        {
            // L'ultima riga legge blocchi da 16 byte fino a 31 byte dopo il suo inizio.
            assert!((h - 1) * 16 + 32 <= a.len().min(b.len()) && w <= 16);
            if crate::blocks::fits(w, &dst[at..], stride) {
                assert!(at + (h - 1) * stride + w <= dst.len());
                for row in 0..h {
                    // SAFETY: le asserzioni tengono le letture dentro `a` e `b` e la riga dentro `dst`, allineata a `w`.
                    unsafe {
                        let (a, b, o) = (a.as_ptr().add(row * 16), b.as_ptr().add(row * 16), dst.as_mut_ptr().add(at + row * stride));
                        if w == 16 { crate::pie::weigh::<16>(a, b, &k, o) } else { crate::pie::weigh::<8>(a, b, &k, o) }
                    }
                }
                return;
            }
            let mut line = crate::pie::Line([0; 16]);
            for row in 0..h {
                // SAFETY: l'asserzione tiene le letture dentro `a` e `b`; per la scheda come in [`fast`].
                unsafe { crate::pie::weigh::<16>(a.as_ptr().add(row * 16), b.as_ptr().add(row * 16), &k, line.0.as_mut_ptr()) };
                let d = &mut dst[at + row * stride..at + row * stride + w];
                for (o, v) in d.chunks_exact_mut(4).zip(line.0.chunks_exact(4)) {
                    put(o, ld(v));
                }
            }
            return;
        }
    }
    let rows = |dst: &mut [u8], f: &mut dyn FnMut(usize, &mut [u8])| {
        for row in 0..h {
            f(row, &mut dst[at + row * stride..at + row * stride + w]);
        }
    };
    match (m, a, b) {
        (Mix::Plain, Some(a), Some(b)) if w % 4 == 0 => rows(dst, &mut |r, d| {
            for ((d, x), y) in d.chunks_exact_mut(4).zip(a[r * 16..r * 16 + w].chunks_exact(4)).zip(b[r * 16..r * 16 + w].chunks_exact(4)) {
                put(d, avg4(ld(x), ld(y)));
            }
        }),
        (Mix::Plain, Some(a), Some(b)) => rows(dst, &mut |r, d| {
            for ((d, &x), &y) in d.iter_mut().zip(&a[r * 16..r * 16 + w]).zip(&b[r * 16..r * 16 + w]) {
                *d = ((x as u16 + y as u16 + 1) >> 1) as u8;
            }
        }),
        (Mix::Plain, Some(p), None) | (Mix::Plain, None, Some(p)) if w % 4 == 0 => rows(dst, &mut |r, d| copy_row(d, &p[r * 16..r * 16 + w])),
        (Mix::Plain, Some(p), None) | (Mix::Plain, None, Some(p)) => rows(dst, &mut |r, d| d.copy_from_slice(&p[r * 16..r * 16 + w])),
        (Mix::Weighted { log_wd, w: ww, o }, Some(a), Some(b)) => {
            let (round, off) = (1 << log_wd, (o[0] + o[1] + 1) >> 1);
            rows(dst, &mut |r, d| {
                for ((d, &x), &y) in d.iter_mut().zip(&a[r * 16..r * 16 + w]).zip(&b[r * 16..r * 16 + w]) {
                    *d = clip(((x as i32 * ww[0] + y as i32 * ww[1] + round) >> (log_wd + 1)) + off);
                }
            })
        }
        (Mix::Weighted { log_wd, w: ww, o }, a, b) => {
            let (p, wt, off) = match (a, b) {
                (Some(a), _) => (a, ww[0], o[0]),
                (_, Some(b)) => (b, ww[1], o[1]),
                _ => return,
            };
            let round = if log_wd >= 1 { 1 << (log_wd - 1) } else { 0 };
            rows(dst, &mut |r, d| {
                for (d, &x) in d.iter_mut().zip(&p[r * 16..r * 16 + w]) {
                    *d = clip(((x as i32 * wt + round) >> log_wd) + off);
                }
            })
        }
        _ => {}
    }
}
