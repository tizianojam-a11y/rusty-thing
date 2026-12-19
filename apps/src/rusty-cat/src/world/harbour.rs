//! Il porto all'alba: il cielo dal viola all'arancio col sole basso, il mare che lo riflette, pescherecci e gru, i
//! magazzini di lamiera, il molo di tavole. Gli ostacoli sono botti, casse, pali d'ormeggio con le cime; al posto dei
//! tombini, i varchi d'acqua fra un pontile e l'altro.
//!
//! La luce viene da dietro, dal sole: le facciate stanno in un'ombra viola, i bordi in alto prendono l'arancio. Il molo e
//! il mare sotto il gatto restano più freddi e più scuri di lui, perché il suo arancio si stacchi.

use crate::art::*;
use alloc::vec::Vec;
use rusty_fx::math::sqrtf;
use rusty_ppu::{Rgb565, TILE};

const SKY: Ink = Ink(1, 24);
const SUN: Ink = Ink(25, 6);
const CLOUD: Ink = Ink(31, 8);
const FAR: Ink = Ink(39, 8);
const MID: Ink = Ink(47, 8);
const HULL_RED: Ink = Ink(55, 5);
const HULL_TEAL: Ink = Ink(60, 5);
const RUST: Ink = Ink(65, 8);
const SLATE: Ink = Ink(73, 8);
const SAGE: Ink = Ink(81, 8);
const WARM: Ink = Ink(89, 6);
const DARK: Ink = Ink(95, 6);
const WOOD: Ink = Ink(101, 10);
const DOCK: Ink = Ink(111, 10);
const STEEL: Ink = Ink(171, 8);
const ROPE: Ink = Ink(179, 4);
const SEA: Ink = Ink(187, 16);
const SHADOW: Ink = Ink(203, 6);
const PAINT: Ink = Ink(209, 8);
const LAMP: Ink = Ink(217, 6);
const ROOF: Ink = Ink(223, 8);
const STONE: Ink = Ink(231, 8);
const BAY: Ink = Ink(239, 10);
const GLOW: Ink = Ink(249, 6);

fn palette() -> [Rgb565; 256] {
    let mut p = [0; 256];
    ramp(&mut p, SKY, &[(0.0, (30, 20, 66)), (0.28, (72, 38, 108)), (0.52, (146, 62, 132)), (0.72, (224, 100, 122)), (0.88, (252, 148, 96)), (1.0, (255, 196, 124))]);
    ramp(&mut p, SUN, &[(0.0, (255, 206, 136)), (1.0, (255, 252, 232))]);
    ramp(&mut p, CLOUD, &[(0.0, (70, 42, 104)), (0.45, (160, 76, 128)), (0.8, (250, 148, 112)), (1.0, (255, 222, 168))]);
    ramp(&mut p, FAR, &[(0.0, (88, 48, 112)), (1.0, (196, 104, 138))]);
    ramp(&mut p, MID, &[(0.0, (30, 20, 50)), (0.5, (70, 44, 92)), (1.0, (176, 150, 180))]);
    ramp(&mut p, HULL_RED, &[(0.0, (60, 22, 40)), (1.0, (196, 72, 72))]);
    ramp(&mut p, HULL_TEAL, &[(0.0, (18, 42, 60)), (1.0, (70, 144, 148))]);
    ramp(&mut p, RUST, &[(0.0, (48, 22, 42)), (0.55, (128, 58, 82)), (1.0, (204, 120, 130))]);
    ramp(&mut p, SLATE, &[(0.0, (26, 28, 54)), (0.55, (72, 82, 118)), (1.0, (150, 160, 186))]);
    ramp(&mut p, SAGE, &[(0.0, (24, 40, 46)), (0.55, (66, 104, 96)), (1.0, (146, 182, 156))]);
    ramp(&mut p, WARM, &[(0.0, (150, 70, 30)), (0.5, (255, 196, 104)), (1.0, (255, 246, 206))]);
    ramp(&mut p, DARK, &[(0.0, (10, 8, 20)), (1.0, (54, 42, 74))]);
    ramp(&mut p, WOOD, &[(0.0, (48, 24, 20)), (0.6, (130, 80, 48)), (1.0, (204, 154, 100))]);
    ramp(&mut p, DOCK, &[(0.0, (18, 16, 28)), (0.6, (84, 72, 92)), (1.0, (156, 136, 146))]);
    ramp(&mut p, STEEL, &[(0.0, (14, 14, 24)), (0.6, (70, 72, 98)), (1.0, (184, 180, 200))]);
    ramp(&mut p, ROPE, &[(0.0, (92, 64, 42)), (1.0, (214, 184, 126))]);
    ramp(&mut p, SEA, &[(0.0, (8, 10, 28)), (0.35, (30, 30, 78)), (0.62, (84, 52, 122)), (0.82, (204, 100, 130)), (1.0, (255, 206, 150))]);
    ramp(&mut p, SHADOW, &[(0.0, (6, 4, 12)), (0.7, (22, 14, 32)), (1.0, (206, 112, 92))]);
    ramp(&mut p, PAINT, &[(0.0, (14, 40, 50)), (0.6, (38, 116, 122)), (1.0, (130, 200, 190))]);
    ramp(&mut p, LAMP, &[(0.0, (220, 130, 50)), (1.0, (255, 250, 222))]);
    ramp(&mut p, ROOF, &[(0.0, (20, 16, 36)), (1.0, (76, 60, 96))]);
    ramp(&mut p, STONE, &[(0.0, (26, 22, 40)), (1.0, (120, 104, 124))]);
    ramp(&mut p, BAY, &[(0.0, (48, 34, 92)), (0.5, (168, 82, 132)), (1.0, (255, 182, 132))]);
    ramp(&mut p, GLOW, &[(0.0, (180, 82, 72)), (0.5, (255, 168, 100)), (1.0, (255, 232, 176))]);
    common(&mut p);
    p
}

/// Un punto della griglia a 0,5: il centro del punto `i`.
fn mid(i: usize) -> f32 {
    i as f32 + 0.5
}

/// Il punto (`x`, `y`) sta sul segmento da `a` a `b`, largo `half` per parte? Lo si chiama solo dentro i riquadri giusti.
fn on_line(x: f32, y: f32, a: (f32, f32), b: (f32, f32), half: f32) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    let (ex, ey) = (x - a.0 - t * dx, y - a.1 - t * dy);
    ex * ex + ey * ey <= half * half
}

// ---------------------------------------------------------------------------------------------------------------- cielo

/// Dove il mare incontra il cielo, sullo schermo.
const HORIZON: usize = 440;
const SUN_AT: (f32, f32) = (724.0, 292.0);
const SUN_R: f32 = 30.0;
/// Fin dove arriva l'alone del sole.
const HALO: f32 = 250.0;

/// Una nuvola: sbuffi tondi tagliati sotto da una riga dritta, accesi da sotto dal sole che sorge.
struct Cloud {
    x0: f32,
    x1: f32,
    y0: f32,
    base: f32,
    puffs: Vec<(f32, f32, f32, f32)>,
    /// Quanto è chiara: quella davanti al sole è quasi una sagoma.
    light: f32,
}

impl Cloud {
    fn new(seed: usize, cx: f32, base: f32, w: f32, tall: f32, light: f32) -> Self {
        let n = (w / 30.0) as usize + 2;
        let mut puffs = Vec::with_capacity(n + 1);
        for i in 0..n {
            let t = i as f32 / (n - 1) as f32;
            let k = 1.0 - (2.0 * t - 1.0) * (2.0 * t - 1.0);
            let ry = tall * (0.3 + 0.7 * k) * (0.8 + (h(i, seed) % 100) as f32 / 250.0);
            let x = cx - w / 2.0 + w * t + (h(i, seed + 1) % 16) as f32 - 8.0;
            puffs.push((x, base, ry * 1.5 + 8.0, ry));
        }
        // La coda lunga e sottile, in fondo.
        puffs.push((cx, base, w / 2.0 + 24.0, tall * 0.22 + 2.0));
        let x0 = puffs.iter().map(|p| p.0 - p.2).fold(f32::MAX, f32::min);
        let x1 = puffs.iter().map(|p| p.0 + p.2).fold(f32::MIN, f32::max);
        let y0 = base - puffs.iter().map(|p| p.3).fold(0.0, f32::max);
        Self { x0, x1, y0, base, puffs, light }
    }

