//! I disegni, tutti fatti qui all'avvio: nessuna immagine da caricare, e niente preso dall'originale del 1982.
//!
//! Lo sfondo è un layer solo e opaco, tagliato in tile di cui si tengono solo quelli diversi. Ciò che si muove è fatto di
//! sprite da 16 × 16 messi vicini: un [`Piece`].

use crate::game::{GROUND, W, sin};
use alloc::{collections::BTreeMap, vec, vec::Vec};
use rusty_ppu::{DirectTile, DirectTiles, Layer, MapEntry, Rgb565, Sprite, TILE, TILE_BYTES, TileInfo, Tileset, rgb};

const COLS: usize = W as usize / TILE;
const ROWS: usize = 600 / TILE;

type Rgb = (u8, u8, u8);

/// Un colore in più tinte, dalla più scura: la prima, e quante sono.
#[derive(Clone, Copy)]
struct Ink(u8, u8);

impl Ink {
    /// `light` da 0 a 1.
    fn at(self, light: f32) -> u8 {
        self.0 + (light.clamp(0.0, 0.999) * self.1 as f32) as u8
    }
}

/// Dall'alto all'orizzonte. Sono colori che lo schermo sa fare esatti, e i passi fra l'uno e l'altro li fa la retinatura: con più
/// tinte, ognuna arrotondata per conto suo, il blu scuro tirava al verde.
const DUSK: [Rgb; 14] = [
    (8, 12, 16),
    (8, 12, 24),
    (16, 20, 32),
    (16, 20, 40),
    (24, 28, 48),
    (32, 28, 48),
    (48, 36, 56),
    (64, 40, 56),
    (88, 48, 48),
    (112, 56, 48),
    (136, 64, 40),
    (160, 76, 40),
    (184, 92, 40),
    (200, 104, 40),
];
const SKY: Ink = Ink(1, DUSK.len() as u8);
const FAR: u8 = 57;
const NEAR: u8 = 58;
const RIM: u8 = 59;
const SOIL: Ink = Ink(60, 8);
const MOON: Ink = Ink(68, 4);
const STEEL: Ink = Ink(72, 8);
const RUST: Ink = Ink(80, 8);
const IVORY: Ink = Ink(88, 8);
const GLASS: Ink = Ink(96, 4);
const FIRE: Ink = Ink(100, 8);
const SMOKE: Ink = Ink(108, 4);
const OLIVE: Ink = Ink(112, 4);
const EDGE: u8 = 116;

/// Riempie le tinte di `ink` lungo le fermate `(dove, colore)`.
fn ramp(pal: &mut [Rgb565; 256], ink: Ink, stops: &[(f32, Rgb)]) {
    for i in 0..ink.1 {
        let t = i as f32 / (ink.1 - 1) as f32;
        let k = stops.iter().rposition(|s| s.0 <= t).unwrap_or(0).min(stops.len() - 2);
        let ((a, from), (b, to)) = (stops[k], stops[k + 1]);
        let f = ((t - a) / (b - a)).clamp(0.0, 1.0);
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f + 0.5) as u8;
        pal[(ink.0 + i) as usize] = rgb(mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2));
    }
}

fn palette() -> [Rgb565; 256] {
    let mut p = [0; 256];
    for (i, (r, g, b)) in DUSK.into_iter().enumerate() {
        p[SKY.0 as usize + i] = rgb(r, g, b);
    }
    (p[FAR as usize], p[NEAR as usize], p[RIM as usize]) = (rgb(44, 30, 38), rgb(20, 16, 22), rgb(120, 64, 38));
    ramp(&mut p, SOIL, &[(0.0, (10, 9, 10)), (1.0, (46, 32, 26))]);
    ramp(&mut p, MOON, &[(0.0, (110, 104, 104)), (1.0, (251, 235, 211))]);
    ramp(&mut p, STEEL, &[(0.0, (34, 42, 56)), (0.6, (104, 120, 146)), (1.0, (190, 204, 226))]);
    ramp(&mut p, RUST, &[(0.0, (84, 26, 10)), (0.6, (232, 80, 26)), (1.0, (249, 160, 63))]);
    ramp(&mut p, IVORY, &[(0.0, (112, 92, 80)), (1.0, (251, 235, 211))]);
    ramp(&mut p, GLASS, &[(0.0, (30, 70, 92)), (1.0, (150, 226, 240))]);
    ramp(&mut p, FIRE, &[(0.0, (110, 26, 12)), (0.5, (240, 110, 28)), (1.0, (255, 244, 190))]);
    ramp(&mut p, SMOKE, &[(0.0, (36, 32, 36)), (1.0, (96, 86, 88))]);
    ramp(&mut p, OLIVE, &[(0.0, (58, 62, 40)), (1.0, (150, 152, 104))]);
    p[EDGE as usize] = rgb(12, 12, 18);
    p
}

