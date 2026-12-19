//! I tetti: notte fonda sui tetti, sotto una luna piena grande; giù la città accesa, lontano una cupola. Comignoli col
//! fumo, antenne, cisterne; i fili del bucato fanno da balconi, e fra un tetto e l'altro si salta il vuoto.

use crate::art::*;
use alloc::vec::Vec;
use rusty_fx::math::{sinf, sqrtf};
use rusty_ppu::{Rgb565, TILE};

const SKY: Ink = Ink(1, 16);
const MOON: Ink = Ink(17, 8);
const FAR: Ink = Ink(25, 8);
const FAR_LIT: Ink = Ink(33, 4);
const CITY: Ink = Ink(37, 8);
const WARM: Ink = Ink(45, 10);
const TERRA: Ink = Ink(55, 12);
const SLATE: Ink = Ink(67, 10);
const BRICK: Ink = Ink(77, 10);
const STEEL: Ink = Ink(87, 10);
const STUCCO: Ink = Ink(97, 8);
const GLASS: Ink = Ink(105, 6);
const SMOKE: Ink = Ink(111, 6);
const CITY_LIT: Ink = Ink(117, 4);
const LAMP: Ink = Ink(171, 6);
const CLOTH: Ink = Ink(177, 6);
const SHIRT: Ink = Ink(187, 6);
const SHADOW: Ink = Ink(193, 6);
const WOOD: Ink = Ink(199, 8);
const CLOUD: Ink = Ink(207, 6);
const BLUE: Ink = Ink(213, 6);
const DEPTH: Ink = Ink(219, 6);

fn palette() -> [Rgb565; 256] {
    let mut p = [0; 256];
    ramp(&mut p, SKY, &[(0.0, (3, 4, 16)), (0.45, (10, 14, 42)), (0.78, (30, 30, 76)), (1.0, (84, 54, 98))]);
    ramp(&mut p, MOON, &[(0.0, (112, 116, 150)), (0.7, (232, 232, 220)), (1.0, (255, 253, 238))]);
    ramp(&mut p, FAR, &[(0.0, (8, 9, 26)), (0.5, (26, 26, 58)), (1.0, (78, 80, 128))]);
    ramp(&mut p, FAR_LIT, &[(0.0, (150, 96, 60)), (1.0, (255, 214, 140))]);
    ramp(&mut p, CITY, &[(0.0, (10, 10, 28)), (1.0, (44, 38, 76))]);
    ramp(&mut p, WARM, &[(0.0, (120, 52, 20)), (0.5, (238, 150, 60)), (1.0, (255, 236, 176))]);
    ramp(&mut p, TERRA, &[(0.0, (20, 9, 13)), (0.5, (84, 36, 32)), (1.0, (186, 104, 78))]);
    ramp(&mut p, SLATE, &[(0.0, (12, 14, 24)), (0.55, (46, 52, 76)), (1.0, (150, 164, 200))]);
    ramp(&mut p, BRICK, &[(0.0, (26, 12, 16)), (0.5, (92, 40, 34)), (1.0, (168, 88, 66))]);
    ramp(&mut p, STEEL, &[(0.0, (14, 16, 22)), (0.6, (72, 80, 100)), (1.0, (196, 206, 226))]);
    ramp(&mut p, STUCCO, &[(0.0, (22, 18, 26)), (0.55, (80, 66, 66)), (1.0, (176, 154, 128))]);
    ramp(&mut p, GLASS, &[(0.0, (10, 14, 30)), (1.0, (86, 118, 168))]);
    ramp(&mut p, SMOKE, &[(0.0, (64, 66, 92)), (1.0, (214, 216, 232))]);
    ramp(&mut p, LAMP, &[(0.0, (200, 120, 40)), (1.0, (255, 250, 220))]);
    ramp(&mut p, CLOTH, &[(0.0, (64, 70, 106)), (0.7, (192, 200, 228)), (1.0, (248, 250, 255))]);
    ramp(&mut p, SHIRT, &[(0.0, (78, 14, 26)), (0.6, (204, 52, 50)), (1.0, (255, 136, 112))]);
    ramp(&mut p, SHADOW, &[(0.0, (3, 3, 8)), (0.6, (12, 12, 24)), (0.8, (40, 44, 72)), (1.0, (126, 146, 196))]);
    ramp(&mut p, WOOD, &[(0.0, (48, 28, 16)), (0.6, (130, 84, 46)), (1.0, (196, 146, 90))]);
    ramp(&mut p, CLOUD, &[(0.0, (12, 14, 38)), (0.5, (36, 38, 76)), (0.85, (130, 132, 176)), (1.0, (226, 228, 240))]);
    ramp(&mut p, CITY_LIT, &[(0.0, (120, 66, 40)), (1.0, (236, 178, 104))]);
    ramp(&mut p, DEPTH, &[(0.0, (2, 2, 5)), (0.4, (30, 16, 14)), (0.75, (110, 58, 28)), (1.0, (214, 146, 70))]);
    ramp(&mut p, BLUE, &[(0.0, (20, 36, 86)), (1.0, (96, 156, 226))]);
    common(&mut p);
    p
}

/// La luna: grande, a destra, alta sopra i tetti.
const MOON_AT: (f32, f32) = (742.0, 158.0);
const MOON_R: f32 = 64.0;
/// Fin dove arriva il suo alone.
const HALO: f32 = 210.0;
/// I mari della luna, macchie grandi e tenui: centro rispetto alla luna, raggio, quanto scuriscono.
const SEAS: [(f32, f32, f32, f32); 4] = [(-20.0, -14.0, 24.0, 0.15), (16.0, -22.0, 17.0, 0.12), (10.0, 18.0, 21.0, 0.13), (-26.0, 22.0, 13.0, 0.1)];
/// I crateri: centro e raggio.
const CRATERS: [(f32, f32, f32); 6] = [(24.0, 26.0, 7.0), (-32.0, -2.0, 5.5), (-6.0, -38.0, 4.5), (36.0, -8.0, 4.0), (-12.0, 36.0, 5.5), (4.0, 2.0, 3.0)];
/// Le nuvole sottili: da dove a dove, la riga di mezzo, quanto sono spesse.
const CLOUDS: [(f32, f32, f32, f32); 4] = [(590.0, 940.0, 222.0, 26.0), (50.0, 410.0, 300.0, 17.0), (270.0, 470.0, 122.0, 10.0), (860.0, 1024.0, 338.0, 12.0)];