    /// Quanto in alto nella nuvola sta il punto (0 in fondo, 1 in cima), se ci sta.
    fn at(&self, x: f32, y: f32) -> Option<f32> {
        if x < self.x0 || x > self.x1 || y < self.y0 || y > self.base {
            return None;
        }
        let inside = self.puffs.iter().any(|&(cx, cy, rx, ry)| {
            let (u, v) = ((x - cx) / rx, (y - cy) / ry);
            u * u + v * v <= 1.0
        });
        inside.then(|| (self.base - y) / (self.base - self.y0))
    }
}

/// Il cielo dell'alba: le tinte di ogni riga calcolate una volta, il sole, le nuvole.
struct Dawn {
    rows: Vec<f32>,
    clouds: Vec<Cloud>,
}

impl Dawn {
    fn new() -> Self {
        let top = (SKY.1 - 1) as f32;
        let rows = (0..H).map(|y| if y < HORIZON { (y as f32 / HORIZON as f32).powf_lite(1.25) * top } else { top - 0.5 }).collect();
        let clouds = Vec::from([
            // Quella sottile che passa davanti al sole, poi le altre, più chiare in basso dove il sole le prende.
            Cloud::new(1, 750.0, 306.0, 150.0, 7.0, 0.12),
            Cloud::new(2, 190.0, 96.0, 250.0, 22.0, 0.05),
            Cloud::new(3, 520.0, 168.0, 190.0, 20.0, 0.12),
            Cloud::new(4, 880.0, 74.0, 280.0, 24.0, 0.04),
            Cloud::new(5, 96.0, 262.0, 170.0, 18.0, 0.3),
            Cloud::new(6, 980.0, 214.0, 150.0, 16.0, 0.28),
            Cloud::new(7, 380.0, 330.0, 130.0, 12.0, 0.42),
        ]);
        Self { rows, clouds }
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        let (fx, fy) = (mid(x), mid(y));
        let (dx, dy) = (fx - SUN_AT.0, fy - SUN_AT.1);
        let far = dx * dx + dy * dy;
        let near = if far < HALO * HALO { 1.0 - sqrtf(far) / HALO } else { 0.0 };
        for c in &self.clouds {
            if let Some(v) = c.at(fx, fy) {
                // L'orlo in basso, acceso dal sole che sta sotto.
                if c.base - fy < 1.6 {
                    return CLOUD.at(0.97);
                }
                return CLOUD.at(c.light + (1.0 - v) * 0.42 + near * 0.35 + dither(x, y) * 0.14);
            }
        }
        if far < SUN_R * SUN_R {
            let d = far / (SUN_R * SUN_R);
            return SUN.at(0.98 - d * d * 0.8 + dither(x, y) * 0.1);
        }
        // Le ultime stelle, in alto.
        if y < 150 && h(x, y).is_multiple_of(1300) {
            return SUN.at((h(y, x) % 100) as f32 / 140.0);
        }
        let tone = self.rows[y] + 5.5 * near * near;
        SKY.0 + (tone + dither(x, y)).clamp(0.0, SKY.1 as f32 - 0.01) as u8
    }
}

// ------------------------------------------------------------------------------------------------------------- lontano

/// Dove finisce il lontano: sotto c'è già l'acqua del piano medio.
const FAR_SEA: usize = HORIZON - FAR_TOP as usize;

/// Il lontano: due promontori, il faro su uno, gru piccole nel porto in fondo. `top` è la cima per ogni colonna.
struct Shore {
    top: Vec<u16>,
}

const LIGHTHOUSE: usize = 380;
const FAR_CRANES: [usize; 3] = [920, 1000, 1590];

impl Shore {
    fn new() -> Self {
        // (centro, mezza larghezza, altezza): i promontori, e due moli bassi dove stanno le gru.
        let bumps = [(300.0, 380.0, 96.0), (1340.0, 300.0, 66.0), (1840.0, 150.0, 34.0), (960.0, 120.0, 12.0), (1590.0, 80.0, 10.0)];
        let top = (0..FAR_W)
            .map(|x| {
                let fx = mid(x);
                let mut e = 0.0f32;
                for (c, w, tall) in bumps {
                    let d = (fx - c).abs();
                    let d = d.min(FAR_W as f32 - d) / w;
                    if d < 1.0 {
                        e += tall * (1.0 - d * d);
                    }
                }
                if e > 14.0 {
                    e += 5.0 * rusty_fx::math::sinf(fx * 0.045) + 3.0 * rusty_fx::math::sinf(fx * 0.13 + 1.0);
                }
                (FAR_SEA as f32 - e.max(0.0)) as u16
            })
            .collect();
        Self { top }
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        if y >= FAR_SEA {
            return 0;
        }
        let (fx, fy) = (mid(x), mid(y));
        // Il faro: torre a strisce, la lanterna accesa, il guizzo di luce.
        let lx = fx - LIGHTHOUSE as f32;
        if lx.abs() < 14.0 {
            let base = self.top[LIGHTHOUSE] as f32 + 4.0;
            let up = base - fy;
            if (0.0..84.0).contains(&up) {
                let half = 10.0 - up * 0.05;
                if lx.abs() < half {
                    let band = (up / 12.0) as i32 % 2 == 0;
                    return FAR.at(if band { 0.72 } else { 0.22 } - lx / 60.0 + dither(x, y) * 0.1);
                }
            }
            if (84.0..88.0).contains(&up) && lx.abs() < 8.0 {
                return FAR.at(0.1);
            }
            if (88.0..96.0).contains(&up) && lx.abs() < 5.0 {
                return if lx.abs() < 1.0 { FAR.at(0.3) } else { LAMP.at(1.0) };
            }
            if (96.0..103.0).contains(&up) && lx.abs() < 6.0 - (up - 96.0) * 0.8 {
                return FAR.at(0.12);
            }
        }
        // Il guizzo della lanterna, una riga di luce.
        if lx.abs() < 22.0 && (fy - (self.top[LIGHTHOUSE] as f32 + 4.0 - 92.0)).abs() < 0.6 {
            return LAMP.at(0.6 - lx.abs() / 40.0);
        }
        // Le gru lontane: torre, braccio, cavo.
        for c in FAR_CRANES {
            let dx = fx - c as f32;
            if (-56.0..30.0).contains(&dx) {
                let up = self.top[c] as f32 + 2.0 - fy;
                let leg = (0.0..64.0).contains(&up) && (dx.abs() - (7.0 - up * 0.07)).abs() < 1.0;
                let jib = (60.0..63.0).contains(&up) && (-54.0..26.0).contains(&dx);
                let cab = (52.0..60.0).contains(&up) && (-4.0..8.0).contains(&dx);
                let cable = dx > -41.0 && dx < -40.0 && (34.0..60.0).contains(&up);
                let weight = (54.0..60.0).contains(&up) && (16.0..26.0).contains(&dx);
                if leg || jib || cab || cable || weight {
                    return FAR.at(0.18);
                }
            }
        }
        let top = self.top[x] as usize;
        if y < top {
            return 0;
        }
        if y == top {
            return FAR.at(0.62);
        }
        // Più chiari in basso: la foschia sul mare.
        FAR.at(0.08 + 0.7 * (fy / FAR_SEA as f32) + dither(x, y) * 0.14)
    }
}