/// La soglia 0..1 di Bayer, 8 × 8: mescola due tinte vicine senza che si veda la riga fra l'una e l'altra.
fn dither(x: usize, y: usize) -> f32 {
    let (mut v, q) = (0, x ^ y);
    for bit in 0..3 {
        v |= (q >> bit & 1) << (5 - 2 * bit) | (y >> bit & 1) << (4 - 2 * bit);
    }
    (v as f32 + 0.5) / 64.0
}

fn hash(x: usize, y: usize) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^ h >> 13
}

/// I due crinali, colonna per colonna.
fn ridges() -> Vec<(f32, f32)> {
    let wave = |x: usize, k: f32, p: f32| sin(x as f32 * k + p);
    (0..W as usize)
        .map(|x| {
            let far = 462.0 + 16.0 * wave(x, 0.0071, 1.0) + 8.0 * wave(x, 0.019, 0.4) + 3.0 * wave(x, 0.047, 2.0);
            let near = 510.0 + 10.0 * wave(x, 0.0093, 4.0) + 5.0 * wave(x, 0.027, 1.1) + 1.6 * wave(x, 0.11, 0.0);
            (far, near)
        })
        .collect()
}

/// Il colore dello sfondo in un punto.
fn backdrop(x: usize, y: usize, (far, near): (f32, f32)) -> u8 {
    let fy = y as f32;
    if fy >= GROUND {
        let deep = (fy - GROUND) / (600.0 - GROUND);
        return match y - GROUND as usize {
            0 | 1 => RIM,
            // Qualche sasso, che si ripete ogni 256 punti.
            _ if hash(x % 256 / 3, y / 2).is_multiple_of(61) => SOIL.at(0.95),
            _ => SOIL.at(0.8 - 0.8 * deep + dither(x, y) / 8.0),
        };
    }
    if fy >= near {
        return NEAR;
    }
    if fy >= far {
        return FAR;
    }
    let (dx, dy) = (x as f32 - 196.0, fy - 250.0);
    let moon = dx * dx + dy * dy;
    if moon < 22.0 * 22.0 && (dx + 10.0) * (dx + 10.0) + (dy + 5.0) * (dy + 5.0) > 21.0 * 21.0 {
        return MOON.at(0.5 + dx / 40.0);
    }
    if y < 330 && hash(x, y).is_multiple_of(2300) {
        return MOON.at((hash(y, x) % 100) as f32 / 100.0 - 0.1);
    }
    let mut tone = tone(fy);
    if moon < 60.0 * 60.0 {
        tone += 1.6 * (1.0 - moon / 3600.0);
    }
    shade(tone, x, y)
}

/// Il cielo senza niente davanti, a quell'altezza.
fn tone(fy: f32) -> f32 {
    let t = fy / 490.0;
    t * (0.55 + 0.45 * t) * (SKY.1 - 1) as f32
}

fn shade(tone: f32, x: usize, y: usize) -> u8 {
    SKY.0 + (tone + dither(x, y)).clamp(0.0, SKY.1 as f32 - 0.01) as u8
}

/// Dove stanno le nuvole: una striscia che si ripete ogni [`CLOUD_W`] punti, e scorre sopra il cielo.
pub const CLOUDS: (i32, i32) = (312, 432);
const CLOUD_W: usize = 512;
/// Dove finisce la striscia lontana e comincia quella vicina.
pub const CLOUD_SPLIT: i32 = (CLOUDS.0 + CLOUDS.1) / 2;
/// Righe di tile della striscia: una in più, vuota, perché siano una potenza di due.
const CLOUD_ROWS: usize = 16;

