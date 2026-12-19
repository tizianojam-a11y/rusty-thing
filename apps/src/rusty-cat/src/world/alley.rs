//! Il vicolo: notte di città, mattoni e finestre accese, la strada bagnata, bidoni e casse.

use crate::art::*;
use alloc::vec::Vec;
use rusty_fx::math::{sinf, sqrtf};
use rusty_ppu::{Rgb565, TILE};

const SKY: Ink = Ink(1, 16);
const MOON: Ink = Ink(17, 6);
const FAR: Ink = Ink(23, 6);
const FAR_LIT: Ink = Ink(29, 4);
const BRICK: Ink = Ink(33, 10);
const STONE: Ink = Ink(43, 10);
const UMBER: Ink = Ink(53, 10);
const WARM: Ink = Ink(63, 10);
const GLASS: Ink = Ink(73, 6);
const STEEL: Ink = Ink(79, 10);
const WOOD: Ink = Ink(89, 8);
const GREEN: Ink = Ink(97, 8);
const ROAD: Ink = Ink(105, 10);
const CURB: Ink = Ink(115, 6);
const LAMP: Ink = Ink(171, 6);
const NEON: Ink = Ink(177, 6);
const MID: Ink = Ink(187, 6);
const SHADOW: Ink = Ink(193, 6);

fn palette() -> [Rgb565; 256] {
    let mut p = [0; 256];
    ramp(&mut p, SKY, &[(0.0, (6, 8, 22)), (0.45, (22, 20, 58)), (0.75, (58, 34, 84)), (1.0, (120, 62, 88))]);
    ramp(&mut p, MOON, &[(0.0, (150, 150, 170)), (1.0, (255, 248, 222))]);
    ramp(&mut p, FAR, &[(0.0, (20, 16, 40)), (1.0, (52, 38, 74))]);
    ramp(&mut p, FAR_LIT, &[(0.0, (150, 96, 60)), (1.0, (255, 214, 140))]);
    ramp(&mut p, BRICK, &[(0.0, (30, 14, 18)), (0.5, (92, 38, 34)), (1.0, (150, 72, 56))]);
    ramp(&mut p, STONE, &[(0.0, (18, 20, 30)), (0.5, (56, 62, 82)), (1.0, (110, 118, 140))]);
    ramp(&mut p, UMBER, &[(0.0, (24, 18, 18)), (0.5, (72, 56, 50)), (1.0, (132, 108, 90))]);
    ramp(&mut p, WARM, &[(0.0, (120, 52, 20)), (0.5, (238, 150, 60)), (1.0, (255, 236, 176))]);
    ramp(&mut p, GLASS, &[(0.0, (10, 14, 28)), (1.0, (60, 86, 130))]);
    ramp(&mut p, STEEL, &[(0.0, (14, 16, 22)), (0.6, (70, 78, 96)), (1.0, (170, 180, 200))]);
    ramp(&mut p, WOOD, &[(0.0, (48, 28, 16)), (0.6, (130, 84, 46)), (1.0, (196, 146, 90))]);
    ramp(&mut p, GREEN, &[(0.0, (16, 34, 28)), (0.6, (48, 98, 78)), (1.0, (120, 170, 140))]);
    ramp(&mut p, ROAD, &[(0.0, (10, 10, 16)), (0.6, (36, 38, 52)), (1.0, (84, 90, 116))]);
    ramp(&mut p, CURB, &[(0.0, (50, 50, 62)), (1.0, (130, 130, 146))]);
    ramp(&mut p, LAMP, &[(0.0, (200, 120, 40)), (1.0, (255, 250, 220))]);
    ramp(&mut p, NEON, &[(0.0, (120, 20, 80)), (0.5, (255, 60, 160)), (1.0, (255, 200, 240))]);
    ramp(&mut p, MID, &[(0.0, (14, 14, 32)), (1.0, (40, 40, 70))]);
    ramp(&mut p, SHADOW, &[(0.0, (3, 3, 6)), (0.7, (14, 12, 20)), (1.0, (120, 70, 50))]);
    common(&mut p);
    p
}