// ---------------------------------------------------------------------------------------------------------------- medio

/// Il piano medio va da `MID_TOP` in giù; da qui in giù è acqua, fino in fondo.
const WATER: usize = HORIZON - MID_TOP as usize;
const MID_H: usize = MID_ROWS * TILE;

/// Ciò che sta nell'acqua del porto: un peschereccio all'ancora, o un pontile con la sua gru.
#[derive(Clone, Copy)]
struct Moored {
    x: usize,
    w: usize,
    boat: bool,
    seed: u32,
}

impl Moored {
    /// Dove galleggia: un po' più in basso quelli più vicini.
    fn waterline(&self) -> f32 {
        (WATER + 36 + (self.seed % 3) as usize * 5) as f32
    }

    /// Il peschereccio nel punto (`lx` dal suo inizio, `y`), se c'è. Lo scafo, la cabina, l'albero con le sartie.
    fn boat(&self, lx: f32, y: f32) -> Option<u8> {
        let w = self.w as f32;
        let lx = if self.seed & 8 != 0 { w - lx } else { lx };
        if !(0.0..w).contains(&lx) {
            return None;
        }
        let wl = self.waterline();
        let tall = 22.0 + (self.seed % 4) as f32 * 2.0;
        let deck = wl - tall;
        let hull = if self.seed & 16 != 0 { HULL_RED } else { HULL_TEAL };
        // La prua è a destra e sale un poco.
        let s = lx / w;
        let top = deck - 8.0 * s * s * s * s;
        if y >= top && y < wl {
            let t = ((y - deck) / tall).clamp(0.0, 1.0);
            if lx >= 6.0 * t * t && lx <= w - 4.0 - 30.0 * t * t {
                return Some(if y < top + 2.0 {
                    GLOW.at(0.3)
                } else if y < top + 5.0 {
                    MID.at(0.8)
                } else {
                    hull.at(0.62 - t * 0.45 + dither(lx as usize, y as usize) * 0.1)
                });
            }
        }
        // La cabina, con le finestre.
        let cab = w * 0.2 + (self.seed % 3) as f32 * 6.0;
        let (cw, ch) = (32.0, 22.0);
        if y >= deck - ch - 3.0 && y < deck - ch && lx >= cab - 3.0 && lx < cab + cw + 3.0 {
            return Some(ROOF.at(0.25));
        }
        if y >= deck - ch && y < deck && lx >= cab && lx < cab + cw {
            let (wx, wy) = ((lx - cab) as i32, (y - deck + ch) as i32);
            if (5..12).contains(&wy) && (wx % 10) > 3 && wx < 30 {
                return Some(if self.seed & 32 != 0 { WARM.at(0.75 - wy as f32 / 20.0) } else { BAY.at(0.75) });
            }
            return Some(MID.at(0.7 - wy as f32 / 50.0 - if wx < 2 { 0.2 } else { 0.0 }));
        }
        // L'albero, la crocetta, la bandierina, le sartie, il bigo per le reti.
        let mast = w * 0.56;
        let high = 70.0 + (self.seed % 5) as f32 * 8.0;
        let peak = deck - high;
        if y >= peak && y < deck {
            if (lx - mast).abs() < 1.1 {
                return Some(MID.at(0.25));
            }
            if (y - (peak + high * 0.28)).abs() < 0.6 && (lx - mast).abs() < 11.0 {
                return Some(MID.at(0.25));
            }
            let up = y - peak;
            if up < 7.0 && lx > mast && lx < mast + 12.0 - up * 1.6 {
                return Some(HULL_RED.at(0.85));
            }
            let lines = [((mast, peak), (6.0, deck - 1.0)), ((mast, peak), (w - 5.0, deck - 8.0)), ((mast, deck - high * 0.3), (mast + w * 0.32, deck - high * 0.72))];
            if lines.iter().any(|&(a, b)| on_line(lx, y, a, b, 0.6)) {
                return Some(MID.at(0.3));
            }
        }
        None
    }

    /// Il pontile e la sua gru, nel punto (`lx` dal suo inizio, `y`).
    fn pier(&self, lx: f32, y: f32) -> Option<u8> {
        let slab = (WATER - 12) as f32;
        if lx >= 4.0 && lx < self.w as f32 - 4.0 {
            if (slab..slab + 2.0).contains(&y) {
                return Some(GLOW.at(0.15));
            }
            if (slab + 2.0..slab + 16.0).contains(&y) {
                return Some(STONE.at(0.42 - (y - slab) / 40.0));
            }
            if (slab + 16.0..slab + 28.0).contains(&y) && (lx as i32 % 22) < 4 {
                return Some(MID.at(0.12));
            }
        }
        // La gru: portale a gambe larghe, la casa delle macchine, il braccio a traliccio, il cavo col gancio.
        let c = self.w as f32 * 0.66;
        let (dx, g) = (lx - c, slab);
        if !(-170.0..40.0).contains(&dx) || y < g - 190.0 || y >= g {
            return None;
        }
        let dark = MID.at(0.16 + dither(lx as usize, y as usize) * 0.08);
        let up = g - y;
        if up < 66.0 {
            let k = up / 66.0;
            if (dx.abs() - (26.0 - 14.0 * k)).abs() < 1.6 {
                return Some(dark);
            }
            if up > 60.0 && dx.abs() < 17.0 {
                return Some(dark);
            }
            if (up - 30.0).abs() < 0.8 && dx.abs() < 20.0 {
                return Some(dark);
            }
            return None;
        }
        if (66.0..94.0).contains(&up) && (-20.0..18.0).contains(&dx) {
            if (78.0..86.0).contains(&up) && (-14.0..-6.0).contains(&dx) {
                return Some(WARM.at(0.7));
            }
            return Some(HULL_RED.at(0.42 - (up - 66.0) / 100.0 + dither(lx as usize, y as usize) * 0.1));
        }
        if (94.0..98.0).contains(&up) && (-22.0..20.0).contains(&dx) {
            return Some(ROOF.at(0.1));
        }
        if (68.0..84.0).contains(&up) && (18.0..32.0).contains(&dx) {
            return Some(dark);
        }
        let apex = (4.0, g - 132.0);
        let pivot = (-16.0, g - 80.0);
        let tip = (-152.0, g - 176.0);
        let (px, py) = (dx, y);
        if py > apex.1 - 1.0 && (on_line(px, py, (-14.0, g - 98.0), apex, 1.1) || on_line(px, py, (16.0, g - 98.0), apex, 1.1)) {
            return Some(dark);
        }
        // Il braccio: due correnti e le diagonali fra loro.
        let (bx, by) = (tip.0 - pivot.0, tip.1 - pivot.1);
        let len = sqrtf(bx * bx + by * by);
        let (ux, uy) = (bx / len, by / len);
        let (rx, ry) = (px - pivot.0, py - pivot.1);
        let along = rx * ux + ry * uy;
        let side = rx * -uy + ry * ux;
        if (0.0..len).contains(&along) && side.abs() < 4.0 {
            let zig = ((along / 10.0) % 2.0 - 1.0).abs() * 8.0 - 4.0;
            if side.abs() > 2.6 || (side - zig).abs() < 0.9 {
                return Some(dark);
            }
        }
        if py > apex.1 && py < tip.1 + 2.0 && on_line(px, py, apex, tip, 0.55) {
            return Some(dark);
        }
        let hook = g - 108.0;
        if (px - tip.0).abs() < 0.6 && py > tip.1 && py < hook {
            return Some(dark);
        }
        if (px - tip.0).abs() < 3.0 && (hook..hook + 6.0).contains(&py) {
            return Some(dark);
        }
        None
    }

    fn at(&self, lx: f32, y: f32) -> Option<u8> {
        if self.boat { self.boat(lx, y) } else { self.pier(lx, y) }
    }
}

