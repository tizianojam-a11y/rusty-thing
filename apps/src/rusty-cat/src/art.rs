//! I disegni di Rusty-Cat, tutti fatti qui all'avvio: nessuna immagine da caricare, niente preso da altri giochi.
//!
//! Sette layer della PPU, dal fondo: il cielo con la luna (fermo), la città lontana e i palazzi a metà strada (scorrono
//! piano), le facciate del vicolo (a metà velocità), il marciapiede e la strada (alla velocità del gatto), le sagome
//! davanti. Bidoni, casse, pesci e lampioni sono sprite da 16 × 16; il gatto e il cane sono disegni a cartone animato
//! ([`crate::toon`]), dipinti sopra.

use crate::game::Kind;
use alloc::{collections::BTreeMap, vec, vec::Vec};
use rusty_fx::math::{sinf, sqrtf};
use crate::toon::Toons;
use rusty_fx::hash;
use rusty_ppu::{Affine, AffineLine, DirectTile, DirectTiles, FP_ONE, Layer, MAX_LAYERS, MapEntry, PlaneInfo, PlaneTiles, Rgb565, Sprite, TILE, TILE_BYTES, TileInfo, Tileset, rgb};

pub const W: usize = 1024;
pub const H: usize = 600;

/// Dove stanno i layer sullo schermo, dal fondo: cielo, città lontana, palazzi a metà strada, facciate del vicolo,
/// marciapiede, strada in prospettiva, e davanti a tutto le sagome scure che sfrecciano.
pub const FAR_TOP: i32 = 200;
const FAR_ROWS: usize = 32;
pub const MID_TOP: i32 = 112;
const MID_ROWS: usize = 48;
const NEAR_ROWS: usize = 64;
pub const STREET_TOP: i32 = 504;
const STREET_ROWS: usize = 8;
/// La strada: da qui in giù ogni riga scorre un po' più veloce di quella sopra, come vista dall'alto in prospettiva.
pub const ROAD_TOP: i32 = 546;
const ROAD_ROWS: usize = 8;
pub const FRONT_TOP: i32 = 528;
const FRONT_ROWS: usize = 16;
/// Quanto sono larghi i layer che scorrono, in punti: si ripetono.
const FAR_W: usize = 2048;
const MID_W: usize = 2048;
const NEAR_W: usize = 2048;
const STREET_W: usize = 1024;
const FRONT_W: usize = 4096;
/// Velocità di ogni piano rispetto al gatto.
pub const SPEEDS: [f32; 5] = [1.55, 0.5, 0.31, 0.15, 1.0];

type Rgb = (u8, u8, u8);

/// Un colore in più tinte, dalla più scura: la prima, e quante sono.
#[derive(Clone, Copy)]
struct Ink(u8, u8);

impl Ink {
    fn at(self, light: f32) -> u8 {
        self.0 + (light.clamp(0.0, 0.999) * self.1 as f32) as u8
    }
}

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
const GINGER: Ink = Ink(121, 12);
const CREAM: Ink = Ink(133, 4);
const EYE: Ink = Ink(137, 3);
const PINK: Ink = Ink(140, 3);
const DOG: Ink = Ink(143, 8);
const FISH: Ink = Ink(151, 8);
const GOLD: Ink = Ink(159, 6);
const MOUSE: Ink = Ink(165, 6);
const LAMP: Ink = Ink(171, 6);
const NEON: Ink = Ink(177, 6);
const MID: Ink = Ink(187, 6);
const SHADOW: Ink = Ink(193, 6);
const EDGE: u8 = 183;
const VOID: u8 = 184;
const WHITE: u8 = 185;
const RED: u8 = 186;