/// Il cielo: notte in alto, viola verso l'orizzonte, la luna col suo alone, le stelle. La tinta di ogni riga si calcola
/// una volta sola: `rows` la tiene.
fn sky(rows: &[f32], x: usize, y: usize) -> u8 {
    let fy = y as f32;
    let (dx, dy) = (x as f32 - 790.0, fy - 112.0);
    let far = dx * dx + dy * dy;
    let mut tone = rows[y];
    if far < 160.0 * 160.0 {
        let d = sqrtf(far);
        if d < 34.0 {
            // Qualche macchia sulla luna.
            let spots = (sinf(x as f32 * 0.31) + sinf(fy * 0.27 + x as f32 * 0.11)) * 0.12;
            return MOON.at(0.85 - (dx + dy) / 120.0 + spots);
        }
        tone += 3.2 * (1.0 - d / 160.0) * (1.0 - d / 160.0);
    }
    if fy < 300.0 && h(x, y).is_multiple_of(900) {
        return MOON.at((h(y, x) % 100) as f32 / 100.0 - 0.2);
    }
    SKY.0 + (tone + dither(x, y)).clamp(0.0, SKY.1 as f32 - 0.01) as u8
}

/// Davanti a tutto: ringhiere, sacchi, pali e cespugli scuri, col bordo appena acceso dai lampioni. Sfrecciano più veloci del
/// gatto e lo coprono, e così il vicolo ha profondità. `y` dal bordo alto del layer.
fn front(x: usize, y: usize) -> u8 {
    let sy = y as i32 + FRONT_TOP;
    if !silhouette(x, sy) {
        return 0;
    }
    // Il bordo in alto prende la luce calda dei lampioni.
    let rim = !silhouette(x, sy - 2);
    SHADOW.at(if rim { 0.9 } else { 0.12 + dither(x, y) * 0.25 })
}

/// La forma delle cose in primo piano, nel punto (`x` del piano, `sy` dello schermo).
fn silhouette(x: usize, sy: i32) -> bool {
    let block = x / 512;
    let lx = x % 512;
    let ground = 600 - 18;
    match h(block, 77) % 4 {
        // Una ringhiera bassa.
        0 => (60..300).contains(&lx) && (sy > ground - 40 && ((lx - 60) % 22 < 4 || (ground - 40..ground - 34).contains(&sy) || sy > ground)),
        // Sacchi della spazzatura.
        1 => {
            let bag = |cx: f32, r: f32| {
                let (dx, dy) = (lx as f32 - cx, sy as f32 - (ground as f32 + 6.0 - r * 0.8));
                dx * dx / (r * r) + dy * dy / (r * r * 0.8) < 1.0
            };
            bag(120.0, 34.0) || bag(170.0, 28.0) || bag(150.0, 40.0)
        }
        // Un palo alto, oltre lo schermo.
        2 => (200..212).contains(&lx) || ((180..232).contains(&lx) && sy > ground),
        // Erbacce: ciuffi a punta.
        _ => {
            let tuft = (lx % 9) as f32 - 4.5;
            let tall = 14.0 + 12.0 * (lx as f32 * 0.05).sin_lite().abs() + (h(lx / 9, block) % 10) as f32;
            (40..380).contains(&lx) && sy as f32 > ground as f32 + 4.0 - tall * (1.0 - tuft.abs() / 5.0)
        }
    }
}

/// Un palazzo del vicolo: dove comincia, quanto è largo, dove finisce in alto, di che cosa è fatto.
#[derive(Clone, Copy)]
struct House {
    x: usize,
    w: usize,
    top: usize,
    stuff: Ink,
    seed: u32,
}

/// Le facciate del vicolo, con spazi fra l'una e l'altra da cui si vedono i palazzi lontani; per ogni colonna, quale.
struct Street(Vec<House>, Vec<u16>);