/// Il porto in mezzo: l'acqua che riflette l'alba, e le barche e i pontili; per ogni colonna, che cosa c'è.
struct Basin(Vec<Moored>, Vec<u16>);

impl Basin {
    fn new() -> Self {
        let (mut x, mut out, mut i) = (40usize, Vec::new(), 0usize);
        while x < MID_W - 200 {
            let seed = h(i, 61);
            let boat = !seed.is_multiple_of(3);
            let w = if boat { 120 + (seed >> 4) as usize % 4 * 16 } else { 300 + (seed >> 4) as usize % 3 * 20 };
            let w = w.min(MID_W - 40 - x);
            out.push(Moored { x, w, boat, seed });
            x += w + 30 + (seed >> 9) as usize % 5 * 30;
            i += 1;
        }
        let index = (0..MID_W).map(|x| out.iter().position(|m| x >= m.x && x < m.x + m.w).map_or(u16::MAX, |i| i as u16)).collect();
        Self(out, index)
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        let thing = self.1.get(x).and_then(|&i| self.0.get(i as usize));
        let fy = mid(y);
        if let Some(m) = thing {
            let lx = mid(x) - m.x as f32;
            if let Some(c) = m.at(lx, fy) {
                return c;
            }
        }
        if y < WATER {
            return 0;
        }
        // L'acqua: chiara verso l'orizzonte, dove riflette il cielo acceso, più scura vicino.
        let depth = (y - WATER) as f32 / (MID_H - WATER) as f32;
        let tone = 0.82 - depth * 0.5;
        // Il riflesso capovolto della barca, rotto dalle increspature.
        if let Some(m) = thing.filter(|m| m.boat) {
            let wl = m.waterline();
            let below = fy - wl;
            if below > 0.0 && (y as i32 + x as i32 / 9) % 3 != 2 {
                let wobble = [0.0, 1.0, 2.0, 1.0, 0.0, -1.0, -2.0, -1.0][y % 8];
                if m.boat(mid(x) - m.x as f32 + wobble, wl - below).is_some() {
                    return BAY.at(tone - 0.42 + dither(x, y) * 0.1);
                }
            }
        }
        // Le increspature: trattini chiari, con l'ombra sotto. Si ripetono ogni 128 punti: tile uguali.
        let (xx, band, row) = (x % 128, (y - WATER) / 3, (y - WATER) % 3);
        let v = h(xx / 32 + band * 5, band + 11);
        if v.is_multiple_of(2) && row < 2 {
            let (s, len) = ((v >> 8) as usize % 16, 5 + (v >> 12) as usize % 10 + band / 2);
            if (s..s + len).contains(&(xx % 32)) {
                return BAY.at(if row == 0 { tone + 0.2 } else { tone - 0.2 });
            }
        }
        BAY.at(tone + dither(x, y) * 0.12)
    }
}

// --------------------------------------------------------------------------------------------------------------- vicino

/// Dove poggiano i magazzini: la banchina corre sotto tutti, anche negli spazi fra l'uno e l'altro.
const QUAY: usize = 490;

/// Le cifre da 3 × 5, una riga ogni tre bit: i numeri dipinti sui magazzini.
const DIGITS: [u16; 10] = [0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71222, 0o75757, 0o75717];

fn digit(n: usize, cx: usize, cy: usize) -> bool {
    let (col, row) = (2 - cx.min(2), cy.min(4));
    DIGITS[n % 10] >> (3 * (4 - row) + col) & 1 != 0
}

/// Un magazzino: dove comincia, quanto è largo, l'altezza della gronda, il tetto (a capanna o a denti di sega), di che
/// lamiera è, la porta grande, il suo numero.
#[derive(Clone, Copy)]
struct Shed {
    x: usize,
    w: usize,
    eave: usize,
    saw: bool,
    stuff: Ink,
    seed: u32,
    door: (usize, usize, usize),
    open: bool,
    number: usize,
}

impl Shed {
    /// La cima del tetto nella colonna `lx`.
    fn roof(&self, lx: usize) -> usize {
        let (w, e) = (self.w as f32, self.eave as f32);
        let y = if self.saw {
            // Denti da 64: sale piano, poi scende a picco.
            let t = (lx % 64) as f32;
            if t < 54.0 { e - 30.0 * t / 54.0 } else { e - 30.0 * (64.0 - t) / 10.0 }
        } else {
            e - w * 0.17 * (1.0 - (mid(lx) - w / 2.0).abs() / (w / 2.0))
        };
        y.max(0.0) as usize
    }
}

/// I magazzini, con spazi fra l'uno e l'altro da cui si vedono le barche; per ogni colonna, quale, e dove ha il tetto.
struct Docks {
    sheds: Vec<Shed>,
    index: Vec<u16>,
    roof: Vec<u16>,
}