/// Un punto della striscia: la tinta del cielo scurita dalla nuvola, o 0 dove si vede il cielo dietro.
fn cloud(x: usize, y: usize) -> u8 {
    let fy = y as f32;
    if !(CLOUDS.0 as f32..CLOUDS.1 as f32).contains(&fy) {
        return 0;
    }
    let u = x as f32 * core::f32::consts::TAU / CLOUD_W as f32;
    let shape = sin(u + fy * 0.09) + sin(u * 2.0 - fy * 0.06 + 1.7) + 0.7 * sin(u + fy * 0.37 + 0.5);
    // Due strisce che scorrono a velocità diverse: ogni nuvola sfuma prima del bordo della sua, o la si vedrebbe tagliata.
    let (top, bottom) = if y < CLOUD_SPLIT as usize { (CLOUDS.0, CLOUD_SPLIT) } else { (CLOUD_SPLIT, CLOUDS.1) };
    let fade = ((fy - top as f32) * (bottom as f32 - fy) / 500.0).clamp(0.0, 1.0);
    let thick = (shape - 0.7).clamp(0.0, 1.0) * 2.2 * fade;
    let (clear, cloudy) = (shade(tone(fy), x, y), shade(tone(fy) - thick, x, y));
    if cloudy == clear { 0 } else { cloudy }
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

/// Un disegno fatto di sprite da 16 × 16: il primo tile, e quanti sprite è largo e alto.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    tile: u16,
    cols: i16,
    rows: i16,
}

/// Gli sprite di un quadro. Quelli messi prima stanno davanti.
pub struct Cast(pub Vec<Sprite>);

impl Cast {
    /// Mette `piece` con l'angolo in (`x`, `y`). Oltre i posti della PPU, o fuori dallo schermo, non fa niente.
    pub fn put(&mut self, piece: Piece, x: f32, y: f32, flip: bool) {
        for i in 0..piece.cols * piece.rows {
            let (col, row) = (i % piece.cols, i / piece.cols);
            let at = x as i16 + 16 * if flip { piece.cols - 1 - col } else { col };
            if self.0.len() < self.0.capacity() && at > -16 && at < W as i16 {
                let flags = Sprite::VISIBLE | if flip { Sprite::FLIP_X } else { 0 };
                self.0.push(Sprite { x: at, y: y as i16 + 16 * row, tile: piece.tile + 4 * i as u16, size: 1, flags });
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
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (ex, ey) = (x - ax - t * dx, y - ay - t * dy);
            (ex * ex + ey * ey <= thick * thick / 4.0).then_some(ink)
        });
    }