impl Street {
    fn new() -> Self {
        let (mut x, mut out, mut i) = (24usize, Vec::new(), 0u32);
        while x < NEAR_W - 200 {
            let w = (232 + h(i as usize, 21) % 5 * 32) as usize;
            let w = w.min(NEAR_W - 24 - x);
            let top = (56 + h(i as usize, 22) % 6 * 24) as usize;
            let stuff = [BRICK, STONE, UMBER][(h(i as usize, 23) % 3) as usize];
            out.push(House { x, w, top, stuff, seed: h(i as usize, 24) });
            x += w + (40 + h(i as usize, 25) % 3 * 24) as usize;
            i += 1;
        }
        let index = (0..NEAR_W).map(|x| out.iter().position(|b| x >= b.x && x < b.x + b.w).map_or(u16::MAX, |i| i as u16)).collect();
        Self(out, index)
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        let Some(b) = self.1.get(x).and_then(|&i| self.0.get(i as usize)) else { return 0 };
        if y < b.top {
            return 0;
        }
        let (lx, ly) = (x - b.x, y - b.top);
        let s = b.stuff;
        // Il cornicione in cima.
        if ly < 6 {
            return s.at(if ly < 2 { 0.95 } else { 0.72 });
        }
        if ly < 9 {
            return s.at(0.12);
        }
        // Lo zoccolo in basso, scuro.
        if y >= 476 {
            return if y < 479 { s.at(0.55) } else { s.at(0.18 + (y - 479) as f32 / 120.0) };
        }
        // Il tubo della grondaia, sul lato.
        let pipe = 10 + (b.seed % 2) as usize * (b.w - 26);
        if lx >= pipe && lx < pipe + 6 {
            let l = [0.35, 0.6, 0.8, 0.7, 0.45, 0.25][lx - pipe];
            return if ly % 64 < 3 { STEEL.at(l * 0.6) } else { STEEL.at(l) };
        }
        // Le finestre, a griglia.
        let (cols, gx) = ((b.w - 32) / 64, (b.w - 32) % 64 / 2 + 16);
        if lx >= gx && lx < gx + cols * 64 && ly >= 30 {
            let (cx, cy) = ((lx - gx) % 64, (ly - 30) % 88);
            let (wx, wy) = ((lx - gx) / 64, (ly - 30) / 88);
            if y < 440 && (14..50).contains(&cx) && (8..60).contains(&cy) {
                let lit = h(wx + b.seed as usize % 97, wy + 31).is_multiple_of(3);
                let (ix, iy) = (cx - 14, cy - 8);
                // Il telaio, e la croce.
                if !(2..34).contains(&ix) || !(2..50).contains(&iy) || (16..18).contains(&ix) || (22..24).contains(&iy) {
                    return s.at(0.85);
                }
                if lit {
                    // Luce calda, con una tenda che scende da un lato.
                    let curtain = (b.seed + wx as u32 + wy as u32).is_multiple_of(3) && ix > 22;
                    let glow = 0.9 - iy as f32 / 70.0 + dither(x, y) * 0.1;
                    return if curtain { WARM.at(glow - 0.45) } else { WARM.at(glow) };
                }
                // Buio, con un riflesso obliquo.
                let shine = ((ix as i32 - iy as i32 / 2).rem_euclid(24)) < 3;
                return GLASS.at(if shine { 0.9 } else { 0.25 + iy as f32 / 120.0 });
            }
            // Il davanzale.
            if y < 440 && (10..54).contains(&cx) && (60..64).contains(&cy) {
                return s.at(if cy == 60 { 0.9 } else { 0.4 });
            }
        }
        // I mattoni: file da 8, mattoni da 16, a sfalsare.
        let row = ly / 8;
        let shift = if row % 2 == 0 { 0 } else { 8 };
        let (bx, by) = ((lx + shift) % 16, ly % 8);
        if by == 7 || bx == 15 {
            return s.at(0.14);
        }
        let tone = [0.42, 0.5, 0.58][(h((lx + shift) / 16, row) % 3) as usize];
        s.at(tone + if by == 0 { 0.1 } else { 0.0 })
    }
}

