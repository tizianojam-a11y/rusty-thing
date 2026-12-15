//! I due marker: attorno al corpo nel fuoco la pelle nera dello schermo è strappata, e sotto si vede il
//! chip, in verde.
//!
//! Le immagini le disegna `tools/teargen.py`. Il chip è una piastrella che si ripete: scorre a una
//! profondità diversa dalla pelle, e sulle piste passa corrente. Non si muove mai da solo: la corrente
//! avanza solo con la propria orbita, così uno schermo fermo non costa niente.

use crate::{Circle, Painter, Rect, orbit::Side, theme::mix};

/// Uno strappo per lato, prima il sinistro. Le righe non hanno i bordi vuoti.
static TEARS: &[u8] = include_bytes!("../assets/tear.bin");
static CIRCUIT: &[u8; TILE_W * TILE_H] = include_bytes!("../assets/circuit.bin");

/// Lato del riquadro di uno strappo, in pixel.
const SIDE: usize = 288;
/// Fin dove arriva il suo bordo, dal centro, senza le crepe.
pub const REACH: i32 = 106;
const TILE_W: usize = 256;
const TILE_H: usize = 256;
/// Il primo numero delle piste nella piastrella, e quanti sono.
const WIRE: usize = 64;
const WIRES: usize = 192;
/// Livelli di luce dentro il buco, e il loro primo numero nello strappo.
const SHADES: usize = 4;
const HOLE: u8 = 9;

/// La riga `y` dello strappo di un lato: quanti byte vuoti ha a sinistra, e gli altri.
fn line(side: Side, y: usize) -> (usize, &'static [u8]) {
    let head = &TEARS[4 * (side as usize * SIDE + y)..][..4];
    let at = 8 * SIDE + u16::from_le_bytes([head[0], head[1]]) as usize;
    (head[2] as usize, &TEARS[at..at + head[3] as usize])
}

const fn rgb(hex: u32) -> u16 {
    ((hex >> 8 & 0xF800) | (hex >> 5 & 0x07E0) | (hex >> 3 & 0x001F)) as u16
}

const DEEP: u16 = rgb(0x041000);
/// Il verde delle carrozzerie.
pub const GREEN: u16 = rgb(0x6CCB12);
const HOT: u16 = rgb(0xE6FFA0);

/// Luce sulla pelle, poi le fibre del bordo.
const SKIN: [u16; HOLE as usize] =
    [0, rgb(0x102008), rgb(0x183008), rgb(0x204808), rgb(0x383430), rgb(0x585048), rgb(0x887C70), rgb(0xC0B4A0), rgb(0xFBEBD3)];

/// Lo strappo di un lato.
pub struct Tear {
    side: Side,
    /// Il colore di ogni numero della piastrella, per ogni livello di luce.
    colors: [[u16; 256]; SHADES],
    current: i32,
    shift: (usize, usize),
}

impl Tear {
    pub const fn new(side: Side) -> Self {
        Self { side, colors: [[0; 256]; SHADES], current: -1, shift: (0, 0) }
    }

    /// `travel` è la strada fatta dalla sua orbita, in 65536esimi di corpo: da qui tutto il resto. `pulse`, tra
    /// 0 e 256, fa passare un impulso sulle piste a chip fermo: ai due capi i colori sono gli stessi.
    pub fn follow(&mut self, travel: i32, pulse: i32) {
        // I due lati guardano parti diverse della piastrella.
        let aside = self.side as usize * TILE_W / 2;
        self.shift = (aside, (((travel >> 8) * 72) >> 8).rem_euclid(TILE_H as i32) as usize);
        let current = ((travel >> 9) + pulse * (WIRES as i32 / 3) / 256).rem_euclid(WIRES as i32);
        if current == self.current {
            return;
        }
        self.current = current;
        for (shade, colors) in self.colors.iter_mut().enumerate() {
            // Da un terzo della luce a tre quarti: il tono resta scuro, spicca il chip nel mezzo.
            let lit = 5 + 2 * shade as u16;
            for (i, c) in colors.iter_mut().enumerate() {
                let full = if i < WIRE {
                    if i < 48 { mix(DEEP, GREEN, i as u16 * 15 / 48) } else { mix(GREEN, HOT, i as u16 - 48) }
                } else {
                    // Tre impulsi su ogni giro, ognuno con la sua coda.
                    let behind = (current + WIRES as i32 - (i - WIRE) as i32) % (WIRES as i32 / 3);
                    let heat = (15 - behind / 2).max(0) as u16;
                    mix(mix(DEEP, GREEN, 6), HOT, heat)
                };
                *c = mix(0, full, lit);
            }
        }
    }