/// Il cielo: notte fonda in alto, verso l'orizzonte il bagliore della città; la luna col suo alone, nuvole sottili, stelle.
/// La tinta di ogni riga si calcola una volta sola: `rows` la tiene.
fn sky(rows: &[f32], x: usize, y: usize) -> u8 {
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    if let Some(c) = cloud(fx, fy) {
        return c;
    }
    let (dx, dy) = (fx - MOON_AT.0, fy - MOON_AT.1);
    let far = dx * dx + dy * dy;
    let mut tone = rows[y];
    if far < HALO * HALO {
        let d = sqrtf(far);
        if d < MOON_R {
            return moon(dx, dy, d, x, y);
        }
        let k = 1.0 - d / HALO;
        tone += 3.6 * k * k;
        // Il bordo della luna brilla; più in là un anello appena accennato.
        if d < MOON_R + 9.0 {
            tone += 3.5 * (MOON_R + 9.0 - d) / 9.0;
        }
        if (MOON_R + 34.0..MOON_R + 38.0).contains(&d) {
            tone += 0.7;
        }
    } else if let Some(c) = star(x, y) {
        return c;
    }
    // A ottavi: le zone dove il colore cambia piano fanno tile uguali.
    let tone = (tone * 8.0) as i32 as f32 / 8.0;
    SKY.0 + (tone + dither(x, y)).clamp(0.0, SKY.1 as f32 - 0.01) as u8
}

/// Un punto della luna, a (`dx`, `dy`) dal centro e `d` lontano.
fn moon(dx: f32, dy: f32, d: f32, x: usize, y: usize) -> u8 {
    let r = d / MOON_R;
    let mut l = 0.98 - 0.3 * r * r * r * r - (dx + dy) * 0.0012;
    for &(cx, cy, rr, k) in &SEAS {
        let (ex, ey) = ((dx - cx) / rr, (dy - cy) / rr);
        let e = ex * ex + ey * ey;
        if e < 1.0 {
            l -= k * (1.0 - e * e);
        }
    }
    // Il cratere: un buco, col bordo acceso dalla parte opposta alla luce.
    for &(cx, cy, rr) in &CRATERS {
        let (ex, ey) = ((dx - cx) / rr, (dy - cy) / rr);
        let e = ex * ex + ey * ey;
        if e < 1.0 {
            l -= 0.13;
            if e > 0.45 {
                l += if ex + ey > 0.0 { 0.22 } else { -0.08 };
            }
        }
    }
    MOON.at(l + (dither(x, y) - 0.5) * 0.12)
}

/// Le nuvole: sotto piatte, sopra a sbuffi, col bordo acceso dalla luna.
fn cloud(fx: f32, fy: f32) -> Option<u8> {
    for &(x0, x1, mid, thick) in &CLOUDS {
        if fx < x0 || fx >= x1 || fy < mid - thick - 1.0 || fy > mid + thick {
            continue;
        }
        let t = (fx - x0) / (x1 - x0) * 2.0 - 1.0;
        let body = thick * (1.0 - t * t);
        // Sbuffi tondi: il seno preso in valore assoluto fa le gobbe.
        let puff = 0.5 + 0.5 * sinf(fx * 0.045 + mid).abs();
        let (top, bottom) = (mid - body * puff, mid + body * 0.25);
        if fy < top || fy >= bottom || bottom - top < 1.5 {
            continue;
        }
        let near = (fx - MOON_AT.0).abs() < 260.0;
        if fy < top + if near { 2.0 } else { 1.2 } {
            return Some(CLOUD.at(if near { 0.97 } else { 0.72 }));
        }
        let k = (bottom - fy) / (bottom - top);
        return Some(CLOUD.at(0.18 + k * if near { 0.34 } else { 0.2 } + dither(fx as usize, fy as usize) * 0.12));
    }
    None
}

/// Le stelle: al più una per casella da 22 punti, poche grandi a croce.
fn star(x: usize, y: usize) -> Option<u8> {
    if y >= 420 {
        return None;
    }
    let v = h(x / 22, y / 22 + 500);
    if v % 7 >= 3 {
        return None;
    }
    let (sx, sy) = (x / 22 * 22 + 3 + (v >> 8) as usize % 16, y / 22 * 22 + 3 + (v >> 16) as usize % 16);
    let (ax, ay) = (x.abs_diff(sx), y.abs_diff(sy));
    let big = (v >> 24).is_multiple_of(6);
    match (ax, ay) {
        (0, 0) => Some(MOON.at(if big { 0.99 } else { 0.25 + ((v >> 4) % 60) as f32 / 100.0 })),
        (0, 1) | (1, 0) if big => Some(MOON.at(0.6)),
        (0, 2) | (2, 0) if big => Some(MOON.at(0.05)),
        _ => None,
    }
}

/// La città lontana: palazzi bassi, una cupola grande e un campanile. `y` dal bordo alto del layer.
struct Far(Skyline);

/// Dove stanno la cupola e il campanile, nel piano lontano.
const DOME_X: f32 = 560.0;
const TOWER_X: f32 = 1460.0;

impl Far {
    fn at(&self, x: usize, y: usize) -> u8 {
        if let Some(c) = dome(x, y).or_else(|| tower(x, y)) {
            return c;
        }
        self.0.at(x, y)
    }
}