impl Docks {
    fn new() -> Self {
        let (mut x, mut sheds, mut i) = (16usize, Vec::new(), 0usize);
        while x < NEAR_W - 240 {
            let v = h(i, 71);
            let w = (224 + v % 5 * 32) as usize;
            let w = w.min(NEAR_W - 16 - x);
            let eave = (320 + (v >> 4) % 5 * 16) as usize;
            let dw = 72 + (v >> 8) as usize % 4 * 8;
            let dh = 112 + (v >> 10) as usize % 3 * 12;
            let dx = if (v >> 12).is_multiple_of(2) { (w - dw) / 2 / 8 * 8 } else { w / 5 / 8 * 8 };
            sheds.push(Shed {
                x,
                w,
                eave,
                saw: (v >> 13).is_multiple_of(3),
                stuff: [RUST, SLATE, SAGE][(v >> 15) as usize % 3],
                seed: h(i, 72),
                door: (dx, dw, dh),
                open: (v >> 17).is_multiple_of(3),
                number: 1 + (i * 7 + 3) % 29,
            });
            x += w + 72 + (v >> 19) as usize % 3 * 32;
            i += 1;
        }
        let index: Vec<u16> = (0..NEAR_W).map(|x| sheds.iter().position(|b| x >= b.x && x < b.x + b.w).map_or(u16::MAX, |i| i as u16)).collect();
        let roof = (0..NEAR_W).map(|x| sheds.get(index[x] as usize).map_or(u16::MAX, |s| s.roof(x - s.x) as u16)).collect();
        Self { sheds, index, roof }
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        if y >= QUAY {
            return quay(x, y);
        }
        let top = self.roof[x] as usize;
        if y < top {
            return 0;
        }
        let s = self.sheds[self.index[x] as usize];
        let (lx, ly) = (x - s.x, y - top);
        let k = s.stuff;
        // Il bordo del tetto: acceso sopra dal sole che sta dietro, scuro sotto.
        if ly < 2 {
            return GLOW.at(0.55 - ly as f32 * 0.3);
        }
        if ly < 6 {
            return ROOF.at(0.35 - ly as f32 * 0.05);
        }
        // I fianchi del magazzino, appena accesi.
        if lx < 2 || lx + 2 >= s.w {
            return k.at(if lx < 2 { 0.75 } else { 0.2 });
        }
        if s.saw && y < s.eave {
            // Le vetrate dei denti di sega, che prendono il rosa del cielo.
            let t = lx % 64;
            return if t >= 52 { ROOF.at(0.2) } else { BAY.at(0.55 + (s.eave - y) as f32 / 80.0 + dither(x, y) * 0.1) };
        }
        // La gronda, poi la lamiera.
        if (s.eave..s.eave + 4).contains(&y) {
            return ROOF.at(if y == s.eave { 0.6 } else { 0.15 });
        }
        if !s.saw && y < s.eave {
            // Il frontone: un oblò e il numero.
            let (cx, cy) = (s.w / 2, s.eave - (s.w as f32 * 0.07) as usize);
            let (dx, dy) = (lx as i32 - cx as i32, y as i32 - cy as i32);
            let r2 = dx * dx + dy * dy;
            if r2 < 100 {
                return if h(s.seed as usize, 3).is_multiple_of(2) { WARM.at(0.8 - dy as f32 / 30.0) } else { DARK.at(0.3 + (dx - dy) as f32 / 40.0) };
            }
            if r2 < 144 {
                return ROOF.at(0.2);
            }
        }
        let (dx, dw, dh) = s.door;
        let floor = QUAY;
        // La porta grande, scorrevole, col binario sopra.
        if lx + 4 >= dx && lx < dx + dw + 4 && y + dh + 6 >= floor {
            if y + dh + 6 < floor + 4 {
                return STEEL.at(0.55 - (y + dh + 6 - floor) as f32 * 0.12);
            }
            if lx < dx || lx >= dx + dw || y + dh < floor {
                return ROOF.at(0.18);
            }
            let (ix, iy) = (lx - dx, y + dh - floor);
            if s.open && ix > dw / 2 {
                // Dentro: buio, la luce calda in fondo e casse ammucchiate.
                if iy + 30 > dh && ix % 24 < 20 && ix > dw / 2 + 4 {
                    return DARK.at(0.5 - (iy + 30 - dh) as f32 / 60.0);
                }
                let fall = iy as f32 / dh as f32;
                return if fall > 0.5 { WARM.at((fall - 0.5) * 1.1 + dither(x, y) * 0.12) } else { DARK.at(0.15 + fall * 0.9 + dither(x, y) * 0.1) };
            }
            let ix = if s.open { ix + dw / 2 } else { ix };
            let brace = {
                let (half, local) = (dw / 2, ix % (dw / 2));
                let a = local as f32 / half as f32;
                let b = iy as f32 / dh as f32;
                (a - b).abs() < 0.03 || (a + b - 1.0).abs() < 0.03
            };
            if ix % (dw / 2) < 2 || iy < 3 || iy + 3 > dh {
                return k.at(0.2);
            }
            if brace {
                return k.at(0.62);
            }
            return k.at(if ix % 8 == 0 { 0.22 } else { 0.4 } - iy as f32 / dh as f32 * 0.12 + dither(x, y) * 0.08);
        }
        // Il numero, dipinto in grande accanto alla porta.
        // Sta a metà del lato più largo accanto alla porta; se nessuno è largo abbastanza, niente numero.
        let (left, right) = (dx.saturating_sub(4), s.w.saturating_sub(dx + dw + 4));
        let nx = if left >= right { left / 2 } else { dx + dw + 4 + right / 2 }.saturating_sub(24);
        let ny = if left.max(right) >= 64 { s.eave + 22 } else { usize::MAX / 2 };
        // Cifre da 3 × 5 celle di 7 punti, la seconda 6 punti più in là; la vernice un po' consumata.
        if (nx..nx + 48).contains(&lx) && (ny..ny + 35).contains(&y) {
            let (px, cy) = (lx - nx, (y - ny) / 7);
            let (d, px) = if px >= 27 { (s.number % 10, px - 27) } else { (s.number / 10, px) };
            if px < 21 && digit(d, px / 7, cy) && !h(x / 3, y / 2).is_multiple_of(9) {
                return k.at(0.9);
            }
        }
        // Le finestre in alto, a quattro vetri.
        let wy = s.eave + 74;
        if (wy..wy + 26).contains(&y) && lx >= 12 && lx + 12 < s.w {
            let (cx, cy) = ((lx - 12) % 48, y - wy);
            if (8..34).contains(&cx) && !(lx + 4 >= dx && lx < dx + dw + 4) {
                let (ix, iy) = (cx - 8, cy);
                if !(2..24).contains(&ix) || !(2..24).contains(&iy) || (12..14).contains(&ix) || (12..14).contains(&iy) {
                    return ROOF.at(0.25);
                }
                if h((lx - 12) / 48 + s.seed as usize % 31, 7).is_multiple_of(3) {
                    return WARM.at(0.85 - iy as f32 / 40.0 + dither(x, y) * 0.1);
                }
                let shine = (ix as i32 - iy as i32).rem_euclid(18) < 3;
                return if shine { BAY.at(0.7) } else { DARK.at(0.35 + iy as f32 / 50.0) };
            }
        }
        // Il tubo della grondaia.
        let pipe = if s.seed.is_multiple_of(2) { 8 } else { s.w - 14 };
        if (pipe..pipe + 5).contains(&lx) && y > s.eave {
            return STEEL.at([0.3, 0.55, 0.7, 0.5, 0.25][lx - pipe] - if (y - s.eave) % 48 < 2 { 0.15 } else { 0.0 });
        }
        // La lamiera ondulata: costole ogni 8 punti, più scura in basso, le giunte ogni 48.
        let fall = (y as f32 - s.eave as f32).max(0.0) / (QUAY - s.eave) as f32;
        if y > s.eave && (y - s.eave).is_multiple_of(48) {
            return k.at(0.18);
        }
        let rib = [0.1, 0.16, 0.2, 0.14, 0.04, -0.04, -0.08, 0.0][x % 8];
        k.at(0.6 - fall * 0.32 + rib + dither(x, y) * 0.08)
    }
}

/// La banchina sotto i magazzini: il bordo acceso, i blocchi di pietra.
fn quay(x: usize, y: usize) -> u8 {
    match y {
        QUAY => GLOW.at(0.2),
        491 => STONE.at(0.8),
        _ => {
            let row = (y - 492) / 6;
            let shift = if row.is_multiple_of(2) { 0 } else { 16 };
            if (y - 492) % 6 == 5 || (x + shift).is_multiple_of(32) {
                STONE.at(0.1)
            } else {
                STONE.at(0.5 - (y - 492) as f32 * 0.02 + ((h((x + shift) / 32, row) % 3) as f32) * 0.05)
            }
        }
    }
}

// --------------------------------------------------------------------------------------------------- molo, mare, davanti

/// Le file di tavole del molo: quanto sono lunghe, e quanto sfalsate. Le lunghezze dividono 1024: il molo si ripete
/// senza giunte storte.
const PLANKS: [(usize, usize); 4] = [(256, 0), (128, 50), (256, 170), (128, 100)];
/// Dove comincia ogni fila sullo schermo, e dove finisce l'ultima: alte 7, 8, 9 e 10, come viste dall'alto.
const PLANK_TOPS: [usize; 5] = [508, 515, 523, 532, 542];

/// La fila di tavole alla riga `sy` dello schermo: quale, dove comincia, quanto è alta.
fn plank(sy: usize) -> (usize, usize, usize) {
    let row = PLANK_TOPS.iter().rposition(|&t| t <= sy).unwrap_or(0).min(3);
    (row, PLANK_TOPS[row], PLANK_TOPS[row + 1] - PLANK_TOPS[row])
}