    /// Un filo scuro attorno a ciò che c'è: stacca il disegno dal cielo.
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
    fn cut(self, tiles: &mut Vec<u8>) -> Piece {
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
    0.55 - 0.45 * v
}

/// Verso destra. Le due figure si alternano: le pale viste larghe, e di taglio.
fn heli(wide: bool) -> Canvas {
    let mut c = Canvas::new(64, 32);
    c.poly(&[(30.0, 13.0), (5.0, 11.0), (5.0, 14.0), (28.0, 22.0)], |_, y| STEEL.at(1.0 - (y - 8.0) / 16.0));
    c.poly(&[(1.0, 4.0), (6.0, 4.0), (11.0, 13.0), (4.0, 14.0)], |_, _| RUST.at(0.6));
    c.oval((39.0, 18.0), (16.0, 8.0), |_, v| STEEL.at(top(v)));
    c.oval((47.0, 16.5), (7.0, 5.0), |u, v| GLASS.at(top(v) - u * 0.3));
    c.poly(&[(30.0, 14.0), (38.0, 14.0), (38.0, 24.0), (31.0, 24.0)], |_, _| EDGE);
    c.line((24.0, 23.5), (46.0, 25.0), 2.0, RUST.at(0.7));
    c.line((33.0, 25.0), (31.0, 29.0), 1.4, STEEL.at(0.4));
    c.line((45.0, 25.0), (47.0, 29.0), 1.4, STEEL.at(0.4));
    c.line((26.0, 29.5), (53.0, 29.5), 1.6, STEEL.at(0.7));
    c.line((39.0, 5.0), (39.0, 11.0), 3.0, STEEL.at(0.5));
    c.outline();
    let (a, b) = if wide { (15.0, 63.0) } else { (29.0, 49.0) };
    c.line((a, 4.5), (b, 4.5), 1.8, IVORY.at(if wide { 0.5 } else { 0.9 }));
    let tail = if wide { ((3.0, 4.0), (3.0, 18.0)) } else { ((0.0, 11.0), (8.0, 11.0)) };
    c.line(tail.0, tail.1, 1.3, IVORY.at(0.7));
    c
}

/// Verso destra, con la fiamma lunga o corta.
fn jet(long: bool) -> Canvas {
    let mut c = Canvas::new(64, 32);
    c.poly(&[(6.0, 4.0), (12.0, 4.0), (24.0, 13.0), (8.0, 13.0)], |_, _| RUST.at(0.6));
    c.poly(&[(63.0, 18.0), (46.0, 12.0), (14.0, 12.0), (7.0, 14.0), (7.0, 20.0), (42.0, 21.5)], |_, y| STEEL.at(1.0 - (y - 11.0) / 12.0));
    c.oval((43.0, 13.0), (8.0, 3.5), |_, v| GLASS.at(top(v)));
    c.poly(&[(40.0, 17.0), (20.0, 26.0), (13.0, 26.0), (22.0, 17.0)], |_, y| STEEL.at(0.5 - (y - 17.0) / 30.0));
    c.outline();
    let end = if long { 1.0 } else { 4.0 };
    c.poly(&[(6.0, 14.5), (end, 17.0), (6.0, 19.5)], |x, _| FIRE.at(x / 7.0));
    c
}

/// Come sta un uomo.
#[derive(Clone, Copy)]
enum Pose {
    Hang,
    Stand,
    Run(bool),
}

fn man(pose: Pose) -> Canvas {
    let mut c = Canvas::new(16, 32);
    let (cloth, limb) = (OLIVE.at(0.9), OLIVE.at(0.5));
    let legs = match pose {
        Pose::Hang => [(6.0, 29.0), (10.5, 30.0)],
        Pose::Stand => [(5.5, 31.0), (10.5, 31.0)],
        Pose::Run(false) => [(3.0, 29.0), (12.5, 31.0)],
        Pose::Run(true) => [(7.0, 31.0), (9.5, 29.0)],
    };
    for foot in legs {
        c.line((8.0, 23.0), foot, 3.0, limb);
    }
    c.line((8.0, 16.0), (8.0, 22.0), 6.0, cloth);
    let hands = match pose {
        Pose::Hang => [(2.5, 9.5), (13.5, 9.5)],
        _ => [(5.0, 21.0), (12.5, 18.5)],
    };
    for hand in hands {
        c.line((8.0, 15.5), hand, 2.4, limb);
    }
    if !matches!(pose, Pose::Hang) {
        c.line((5.0, 21.5), (14.5, 16.5), 1.6, STEEL.at(0.8));
    }
    c.oval((8.0, 11.0), (3.0, 3.2), |_, _| IVORY.at(0.8));
    c.poly(&[(4.5, 10.5), (5.0, 8.0), (8.0, 7.0), (11.0, 8.0), (11.5, 10.5)], |_, _| RUST.at(0.55));
    c.outline();
    c
}

fn chute() -> Canvas {
    let mut c = Canvas::new(32, 32);
    for x in [1.5, 8.0, 24.0, 30.5] {
        c.line((x, 17.0), (16.0, 31.5), 1.0, IVORY.at(0.35));
    }
    c.each(|x, y| {
        let (u, v) = ((x - 16.0) / 15.5, (y - 18.0) / 17.0);
        // Cinque spicchi, stretti ai lati come su una cupola, e l'orlo ad archetti.
        let wide = rusty_fx::math::sqrtf((1.0 - v * v).max(0.01));
        let slice = (libm::asinf((u / wide).clamp(-1.0, 1.0)) / core::f32::consts::PI + 0.5) * 5.0;
        let part = slice - slice as i32 as f32 - 0.5;
        (u * u + v * v <= 1.0 && y < 17.5 + 12.0 * part * part).then(|| {
            let light = 1.0 - 0.18 * (u + 1.0) - part * part + v * 0.1;
            if slice as i32 % 2 == 0 { IVORY.at(light) } else { RUST.at(light * 0.85) }
        })
    });
    c.outline();
    c
}

fn torn() -> Canvas {
    let mut c = Canvas::new(16, 32);
    c.line((8.0, 31.5), (7.0, 20.0), 1.0, IVORY.at(0.35));
    let rag = [(7.0, 22.0), (4.0, 15.0), (6.0, 9.0), (4.0, 2.0), (8.0, 5.0), (12.0, 1.0), (10.0, 9.0), (12.0, 15.0)];
    c.poly(&rag, |x, _| if x as i32 % 4 < 2 { IVORY.at(0.8) } else { RUST.at(0.5) });
    c.outline();
    c
}

fn bomb() -> Canvas {
    let mut c = Canvas::new(16, 32);
    c.poly(&[(3.5, 5.0), (12.5, 5.0), (9.5, 14.0), (6.5, 14.0)], |_, _| RUST.at(0.5));
    c.oval((8.0, 17.0), (4.5, 9.5), |u, _| STEEL.at(0.7 - u * 0.4));
    c.line((4.0, 19.5), (12.0, 19.5), 2.0, RUST.at(0.8));
    c.outline();
    c
}

fn puff(age: usize) -> Canvas {
    let mut c = Canvas::new(16, 16);
    let r = [4.5, 6.5, 6.0, 5.0, 4.0, 2.6][age];
    c.oval((8.0, 8.0), (r, r), |u, v| {
        let heat = 1.2 - age as f32 * 0.2 - (u * u + v * v) * 0.5;
        if age < 4 { FIRE.at(heat) } else { SMOKE.at(1.6 - age as f32 * 0.25) }
    });
    c
}

fn shard(turn: usize) -> Canvas {
    let mut c = Canvas::new(16, 16);
    let p = [0.0, 2.3, 3.6].map(|b| {
        let a = turn as f32 * 0.8 + b;
        (8.0 + 4.2 * sin(a), 8.0 + 4.2 * sin(a + 1.571))
    });
    c.poly(&p, |_, _| if turn.is_multiple_of(2) { STEEL.at(0.7) } else { RUST.at(0.5) });
    c
}

/// La base del cannone, larga 96 e alta 64, intera o dopo l'esplosione.
fn bunker(whole: bool) -> Canvas {
    let mut c = Canvas::new(96, 64);
    if !whole {
        let wreck = [(4.0, 64.0), (9.0, 44.0), (20.0, 49.0), (27.0, 34.0), (36.0, 46.0), (46.0, 40.0), (54.0, 51.0), (66.0, 37.0), (74.0, 48.0), (86.0, 45.0), (92.0, 64.0)];
        c.poly(&wreck, |x, y| if hash(x as usize / 3, y as usize / 3).is_multiple_of(9) { FIRE.at(0.35) } else { STEEL.at(0.3 - (y - 34.0) / 120.0) });
        c.outline();
        return c;
    }
    c.oval((48.0, 25.0), (24.0, 20.0), |u, v| STEEL.at(0.5 - 0.3 * v - 0.25 * u));
    c.poly(&[(4.0, 64.0), (13.0, 23.0), (83.0, 23.0), (92.0, 64.0)], |x, y| STEEL.at(0.62 - (y - 23.0) / 90.0 - (x - 48.0) / 260.0));
    c.poly(&[(13.0, 23.0), (83.0, 23.0), (84.0, 27.0), (12.0, 27.0)], |_, _| RUST.at(0.7));
    for x in [30.0, 48.0, 66.0] {
        c.line((x - 5.0, 38.0), (x + 5.0, 38.0), 5.0, EDGE);
        c.line((x - 4.0, 38.0), (x + 4.0, 38.0), 2.0, FIRE.at(0.75));
    }
    c.line((8.0, 51.0), (88.0, 51.0), 1.0, STEEL.at(0.15));
    c.outline();
    c
}

/// Tutti i disegni del gioco.
pub struct Art {
    pub palette: [Rgb565; 256],
    map: Vec<MapEntry>,
    back: Tiles,
    cloud_map: Vec<MapEntry>,
    clouds: Tiles,
    cast: Tiles,
    pub heli: [Piece; 2],
    pub jet: [Piece; 2],
    pub hang: Piece,
    pub stand: Piece,
    pub run: [Piece; 2],
    pub chute: Piece,
    pub torn: Piece,
    pub bomb: Piece,
    pub puff: [Piece; 6],
    pub shard: [Piece; 4],
    pub bunker: Piece,
    pub ruin: Piece,
}

impl Default for Art {
    fn default() -> Self {
        Self::new()
    }
}

impl Art {
    pub fn new() -> Self {
        let palette = palette();
        let (map, back) = background();
        let (cloud_map, clouds) = tiled(CLOUD_W / TILE, CLOUD_ROWS, |x, y| cloud(x, y + CLOUDS.0 as usize));
        let mut t = Vec::with_capacity(220 * TILE_BYTES);
        let mut cut = |c: Canvas| c.cut(&mut t);
        let (heli, jet) = ([true, false].map(|w| cut(heli(w))), [true, false].map(|l| cut(jet(l))));
        let (hang, stand, run) = (cut(man(Pose::Hang)), cut(man(Pose::Stand)), [false, true].map(|s| cut(man(Pose::Run(s)))));
        let (chute, torn, bomb) = (cut(chute()), cut(torn()), cut(bomb()));
        let (puff, shard) = (core::array::from_fn(|i| cut(puff(i))), core::array::from_fn(|i| cut(shard(i))));
        let (bunker, ruin) = (cut(bunker(true)), cut(bunker(false)));
        Self { back: Tiles::new(back, &palette), cloud_map, clouds: Tiles::new(clouds, &palette), cast: Tiles::new(t, &palette), palette, map, heli, jet, hang, stand, run, chute, torn, bomb, puff, shard, bunker, ruin }
    }