/// La cupola: lanterna in cima, spicchi con le costole, il tamburo a finestre, la base. La luna la illumina da destra.
fn dome(x: usize, y: usize) -> Option<u8> {
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    let dx = fx - DOME_X;
    if dx.abs() > 88.0 {
        return None;
    }
    let lit = |l: f32| Some(FAR.at(l + (dither(x, y) - 0.5) * 0.1));
    // La guglia con la palla.
    if fy < 34.0 {
        let (bx, by) = (dx, fy - 30.0);
        return if dx.abs() < 1.0 && fy > 14.0 {
            lit(0.75)
        } else if bx * bx + by * by < 7.0 {
            lit(0.6 + bx * 0.15)
        } else {
            None
        };
    }
    // Il cappello e la lanterna con le aperture accese.
    if fy < 44.0 {
        let (u, v) = (dx / 11.0, (fy - 44.0) / 10.0);
        return (u * u + v * v < 1.0).then(|| FAR.at(0.3 + u.max(0.0) * 0.5 + (dither(x, y) - 0.5) * 0.1));
    }
    if fy < 60.0 {
        if dx.abs() >= 9.0 {
            return None;
        }
        return if (dx + 9.0) as i32 % 6 < 2 || fy < 46.0 { lit(0.45 + dx * 0.02) } else { Some(FAR_LIT.at(0.2)) };
    }
    // Gli spicchi: le costole sono i meridiani, dove il seno della longitudine vale questi.
    const CY: f32 = 122.0;
    if fy < CY {
        let (u, v) = (dx / 60.0, (fy - CY) / 64.0);
        let e = u * u + v * v;
        if e >= 1.0 {
            return None;
        }
        let s = u / sqrtf(1.0 - v * v);
        let rib = [-0.924f32, -0.707, -0.383, 0.0, 0.383, 0.707, 0.924].iter().any(|&k| (s - k).abs() < 0.03);
        let l = 0.2 + 0.55 * (0.7 * s - 0.6 * v).max(0.0) - e * e * 0.1;
        return lit(if rib { l + if s > 0.0 { 0.2 } else { -0.1 } } else { l });
    }
    // Il cornicione, il tamburo con lesene e finestre ad arco, la base.
    if fy < CY + 5.0 {
        return (dx.abs() < 66.0).then(|| FAR.at(if fy < CY + 1.0 { 0.7 } else { 0.35 + dx / 300.0 }));
    }
    let side = (dx / 60.0).clamp(-1.0, 1.0);
    if fy < 168.0 {
        if dx.abs() >= 60.0 {
            return None;
        }
        let p = (dx + 60.0) % 15.0;
        if p < 3.0 {
            return lit(0.4 + side * 0.25);
        }
        let (wx, wy) = (p - 9.0, fy - 140.0);
        if wx.abs() < 3.5 && wy < 14.0 && (wy > 0.0 || wx * wx + wy * wy < 12.0) {
            let on = h(((dx + 60.0) / 15.0) as usize, 7).is_multiple_of(3);
            return Some(if on { FAR_LIT.at(0.5 - wy / 40.0) } else { FAR.at(0.05) });
        }
        return lit(0.22 + side * 0.18);
    }
    if fy < 172.0 {
        return (dx.abs() < 70.0).then(|| FAR.at(if fy < 169.0 { 0.6 } else { 0.3 }));
    }
    (dx.abs() < 86.0).then(|| {
        let window = (dx + 86.0) as i32 % 12 >= 5 && (dx + 86.0) as i32 % 12 < 8 && (fy as i32 - 180) % 22 < 8 && fy > 180.0;
        if window && h(((dx + 86.0) / 12.0) as usize, (fy as usize - 180) / 22).is_multiple_of(4) {
            FAR_LIT.at(0.3)
        } else {
            FAR.at(0.16 + side * 0.08 + fy / 256.0 * 0.3 + dither(x, y) * 0.1)
        }
    })
}

/// Il campanile: tetto a punta, la cella con due archi, il fusto con le feritoie.
fn tower(x: usize, y: usize) -> Option<u8> {
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    let dx = fx - TOWER_X;
    if dx.abs() > 17.0 || fy < 34.0 {
        return None;
    }
    let lit = |l: f32| Some(FAR.at(l + (dither(x, y) - 0.5) * 0.1));
    if fy < 72.0 {
        let half = (fy - 40.0) / 32.0 * 17.0;
        return if dx.abs() < 0.8 || dx.abs() < half { lit(if dx > 0.0 { 0.5 } else { 0.22 }) } else { None };
    }
    if dx.abs() >= 14.0 {
        return (fy < 76.0).then(|| FAR.at(0.6));
    }
    if fy < 76.0 {
        return lit(0.6);
    }
    let side = if dx > 5.0 { 0.18 } else { 0.0 };
    if fy < 106.0 {
        let a = dx.abs() - 6.5;
        let wy = fy - 86.0;
        if a.abs() < 3.5 && wy < 16.0 && (wy > 0.0 || a * a + wy * wy < 12.0) {
            return Some(FAR.at(0.02));
        }
        return lit(0.3 + side);
    }
    if fy < 109.0 {
        return lit(0.55);
    }
    let slit = dx.abs() < 1.5 && (fy as i32 - 120) % 30 < 8 && fy > 120.0;
    lit(if slit { 0.02 } else { 0.18 + side + fy / 256.0 * 0.25 })
}

/// I tetti vicini, dietro la linea dove corre il gatto: a padiglione, a capanna, alla mansarda, terrazze.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Hip,
    Gable,
    Mansard,
    Terrace,
}

/// Un tetto: dove comincia, quanto è largo, la cima, la gronda (o il cornicione), di che forma.
#[derive(Clone, Copy)]
struct Roof {
    x: usize,
    w: i32,
    top: i32,
    base: i32,
    shape: Shape,
    seed: u32,
}

impl Roof {
    /// La cima del tetto nella colonna `lx`.
    fn surface(&self, lx: i32) -> i32 {
        let d = lx.min(self.w - 1 - lx);
        match self.shape {
            Shape::Hip => self.top + (self.base - self.top - d).max(0),
            Shape::Gable => self.top + (self.w / 2 - d).max(0) * 3 / 4,
            Shape::Mansard => {
                let (b, k, t) = (self.base, self.base - 64, self.top);
                if d >= 40 {
                    t
                } else if d >= 14 {
                    k - (d - 14) * (k - t) / 26
                } else {
                    b - d * 64 / 14
                }
            }
            Shape::Terrace => self.top,
        }
    }

    fn at(&self, lx: i32, y: i32, x: usize) -> u8 {
        if let Some(c) = self.extras(lx, y) {
            return c;
        }
        let s = self.surface(lx);
        if y < s && self.shape != Shape::Terrace {
            return 0;
        }
        let dith = dither(x, y as usize);
        match self.shape {
            Shape::Hip => self.hip(lx, y, s, dith),
            Shape::Gable => self.gable(lx, y, s, dith),
            Shape::Mansard => self.mansard(lx, y, s, dith),
            Shape::Terrace => self.terrace(lx, y, dith),
        }
    }

