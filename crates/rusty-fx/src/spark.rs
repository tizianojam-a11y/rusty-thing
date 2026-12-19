//! Scintille: punti di luce che volano, cadono e si spengono. La luce si somma a ciò che c'è sotto.

use crate::{Mask, color};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug)]
pub struct Spark {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    /// Passi che le restano, e quanti ne aveva.
    pub left: u16,
    pub life: u16,
    pub color: u16,
    /// Raggio del punto, da 0 a 3.
    pub size: u8,
}

/// Le scintille di una scena, con un massimo: oltre, le nuove prendono il posto delle più vecchie.
pub struct Sparks {
    pub all: Vec<Spark>,
    most: usize,
    dots: [Mask; 4],
}

impl Sparks {
    pub fn new(most: usize) -> Self {
        let dot = |r: f32| {
            let side = (2.0 * r + 3.0) as usize;
            let c = side as f32 / 2.0;
            Mask::shape(side, side, |x, y| {
                let d = crate::math::sqrtf((x - c) * (x - c) + (y - c) * (y - c));
                // Un nocciolo pieno e un alone che sfuma.
                (1.0 - (d - r * 0.35) / (r + 1.0)).clamp(0.0, 1.0)
            })
        };
        Self { all: Vec::with_capacity(most), most, dots: [dot(0.6), dot(1.4), dot(2.4), dot(3.6)] }
    }

    pub fn add(&mut self, s: Spark) {
        if self.all.len() >= self.most {
            // La più vecchia è quella con meno passi davanti.
            if let Some((i, _)) = self.all.iter().enumerate().min_by_key(|(_, s)| s.left) {
                self.all.swap_remove(i);
            }
        }
        self.all.push(s);
    }

    /// Un passo: si muovono, la gravità le tira giù, l'aria le frena.
    pub fn step(&mut self, gravity: f32, drag: f32) {
        self.all.retain_mut(|s| {
            s.x += s.vx;
            s.y += s.vy;
            s.vy += gravity;
            s.vx *= drag;
            s.vy *= drag;
            s.left = s.left.saturating_sub(1);
            s.left > 0
        });
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Le righe dello schermo che toccano, da..a: per sapere quali fasce rifare.
    pub fn rows(&self) -> Option<(i32, i32)> {
        let mut out: Option<(i32, i32)> = None;
        for s in &self.all {
            let (a, b) = (s.y as i32 - 6, s.y as i32 + 7);
            out = Some(out.map_or((a, b), |(lo, hi)| (lo.min(a), hi.max(b))));
        }
        out
    }

    /// Le dipinge nella fascia, spostate di `shift`.
    pub fn paint(&self, rows: &mut [u16], width: usize, y0: usize, shift: (i32, i32)) {
        let (top, bottom) = (y0 as f32 - 8.0, (y0 + rows.len() / width) as f32 + 8.0);
        for s in self.all.iter().filter(|s| s.y > top && s.y < bottom) {
            let dot = &self.dots[s.size.min(3) as usize];
            // Si spengono nell'ultimo terzo della vita.
            let fade = (s.left as u32 * 3 * 32 / s.life.max(1) as u32).min(32);
            let c = color::scale(s.color, fade);
            let half = dot.w as i32 / 2;
            dot.glow(rows, width, y0, s.x as i32 - half + shift.0, s.y as i32 - half + shift.1, 32, |_| c);
        }
    }
}