    pub fn layer(&self) -> Layer<'_> {
        Layer::new(self.back.set(), &self.map, COLS, ROWS)
    }

    /// Le nuvole fra le righe `rows`, spostate di `drift` punti verso destra. Due strisce a velocità diverse sembrano lontane
    /// e vicine.
    pub fn clouds(&self, rows: (i32, i32), drift: i32) -> Layer<'_> {
        let mut l = Layer::new(self.clouds.set(), &self.cloud_map, CLOUD_W / TILE, CLOUD_ROWS);
        (l.scroll_x, l.scroll_y, l.rows) = (-drift, -CLOUDS.0, rows);
        l
    }

    pub fn sprites(&self) -> Tileset<'_> {
        self.cast.set()
    }

    /// Quanti tile diversi ha lo sfondo.
    pub fn count(&self) -> usize {
        self.back.info.len()
    }
}

/// Lo sfondo, un tile per volta: l'immagine intera non esiste mai.
fn background() -> (Vec<MapEntry>, Vec<u8>) {
    let ridges = ridges();
    tiled(COLS, ROWS, |x, y| backdrop(x, y, ridges[x]))
}

/// Un'immagine di `cols` × `rows` tile, tenendo una volta sola quelli uguali.
fn tiled(cols: usize, rows: usize, at: impl Fn(usize, usize) -> u8) -> (Vec<MapEntry>, Vec<u8>) {
    let (mut map, mut tiles) = (Vec::with_capacity(cols * rows), Vec::new());
    let mut known: BTreeMap<[u8; TILE_BYTES], u16> = BTreeMap::new();
    for row in 0..rows {
        for col in 0..cols {
            let tile: [u8; TILE_BYTES] = core::array::from_fn(|i| at(col * TILE + i % TILE, row * TILE + i / TILE));
            let n = *known.entry(tile).or_insert_with(|| {
                tiles.extend_from_slice(&tile);
                (tiles.len() / TILE_BYTES - 1) as u16
            });
            map.push(MapEntry::new(n));
        }
    }
    (map, tiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_sfondo_sta_in_pochi_tile() {
        let a = Art::new();
        std::println!("sfondo: {} tile diversi su {}, sprite: {} tile", a.count(), a.map.len(), a.cast.info.len());
        assert!(a.count() < 2600);
        assert!(a.back.info.iter().all(|i| i.opaque == 0xFF), "lo sfondo copre tutto");
    }

    #[test]
    fn gli_sprite_di_un_disegno_girato_stanno_al_rovescio() {
        let a = Art::new();
        let mut c = Cast(Vec::with_capacity(16));
        c.put(a.jet[0], 100.0, 50.0, false);
        c.put(a.jet[0], 100.0, 50.0, true);
        assert_eq!((c.0[0].x, c.0[3].x, c.0[8].x, c.0[11].x), (100, 148, 148, 100));
        assert_eq!(c.0[4].y, 66);
        c.put(a.jet[0], 0.0, 0.0, false);
        assert_eq!(c.0.len(), 16, "i posti sono contati");
    }
}
