//! Con che cosa si riempie una forma: un colore, una sfumatura, una piastrella che si ripete.

use alloc::vec::Vec;
use hayro_interpret::encode::EncodedShadingPattern;
use kurbo::Rect;
use rusty_pen::{
    Area, Move,
    ink::{CLEAR, Flat, Glass, dim, glass, scatter},
};

pub enum Ink {
    Flat(Flat),
    Shade(Shade),
    Tile(Tile),
}

/// Una sfumatura, calcolata a strisce: ogni pixel, mentre si calcola, costa 16 byte.
pub struct Shade {
    code: EncodedShadingPattern,
    area: Area,
    /// La striscia pronta: da che riga, quante righe al massimo, e i colori.
    from: i32,
    rows: i32,
    colors: Vec<Glass>,
}

/// Mezzo mega di conti per volta.
const STRIP: i32 = 32_768;

impl Shade {
    pub fn new(code: EncodedShadingPattern, area: Area) -> Self {
        let rows = (STRIP / area.width().max(1) as i32).max(1);
        Self { code, area, from: 0, rows, colors: Vec::new() }
    }

    fn prepare(&mut self, y: i32) {
        let end = (y + self.rows).min(self.area.y1).max(y + 1);
        let strip = Rect::new(self.area.x0.into(), y.into(), self.area.x1.into(), end.into());
        self.colors.clear();
        let (colors, left, wide) = (&mut self.colors, self.area.x0, self.area.width());
        self.code.sample_texture(strip, 1.0, |c| {
            let [r, g, b, a] = c.map(|v| (v * 255.0 + 0.5) as u8);
            let (i, j) = ((colors.len() % wide) as i32, (colors.len() / wide) as i32);
            colors.push(scatter(glass([r, g, b], a), left + i, y + j));
        });
        self.from = y;
    }
}

/// Una piastrella che si ripete.
pub struct Tile {
    pub dots: Vec<Glass>,
    pub width: i32,
    pub height: i32,
    pub repeat: (bool, bool),
    /// Da pixel a punti della piastrella.
    pub back: Move,
    pub alpha: u8,
}

impl Ink {
    /// I colori di `n` pixel da `x` in poi sulla riga `y`. Le righe si chiedono dall'alto in basso.
    pub fn colors(&mut self, y: i32, x: i32, n: i32, to: &mut Vec<Glass>) {
        to.clear();
        match self {
            Self::Flat(f) => to.resize(n as usize, glass(f.rgb, f.alpha)),
            Self::Shade(s) => {
                let wide = s.area.width();
                if s.colors.is_empty() || y < s.from || (y - s.from) as usize * wide >= s.colors.len() {
                    s.prepare(y);
                }
                let at = (y - s.from) as usize * wide + (x - s.area.x0) as usize;
                to.extend((at..at + n as usize).map(|i| s.colors.get(i).copied().unwrap_or(CLEAR)));
            }
            Self::Tile(t) => {
                let [a, b, ..] = t.back.parts();
                let [u, v] = t.back.at([x as f32 + 0.5, y as f32 + 0.5]);
                let place = |v: f32, size: i32, repeat: bool| {
                    let v = rusty_math::floorf(v) as i32;
                    if repeat { v.rem_euclid(size) } else { v.clamp(0, size - 1) }
                };
                to.extend((0..n).map(|k| {
                    let (u, v) = (u + a * k as f32, v + b * k as f32);
                    let (i, j) = (place(u, t.width, t.repeat.0), place(v, t.height, t.repeat.1));
                    dim(t.dots[(j * t.width + i) as usize], t.alpha)
                }));
            }
        }
    }
}

/// Una piastrella lungo un lato.
pub struct Axis {
    pub start: f64,
    pub scale: f32,
    pub size: i32,
    pub step: f64,
    /// Quali copie del disegno cadono nella piastrella: può essere più largo del passo.
    pub copies: (i32, i32),
    pub repeat: bool,
}

impl Axis {
    /// `cell` è il disegno, `step` ogni quanto si ripete, `view` ciò che se ne vede.
    pub fn new(scale: f32, cell: (f64, f64), step: f32, view: (f64, f64)) -> Self {
        let step = step.abs();
        let seen = (view.1 - view.0).max(0.0) as f32;
        // Un passo è fatto di pixel interi.
        let scale = rusty_math::roundf(step * scale).max(1.0) / step;
        let long = (cell.1 - cell.0) as f32;
        if seen >= step {
            let first = rusty_math::floorf(-long / step) as i32 + 1;
            Self { start: cell.0, scale, size: rusty_math::roundf(step * scale).max(1.0) as i32, step: step.into(), copies: (first, 0), repeat: true }
        } else {
            // Se ne vede una sola, o un pezzo: si disegna quello.
            let start = cell.0 + f64::from(rusty_math::floorf((view.0 - cell.0) as f32 * scale) / scale);
            let size = rusty_math::ceilf((view.1 - start) as f32 * scale).max(1.0) as i32;
            let copies = (rusty_math::ceilf((view.0 - cell.1) as f32 / step) as i32, rusty_math::floorf((view.1 - cell.0) as f32 / step) as i32);
            Self { start, scale, size, step: step.into(), copies, repeat: false }
        }
    }

    pub fn count(&self) -> i64 {
        (i64::from(self.copies.1) - i64::from(self.copies.0) + 1).max(0)
    }
}