/// Riempie le tinte di `ink` lungo le fermate `(dove, colore)`.
fn ramp(pal: &mut [Rgb565; 256], ink: Ink, stops: &[(f32, Rgb)]) {
    for i in 0..ink.1 {
        let t = i as f32 / (ink.1 - 1).max(1) as f32;
        let k = stops.iter().rposition(|s| s.0 <= t).unwrap_or(0).min(stops.len() - 2);
        let ((a, from), (b, to)) = (stops[k], stops[k + 1]);
        let f = ((t - a) / (b - a)).clamp(0.0, 1.0);
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f + 0.5) as u8;
        pal[(ink.0 + i) as usize] = rgb(mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2));
    }
}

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
    ramp(&mut p, GINGER, &[(0.0, (90, 30, 8)), (0.45, (220, 100, 28)), (0.8, (255, 160, 70)), (1.0, (255, 214, 150))]);
    ramp(&mut p, CREAM, &[(0.0, (200, 170, 140)), (1.0, (255, 244, 226))]);
    ramp(&mut p, EYE, &[(0.0, (60, 150, 40)), (1.0, (190, 255, 90))]);
    ramp(&mut p, PINK, &[(0.0, (190, 90, 110)), (1.0, (255, 160, 180))]);
    ramp(&mut p, DOG, &[(0.0, (40, 24, 16)), (0.6, (120, 80, 50)), (1.0, (190, 150, 110))]);
    ramp(&mut p, FISH, &[(0.0, (30, 60, 100)), (0.6, (110, 170, 210)), (1.0, (230, 246, 255))]);
    ramp(&mut p, GOLD, &[(0.0, (140, 80, 10)), (0.6, (250, 190, 40)), (1.0, (255, 250, 180))]);
    ramp(&mut p, MOUSE, &[(0.0, (50, 50, 60)), (1.0, (170, 170, 186))]);
    ramp(&mut p, LAMP, &[(0.0, (200, 120, 40)), (1.0, (255, 250, 220))]);
    ramp(&mut p, NEON, &[(0.0, (120, 20, 80)), (0.5, (255, 60, 160)), (1.0, (255, 200, 240))]);
    ramp(&mut p, MID, &[(0.0, (14, 14, 32)), (1.0, (40, 40, 70))]);
    ramp(&mut p, SHADOW, &[(0.0, (3, 3, 6)), (0.7, (14, 12, 20)), (1.0, (120, 70, 50))]);
    p[EDGE as usize] = rgb(10, 8, 14);
    p[VOID as usize] = rgb(2, 2, 4);
    p[WHITE as usize] = rgb(255, 255, 255);
    p[RED as usize] = rgb(220, 40, 40);
    p
}

/// La soglia 0..1 di Bayer, 8 × 8.
fn dither(x: usize, y: usize) -> f32 {
    (rusty_fx::bayer(x, y) as f32 + 0.5) / 64.0
}