    /// Comignoli e antenne sopra il tetto, scuri.
    fn extras(&self, lx: i32, y: i32) -> Option<u8> {
        if self.shape == Shape::Terrace {
            return None;
        }
        if !self.seed.is_multiple_of(3) {
            let c0 = self.w * (22 + (self.seed >> 4) as i32 % 40) / 100;
            let (a, b) = (self.surface(c0), self.surface(c0 + 13));
            let top = a.min(b) - 22 - (self.seed >> 9) as i32 % 14;
            if (c0 - 2..c0 + 16).contains(&lx) && (top..top + 4).contains(&y) {
                return Some(STUCCO.at(if y == top { 0.62 } else { 0.32 }));
            }
            if (c0..c0 + 14).contains(&lx) && y >= top + 4 && y < a.max(b) + 2 {
                let (ly, row) = (y - top - 4, (y - top - 4) / 4);
                let bx = (lx - c0 + row % 2 * 3) % 7;
                return Some(if lx == c0 + 13 {
                    BRICK.at(0.55)
                } else if ly % 4 == 3 || bx == 6 {
                    BRICK.at(0.08)
                } else {
                    BRICK.at(0.24 + (h((lx - c0 + row % 2 * 3) as usize / 7, row as usize) % 3) as f32 * 0.04)
                });
            }
        }
        if self.seed % 4 == 1 {
            let a0 = self.w * (58 + (self.seed >> 13) as i32 % 26) / 100;
            let s0 = self.surface(a0);
            let mast = s0 - 58;
            if (a0..a0 + 2).contains(&lx) && (mast..s0).contains(&y) {
                return Some(STEEL.at(if lx == a0 { 0.45 } else { 0.25 }));
            }
            for (k, half) in [12, 9, 6].into_iter().enumerate() {
                let by = mast + 2 + k as i32 * 6;
                if (by..by + 2).contains(&y) && (lx - a0).abs() <= half {
                    return Some(STEEL.at(if y == by { 0.55 } else { 0.25 }));
                }
            }
        }
        None
    }

    /// A padiglione, visto sul lato lungo: file di tegole, la gronda, un filo di muro buio.
    fn hip(&self, lx: i32, y: i32, s: i32, dith: f32) -> u8 {
        let e = self.base;
        if y < e {
            if y - s < 2 {
                return TERRA.at(0.68);
            }
            let (row, ry) = ((y - self.top) / 7, (y - self.top) % 7);
            let cx = (lx + row % 2 * 5) % 10;
            let u = (cx as f32 - 4.5) / 5.0;
            let base = 0.4 - (y - self.top) as f32 / (e - self.top).max(1) as f32 * 0.2;
            let l = match ry {
                6 => base - 0.24,
                0 => base + 0.1,
                _ => base + 0.1 * (1.0 - u * u),
            };
            return TERRA.at(l + dith * 0.06);
        }
        if y < e + 3 {
            return STEEL.at(if y == e { 0.5 } else { 0.22 });
        }
        STUCCO.at(0.08)
    }

    /// A capanna, vista di fronte: il frontone col suo oblò, le tegole sul bordo, sotto il muro con due finestre.
    fn gable(&self, lx: i32, y: i32, s: i32, dith: f32) -> u8 {
        if y - s < 5 {
            return if y - s < 2 { TERRA.at(0.72) } else { TERRA.at(if (lx / 5) % 2 == 0 { 0.36 } else { 0.24 }) };
        }
        let e = self.base;
        let (ox, oy) = (self.w / 2, self.top + (e - self.top) * 3 / 5);
        let (dx, dy) = (lx - ox, y - oy);
        let r2 = dx * dx + dy * dy;
        if r2 < 100 {
            return if r2 >= 56 {
                STUCCO.at(0.62)
            } else if dx == 0 || dy == 0 {
                STUCCO.at(0.3)
            } else if self.seed.is_multiple_of(2) {
                WARM.at(0.85 - dy as f32 * 0.03)
            } else {
                GLASS.at(0.25 - dy as f32 * 0.02)
            };
        }
        if (e..e + 4).contains(&y) {
            return STUCCO.at(if y == e { 0.68 } else { 0.42 });
        }
        if y > e + 12 && y < e + 40 {
            let q = self.w / 4;
            for (i, c) in [q, self.w - q].into_iter().enumerate() {
                let wx = lx - c;
                if wx.abs() < 8 {
                    let (iy, edge) = (y - e - 12, wx.abs() >= 6 || y < e + 14);
                    return if edge {
                        STUCCO.at(0.6)
                    } else if h(self.seed as usize + i, 3).is_multiple_of(3) {
                        WARM.at(0.9 - iy as f32 / 40.0 + dith * 0.08)
                    } else {
                        GLASS.at(0.15 + if (wx - iy / 2).rem_euclid(14) < 2 { 0.5 } else { 0.0 })
                    };
                }
            }
        }
        STUCCO.at(0.4 - (y - self.top) as f32 / 300.0 + dith * 0.08)
    }

    /// Alla mansarda: ardesia a scaglie, gli abbaini accesi, il cornicione, e sotto la facciata.
    fn mansard(&self, lx: i32, y: i32, s: i32, dith: f32) -> u8 {
        let (b, k) = (self.base, self.base - 64);
        if y < b {
            // Gli abbaini, nella parte ripida: il tettuccio a punta, la cornice, il vetro.
            let i = (lx - 20) / 48;
            let c = 44 + i * 48;
            if lx >= 20 && c + 16 < self.w - 20 {
                let dx = (lx - c).abs();
                if (k - 4..k + 8).contains(&y) && dx * 12 <= (y - k + 4) * 14 {
                    return if dx * 12 > (y - k + 3) * 14 { SLATE.at(0.85) } else { SLATE.at(0.42 - (y - k) as f32 * 0.02) };
                }
                if dx <= 10 && (k + 8..b - 8).contains(&y) {
                    return if dx >= 7 || y < k + 11 || y >= b - 11 {
                        STUCCO.at(if lx > c { 0.55 } else { 0.38 })
                    } else if h(c as usize, self.seed as usize).is_multiple_of(2) {
                        WARM.at(0.9 - (y - k - 11) as f32 / 50.0 + dith * 0.08)
                    } else {
                        GLASS.at(0.2 + (y - k) as f32 / 200.0)
                    };
                }
            }
            if y - s < 2 {
                return STEEL.at(0.75);
            }
            if (k - 1..k + 1).contains(&y) {
                return STEEL.at(0.6);
            }
            let (row, ry) = ((y - self.top) / 6, (y - self.top) % 6);
            let cx = (lx + row % 2 * 4) % 8;
            let u = (cx as f32 - 3.5) / 4.0;
            let base = if y < k { 0.5 } else { 0.32 };
            return SLATE.at(if ry as f32 >= 4.0 + u * u * 2.0 { base - 0.2 } else { base + dith * 0.08 });
        }
        if y < b + 5 {
            return STUCCO.at(if y == b { 0.72 } else { 0.45 });
        }
        // La facciata: finestre alte, alcune accese.
        let (wx, wy) = ((lx - 12).rem_euclid(36), y - b - 14);
        if lx > 12 && lx < self.w - 12 && (8..22).contains(&wx) && (0..40).contains(&wy) {
            let lit = h(((lx - 12) / 36) as usize, self.seed as usize).is_multiple_of(3);
            return if wx < 10 || wx >= 20 || wy < 2 {
                STUCCO.at(0.55)
            } else if lit {
                WARM.at(0.92 - wy as f32 / 45.0 + dith * 0.08)
            } else {
                GLASS.at(0.18)
            };
        }
        STUCCO.at(0.34 - (y - b) as f32 / 200.0 + dith * 0.08)
    }