/// Il molo di tavole dove corre il gatto. `y` dal bordo alto del layer.
fn dock(x: usize, y: usize) -> u8 {
    let sy = y + STREET_TOP as usize;
    match sy {
        // Il trave in fondo, acceso dall'alba.
        504 => GLOW.at(0.45),
        505 => GLOW.at(0.1),
        506 => DOCK.at(0.7),
        507 => DOCK.at(0.08),
        508..=541 => {
            // Quattro file di tavole per il lungo, più alte quelle vicine: le fessure fra l'una e l'altra, le giunte
            // sfalsate, le venature e i chiodi sulle travi sotto.
            let (row, top, tall) = plank(sy);
            let py = sy - top;
            if py == 0 && row > 0 {
                return DOCK.at(0.05);
            }
            let (len, shift) = PLANKS[row];
            let at = (x + shift) % len;
            if at == 0 {
                return DOCK.at(0.08);
            }
            if py == tall / 2 && (x % 64 == 8 || at == 4 || at == len - 4) {
                return STEEL.at(0.8);
            }
            let piece = h((x + shift) / len, row + 40);
            let tone = 0.5 + (piece % 4) as f32 * 0.04 + row as f32 * 0.02;
            let grain = h((x + shift) / 20 + row * 7, py + row * 11).is_multiple_of(4);
            let light = if py == 1 || (py == 0 && row == 0) { 0.12 } else if py + 1 == tall { -0.14 } else { 0.0 };
            DOCK.at(tone + light - if grain { 0.08 } else { 0.0 } + if at == 1 { 0.1 } else { 0.0 } + dither(x, sy) * 0.06)
        }
        // Il trave davanti, coi bulloni.
        542 => DOCK.at(0.55),
        543..=545 => {
            if x % 64 == 32 && sy == 544 {
                STEEL.at(0.8)
            } else {
                DOCK.at(0.28 - (sy - 543) as f32 * 0.06)
            }
        }
        _ => DOCK.at(0.05),
    }
}

/// Il mare sotto il molo: in ombra subito sotto, poi il riflesso dell'alba con le increspature e i guizzi di luce. In
/// prospettiva le righe in basso scorrono più svelte, come acqua vicina. `y` dal bordo alto del layer.
fn sea(x: usize, y: usize) -> u8 {
    if y < 3 {
        return SEA.at(0.04);
    }
    // Lontano rosa, vicino viola: riflette il cielo sempre più alto.
    let near = y as f32 / 54.0;
    let shade = if y < 10 { (10 - y) as f32 * 0.05 } else { 0.0 };
    let tone = 0.68 - near * 0.3 - shade;
    // Increspature: un trattino acceso con l'ombra sotto, a fasce sfalsate.
    let (band, row) = (y / 5, y % 5);
    let x2 = x + band * 37;
    let v = h(x2 / 40, band + 300);
    let (s, len) = ((v >> 8) as usize % 20, 6 + (v >> 13) as usize % 14 + band);
    let inside = (s..s + len).contains(&(x2 % 40));
    if !v.is_multiple_of(3) && inside {
        if row == 0 {
            return SEA.at(tone + 0.18 + if (v >> 20).is_multiple_of(4) { 0.14 } else { 0.0 });
        }
        if row == 1 {
            return SEA.at(tone - 0.16);
        }
    }
    // I guizzi del sole, piccole croci d'oro.
    let g = h(x / 6, y / 6 + 500);
    if g.is_multiple_of(23) {
        let (cx, cy) = (x / 6 * 6 + 3, y / 6 * 6 + 3);
        let (dx, dy) = (x.abs_diff(cx), y.abs_diff(cy));
        if dx + dy == 0 {
            return SEA.at(0.99);
        }
        if (dx == 0 && dy == 1) || (dy == 0 && dx <= 2) {
            return SEA.at(0.88);
        }
    }
    SEA.at(tone + dither(x, y) * 0.1)
}

/// Davanti a tutto: bitte, pali, rotoli di cima, un'ancora, casse da pesce, scuri col bordo acceso dall'alba. `y` dal
/// bordo alto del layer.
fn front(x: usize, y: usize) -> u8 {
    let sy = y as i32 + FRONT_TOP;
    if !silhouette(x, sy) {
        return 0;
    }
    let rim = !silhouette(x, sy - 2);
    SHADOW.at(if rim { 0.92 } else { 0.1 + dither(x, y) * 0.25 })
}