fn h(x: usize, y: usize) -> u32 {
    hash(x as u32, y as u32)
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

trait Lite {
    fn powf_lite(self, e: f32) -> f32;
}
impl Lite for f32 {
    fn powf_lite(self, e: f32) -> f32 {
        libm::powf(self.max(0.0), e)
    }
}

/// Sagome di palazzi con poche finestre accese: la città lontana, e quella a metà strada. `y` dal bordo alto del layer.
struct Skyline {
    houses: Vec<(usize, usize, f32, bool)>,
    /// Per ogni colonna, il palazzo che ci sta: cercarlo punto per punto costava.
    index: Vec<u16>,
    ink: Ink,
    lit: Ink,
    /// Le finestre: passo orizzontale e verticale, e una ogni quante è accesa.
    cell: (usize, usize, u32),
    rows: usize,
}

impl Skyline {
    #[allow(clippy::too_many_arguments)]
    fn new(seed: usize, width: usize, wide: (u32, u32), tall: (u32, u32), ink: Ink, lit: Ink, cell: (usize, usize, u32), rows: usize) -> Self {
        let (mut x, mut out, mut i) = (0, Vec::new(), 0usize);
        while x < width {
            let w = (wide.0 + h(i, seed) % wide.1) as usize;
            let w = if x + w > width - wide.0 as usize { width - x } else { w };
            let top = (tall.0 + h(i, seed + 1) % tall.1) as f32;
            out.push((x, w, top, h(i, seed + 2).is_multiple_of(4)));
            x += w;
            i += 1;
        }
        let index = (0..width).map(|x| out.iter().position(|b| x >= b.0 && x < b.0 + b.1).map_or(u16::MAX, |i| i as u16)).collect();
        Self { houses: out, index, ink, lit, cell, rows }
    }

    fn at(&self, x: usize, y: usize) -> u8 {
        let fy = y as f32;
        let Some(&(bx, w, top, spire)) = self.index.get(x).and_then(|&i| self.houses.get(i as usize)) else { return 0 };
        let mid = bx as f32 + w as f32 / 2.0;
        // Un'antenna, o un serbatoio d'acqua sul tetto.
        let antenna = spire && (x as f32 - mid).abs() < 1.5 && fy > top - 26.0;
        let tank = !spire && w > 60 && (x as f32 - mid - 10.0).abs() < 9.0 && fy > top - 16.0 && (fy < top - 4.0 || ((x as f32 - mid - 10.0).abs() > 6.0 && (x as i32 % 5) < 2));
        if fy < top && !antenna && !tank {
            return 0;
        }
        let (sx, sy, one) = self.cell;
        let (lx, ly) = (x - bx, (y as i32 - top as i32).max(0) as usize);
        let (cx, cy, wx, wy) = (lx % sx, ly % sy, lx / sx, ly / sy);
        if fy >= top && cx >= sx / 3 && cx < sx * 2 / 3 + 1 && cy >= sy / 3 && cy < sy * 4 / 5 && lx > 3 && lx + 3 < w && h(wx + bx * 3, wy).is_multiple_of(one) {
            return self.lit.at((h(wx, wy + bx) % 100) as f32 / 100.0);
        }
        // Più chiari in basso: la foschia della città.
        self.ink.at(fy / (self.rows * TILE) as f32 * 0.9 + dither(x, y) * 0.15)
    }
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

trait SinLite {
    fn sin_lite(self) -> f32;
}
impl SinLite for f32 {
    fn sin_lite(self) -> f32 {
        sinf(self)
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

/// Tile in palette, e gli stessi già in RGB565 per la strada veloce della PPU.
struct Tiles {
    indexed: Vec<u8>,
    direct: Vec<DirectTile>,
    info: Vec<TileInfo>,
}

impl Tiles {
    fn new(indexed: Vec<u8>, pal: &[Rgb565; 256]) -> Self {
        let n = indexed.len() / TILE_BYTES;
        let (mut direct, mut info) = (vec![DirectTile::EMPTY; n], vec![TileInfo::default(); n]);
        DirectTiles::convert(&Tileset::new(&indexed), pal, &mut direct, &mut info);
        Self { indexed, direct, info }
    }

    fn set(&self) -> Tileset<'_> {
        Tileset::new(&self.indexed).with_direct(DirectTiles::from_parts(&self.direct, &self.info))
    }
}

/// Un'immagine di `cols` × `rows` tile, tenendo una volta sola quelli uguali. `flags` va su ogni voce.
fn tiled(cols: usize, rows: usize, flags: u16, at: impl Fn(usize, usize) -> u8) -> (Vec<MapEntry>, Vec<u8>) {
    let (mut map, mut tiles) = (Vec::with_capacity(cols * rows), Vec::new());
    let mut known: BTreeMap<[u8; TILE_BYTES], u16> = BTreeMap::new();
    for row in 0..rows {
        for col in 0..cols {
            let tile: [u8; TILE_BYTES] = core::array::from_fn(|i| at(col * TILE + i % TILE, row * TILE + i / TILE));
            let n = *known.entry(tile).or_insert_with(|| {
                tiles.extend_from_slice(&tile);
                (tiles.len() / TILE_BYTES - 1) as u16
            });
            map.push(MapEntry::with_flags(n.min(0xFFF), flags));
        }
    }
    (map, tiles)
}

/// Un disegno fatto di sprite da 16 × 16: il primo tile, e quanti sprite è largo e alto.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    tile: u16,
    pub cols: i16,
    pub rows: i16,
}

/// Gli sprite di un quadro. Quelli messi prima stanno davanti.
pub struct Cast(pub Vec<Sprite>);

impl Cast {
    /// Mette `piece` con l'angolo in alto a sinistra in (`x`, `y`). Fuori dallo schermo, o oltre i posti, non fa niente.
    pub fn put(&mut self, piece: Piece, x: i32, y: i32, flip: bool, front: bool) {
        for i in 0..piece.cols * piece.rows {
            let (col, row) = (i % piece.cols, i / piece.cols);
            let at = x + 16 * if flip { piece.cols - 1 - col } else { col } as i32;
            let sy = y + 16 * row as i32;
            if self.0.len() < self.0.capacity() && at > -16 && at < W as i32 && sy > -16 && sy < H as i32 {
                let flags = Sprite::VISIBLE | if flip { Sprite::FLIP_X } else { 0 } | if front { Sprite::PRIO } else { 0 };
                self.0.push(Sprite { x: at as i16, y: sy as i16, tile: piece.tile + 4 * i as u16, size: 1, flags });
            }
        }
    }
}

/// Un foglio su cui si disegna uno sprite. Le coordinate sono in punti, col centro del primo in 0,5.
struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Self { w, h, px: vec![0; w * h] }
    }

    fn each(&mut self, ink: impl Fn(f32, f32) -> Option<u8>) {
        for (i, p) in self.px.iter_mut().enumerate() {
            if let Some(c) = ink((i % self.w) as f32 + 0.5, (i / self.w) as f32 + 0.5) {
                *p = c;
            }
        }
    }

    /// `ink` riceve la posizione da -1 a 1 sui due assi.
    fn oval(&mut self, (cx, cy): (f32, f32), (rx, ry): (f32, f32), ink: impl Fn(f32, f32) -> u8) {
        self.each(|x, y| {
            let (u, v) = ((x - cx) / rx, (y - cy) / ry);
            (u * u + v * v <= 1.0).then(|| ink(u, v))
        });
    }

    fn poly(&mut self, p: &[(f32, f32)], ink: impl Fn(f32, f32) -> u8) {
        self.each(|x, y| {
            let mut inside = false;
            for (i, &(ax, ay)) in p.iter().enumerate() {
                let (bx, by) = p[(i + 1) % p.len()];
                inside ^= (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax;
            }
            inside.then(|| ink(x, y))
        });
    }

    fn line(&mut self, (ax, ay): (f32, f32), (bx, by): (f32, f32), thick: f32, ink: u8) {
        let (dx, dy) = (bx - ax, by - ay);
        self.each(|x, y| {
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(0.001)).clamp(0.0, 1.0);
            let (ex, ey) = (x - ax - t * dx, y - ay - t * dy);
            (ex * ex + ey * ey <= thick * thick / 4.0).then_some(ink)
        });
    }

    fn rect(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), ink: impl Fn(f32, f32) -> u8) {
        self.each(|x, y| (x >= x0 && x < x1 && y >= y0 && y < y1).then(|| ink(x, y)));
    }

    /// Un filo scuro attorno a ciò che c'è: stacca il disegno dallo sfondo.
    fn outline(&mut self) {
        let old = self.px.clone();
        let (w, h) = (self.w, self.h);
        for (i, p) in self.px.iter_mut().enumerate().filter(|(i, _)| old[*i] == 0) {
            let (x, y) = (i % w, i / w);
            let near = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
            if near.into_iter().flatten().any(|n| old[n] != 0) {
                *p = EDGE;
            }
        }
    }

    /// Taglia il foglio in sprite e lo aggiunge a `tiles`.
    fn cut(&self, tiles: &mut Vec<u8>) -> Piece {
        let (cols, rows) = (self.w / 16, self.h / 16);
        let tile = (tiles.len() / TILE_BYTES) as u16;
        for i in 0..cols * rows * 4 {
            let (x, y) = (i / 4 % cols * 16 + i % 2 * TILE, i / 4 / cols * 16 + i / 2 % 2 * TILE);
            for line in y..y + TILE {
                tiles.extend_from_slice(&self.px[line * self.w + x..][..TILE]);
            }
        }
        Piece { tile, cols: cols as i16, rows: rows as i16 }
    }

}