/// Il marciapiede. `y` dal bordo alto del layer.
fn pavement(x: usize, y: usize) -> u8 {
    let sy = y + STREET_TOP as usize;
    match sy {
        // Il bordo del marciapiede, dove poggia il gatto.
        504..=507 => CURB.at(0.9 - (sy - 504) as f32 * 0.12),
        508..=541 => {
            // Lastre da 64, con le fughe.
            if x.is_multiple_of(64) || (sy - 508) == 17 {
                ROAD.at(0.2)
            } else {
                ROAD.at(0.62 + (h(x / 64, (sy - 508) / 17) % 3) as f32 * 0.04 - (sy - 508) as f32 * 0.004 + dither(x, sy) * 0.06)
            }
        }
        542..=545 => CURB.at(0.7 - (sy - 542) as f32 * 0.15),
        _ => ROAD.at(0.08),
    }
}

/// La strada bagnata: macchie che riflettono e la riga tratteggiata. `y` dal bordo alto del layer.
fn road(x: usize, y: usize) -> u8 {
    let sy = y + ROAD_TOP as usize;
    if sy < 550 {
        return ROAD.at(0.08);
    }
    if (574..578).contains(&sy) && x % 128 < 64 {
        return CURB.at(0.55);
    }
    let wet = sinf(x as f32 * 0.0245 + sy as f32 * 0.13) + sinf(x as f32 * 0.0123 - 1.0) > 1.2;
    let speck = h(x, sy).is_multiple_of(37);
    ROAD.at(if wet { 0.5 } else { 0.28 } + if speck { 0.12 } else { 0.0 } + dither(x, sy) * 0.1)
}

fn bin() -> Canvas {
    let mut c = Canvas::new(48, 64);
    c.rect((4.0, 10.0), (44.0, 64.0), |x, y| {
        let u = (x - 24.0) / 20.0;
        let rib = (y as i32 - 22) % 18 < 3 && y > 20.0;
        GREEN.at(0.75 - u * u * 0.5 - u * 0.2 - if rib { 0.25 } else { 0.0 })
    });
    c.rect((2.0, 4.0), (46.0, 11.0), |x, y| STEEL.at(0.75 - (y - 4.0) / 14.0 - (x - 24.0).abs() / 80.0));
    c.rect((19.0, 1.0), (29.0, 4.0), |_, _| STEEL.at(0.5));
    // Una lisca che spunta dal coperchio.
    c.line((30.0, 3.0), (40.0, 0.5), 1.0, CREAM.at(0.8));
    c.outline();
    c
}

fn crate_box(c: &mut Canvas, x0: f32, y0: f32, s: f32) {
    c.rect((x0, y0), (x0 + s, y0 + s), |x, y| {
        let border = x < x0 + 5.0 || x >= x0 + s - 5.0 || y < y0 + 5.0 || y >= y0 + s - 5.0;
        let plank = ((y - y0) as i32 / 11) % 2 == 0;
        let grain = sinf(x * 0.7 + y * 0.05) * 0.04;
        if border { WOOD.at(0.45 + grain) } else { WOOD.at(if plank { 0.7 } else { 0.62 } + grain) }
    });
    c.line((x0 + 5.0, y0 + s - 5.0), (x0 + s - 5.0, y0 + 5.0), 4.0, WOOD.at(0.4));
    for (dx, dy) in [(2.5, 2.5), (s - 2.5, 2.5), (2.5, s - 2.5), (s - 2.5, s - 2.5)] {
        c.oval((x0 + dx, y0 + dy), (1.0, 1.0), |_, _| STEEL.at(0.8));
    }
}

fn crate_one() -> Canvas {
    let mut c = Canvas::new(64, 64);
    crate_box(&mut c, 0.0, 12.0, 52.0);
    c.outline();
    c
}

fn stack() -> Canvas {
    let mut c = Canvas::new(64, 112);
    crate_box(&mut c, 0.0, 60.0, 52.0);
    crate_box(&mut c, 0.0, 8.0, 52.0);
    c.outline();
    c
}

