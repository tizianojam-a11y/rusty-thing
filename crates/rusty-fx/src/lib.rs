//! Effetti per i giochi, tutti a fasce come il resto dello schermo.
//!
//! - [`color`]: fondere due colori RGB565 senza scomporli tre volte, e sommare la luce.
//! - [`Mask`]: una forma in trasparenze da 0 a 32, di solito una scritta, da colorare, sfumare e far brillare.
//! - [`Sparks`]: scintille che volano, cadono e si spengono.
//! - [`Dirty`]: quali fasce di ognuno dei tre framebuffer vanno rifatte, così a schermo fermo non si disegna niente.
//! - [`Picture`]: un'immagine intera in RGB565, con la sua trasparenza se serve.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod color;
mod dirty;
pub mod exit;
/// I conti in virgola veloci: stanno in `rusty-math`, per tutte le app.
pub use rusty_math as math;
mod mask;
mod spark;

pub use dirty::Dirty;
pub use exit::Exit;
pub use mask::{Mask, Writer};
pub use spark::{Spark, Sparks};

use alloc::{vec, vec::Vec};

/// Un'immagine in RGB565, con la trasparenza da 0 a 32 per ogni punto (vuota se è tutta piena).
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u16>,
    pub alpha: Vec<u8>,
}

impl Picture {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, px: vec![0; w * h], alpha: vec![0; w * h] }
    }

    /// La mette con l'angolo in (`x`, `y`), nelle righe `rows` che cominciano dalla riga `y0` dello schermo.
    pub fn paint(&self, rows: &mut [u16], width: usize, y0: usize, x: i32, y: i32) {
        let Some((top, bottom, left, right)) = clip(rows.len() / width, width, y0, x, y, self.w, self.h) else { return };
        for sy in top..bottom {
            let line = &mut rows[(sy - y0 as i32) as usize * width..][..width];
            let from = (sy - y) as usize * self.w;
            for sx in left..right {
                let i = from + (sx - x) as usize;
                let a = if self.alpha.is_empty() { 32 } else { self.alpha[i] as u32 };
                match a {
                    0 => {}
                    32 => line[sx as usize] = self.px[i],
                    _ => line[sx as usize] = color::mix(line[sx as usize], self.px[i], a),
                }
            }
        }
    }

    /// Come [`Picture::paint`], ma la luce si somma a ciò che c'è sotto, scalata di `gain` trentaduesimi.
    pub fn glow(&self, rows: &mut [u16], width: usize, y0: usize, x: i32, y: i32, gain: u32) {
        let Some((top, bottom, left, right)) = clip(rows.len() / width, width, y0, x, y, self.w, self.h) else { return };
        for sy in top..bottom {
            let line = &mut rows[(sy - y0 as i32) as usize * width..][..width];
            let from = (sy - y) as usize * self.w;
            for sx in left..right {
                let i = from + (sx - x) as usize;
                let a = if self.alpha.is_empty() { 32 } else { self.alpha[i] as u32 } * gain / 32;
                if a > 0 {
                    line[sx as usize] = color::add(line[sx as usize], color::scale(self.px[i], a));
                }
            }
        }
    }
}

/// Le righe e le colonne dello schermo in cui un riquadro tocca la fascia: `None` se non la tocca.
#[inline]
pub fn clip(height: usize, width: usize, y0: usize, x: i32, y: i32, w: usize, h: usize) -> Option<(i32, i32, i32, i32)> {
    let (top, bottom) = (y.max(y0 as i32), (y + h as i32).min((y0 + height) as i32));
    let (left, right) = (x.max(0), (x + w as i32).min(width as i32));
    (top < bottom && left < right).then_some((top, bottom, left, right))
}

/// La soglia di Bayer 8 × 8, da 0 a 63: mescola due tinte vicine senza che si veda il gradino.
#[inline]
pub fn bayer(x: usize, y: usize) -> u32 {
    let (mut v, q) = (0, x ^ y);
    for bit in 0..3 {
        v |= (q >> bit & 1) << (5 - 2 * bit) | (y >> bit & 1) << (4 - 2 * bit);
    }
    v as u32
}

/// Un colore in virgola (0..255 per canale) portato in RGB565, con la retinatura: i passaggi lenti non fanno gradini.
#[inline]
pub fn dithered(r: f32, g: f32, b: f32, x: usize, y: usize) -> u16 {
    let t = (bayer(x, y) as f32 + 0.5) / 64.0;
    let q = |v: f32, steps: f32| ((v.clamp(0.0, 255.0) / 255.0 * steps + t) as u32).min(steps as u32);
    (q(r, 31.0) << 11 | q(g, 63.0) << 5 | q(b, 31.0)) as u16
}

/// Un numero a caso che non cambia: lo stesso punto dà sempre lo stesso.
#[inline]
pub fn hash(x: u32, y: u32) -> u32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^ h >> 13
}

/// Numeri a caso per il gioco: veloci, e la stessa partita dallo stesso seme.
#[derive(Clone)]
pub struct Dice(pub u32);

impl Dice {
    pub fn next(&mut self) -> u32 {
        // xorshift32
        let mut x = self.0.max(1);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Da 0 a `n` escluso.
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next() as u64 * n as u64) >> 32) as u32
    }
    /// Da `a` a `b`.
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_retinatura_non_esce_dai_limiti() {
        assert_eq!(dithered(255.0, 255.0, 255.0, 7, 7), 0xFFFF);
        assert_eq!(dithered(0.0, 0.0, 0.0, 0, 0), 0);
        let mid: u32 = (0..64).map(|i| dithered(128.0, 0.0, 0.0, i % 8, i / 8) as u32 >> 11).sum();
        assert!((15 * 64..=16 * 64).contains(&mid), "{mid}");
    }

    #[test]
    fn i_dadi_restano_nei_limiti() {
        let mut d = Dice(7);
        for _ in 0..1000 {
            assert!(d.below(7) < 7);
            let r = d.range(-2.0, 3.0);
            assert!((-2.0..=3.0).contains(&r));
        }
    }
}