    /// La terrazza: la balaustra (fra le colonnine si vede la città), il casotto della scala, il lucernario di vetro.
    fn terrace(&self, lx: i32, y: i32, dith: f32) -> u8 {
        let p = self.top;
        if y >= p {
            if y < p + 4 {
                return STUCCO.at(if y == p { 0.82 } else { 0.55 });
            }
            if y < p + 22 {
                if lx < 8 || lx >= self.w - 8 {
                    return STUCCO.at(if lx >= self.w - 2 { 0.6 } else { 0.42 });
                }
                let cx = (lx - 8) % 10;
                let t = (y - p - 4) as f32 / 18.0;
                let half = 1.6 + 1.6 * sinf(t * 3.1416) + if t > 0.85 { 1.5 } else { 0.0 };
                let off = cx as f32 + 0.5 - 5.0;
                return if off.abs() < half { STUCCO.at(0.5 + off * 0.06) } else { 0 };
            }
            if y < p + 26 {
                return STUCCO.at(if y == p + 22 { 0.6 } else { 0.4 });
            }
            return STUCCO.at(0.26 - (y - p) as f32 / 300.0 + dith * 0.08);
        }
        // Il casotto, col tetto piatto e la porta.
        let hx = self.w / 6;
        if (hx - 2..hx + 46).contains(&lx) && (p - 50..p - 46).contains(&y) {
            return STUCCO.at(if y == p - 50 { 0.75 } else { 0.42 });
        }
        if (hx..hx + 44).contains(&lx) && y >= p - 46 {
            if (hx + 15..hx + 29).contains(&lx) && y >= p - 36 {
                let edge = lx < hx + 17 || lx >= hx + 27 || y < p - 34;
                return if edge {
                    STUCCO.at(0.55)
                } else if self.seed.is_multiple_of(2) {
                    WARM.at(0.88 - (y - p + 34) as f32 / 50.0 + dith * 0.08)
                } else {
                    WOOD.at(0.25)
                };
            }
            return STUCCO.at(if lx >= hx + 41 { 0.5 } else { 0.32 + dith * 0.06 });
        }
        // Il lucernario: una piramide di vetro coi telai, e un riflesso di luna.
        let gx = self.w * 3 / 5;
        let dx = lx - gx - 22;
        if y >= p - 22 && dx.abs() <= y - (p - 22) {
            let frame = dx.abs() >= y - (p - 22) - 1 || dx.rem_euclid(11) == 0 || y == p - 1;
            let shine = (dx + (y - p)).rem_euclid(17) < 2 && dx > 0;
            return if frame {
                STEEL.at(0.5)
            } else if shine {
                GLASS.at(0.95)
            } else {
                GLASS.at(0.35 + (y - p + 22) as f32 / 60.0)
            };
        }
        0
    }
}

/// I tetti vicini, con spazi fra l'uno e l'altro; per ogni colonna, quale.
struct Roofs(Vec<Roof>, Vec<u16>);

impl Roofs {
    fn new() -> Self {
        let (mut x, mut out, mut i) = (16usize, Vec::new(), 0usize);
        while x < NEAR_W - 160 {
            let k = h(i, 61);
            let shape = [Shape::Hip, Shape::Gable, Shape::Mansard, Shape::Terrace, Shape::Hip][(k % 5) as usize];
            let pick = |n: u32, step: i32| ((k >> 8) % n) as i32 * step;
            let (w, top, base) = match shape {
                Shape::Hip => {
                    let top = 404 + pick(4, 12);
                    (200 + pick(4, 32), top, 490)
                }
                Shape::Gable => {
                    let w = 120 + pick(3, 24);
                    let top = 352 + ((k >> 12) % 4) as i32 * 14;
                    (w, top, top + w / 2 * 3 / 4)
                }
                Shape::Mansard => {
                    let base = 440 + pick(4, 10);
                    (176 + ((k >> 12) % 3) as i32 * 48, base - 88, base)
                }
                Shape::Terrace => (168 + pick(3, 32), 436 + ((k >> 12) % 3) as i32 * 14, 504),
            };
            let w = w.min((NEAR_W - 16 - x) as i32);
            out.push(Roof { x, w, top, base, shape, seed: h(i, 64) });
            x += w as usize + 28 + (h(i, 62) % 4 * 20) as usize;
            i += 1;
        }
        let index = (0..NEAR_W).map(|x| out.iter().position(|r| x >= r.x && x < r.x + r.w as usize).map_or(u16::MAX, |i| i as u16)).collect();
        Self(out, index)
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        let Some(r) = self.1.get(x).and_then(|&i| self.0.get(i as usize)) else { return 0 };
        r.at((x - r.x) as i32, y as i32, x)
    }
}

/// Il colmo del tetto dove corre il gatto: il filo acceso dalla luna, i coppi del colmo di lato, poi la falda che scende
/// verso di noi. `y` dal bordo alto del layer.
fn ridge(x: usize, y: usize) -> u8 {
    let sy = y + STREET_TOP as usize;
    match sy {
        // Le due righe sopra restano buie: anche sopra un salto fra i tetti.
        504..=505 => TERRA.at(0.02),
        506..=507 => TERRA.at(if sy == 506 { 0.97 } else { 0.8 }),
        508..=521 => {
            let (lx, v) = (x % 40, (sy - 508) as f32 / 14.0);
            let base = 0.64 - 0.44 * v + (h(x / 40, 5) % 3) as f32 * 0.03;
            let l = match lx {
                0..=1 => base - 0.32,
                2..=4 => base + 0.12,
                _ => base,
            };
            TERRA.at(l + dither(x, sy) * 0.06)
        }
        522..=523 => TERRA.at(0.02),
        _ => slope(x, sy - 524),
    }
}

/// Dove comincia ogni fila di coppi della falda, dal colmo in giù: più in basso, più vicine, più alte.
const COURSES: [usize; 10] = [0, 9, 19, 30, 42, 55, 69, 84, 100, 200];

