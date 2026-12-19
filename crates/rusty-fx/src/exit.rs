//! Il tasto per uscire dai giochi: uguale in tutti, stessa misura e stesso posto, così la mano lo trova senza cercarlo.
//!
//! Una pillola di vetro scuro con un bordo che sfuma dall'arancio all'oro, un alone morbido attorno, a sinistra un tondo
//! con la porta e la freccia, e la scritta. Si disegna una volta all'apertura; a ogni quadro è solo una copia.

use crate::{Mask, Picture, Writer, color, dithered};
use crate::math::sqrtf;

/// Il tasto, alone compreso, nello schermo da 1024 × 600: in basso al centro, sopra il bordo.
pub const AREA: Area = Area { x: 512 - 128, y: 456, w: 256, h: 96 };
/// Margine dell'alone attorno alla pillola.
const PAD: i32 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    /// Il dito lo prende anche un po' fuori dalla pillola: tutto il rettangolo con l'alone.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Distanza con segno dal bordo di un rettangolo dagli spigoli tondi: negativa dentro.
fn rounded(x: f32, y: f32, (cx, cy, hw, hh): (f32, f32, f32, f32), corner: f32) -> f32 {
    let (qx, qy) = ((x - cx).abs() - (hw - corner), (y - cy).abs() - (hh - corner));
    sqrtf(qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)) + qx.max(qy).min(0.0) - corner
}

pub struct Exit {
    picture: Picture,
}

impl Exit {
    /// Il tasto con questa scritta, di solito "Esci" o "Exit".
    pub fn new(label: &str, writer: &mut Writer) -> Self {
        let (w, h) = (AREA.w as usize, AREA.h as usize);
        let mut p = Picture::new(w, h);
        let pill = (w as f32 / 2.0, h as f32 / 2.0, w as f32 / 2.0 - PAD as f32, h as f32 / 2.0 - PAD as f32);
        let corner = pill.3;
        // L'icona: un tondo a sinistra dentro la pillola.
        let (ix, iy, ir) = (PAD as f32 + corner, h as f32 / 2.0, corner - 7.0);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = rounded(fx, fy, pill, corner);
                let i = y * w + x;
                let along = (fx - PAD as f32) / (w as f32 - 2.0 * PAD as f32);
                // Il bordo: arancio a sinistra, oro a destra.
                let rim = (255.0, 120.0 + 90.0 * along, 40.0 + 30.0 * along);
                if d > 0.0 {
                    // Fuori: l'alone, che si spegne in `PAD` punti.
                    let a = (1.0 - d / PAD as f32).clamp(0.0, 1.0);
                    p.px[i] = dithered(rim.0, rim.1, rim.2, x, y);
                    p.alpha[i] = (a * a * 13.0) as u8;
                    continue;
                }
                let top = 1.0 - (fy - PAD as f32) / (h as f32 - 2.0 * PAD as f32);
                // Vetro scuro, più chiaro in alto, con un riflesso nella metà di sopra.
                let mut c = (22.0 + 26.0 * top, 24.0 + 24.0 * top, 34.0 + 30.0 * top);
                if fy < h as f32 / 2.0 && d < -3.0 {
                    let shine = 0.10 * (1.0 - (fy - PAD as f32) / (h as f32 / 2.0 - PAD as f32)).clamp(0.0, 1.0);
                    c = (c.0 + (255.0 - c.0) * shine, c.1 + (255.0 - c.1) * shine, c.2 + (255.0 - c.2) * shine);
                }
                // Il bordo, 2 punti, più acceso in alto.
                let edge = (1.0 - (d + 1.5).abs() / 1.5).clamp(0.0, 1.0) * (0.75 + 0.25 * top);
                c = (c.0 + (rim.0 - c.0) * edge, c.1 + (rim.1 - c.1) * edge, c.2 + (rim.2 - c.2) * edge);
                // Il tondo dell'icona: pieno del colore del bordo.
                let id = sqrtf((fx - ix) * (fx - ix) + (fy - iy) * (fy - iy)) - ir;
                let disc = (0.5 - id).clamp(0.0, 1.0);
                let warm = (255.0, 140.0 + 40.0 * top, 50.0 + 20.0 * top);
                c = (c.0 + (warm.0 - c.0) * disc, c.1 + (warm.1 - c.1) * disc, c.2 + (warm.2 - c.2) * disc);
                p.px[i] = dithered(c.0, c.1, c.2, x, y);
                p.alpha[i] = ((0.5 - d).clamp(0.0, 1.0) * 32.0) as u8;
            }
        }
        // Nel tondo, scuri: la porta aperta e la freccia che esce a sinistra.
        let ink = color::rgb(40, 22, 12);
        let icon = Mask::shape(2 * ir as usize, 2 * ir as usize, |x, y| {
            let (u, v) = (x / ir - 1.0, y / ir - 1.0);
            // Lo stipite: un rettangolo vuoto a destra.
            let frame = {
                let (qx, qy) = ((u - 0.22).abs() - 0.30, v.abs() - 0.52);
                let outside = sqrtf(qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)) + qx.max(qy).min(0.0);
                0.09 - outside.abs()
            };
            // La freccia che esce a sinistra: un'asta, e la punta a triangolo.
            let shaft = 0.075 - v.abs().max((u + 0.12).abs() - 0.36);
            let head = ((u + 0.64) * 0.78 - v.abs()).min(-0.26 - u);
            frame.max(shaft).max(head) * ir + 0.5
        });
        icon.paint(&mut p.px, w, 0, (ix - ir) as i32, (iy - ir) as i32, |_| ink);
        let text = writer.text(26, true, 1, label);
        let room = (ix + ir + 6.0) as i32..(w as i32 - PAD - 10);
        let tx = room.start + (room.end - room.start - text.w as i32) / 2;
        let ty = (h as i32 - text.h as i32) / 2;
        // Un'ombra sotto, poi il bianco caldo.
        text.paint(&mut p.px, w, 0, tx + 1, ty + 2, |_| color::rgb(8, 8, 12));
        text.paint(&mut p.px, w, 0, tx, ty, |_| color::rgb(255, 244, 228));
        Self { picture: p }
    }

    /// Lo disegna nella fascia che comincia alla riga `y0`.
    pub fn paint(&self, rows: &mut [u16], width: usize, y0: usize) {
        self.picture.paint(rows, width, y0, AREA.x, AREA.y);
    }

    /// Il tasto occupa queste righe: per chi ridisegna solo le fasce che cambiano.
    pub fn rows(&self) -> core::ops::Range<i32> {
        AREA.y..AREA.y + AREA.h
    }
}