    /// La riga della piastrella sotto la riga `y` dello schermo, e da dove comincia.
    fn tile(&self, y: i32) -> (&'static [u8; TILE_W], usize) {
        let v = (y as usize + self.shift.1) % TILE_H;
        (CIRCUIT[v * TILE_W..].first_chunk().unwrap_or(&[0; TILE_W]), self.shift.0)
    }

    /// Lo strappo, col centro in (`cx`, `cy`).
    pub fn paint(&self, p: &mut Painter, (cx, cy): (i32, i32)) {
        // I due pixel di un byte restano insieme.
        let at = Rect::new((cx - SIDE as i32 / 2) & !1, cy - SIDE as i32 / 2, SIDE as i32, SIDE as i32);
        p.rows(at, |y, x, row| {
            let (tile, shift) = self.tile(y);
            let (empty, bytes) = line(self.side, (y - at.y) as usize);
            // A sinistra lo schermo può tagliare il riquadro.
            let cut = (x - at.x) as usize / 2;
            let (gap, bytes) = (empty.saturating_sub(cut), bytes.get(cut.saturating_sub(empty)..).unwrap_or(&[]));
            let Some(row) = row.get_mut(2 * gap..) else { return };
            let paint = |px: &mut u16, s: u8, u: usize| match s {
                0 => {}
                1..HOLE => *px = SKIN[s as usize],
                _ => *px = self.colors[(s - HOLE) as usize & 3][tile[u % TILE_W] as usize],
            };
            let mut u = x as usize + 2 * gap + shift;
            for ([a, b], &s) in row.as_chunks_mut::<2>().0.iter_mut().zip(bytes) {
                // Attorno c'è pelle intatta: un confronto salta due pixel.
                if s != 0 {
                    paint(a, s >> 4, u);
                    paint(b, s & 15, u + 1);
                }
                u += 2;
            }
        });
    }

    /// Il chip visto attraverso un cerchio.
    pub fn paint_through(&self, p: &mut Painter, c: Circle) {
        p.rows_in(c, |y, x, row| {
            let (tile, shift) = self.tile(y);
            let first = row.len().min(TILE_W);
            for (px, u) in row[..first].iter_mut().zip(x as usize + shift..) {
                *px = self.colors[SHADES - 1][tile[u % TILE_W] as usize];
            }
            // Da qui la piastrella si ripete: si copia. Non con `copy_within`, che sul P4 va un byte alla volta.
            let (first, rest) = row.split_at_mut(first);
            for part in rest.chunks_mut(TILE_W) {
                part.copy_from_slice(&first[..part.len()]);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_goes_round_and_nothing_moves_by_itself() {
        let mut t = Tear::new(Side::Left);
        t.follow(0, 0);
        let still = t.colors;
        t.follow(0, 256);
        assert!(still == t.colors);
        t.follow(40_000, 0);
        assert!(still != t.colors);
        // Un giro intero di corrente riporta agli stessi colori; anche all'indietro non si rompe niente.
        t.follow((WIRES as i32) << 9, 0);
        assert!(still == t.colors);
        t.follow(-30_000, 99);
    }

    #[test]
    fn the_hole_is_round_and_holds_a_body() {
        for (side, y) in [Side::Left, Side::Right].into_iter().flat_map(|s| (0..SIDE).map(move |y| (s, y))) {
            let (empty, bytes) = line(side, y);
            assert!(empty + bytes.len() <= SIDE / 2);
            let pixel = |x: usize| bytes.get((x / 2).wrapping_sub(empty)).map_or(0, |b| b >> (4 - x % 2 * 4) & 15);
            for x in 0..SIDE {
                let s = pixel(x);
                assert!(s < HOLE + SHADES as u8);
                let (dx, dy) = (2 * x as i32 + 1 - SIDE as i32, 2 * y as i32 + 1 - SIDE as i32);
                let r2 = (dx * dx + dy * dy) / 4;
                // Dentro ci sta il corpo con margine, e sull'asse dei nomi non sporge.
                assert!(s >= HOLE || r2 > (crate::orbit::BODY + 14).pow(2), "{x},{y}");
                assert!(s < 4 || dy.abs() > 60 || r2 <= REACH * REACH, "{x},{y}");
            }
        }
    }
}