/// La falda di coppi vista dall'alto: colonne di coppi in su (chiari, tondi) e in giù (scuri, a canale), e a ogni fila
/// l'ombra curva del coppo di sopra.
fn slope(x: usize, y: usize) -> u8 {
    let k = COURSES.iter().rposition(|&r| r <= y).unwrap_or(0).min(8);
    let (ry, tall) = (y - COURSES[k], COURSES[k + 1] - COURSES[k]);
    let cx = x % 24;
    let cap = cx < 13;
    let u = if cap { (cx as f32 - 6.0) / 6.5 } else { (cx as f32 - 18.5) / 5.5 };
    let curve = 1.0 - u * u;
    let shade = (ry as f32) < 1.5 + if cap { 2.0 * curve } else { 0.5 };
    if shade {
        return TERRA.at(0.03);
    }
    let var = (h(x / 24, k) % 4) as f32 * 0.03;
    let lip = ry + 2 >= tall;
    let l = if cap { 0.3 + 0.32 * curve } else { 0.15 + 0.12 * u * u } + var + if lip { 0.12 } else { 0.0 } - y as f32 * 0.0015;
    TERRA.at(l + dither(x, y) * 0.07)
}

/// La falda sotto, in prospettiva. `y` dal bordo alto del layer.
fn road(x: usize, y: usize) -> u8 {
    slope(x, y + (ROAD_TOP - 524) as usize)
}

/// Davanti a tutto: comignoli, grondaie, antenne e abbaini scuri, col bordo acceso dalla luna. `y` dal bordo alto del
/// layer.
fn front(x: usize, y: usize) -> u8 {
    let sy = y as i32 + FRONT_TOP;
    let (kind, lx) = (h(x / 512, 91) % 6, (x % 512) as i32);
    if !silhouette(kind, lx, sy) {
        return 0;
    }
    // Nell'abbaino c'è chi ha ancora la luce accesa.
    if kind == 3 && (246..266).contains(&lx) && (570..592).contains(&sy) {
        return if (255..257).contains(&lx) || sy == 580 { SHADOW.at(0.1) } else { WARM.at(0.92 - (sy - 570) as f32 * 0.02) };
    }
    let rim = !silhouette(kind, lx, sy - 2);
    SHADOW.at(if rim { 0.95 } else { 0.1 + dither(x, y) * 0.25 })
}

/// La forma delle cose in primo piano, nel punto (`lx` del blocco, `sy` dello schermo).
fn silhouette(kind: u32, lx: i32, sy: i32) -> bool {
    let inside = |a: i32, b: i32| (a..b).contains(&lx);
    match kind {
        // Un comignolo largo, con due vasi.
        0 => (inside(120, 184) && sy >= 556) || (inside(112, 192) && (548..556).contains(&sy)) || ((534..548).contains(&sy) && (inside(128, 142) || inside(160, 174))) || ((530..534).contains(&sy) && (inside(126, 144) || inside(158, 176))),
        // La grondaia, coi suoi ganci e il pluviale.
        1 => (inside(40, 470) && sy >= 584 && (sy < 592 || sy >= 596)) || (inside(40, 470) && (592..596).contains(&sy) && lx % 64 < 6) || (inside(300, 308) && sy >= 584) || ((lx == 40 || lx == 469) && sy >= 578),
        // Un'antenna, a lisca di pesce.
        2 => (inside(254, 258) && sy >= 530) || ((534..537).contains(&sy) && inside(226, 286)) || ((543..546).contains(&sy) && inside(232, 280)) || ((552..555).contains(&sy) && inside(238, 274)),
        // Un abbaino: il tettuccio, la finestra.
        3 => {
            let dx = (lx - 256).abs();
            (inside(255, 257) && (540..550).contains(&sy)) || ((548..566).contains(&sy) && dx * 9 <= (sy - 548) * 14) || (sy >= 566 && dx < 24)
        }
        // Un tubo con il cappello a cono.
        4 => (inside(300, 310) && sy >= 546) || ((538..548).contains(&sy) && (lx - 305).abs() * 10 <= (sy - 536) * 13),
        _ => false,
    }
}

/// Mattoni da 12 × 6, sfalsati: `(lx, ly)` dentro il muro.
fn brick(lx: f32, ly: f32, l: f32) -> u8 {
    let row = (ly / 6.0) as i32;
    let bx = ((lx + if row % 2 == 0 { 0.0 } else { 6.0 }) as i32) % 12;
    if ly as i32 % 6 == 5 || bx == 11 {
        BRICK.at(l - 0.28)
    } else {
        BRICK.at(l + (h(((lx as i32 + row % 2 * 6) / 12) as usize, row as usize) % 3) as f32 * 0.05)
    }
}

/// Un comignolo basso, che fuma.
fn bin() -> Canvas {
    let mut c = Canvas::new(48, 96);
    c.rect((3.0, 42.0), (41.0, 96.0), |x, y| brick(x - 3.0, y - 42.0, 0.4 + (x - 22.0) / 110.0 - (50.0 - y).max(0.0) * 0.03));
    c.rect((38.0, 42.0), (41.0, 96.0), |_, y| BRICK.at(0.8 - (y - 16.0) / 400.0));
    c.rect((0.0, 36.0), (44.0, 42.0), |x, y| STUCCO.at(if y < 37.0 { 0.92 } else { 0.62 - (y - 37.0) * 0.06 } - (22.0 - x).abs() / 220.0));
    c.outline();
    // Il fumo: sbuffi che salgono e schiariscono, tutti dentro un solo bordo grigio, più tenue del filo scuro.
    const PUFFS: [(f32, f32, f32, f32); 4] = [(14.0, 30.0, 7.0, 0.4), (21.0, 21.5, 6.6, 0.55), (29.5, 13.0, 5.8, 0.7), (37.5, 6.0, 4.4, 0.85)];
    for &(x, y, r, _) in &PUFFS {
        c.oval((x, y), (r + 1.0, r * 0.85 + 1.0), |_, _| SMOKE.at(0.0));
    }
    for &(x, y, r, l) in &PUFFS {
        c.oval((x, y), (r, r * 0.85), |u, v| SMOKE.at(l + 0.28 * (-v - u * 0.4)));
    }
    c
}

