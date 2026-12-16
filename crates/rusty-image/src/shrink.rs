//! Dalle righe dell'immagine grande a quella piccola: ogni pixel è la media di tutta l'area che copre.
//!
//! Rosso e blu viaggiano insieme in un numero da 32 bit, il verde accanto: una moltiplicazione ne pesa due. I pesi di ogni
//! pixel in uscita fanno sempre 256 esatti, quindi il bianco resta bianco.

use crate::{Picture, Want};
use alloc::{vec, vec::Vec};

/// Un punto: rosso e blu a 8 bit nelle due metà del primo numero, il verde nel secondo.
pub type Dot = [u32; 2];

pub const fn dot([r, g, b]: [u8; 3]) -> Dot {
    [(r as u32) << 16 | b as u32, g as u32]
}

pub struct Shrink {
    from: (u32, u32),
    to: (u32, u32),
    /// Per ogni punto in ingresso: quanto pesa in quello in uscita (9 bit), quanto nel prossimo (9 bit), e in cima se lo
    /// finisce. Vuoto se la larghezza resta quella.
    weights: Vec<u32>,
    /// La riga stretta.
    line: Vec<Dot>,
    /// Le righe strette sommate finora, per 256.
    sum: Vec<Dot>,
    taken: u32,
    pixels: Vec<u16>,
}

/// Quanto pesa il punto `k` di `from` nel suo punto in uscita e nel prossimo, e se lo finisce.
fn weigh(k: u32, from: u32, to: u32) -> (u32, u32, bool) {
    let out = k * to / from;
    // Quanta parte, in 256esimi, è coperta fino a un certo bordo.
    let covered = |edge: u32| (edge * 256 + from / 2) / from;
    let (begin, end) = (k * to - out * from, (k + 1) * to - out * from);
    if end < from { (covered(end) - covered(begin), 0, false) } else { (256 - covered(begin), covered(end - from), true) }
}

/// La misura che sta in `room` senza cambiare proporzioni né ingrandire.
pub fn fit((w, h): (u32, u32), room: (u32, u32)) -> (u32, u32) {
    if w <= room.0 && h <= room.1 {
        return (w, h);
    }
    let (a, b) = (w as u64 * room.1 as u64, h as u64 * room.0 as u64);
    if a > b { (room.0, ((b + w as u64 / 2) / w as u64).max(1) as u32) } else { (((a + h as u64 / 2) / h as u64).max(1) as u32, room.1) }
}

const ENDS: u32 = 1 << 31;

/// Il disegno che nasconde i gradini dei 5 e 6 bit.
const DITHER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

impl Shrink {
    /// `from`: quanto è grande ciò che arriva; `to`: ciò che deve uscire, mai più grande.
    pub fn new(from: (u32, u32), to: (u32, u32)) -> Self {
        let to = (to.0.min(from.0), to.1.min(from.1));
        let weights = |k| {
            let (a, b, ends) = weigh(k, from.0, to.0);
            a | b << 9 | if ends { ENDS } else { 0 }
        };
        let n = to.0 as usize;
        Self {
            from,
            to,
            weights: if from.0 == to.0 { Vec::new() } else { (0..from.0).map(weights).collect() },
            line: vec![[0; 2]; n],
            sum: vec![[0; 2]; n],
            taken: 0,
            pixels: Vec::with_capacity((to.0 * to.1) as usize),
        }
    }

    /// Una riga, in RGB. Quelle oltre l'ultima non contano.
    pub fn push(&mut self, rgb: &[u8]) {
        self.push_dots(rgb.as_chunks::<3>().0.iter().map(|p| dot(*p)));
    }