fn silhouette(x: usize, sy: i32) -> bool {
    let block = x / 512;
    let lx = (x % 512) as f32 + 0.5;
    let y = sy as f32 + 0.5;
    let ground = 590.0;
    let oval = |cx: f32, cy: f32, rx: f32, ry: f32| {
        let (u, v) = ((lx - cx) / rx, (y - cy) / ry);
        u * u + v * v <= 1.0
    };
    // Una cosa per tratto, in un ordine fisso: così non escono tre ancore di fila; due tratti restano vuoti.
    match [0, 2, 1, 9, 3, 4, 9, 1][block % 8] {
        // Una bitta, con la cima che parte e scende fuori dallo schermo.
        0 => {
            let post = (lx - 200.0).abs() < 15.0 && y > ground - 26.0;
            let cap = oval(200.0, ground - 28.0, 22.0, 7.0);
            let sag = ground - 26.0 + (lx - 214.0) * (lx - 214.0) * 0.0012;
            let rope = lx > 210.0 && lx < 420.0 && (y - sag).abs() < 2.2;
            post || cap || rope
        }
        // Tre pali, con la cima appesa fra l'uno e l'altro.
        1 => {
            let posts = [(110.0, 48.0), (170.0, 32.0), (226.0, 40.0)];
            let pile = posts.iter().any(|&(cx, tall)| (lx - cx).abs() < 10.0 && (y > ground - tall || oval(cx, ground - tall, 10.0, 4.0)));
            let swag = |a: (f32, f32), b: (f32, f32)| {
                let t = (lx - a.0) / (b.0 - a.0);
                (0.0..1.0).contains(&t) && (y - (ground - a.1 + 6.0 + (a.1 - b.1) * t + 24.0 * t * (1.0 - t))).abs() < 1.8
            };
            pile || swag(posts[0], posts[1]) || swag(posts[1], posts[2])
        }
        // Rotoli di cima, uno sull'altro.
        2 => oval(262.0, ground + 2.0, 54.0, 13.0) || oval(264.0, ground - 11.0, 42.0, 11.0) || oval(266.0, ground - 22.0, 28.0, 8.0),
        // Un'ancora ritta.
        3 => {
            let (dx, up) = (lx - 300.0, ground - y);
            let shank = dx.abs() < 3.0 && (4.0..44.0).contains(&up);
            let ring = {
                let d = dx * dx + (up - 48.0) * (up - 48.0);
                (12.0..36.0).contains(&d)
            };
            let stock = (up - 38.0).abs() < 2.0 && dx.abs() < 15.0;
            let arm = {
                let d = sqrtf(dx * dx + (up - 22.0) * (up - 22.0));
                up < 22.0 && (d - 19.0).abs() < 2.6
            };
            let fluke = |s: f32| {
                let (fx, fy) = (dx * s - 18.0, up - 17.0);
                fy > 0.0 && fy < 10.0 && fx > -5.0 + fy * 0.3 && fx < 5.0 - fy * 0.4
            };
            shank || ring || stock || arm || fluke(1.0) || fluke(-1.0)
        }
        // Due casse da pesce, a stecche.
        4 => {
            let low = (80.0..170.0).contains(&lx) && y > ground - 26.0;
            let high = (96.0..156.0).contains(&lx) && (ground - 50.0..ground - 26.0).contains(&y);
            let inner = |a: f32, b: f32| lx > a + 4.0 && lx < b - 4.0;
            let slot = (y as i32 % 8) < 2 && ((low && inner(80.0, 170.0) && y < ground - 4.0) || (high && inner(96.0, 156.0) && y < ground - 30.0 && y > ground - 46.0));
            (low || high) && !slot
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------------------- gli oggetti

/// Una botte di legno panciuta, coi cerchi di ferro.
fn bin() -> Canvas {
    let mut c = Canvas::new(48, 64);
    c.each(|x, y| {
        if y < 7.0 {
            return None;
        }
        let t = (y - 7.0) / 57.0;
        let belly = 19.0 + 3.0 * (1.0 - (2.0 * t - 1.0) * (2.0 * t - 1.0));
        let u = (x - 22.0) / belly;
        if u.abs() > 1.0 {
            return None;
        }
        let light = 0.66 - u * 0.24 - u * u * 0.34;
        let hoop = [(11.0, 4.0), (22.0, 3.0), (46.0, 3.0), (57.0, 4.0)].iter().any(|&(a, b)| y >= a && y < a + b);
        if hoop {
            return Some(STEEL.at(light * 0.95 + if [11.0, 22.0, 46.0, 57.0].iter().any(|&a| y < a + 1.0 && y >= a) { 0.15 } else { 0.0 }));
        }
        // Le doghe: strette verso i fianchi, come su un cilindro.
        let stave = (u * 1.25 + 1.25) * 3.2;
        let seam = (stave - (stave as i32) as f32) < 0.12;
        let grain = rusty_fx::math::sinf(y * 0.9 + (stave as i32) as f32 * 2.1) * 0.03;
        Some(WOOD.at(light + grain - if seam { 0.22 } else { 0.0 }))
    });
    // Il coperchio, visto appena dall'alto.
    c.oval((22.0, 7.5), (19.0, 4.5), |u, v| if u * u + v * v > 0.62 { WOOD.at(0.78 - v * 0.2) } else { WOOD.at(0.42 + u * 0.06 + if (u * 8.0) as i32 % 2 == 0 { 0.04 } else { 0.0 }) });
    c.outline();
    c
}

/// Una cassa: il telaio, le assi, gli angoli di ferro. Con `paint` è verniciata, con i segni a stampo.
fn crate_box(c: &mut Canvas, x0: f32, y0: f32, s: f32, paint: Option<Ink>, fish: bool) {
    let ink = paint.unwrap_or(WOOD);
    c.rect((x0, y0), (x0 + s, y0 + s), |x, y| {
        let border = x < x0 + 5.0 || x >= x0 + s - 5.0 || y < y0 + 5.0 || y >= y0 + s - 5.0;
        let lit = 0.06 - (x - x0 + y - y0) / s * 0.06;
        if border {
            return ink.at(0.46 + lit + if y < y0 + 1.5 || x < x0 + 1.5 { 0.2 } else { 0.0 });
        }
        let gap = ((y - y0 - 5.0) as i32) % 14 == 13;
        let grain = rusty_fx::math::sinf(x * 0.6 + y * 0.07) * 0.04;
        ink.at(if gap { 0.25 } else { 0.66 + grain } + lit)
    });
    let stencil = CREAM.at(0.15);
    if fish {
        // Un pesce a stampo, e due frecce in su.
        let (cx, cy) = (x0 + s * 0.56, y0 + s * 0.6);
        c.oval((cx, cy), (9.0, 5.0), |_, _| stencil);
        c.poly(&[(cx - 7.0, cy), (cx - 15.0, cy - 5.0), (cx - 15.0, cy + 5.0)], |_, _| stencil);
        c.oval((cx + 4.5, cy - 1.0), (1.2, 1.2), |_, _| ink.at(0.6));
        for ax in [x0 + 11.0, x0 + 19.0] {
            c.rect((ax - 1.0, y0 + 12.0), (ax + 1.0, y0 + 22.0), |_, _| stencil);
            c.poly(&[(ax - 4.0, y0 + 14.0), (ax, y0 + 9.0), (ax + 4.0, y0 + 14.0)], |_, _| stencil);
        }
    } else {
        // Il carico a stampo: una striscia, e un bicchiere da maneggiare con cura.
        c.rect((x0 + 8.0, y0 + s - 15.0), (x0 + s - 8.0, y0 + s - 12.0), |_, _| WOOD.at(0.2));
        let (gx, gy) = (x0 + s / 2.0, y0 + 14.0);
        c.poly(&[(gx - 6.0, gy), (gx + 6.0, gy), (gx + 3.0, gy + 9.0), (gx - 3.0, gy + 9.0)], |_, _| WOOD.at(0.2));
        c.rect((gx - 1.0, gy + 9.0), (gx + 1.0, gy + 15.0), |_, _| WOOD.at(0.2));
        c.rect((gx - 5.0, gy + 15.0), (gx + 5.0, gy + 17.0), |_, _| WOOD.at(0.2));
    }
    // Gli angoli di ferro.
    for (ax, ay, sx, sy) in [(x0, y0, 1.0, 1.0), (x0 + s, y0, -1.0, 1.0), (x0, y0 + s, 1.0, -1.0), (x0 + s, y0 + s, -1.0, -1.0)] {
        c.poly(&[(ax, ay), (ax + 11.0 * sx, ay), (ax, ay + 11.0 * sy)], |_, _| STEEL.at(0.55));
        c.oval((ax + 3.2 * sx, ay + 3.2 * sy), (1.0, 1.0), |_, _| STEEL.at(0.95));
    }
}

fn crate_one() -> Canvas {
    let mut c = Canvas::new(64, 64);
    crate_box(&mut c, 0.0, 12.0, 52.0, Some(PAINT), true);
    c.outline();
    c
}

/// Due casse una sull'altra: sotto quella verniciata, sopra una di legno, legate con una cima.
fn stack() -> Canvas {
    let mut c = Canvas::new(64, 112);
    crate_box(&mut c, 0.0, 60.0, 52.0, Some(PAINT), true);
    crate_box(&mut c, 0.0, 8.0, 52.0, None, false);
    for x in [14.0, 38.0] {
        c.rect((x - 1.5, 8.0), (x + 1.5, 112.0), |_, y| ROPE.at(if (y as i32) % 4 < 2 { 0.75 } else { 0.4 }));
    }
    c.outline();
    c
}

/// Un palo d'ormeggio alto, con un rotolo di cima appeso.
fn fence() -> Canvas {
    let mut c = Canvas::new(32, 96);
    c.rect((3.0, 8.0), (25.0, 96.0), |x, y| {
        let u = (x - 14.0) / 11.0;
        let grain = if ((x * 1.7) as i32 + (y * 0.15) as i32) % 5 == 0 { 0.08 } else { 0.0 };
        WOOD.at(0.5 - u * 0.2 - u * u * 0.28 - grain)
    });
    // La testa del palo, tagliata, con gli anelli.
    c.oval((14.0, 8.0), (11.0, 4.0), |u, v| {
        let r = u * u + v * v;
        WOOD.at(if r > 0.75 { 0.4 } else if ((r * 9.0) as i32) % 2 == 0 { 0.72 } else { 0.62 })
    });
    for y in [18.0, 84.0] {
        c.rect((3.0, y), (25.0, y + 3.0), |x, _| STEEL.at(0.6 - (x - 14.0).abs() / 22.0));
    }
    // La cima: un giro stretto attorno al palo, poi il rotolo appeso.
    let rope = |x: f32, y: f32, light: f32| ROPE.at(light + if ((x + y * 1.4) as i32) % 4 < 2 { 0.12 } else { -0.12 });
    c.rect((1.0, 32.0), (27.0, 38.0), |x, y| rope(x, y, 0.5 - (x - 14.0).abs() / 40.0));
    c.oval((14.0, 54.0), (13.5, 14.0), |u, v| {
        let r = sqrtf(u * u + v * v);
        if r < 0.5 { 0 } else { rope(u * 30.0, v * 30.0, 0.62 - v * 0.25 - u * 0.15 - if r < 0.6 { 0.25 } else { 0.0 }) }
    });
    // Dentro il rotolo si vede il palo: lo si ridipinge.
    c.oval((14.0, 54.0), (6.6, 6.8), |u, _| WOOD.at(0.32 - u * 0.1));
    c.line((20.0, 66.0), (23.0, 80.0), 2.6, ROPE.at(0.45));
    c.outline();
    c
}

/// Una passerella di tavole sulle mensole di ferro, con una cima appesa sotto.
fn ledge() -> Canvas {
    let mut c = Canvas::new(160, 32);
    // La cima che pende fra le mensole.
    c.each(|x, y| {
        let t = (x - 16.0) / 128.0;
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        let sag = 14.0 + 12.0 * 4.0 * t * (1.0 - t);
        ((y - sag).abs() < 1.3).then(|| ROPE.at(if (x as i32) % 4 < 2 { 0.7 } else { 0.35 }))
    });
    for x in [14.0, 146.0] {
        c.line((x, 12.0), (x, 30.0), 3.0, STEEL.at(0.35));
        c.line((x, 30.0), (x + if x < 80.0 { 20.0 } else { -20.0 }, 12.0), 2.4, STEEL.at(0.35));
    }
    c.rect((0.0, 0.0), (160.0, 12.0), |x, y| {
        let board = (x as i32) / 40;
        if y < 2.0 {
            return GLOW.at(0.55 - y * 0.2);
        }
        if y < 4.0 {
            return WOOD.at(0.78);
        }
        if (x as i32) % 40 == 0 {
            return WOOD.at(0.2);
        }
        if (x as i32) % 40 == 20 && (y as i32) == 7 {
            return STEEL.at(0.85);
        }
        let grain = if h(x as usize / 3, board as usize).is_multiple_of(5) && (y as i32) % 3 == 1 { 0.08 } else { 0.0 };
        WOOD.at(0.5 - (y - 4.0) / 30.0 + (h(board as usize, 4) % 3) as f32 * 0.04 - grain)
    });
    c.outline();
    c
}

/// Il varco fra due pontili: le tavole finiscono spezzate, ognuna un po' più in là o più in qua, e sotto c'è l'acqua,
/// in ombra in fondo, poi rosa d'alba con le increspature e un guizzo d'oro. In basso continua nel mare del piano sotto.
fn hole() -> Canvas {
    let mut c = Canvas::new(80, 48);
    c.each(|x, y| {
        let (xi, yi) = (x as usize, y as usize);
        let sy = HOLE_TOP + yi;
        // La fila di tavole: le quattro, il trave davanti (4), o sotto il molo.
        let row = if sy >= 546 { 5 } else if sy >= 542 { 4 } else { plank(sy.max(508)).0 };
        let left = 4.0 + (h(row, 31) % 6) as f32;
        let right = 73.0 - (h(row, 32) % 6) as f32;
        if row < 5 {
            // La testa della tavola spezzata: chiara a sinistra, dove la prende la luce; in ombra a destra.
            if x < left - 3.0 || x >= right + 3.0 {
                return None;
            }
            if x < left {
                return Some(DOCK.at(0.92 - (left - x) * 0.1));
            }
            if x >= right {
                return Some(DOCK.at(0.28 - (x - right) * 0.05));
            }
        } else if !(left..right).contains(&x) {
            return None;
        }
        // Il trave in fondo resta sopra il varco, e ci fa ombra.
        if yi < 2 {
            return Some(VOID);
        }
        // Più scura delle tavole, perché il buco si veda subito; rosa verso il mare aperto.
        let tone = if yi < 9 { 0.03 + y * 0.03 } else { 0.3 + (y - 9.0) / 39.0 * 0.26 };
        // Un guizzo d'oro, a trattini storti.
        let glint = [(20, 31.0, 45.0), (21, 44.0, 51.0), (28, 37.0, 47.0), (34, 30.0, 36.0)];
        if glint.iter().any(|&(gy, a, b)| yi == gy && (a..b).contains(&x)) {
            return Some(SEA.at(0.94));
        }
        if glint.iter().any(|&(gy, a, b)| yi == gy + 1 && (a + 1.0..b - 1.0).contains(&x)) {
            return Some(SEA.at(0.8));
        }
        // Le increspature: un trattino chiaro, l'ombra sotto.
        let (band, line) = (yi / 5, yi % 5);
        let v = h(xi / 16 + band * 3, band + 70);
        if yi > 6 && !v.is_multiple_of(3) && line < 2 {
            let (s, len) = ((v >> 8) as usize % 8, 5 + (v >> 12) as usize % 8);
            if (s..s + len).contains(&(xi % 16)) {
                return Some(SEA.at(if line == 0 { tone + 0.26 } else { tone - 0.15 }));
            }
        }
        Some(SEA.at(tone + dither(xi, yi) * 0.1))
    });
    c
}

/// Dove comincia il disegno del varco sullo schermo: due righe sotto i piedi del gatto, come lo mette la vista.
const HOLE_TOP: usize = 506;

/// Il lampione del molo: palo di ferro, la lanterna accesa, il salvagente appeso.
fn lamp() -> Canvas {
    let mut c = Canvas::new(32, 176);
    c.rect((13.0, 24.0), (19.0, 176.0), |x, _| STEEL.at(0.55 - (x - 15.0).abs() / 8.0));
    c.poly(&[(8.0, 176.0), (10.0, 160.0), (22.0, 160.0), (24.0, 176.0)], |x, _| STEEL.at(0.45 - (x - 15.0) / 40.0));
    for y in [60.0, 150.0] {
        c.rect((11.0, y), (21.0, y + 4.0), |x, _| STEEL.at(0.6 - (x - 15.0).abs() / 20.0));
    }
    // La lanterna: il cappello, i vetri accesi con le sbarre, la base.
    c.poly(&[(5.0, 10.0), (16.0, 2.0), (27.0, 10.0)], |_, _| STEEL.at(0.3));
    c.oval((16.0, 2.0), (1.6, 1.6), |_, _| STEEL.at(0.6));
    c.rect((7.0, 10.0), (25.0, 24.0), |x, y| if (x as i32 - 7) % 6 == 0 { STEEL.at(0.25) } else { LAMP.at(1.0 - (y - 10.0) / 28.0) });
    c.rect((6.0, 24.0), (26.0, 27.0), |_, _| STEEL.at(0.3));
    // Il salvagente, bianco e rosso, col gancio.
    c.line((16.0, 70.0), (16.0, 80.0), 1.2, STEEL.at(0.7));
    c.oval((16.0, 92.0), (12.0, 12.0), |u, v| {
        let r = u * u + v * v;
        if r < 0.3 {
            return 0;
        }
        let seg = if u.abs() > v.abs() { 0 } else { 1 } ^ if u * v > 0.0 { 1 } else { 0 };
        let lit = -u - v > -0.3;
        match (seg, lit) {
            (0, true) => WHITE,
            (0, false) => CREAM.at(0.0),
            (_, true) => RED,
            _ => HULL_RED.at(0.5),
        }
    });
    c.oval((16.0, 92.0), (6.6, 6.6), |_, _| 0);
    c.rect((13.0, 85.0), (19.0, 99.0), |x, _| STEEL.at(0.55 - (x - 15.0).abs() / 8.0));
    c.outline();
    c
}

/// Lo scenario del porto.
pub fn scene() -> Scene {
    let pal = palette();
    let dawn = Dawn::new();
    let sky = Plane::new(W / TILE, H / TILE, 0, &pal, |x, y| dawn.at(x, y));
    let shore = Shore::new();
    let far = Plane::new(FAR_W / TILE, FAR_ROWS, 0, &pal, |x, y| shore.at(x, y));
    let basin = Basin::new();
    let mid = Plane::new(MID_W / TILE, MID_ROWS, 0, &pal, |x, y| basin.at(x, y));
    let docks = Docks::new();
    let near = Plane::new(NEAR_W / TILE, NEAR_ROWS, 0, &pal, |x, y| docks.at(x, y));
    let walk = Plane::new(STREET_W / TILE, STREET_ROWS, 0, &pal, dock);
    let road = Plane::new(STREET_W / TILE, ROAD_ROWS, 0, &pal, sea);
    let front = Plane::new(FRONT_W / TILE, FRONT_ROWS, 0, &pal, front);
    Scene::new(Looks { palette: pal, planes: [sky, far, mid, near, walk, road, front], bin: bin(), crate_one: crate_one(), stack: stack(), fence: fence(), ledge: ledge(), hole: hole(), lamp: lamp() })
}