/// Luce dall'alto: piena in cima, poca in fondo, con `v` da -1 a 1.
fn top(v: f32) -> f32 {
    0.62 - 0.4 * v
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

fn swimmer(gold: bool, wag: bool) -> Canvas {
    let mut c = Canvas::new(32, 16);
    let ink = if gold { GOLD } else { FISH };
    let t = if wag { 2.0 } else { -2.0 };
    c.poly(&[(9.0, 8.0), (2.0, 2.0 + t), (3.0, 14.0 + t)], |_, _| ink.at(0.4));
    c.oval((17.0, 8.0), (10.0, 5.0), |u, v| ink.at(top(v) + 0.1 - u * 0.1));
    c.poly(&[(15.0, 3.6), (19.0, 1.0), (21.0, 4.0)], |_, _| ink.at(0.5));
    c.oval((23.5, 6.8), (1.4, 1.4), |_, _| EDGE);
    c.oval((23.1, 6.4), (0.5, 0.5), |_, _| WHITE);
    c.outline();
    c
}

fn mouse(step: bool) -> Canvas {
    let mut c = Canvas::new(32, 16);
    c.line((5.0, 11.0), (0.5, if step { 7.0 } else { 9.0 }), 1.0, PINK.at(0.3));
    c.oval((14.0, 10.5), (9.0, 4.8), |_, v| MOUSE.at(top(v)));
    c.poly(&[(20.0, 7.0), (28.0, 11.0), (20.0, 14.0)], |_, _| MOUSE.at(0.7));
    c.oval((19.0, 5.5), (2.8, 2.8), |_, _| PINK.at(0.6));
    c.oval((25.0, 9.5), (0.9, 0.9), |_, _| EDGE);
    c.oval((28.3, 11.0), (0.9, 0.9), |_, _| PINK.at(0.9));
    let (a, b) = if step { (9.0, 17.0) } else { (12.0, 15.0) };
    c.line((a, 14.0), (a - 1.0, 15.5), 1.2, PINK.at(0.4));
    c.line((b, 14.0), (b + 1.0, 15.5), 1.2, PINK.at(0.4));
    c.outline();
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

/// Un piano che scorre: la sua mappa e i suoi tile.
struct Plane {
    map: Vec<MapEntry>,
    tiles: Tiles,
    cols: usize,
    rows: usize,
}

impl Plane {
    fn new(cols: usize, rows: usize, flags: u16, pal: &[Rgb565; 256], at: impl Fn(usize, usize) -> u8) -> Self {
        let (map, tiles) = tiled(cols, rows, flags, at);
        Self { map, tiles: Tiles::new(tiles, pal), cols, rows }
    }

    fn layer(&self) -> Layer<'_> {
        Layer::new(self.tiles.set(), &self.map, self.cols, self.rows)
    }
}

/// Tutti i disegni del gioco.
pub struct Art {
    pub palette: [Rgb565; 256],
    sky: Plane,
    far: Plane,
    mid: Plane,
    near: Plane,
    walk: Plane,
    road: Plane,
    front: Plane,
    /// La strada già pronta per il percorso vettoriale della PPU: la legge riga per riga, ognuna con il suo passo.
    road_map: Vec<u32>,
    road_texels: Vec<u32>,
    road_info: PlaneInfo,
    cast: Tiles,
    pub bin: Piece,
    pub crate_one: Piece,
    pub stack: Piece,
    pub fence: Piece,
    pub ledge: Piece,
    pub hole: Piece,
    pub fish: [Piece; 2],
    pub gold: [Piece; 2],
    pub mouse: [Piece; 2],
    pub lamp: Piece,
    /// Il gatto e il cane.
    pub toons: Toons,
}

/// Le righe della strada, una trasformazione per riga: rifatte a ogni quadro.
pub const ROAD_LINES: usize = (H as i32 - ROAD_TOP) as usize;

impl Art {
    /// Tutto, su un filo solo.
    pub fn new() -> Self {
        Self::with(Toons::new)
    }

    /// Gli sfondi e gli oggetti; poi i personaggi, da `toons`: l'app li fa disegnare intanto all'altro core, e qui li aspetta.
    pub fn with(toons: impl FnOnce() -> Toons) -> Self {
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
        let (len, texels) = PlaneTiles::sizes(&road.layer());
        let (mut road_map, mut road_texels) = (vec![0; len], vec![0; texels]);
        let road_info = PlaneTiles::convert(&road.layer(), &mut road_map, &mut road_texels).expect("la strada è adatta al percorso veloce").info();
        let mut t = Vec::with_capacity(900 * TILE_BYTES);
        let mut cut = |c: Canvas| c.cut(&mut t);
        let (bin, crate_one, stack, fence, ledge, hole) = (cut(bin()), cut(crate_one()), cut(stack()), cut(fence()), cut(ledge()), cut(hole()));
        let fish = [cut(swimmer(false, false)), cut(swimmer(false, true))];
        let gold = [cut(swimmer(true, false)), cut(swimmer(true, true))];
        let mouse = [cut(mouse(false)), cut(mouse(true))];
        let lamp = cut(lamp());
        let toons = toons();
        Self {
            toons,
            cast: Tiles::new(t, &pal),
            palette: pal,
            sky,
            far,
            mid,
            near,
            walk,
            road,
            front,
            road_map,
            road_texels,
            road_info,
            bin,
            crate_one,
            stack,
            fence,
            ledge,
            hole,
            fish,
            gold,
            mouse,
            lamp,
        }
    }

    /// Le righe della strada con la telecamera a `camera`: più in basso, più vicina, più veloce e più larga.
    pub fn road_lines(camera: f32, lines: &mut [AffineLine; ROAD_LINES]) {
        for (i, l) in lines.iter_mut().enumerate() {
            let t = i as f32 / ROAD_LINES as f32;
            let speed = 1.0 + 0.75 * t;
            let zoom = 1.0 / (1.0 + 0.45 * t);
            let u = camera * speed + W as f32 / 2.0 * (1.0 - zoom);
            let whole = u as i32;
            l.u0 = (whole << 16).wrapping_add(((u - whole as f32) * FP_ONE as f32) as i32);
            l.v0 = (i as i32) << 16;
            l.du = (zoom * FP_ONE as f32) as i32;
            l.dv = 0;
        }
    }

    /// I layer, davanti per primo, con la telecamera a `camera` punti dall'inizio del vicolo, spostati di `shake`.
    pub fn layers<'a>(&'a self, camera: f32, shake: (i32, i32), road: &'a [AffineLine; ROAD_LINES]) -> [Option<Layer<'a>>; MAX_LAYERS] {
        let (dx, dy) = shake;
        let at = |p: &'a Plane, speed: f32, top: i32, rows: (i32, i32)| {
            let mut l = p.layer();
            (l.scroll_x, l.scroll_y, l.rows) = ((camera * speed) as i32 - dx, -top - dy, (rows.0.saturating_add(dy), rows.1.saturating_add(dy)));
            l
        };
        let front = at(&self.front, SPEEDS[0], FRONT_TOP, (FRONT_TOP, H as i32));
        let walk = at(&self.walk, 1.0, STREET_TOP, (STREET_TOP, ROAD_TOP));
        let mut road_layer = self.road.layer();
        // SAFETY: mappa, colori e misure vengono dalla stessa `convert` in `new`, e nessuno li tocca più.
        let plane = unsafe { PlaneTiles::from_parts(&self.road_map, &self.road_texels, self.road_info) };
        road_layer.affine = Some(Affine { lines: road, y0: ROAD_TOP + dy, wrap: true, plane: Some(plane) });
        let near = at(&self.near, SPEEDS[1], 0, (i32::MIN, STREET_TOP));
        let mid = at(&self.mid, SPEEDS[2], MID_TOP, (MID_TOP, STREET_TOP));
        let far = at(&self.far, SPEEDS[3], FAR_TOP, (FAR_TOP, FAR_TOP + (FAR_ROWS * TILE) as i32));
        let sky = self.sky.layer();
        [Some(front), Some(walk), Some(road_layer), Some(near), Some(mid), Some(far), Some(sky), None]
    }

    pub fn sprites(&self) -> Tileset<'_> {
        self.cast.set()
    }

    /// Il disegno di una cosa del vicolo, `age` passi dopo che è comparsa. I cani no: sono a cartone animato.
    pub fn thing(&self, kind: Kind, age: u32) -> Option<Piece> {
        Some(match kind {
            Kind::Bin => self.bin,
            Kind::Crate => self.crate_one,
            Kind::Stack => self.stack,
            Kind::Fence => self.fence,
            Kind::Ledge => self.ledge,
            Kind::Dog => return None,
            Kind::Hole => self.hole,
            Kind::Fish => self.fish[(age / 12 % 2) as usize],
            Kind::Gold => self.gold[(age / 10 % 2) as usize],
            Kind::Mouse => self.mouse[(age / 6 % 2) as usize],
            Kind::Lamp => self.lamp,
        })
    }

    /// Tile diversi di ogni piano: la PPU ne tiene al più 4096 per piano.
    pub fn counts(&self) -> [usize; 8] {
        [&self.sky, &self.far, &self.mid, &self.near, &self.walk, &self.road, &self.front].map(|p| p.tiles.info.len()).into_iter().chain([self.cast.info.len()]).collect::<Vec<_>>().try_into().unwrap_or([0; 8])
    }
}

impl Default for Art {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ogni_layer_sta_nei_tile_della_ppu() {
        let a = Art::new();
        std::println!("tile: {:?}", a.counts());
        assert!(a.counts()[..7].iter().all(|&n| n < 4096), "{:?}", a.counts());
    }
}