/// Una cassetta di lamiera per l'aria, con le feritoie.
fn crate_one() -> Canvas {
    let mut c = Canvas::new(64, 64);
    let y0 = 12.0;
    c.rect((1.0, y0 + 4.0), (51.0, 64.0), |x, y| STEEL.at(0.52 - (x - 1.0) / 170.0 - (y - y0) / 300.0 + if x > 48.0 { 0.2 } else { 0.0 }));
    c.rect((0.0, y0), (52.0, y0 + 5.0), |x, y| STEEL.at(if y < y0 + 1.0 { 0.95 } else { 0.64 - (y - y0) * 0.05 - x / 400.0 }));
    c.rect((7.0, y0 + 11.0), (45.0, y0 + 39.0), |_, y| STEEL.at(match (y - y0 - 11.0) as i32 % 5 {
        0 => 0.78,
        1 => 0.5,
        _ => 0.1,
    }));
    c.rect((6.0, y0 + 10.0), (46.0, y0 + 11.0), |_, _| STEEL.at(0.2));
    for (dx, dy) in [(3.5, 8.5), (48.5, 8.5), (3.5, 48.5), (48.5, 48.5)] {
        c.oval((dx, y0 + dy), (1.2, 1.2), |_, _| STEEL.at(0.9));
    }
    // La ruggine che cola da una feritoia.
    c.rect((31.0, y0 + 39.0), (34.0, y0 + 49.0), |_, y| TERRA.at(0.5 - (y - y0 - 39.0) / 30.0));
    c.rect((1.0, 60.0), (51.0, 64.0), |_, _| STEEL.at(0.18));
    c.outline();
    c
}

/// Una cisterna alta, di doghe con i cerchi di ferro, su una base di mattoni.
fn stack() -> Canvas {
    let mut c = Canvas::new(64, 112);
    c.rect((2.0, 80.0), (50.0, 112.0), |x, y| brick(x - 2.0, y - 80.0, 0.36 + (x - 26.0) / 110.0));
    c.rect((0.0, 76.0), (52.0, 81.0), |_, y| STUCCO.at(if y < 77.0 { 0.86 } else { 0.5 }));
    c.rect((1.0, 14.0), (51.0, 76.0), |x, y| {
        let u = (x - 26.0) / 25.0;
        let stave = (x - 1.0) as i32 % 7 == 0;
        WOOD.at(0.6 - u * u * 0.35 + u * 0.12 - if stave { 0.22 } else { 0.0 } - (y - 14.0) / 500.0)
    });
    for hy in [22.0, 44.0, 66.0] {
        c.rect((0.0, hy), (52.0, hy + 3.0), |x, y| {
            let u = (x - 26.0) / 26.0;
            STEEL.at(0.72 - (y - hy) * 0.18 - u * u * 0.3 + u * 0.1)
        });
    }
    c.poly(&[(0.0, 15.0), (5.0, 8.0), (47.0, 8.0), (52.0, 15.0)], |x, y| SLATE.at(if y < 9.0 { 0.9 } else { 0.6 - (y - 9.0) * 0.04 + (x - 26.0) / 200.0 }));
    // La scaletta.
    for x in [38.0, 45.0] {
        c.line((x, 12.0), (x, 76.0), 1.2, STEEL.at(0.3));
    }
    for k in 0..8 {
        let y = 18.0 + k as f32 * 8.0;
        c.line((38.0, y), (45.0, y), 1.2, STEEL.at(0.4));
    }
    c.outline();
    c
}

/// Un'antenna della televisione, a lisca di pesce, sul suo palo coi tiranti.
fn fence() -> Canvas {
    let mut c = Canvas::new(32, 96);
    c.line((14.0, 36.0), (1.5, 89.0), 1.0, STEEL.at(0.5));
    c.line((14.0, 36.0), (26.5, 89.0), 1.0, STEEL.at(0.5));
    c.rect((2.0, 86.0), (26.0, 96.0), |x, y| STUCCO.at(if y < 87.0 { 0.82 } else { 0.48 - (x - 14.0).abs() / 80.0 }));
    c.rect((12.0, 2.0), (16.0, 86.0), |x, _| STEEL.at([0.4, 0.78, 0.58, 0.3][((x - 12.0) as usize).min(3)]));
    for i in 0..4 {
        let (y, half) = (i as f32 * 8.0, 14.0 - i as f32 * 3.0);
        c.rect((14.0 - half, y), (14.0 + half, y + 2.0), |_, py| STEEL.at(if py < y + 1.0 { 0.92 } else { 0.48 }));
    }
    c.rect((10.0, 33.0), (18.0, 40.0), |x, _| SLATE.at(0.3 + (x - 10.0) * 0.03));
    c.outline();
    c
}

/// Il filo del bucato fra due paletti: un lenzuolo, una maglia, un asciugamano a righe, due calzini.
fn ledge() -> Canvas {
    let mut c = Canvas::new(160, 32);
    let soft = |x: f32, y: f32| (dither(x as usize, y as usize) - 0.5) * 0.1;
    c.each(|x, y| (x >= 12.0 && x < 58.0 && y >= 2.0 && y < 25.0 + 2.5 * sinf(x * 0.3)).then(|| CLOTH.at(0.6 + 0.18 * sinf(x * 0.25 + 1.0) - (y - 3.0) / 100.0 + soft(x, y))));
    c.poly(&[(66.0, 2.0), (96.0, 2.0), (101.0, 12.0), (93.0, 14.5), (92.0, 27.0), (70.0, 27.0), (69.0, 14.5), (61.0, 12.0)], |x, y| {
        let sleeve = !(70.0..92.0).contains(&x);
        SHIRT.at(0.6 - (y - 3.0) / 80.0 - if sleeve { 0.14 } else { 0.0 } + soft(x, y))
    });
    c.oval((81.0, 2.0), (4.5, 3.0), |_, _| SHIRT.at(0.15));
    c.rect((106.0, 2.0), (128.0, 24.0), |_, y| if (y - 2.0) as i32 / 4 % 2 == 0 { BLUE.at(0.6 - y / 80.0) } else { CLOTH.at(0.75 - y / 120.0) });
    c.each(|x, y| (x >= 106.0 && x < 128.0 && (24.0..26.5).contains(&y) && (x as i32) % 3 != 0).then(|| CLOTH.at(0.5)));
    c.poly(&[(135.0, 2.0), (141.0, 2.0), (141.0, 13.0), (146.0, 15.0), (145.0, 19.0), (135.0, 16.0)], |_, y| BLUE.at(0.45 - y / 80.0));
    c.poly(&[(147.0, 2.0), (152.0, 2.0), (152.0, 12.0), (156.0, 14.0), (155.0, 17.0), (147.0, 15.0)], |_, y| SHIRT.at(0.5 - y / 80.0));
    for x in [2.0, 157.0] {
        c.rect((x - 1.5, 0.0), (x + 1.5, 32.0), |px, py| STEEL.at(0.6 - (px - x).abs() * 0.15 - py / 120.0));
    }
    c.rect((0.0, 0.0), (160.0, 3.0), |_, y| STEEL.at(if y < 1.0 { 0.95 } else { 0.45 }));
    for x in [15, 30, 44, 54, 68, 94, 108, 126, 137, 149] {
        c.rect((x as f32, 0.0), (x as f32 + 2.0, 5.0), |_, y| WOOD.at(0.78 - y / 12.0));
    }
    c.outline();
    // I paletti in basso si perdono nel buio.
    c.each(|x, y| (y > 18.0 && ((x - 2.0).abs() < 3.0 || (x - 157.0).abs() < 3.0) && dither(x as usize, y as usize) < (y - 18.0) / 13.0).then_some(0));
    c
}