fn fence() -> Canvas {
    let mut c = Canvas::new(32, 96);
    for x in [2.0, 11.0, 20.0] {
        c.poly(&[(x, 96.0), (x, 6.0), (x + 4.0, 1.0), (x + 8.0, 6.0), (x + 8.0, 96.0)], |px, _| WOOD.at(0.62 - (px - x - 4.0).abs() / 20.0));
    }
    for y in [22.0, 70.0] {
        c.rect((0.0, y), (30.0, y + 7.0), |_, py| WOOD.at(0.4 - (py - y) / 40.0));
    }
    c.outline();
    c
}

fn ledge() -> Canvas {
    let mut c = Canvas::new(160, 32);
    // Le mensole sotto, poi il piano a grata con la sua luce sul bordo.
    for x in [12.0, 146.0] {
        c.line((x, 12.0), (x, 30.0), 3.0, STEEL.at(0.35));
        c.line((x, 30.0), (x + if x < 80.0 { 22.0 } else { -22.0 }, 12.0), 2.4, STEEL.at(0.35));
    }
    c.rect((0.0, 0.0), (160.0, 12.0), |x, y| {
        if y < 2.0 {
            STEEL.at(0.95)
        } else if y > 9.0 {
            STEEL.at(0.3)
        } else if (x as i32) % 6 < 3 {
            STEEL.at(0.55)
        } else {
            STEEL.at(0.25)
        }
    });
    c.outline();
    c
}

fn hole() -> Canvas {
    let mut c = Canvas::new(80, 16);
    c.oval((38.0, 6.0), (38.0, 6.0), |u, v| if u * u + v * v > 0.7 { STEEL.at(0.65 - v * 0.3) } else { VOID });
    c
}


fn lamp() -> Canvas {
    let mut c = Canvas::new(32, 176);
    c.rect((12.0, 20.0), (17.0, 176.0), |x, _| STEEL.at(0.55 - (x - 14.0).abs() / 8.0));
    c.poly(&[(8.0, 176.0), (10.0, 160.0), (19.0, 160.0), (21.0, 176.0)], |x, _| STEEL.at(0.45 - (x - 14.0) / 40.0));
    c.poly(&[(6.0, 10.0), (23.0, 10.0), (21.0, 24.0), (8.0, 24.0)], |_, y| LAMP.at(1.0 - (y - 10.0) / 30.0));
    c.poly(&[(4.0, 10.0), (14.5, 3.0), (25.0, 10.0)], |_, _| STEEL.at(0.3));
    c.rect((7.0, 24.0), (22.0, 26.0), |_, _| STEEL.at(0.3));
    c.outline();
    c
}

/// Lo scenario del vicolo.
pub fn scene() -> Scene {
    let pal = palette();
    let tones: Vec<f32> = (0..H).map(|y| (y as f32 / 470.0).powf_lite(1.3) * (SKY.1 - 1) as f32).collect();
    let sky = Plane::new(W / TILE, H / TILE, 0, &pal, |x, y| sky(&tones, x, y));
    let far_line = Skyline::new(3, FAR_W, (40, 90), (18, 130), FAR, FAR_LIT, (7, 9, 6), FAR_ROWS);
    let far = Plane::new(FAR_W / TILE, FAR_ROWS, 0, &pal, |x, y| far_line.at(x, y));
    let mid_line = Skyline::new(40, MID_W, (90, 140), (24, 120), MID, WARM, (12, 16, 5), MID_ROWS);
    let mid = Plane::new(MID_W / TILE, MID_ROWS, 0, &pal, |x, y| mid_line.at(x, y));
    let street = Street::new();
    let near = Plane::new(NEAR_W / TILE, NEAR_ROWS, 0, &pal, |x, y| street.at(x, y));
    let walk = Plane::new(STREET_W / TILE, STREET_ROWS, 0, &pal, pavement);
    let road = Plane::new(STREET_W / TILE, ROAD_ROWS, 0, &pal, road);
    let front = Plane::new(FRONT_W / TILE, FRONT_ROWS, 0, &pal, front);
    Scene::new(Looks { palette: pal, planes: [sky, far, mid, near, walk, road, front], bin: bin(), crate_one: crate_one(), stack: stack(), fence: fence(), ledge: ledge(), hole: hole(), lamp: lamp() })
}
