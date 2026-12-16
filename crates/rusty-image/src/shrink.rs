//! Dalle righe dell'immagine grande a quella piccola: ogni pixel è la media di tutta l'area che copre.
//!
//! Solo interi: un pixel in ingresso vale `fuori` unità e uno in uscita ne raccoglie `dentro`, così i bordi si dividono esatti.

use crate::{Picture, Want};
use alloc::{vec, vec::Vec};

pub struct Shrink {
    from: (u32, u32),
    to: (u32, u32),
    /// La riga stretta, 8 bit più 4 di decimali.
    line: Vec<u16>,
    /// Le righe strette sommate finora.
    sum: Vec<u32>,
    /// Unità raccolte in altezza, sulle `from.1` che servono.
    have: u32,
    taken: u32,
    pixels: Vec<u16>,
}

/// La misura che sta in `room` senza cambiare proporzioni né ingrandire.
pub fn fit((w, h): (u32, u32), room: (u32, u32)) -> (u32, u32) {
    if w <= room.0 && h <= room.1 {
        return (w, h);
    }
    let (a, b) = (w as u64 * room.1 as u64, h as u64 * room.0 as u64);
    if a > b { (room.0, ((b + w as u64 / 2) / w as u64).max(1) as u32) } else { (((a + h as u64 / 2) / h as u64).max(1) as u32, room.1) }
}

/// La metà alta del prodotto: moltiplicare per una frazione, in una istruzione.
#[inline(always)]
fn high(a: u32, b: u32) -> u32 {
    ((a as u64 * b as u64) >> 32) as u32
}

/// Il disegno che nasconde i gradini dei 5 e 6 bit.
const DITHER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

impl Shrink {
    /// `from`: quanto è grande ciò che arriva; `to`: ciò che deve uscire, mai più grande.
    pub fn new(from: (u32, u32), to: (u32, u32)) -> Self {
        let to = (to.0.min(from.0), to.1.min(from.1));
        let n = to.0 as usize * 3;
        Self { from, to, line: vec![0; n], sum: vec![0; n], have: 0, taken: 0, pixels: Vec::with_capacity((to.0 * to.1) as usize) }
    }

    /// Una riga, in RGB. Quelle oltre l'ultima non contano.
    pub fn push(&mut self, rgb: &[u8]) {
        if self.taken == self.from.1 {
            return;
        }
        self.taken += 1;
        self.narrow(rgb);
        let mut left = self.to.1;
        while left > 0 {
            let n = left.min(self.from.1 - self.have);
            for (sum, &v) in self.sum.iter_mut().zip(&self.line) {
                *sum += v as u32 * n;
            }
            (self.have, left) = (self.have + n, left - n);
            if self.have == self.from.1 {
                self.emit();
            }
        }
    }

    fn narrow(&mut self, rgb: &[u8]) {
        let (w, n) = (self.from.0, self.to.0);
        let (pixels, _) = rgb.as_chunks::<3>();
        if w == n {
            self.line.iter_mut().zip(rgb).for_each(|(to, &v)| *to = (v as u16) << 4);
            return;
        }
        // 16 / w, in virgola fissa: la somma arriva al massimo a 255 · w.
        let scale = ((16u64 << 32) / w as u64) as u32;
        let (mut acc, mut left) = ([0u32; 3], w);
        let mut out = self.line.as_chunks_mut::<3>().0.iter_mut();
        for p in pixels.iter().take(w as usize) {
            if n < left {
                left -= n;
                (0..3).for_each(|c| acc[c] += p[c] as u32 * n);
                continue;
            }
            // Questo finisce un pixel piccolo, e ciò che ne avanza comincia il prossimo.
            (0..3).for_each(|c| acc[c] += p[c] as u32 * left);
            if let Some(to) = out.next() {
                (0..3).for_each(|c| to[c] = high(acc[c] + w / 32, scale) as u16);
            }
            let rest = n - left;
            acc = p.map(|v| v as u32 * rest);
            left = w - rest;
        }
    }

    fn emit(&mut self) {
        let y = self.pixels.len() / self.to.0.max(1) as usize;
        // Da 12 bit (255 vale 4080) ai livelli che ha lo schermo, in sedicesimi: il disegno decide se salire. Per eccesso di
        // un niente, così il bianco resta bianco.
        let scale = [31u64, 63, 31].map(|most| ((most << 32) / (255 * self.from.1 as u64)) as u32 + 1);
        for (x, sum) in self.sum.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let d = DITHER[y % 4][x % 4] as u32;
            let [r, g, b] = [0, 1, 2].map(|c| (high(sum[c], scale[c]) + d) >> 4);
            self.pixels.push((r << 11 | g << 5 | b) as u16);
            *sum = [0; 3];
        }
        self.have = 0;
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