/// Il vuoto fra due tetti: i bordi rotti dei coppi, i muri che scendono, una finestra accesa, e giù in fondo la luce
/// della strada.
fn hole() -> Canvas {
    let mut c = Canvas::new(80, 96);
    c.each(|x, y| {
        let (px, py) = (x as usize, y as usize);
        if x < 4.0 {
            return Some(if y < 16.0 { TERRA.at(0.82 - y * 0.03) } else if x > 3.0 { TERRA.at(0.5) } else { TERRA.at(0.25 - y / 400.0) });
        }
        if (72.0..77.0).contains(&x) {
            return Some(if y < 16.0 { TERRA.at(0.6 - y * 0.025) } else if x < 73.0 { TERRA.at(0.4) } else { TERRA.at(0.16 - y / 500.0) });
        }
        if x >= 77.0 {
            return None;
        }
        // I muri dei due palazzi, scuri, coi corsi di mattoni.
        let course = py % 6 == 5;
        let window = |a: f32, b: f32, top: f32, tall: f32| (a..b).contains(&x) && (top..top + tall).contains(&y);
        if x < 13.0 {
            if window(5.0, 10.0, 28.0, 8.0) || window(6.0, 10.0, 62.0, 6.0) {
                return Some(WARM.at(0.85 - (y % 30.0) / 30.0));
            }
            return Some(BRICK.at(if course { 0.05 } else { 0.16 - y / 900.0 + dither(px, py) * 0.05 }));
        }
        if x >= 64.0 {
            if window(66.0, 70.0, 46.0, 6.0) || window(66.0, 69.0, 80.0, 5.0) {
                return Some(WARM.at(0.6));
            }
            return Some(BRICK.at(if course { 0.02 } else { 0.08 + dither(px, py) * 0.04 }));
        }
        // In fondo, la strada accesa.
        let l = ((y - 30.0) / 66.0).max(0.0);
        Some(DEPTH.at(l * l + (dither(px, py) - 0.5) * 0.16))
    });
    c
}

/// Un lampione da terrazza: il basamento di mattoni, il palo di ferro, la lanterna a vetri.
fn lamp() -> Canvas {
    let mut c = Canvas::new(32, 176);
    c.rect((4.0, 142.0), (28.0, 176.0), |x, y| brick(x - 4.0, y - 142.0, 0.34 + (x - 16.0) / 80.0));
    c.rect((2.0, 137.0), (30.0, 142.0), |_, y| STUCCO.at(if y < 138.0 { 0.85 } else { 0.48 }));
    c.rect((13.0, 28.0), (18.0, 137.0), |x, _| STEEL.at(0.5 - (x - 15.5).abs() / 7.0));
    for y in [118.0, 128.0] {
        c.rect((11.0, y), (20.0, y + 3.0), |_, py| STEEL.at(if py < y + 1.0 { 0.7 } else { 0.35 }));
    }
    // I riccioli del braccio, sotto la lanterna.
    for s in [-1.0f32, 1.0] {
        c.line((15.5, 40.0), (15.5 + s * 7.0, 32.0), 1.6, STEEL.at(0.45));
        c.line((15.5 + s * 7.0, 32.0), (15.5 + s * 9.0, 36.0), 1.6, STEEL.at(0.45));
    }
    c.poly(&[(9.0, 24.0), (22.0, 24.0), (18.0, 29.0), (13.0, 29.0)], |_, _| STEEL.at(0.35));
    c.rect((8.0, 10.0), (23.0, 24.0), |x, y| if (x - 8.5).abs() < 1.0 || (x - 22.5).abs() < 1.0 || (x - 15.5).abs() < 0.6 { STEEL.at(0.3) } else { LAMP.at(1.0 - (y - 10.0) / 28.0) });
    c.poly(&[(5.0, 10.5), (15.5, 3.0), (26.0, 10.5)], |x, _| STEEL.at(0.35 + (x - 15.5) / 50.0));
    c.oval((15.5, 2.5), (1.8, 1.8), |_, _| STEEL.at(0.6));
    c.outline();
    c
}

/// Lo scenario dei tetti.
pub fn scene() -> Scene {
    let pal = palette();
    let tones: Vec<f32> = (0..H).map(|y| (y as f32 / 470.0).powf_lite(1.25) * (SKY.1 - 1) as f32).collect();
    let sky = Plane::new(W / TILE, H / TILE, 0, &pal, |x, y| sky(&tones, x, y));
    let far_line = Far(Skyline::new(5, FAR_W, (30, 70), (148, 70), FAR, FAR_LIT, (6, 8, 7), FAR_ROWS));
    let far = Plane::new(FAR_W / TILE, FAR_ROWS, 0, &pal, |x, y| far_line.at(x, y));
    let mid_line = Skyline::new(41, MID_W, (48, 80), (176, 116), CITY, CITY_LIT, (8, 10, 2), MID_ROWS);
    let mid = Plane::new(MID_W / TILE, MID_ROWS, 0, &pal, |x, y| mid_line.at(x, y));
    let roofs = Roofs::new();
    let near = Plane::new(NEAR_W / TILE, NEAR_ROWS, 0, &pal, |x, y| roofs.at(x, y));
    let walk = Plane::new(STREET_W / TILE, STREET_ROWS, 0, &pal, ridge);
    let road = Plane::new(STREET_W / TILE, ROAD_ROWS, 0, &pal, road);
    let front = Plane::new(FRONT_W / TILE, FRONT_ROWS, 0, &pal, front);
    Scene::new(Looks { palette: pal, planes: [sky, far, mid, near, walk, road, front], bin: bin(), crate_one: crate_one(), stack: stack(), fence: fence(), ledge: ledge(), hole: hole(), lamp: lamp() })
}