    /// Come [`Shrink::push`].
    #[inline(always)]
    pub fn push_dots(&mut self, dots: impl Iterator<Item = Dot>) {
        if self.taken == self.from.1 {
            return;
        }
        if self.weights.is_empty() {
            self.line.iter_mut().zip(dots).for_each(|(to, d)| *to = d);
        } else {
            let mut sum = [0u32; 2];
            let mut out = self.line.iter_mut();
            for (&w, d) in self.weights.iter().zip(dots) {
                let a = w & 511;
                sum = [sum[0].wrapping_add(d[0] * a), sum[1] + d[1] * a];
                if w & ENDS != 0 {
                    if let Some(to) = out.next() {
                        *to = [(sum[0] + 0x0080_0080) >> 8 & 0x00FF_00FF, (sum[1] + 0x80) >> 8];
                    }
                    let b = w >> 9 & 511;
                    sum = [d[0] * b, d[1] * b];
                }
            }
        }
        let (a, b, ends) = weigh(self.taken, self.from.1, self.to.1);
        self.taken += 1;
        if a == 256 {
            self.sum.iter_mut().zip(&self.line).for_each(|(sum, d)| *sum = [d[0] << 8, d[1] << 8]);
        } else {
            self.sum.iter_mut().zip(&self.line).for_each(|(sum, d)| *sum = [sum[0] + d[0] * a, sum[1] + d[1] * a]);
        }
        if ends {
            self.emit();
            self.sum.iter_mut().zip(&self.line).for_each(|(sum, d)| *sum = [d[0] * b, d[1] * b]);
        }
    }

    fn emit(&mut self) {
        let row = &DITHER[self.pixels.len() / self.to.0.max(1) as usize % 4];
        // Da 16 bit (il bianco vale 65280) ai livelli che ha lo schermo, in sedicesimi: il disegno decide se salire. Per
        // eccesso di un niente, così il bianco resta bianco.
        const FIVE: u32 = (31 * 16 << 16) / 65280 + 1;
        const SIX: u32 = (63 * 16 << 16) / 65280 + 1;
        self.pixels.extend(self.sum.iter().enumerate().map(|(x, [rb, g])| {
            let d = row[x % 4] as u32;
            let level = |v: u32, scale: u32| ((v * scale >> 16) + d) >> 4;
            (level(rb >> 16, FIVE) << 11 | level(*g, SIX) << 5 | level(rb & 0xFFFF, FIVE)) as u16
        }));
    }

    /// L'immagine è già questa.
    pub fn put(&mut self, pixels: Vec<u16>) {
        self.pixels = pixels;
    }

    /// Quante righe sono arrivate.
    pub fn taken(&self) -> u32 {
        self.taken
    }

    /// L'immagine, raddrizzata come dice `turn` (i valori di EXIF, da 1 a 8). Ciò che non è arrivato è nero.
    pub fn finish(&mut self, turn: u8, full: (u32, u32)) -> Picture {
        let (w, h) = (self.to.0 as usize, self.to.1 as usize);
        self.pixels.resize(w * h, 0);
        let px = core::mem::take(&mut self.pixels);
        let side = turn >= 5;
        let (width, height) = if side { (h, w) } else { (w, h) };
        let at = |x: usize, y: usize| match turn {
            2 => (w - 1 - x, y),
            3 => (w - 1 - x, h - 1 - y),
            4 => (x, h - 1 - y),
            5 => (y, x),
            6 => (y, h - 1 - x),
            7 => (w - 1 - y, h - 1 - x),
            8 => (w - 1 - y, x),
            _ => (x, y),
        };
        let pixels = if turn <= 1 {
            px
        } else {
            (0..width * height)
                .map(|i| {
                    let (x, y) = at(i % width, i / width);
                    px[y * w + x]
                })
                .collect()
        };
        Picture { width, height, pixels, full: if side { (full.1, full.0) } else { full } }
    }
}

/// Lo spazio per un'immagine che va girata come dice `turn`.
pub fn room(want: &Want, turn: u8) -> (u32, u32) {
    if turn >= 5 { (want.height, want.width) } else { (want.width, want.height) }
}
