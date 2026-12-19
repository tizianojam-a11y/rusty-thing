//! I disegni di Rusty-Cat, tutti fatti qui all'avvio: nessuna immagine da caricare, niente preso da altri giochi.
//!
//! Qui gli attrezzi e ciò che è uguale in ogni mondo: i piani della PPU, gli sprite, la tavolozza comune, pesci e topi.
//! Ogni mondo ([`crate::world`]) disegna i suoi sette piani e i suoi ostacoli, con le tinte sue: dal fondo il cielo
//! (fermo), il lontano e il medio (scorrono piano), il vicino (a metà velocità), il piano dove corre il gatto e quello
//! sotto in prospettiva, le sagome davanti. Il gatto e chi lo insegue sono a cartone animato ([`crate::toon`]).
//!
//! La tavolozza: lo 0 è trasparente; le tinte da 121 a 170 e da 183 a 186 sono comuni, tutte le altre del mondo.

use crate::game::Kind;
use crate::toon::Toons;
use alloc::{collections::BTreeMap, vec, vec::Vec};
use rusty_fx::hash;
use rusty_fx::math::sinf;
use rusty_ppu::{Affine, AffineLine, DirectTile, DirectTiles, FP_ONE, Layer, MAX_LAYERS, MapEntry, PlaneInfo, PlaneTiles, Rgb565, Sprite, TILE, TILE_BYTES, TileInfo, Tileset, rgb};

pub const W: usize = 1024;
pub const H: usize = 600;

/// Dove stanno i layer sullo schermo, dal fondo: cielo, città lontana, palazzi a metà strada, facciate del vicolo,
/// marciapiede, strada in prospettiva, e davanti a tutto le sagome scure che sfrecciano.
pub const FAR_TOP: i32 = 200;
pub(crate) const FAR_ROWS: usize = 32;
pub const MID_TOP: i32 = 112;
pub(crate) const MID_ROWS: usize = 48;
pub(crate) const NEAR_ROWS: usize = 64;
pub const STREET_TOP: i32 = 504;
pub(crate) const STREET_ROWS: usize = 8;
/// La strada: da qui in giù ogni riga scorre un po' più veloce di quella sopra, come vista dall'alto in prospettiva.
pub const ROAD_TOP: i32 = 546;
pub(crate) const ROAD_ROWS: usize = 8;
pub const FRONT_TOP: i32 = 528;
pub(crate) const FRONT_ROWS: usize = 16;
/// Quanto sono larghi i layer che scorrono, in punti: si ripetono.
pub(crate) const FAR_W: usize = 2048;
pub(crate) const MID_W: usize = 2048;
pub(crate) const NEAR_W: usize = 2048;
pub(crate) const STREET_W: usize = 1024;
pub(crate) const FRONT_W: usize = 4096;
/// Velocità di ogni piano rispetto al gatto.
pub const SPEEDS: [f32; 5] = [1.55, 0.5, 0.31, 0.15, 1.0];

pub(crate) type Rgb = (u8, u8, u8);

/// Un colore in più tinte, dalla più scura: la prima, e quante sono.
#[derive(Clone, Copy)]
pub(crate) struct Ink(pub u8, pub u8);

impl Ink {
    pub(crate) fn at(self, light: f32) -> u8 {
        self.0 + (light.clamp(0.0, 0.999) * self.1 as f32) as u8
    }
}

// Le tinte comuni a tutti i mondi.
pub(crate) const GINGER: Ink = Ink(121, 12);
pub(crate) const CREAM: Ink = Ink(133, 4);
pub(crate) const EYE: Ink = Ink(137, 3);
pub(crate) const PINK: Ink = Ink(140, 3);
pub(crate) const DOG: Ink = Ink(143, 8);
pub(crate) const FISH: Ink = Ink(151, 8);
pub(crate) const GOLD: Ink = Ink(159, 6);
pub(crate) const MOUSE: Ink = Ink(165, 6);
pub(crate) const EDGE: u8 = 183;
pub(crate) const VOID: u8 = 184;
pub(crate) const WHITE: u8 = 185;
pub(crate) const RED: u8 = 186;

/// Riempie le tinte di `ink` lungo le fermate `(dove, colore)`.
pub(crate) fn ramp(pal: &mut [Rgb565; 256], ink: Ink, stops: &[(f32, Rgb)]) {
    for i in 0..ink.1 {
        let t = i as f32 / (ink.1 - 1).max(1) as f32;
        let k = stops.iter().rposition(|s| s.0 <= t).unwrap_or(0).min(stops.len() - 2);
        let ((a, from), (b, to)) = (stops[k], stops[k + 1]);
        let f = ((t - a) / (b - a)).clamp(0.0, 1.0);
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f + 0.5) as u8;
        pal[(ink.0 + i) as usize] = rgb(mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2));
    }
}

/// Le tinte comuni: le mette ogni mondo nella sua tavolozza.
pub(crate) fn common(p: &mut [Rgb565; 256]) {
    ramp(p, GINGER, &[(0.0, (90, 30, 8)), (0.45, (220, 100, 28)), (0.8, (255, 160, 70)), (1.0, (255, 214, 150))]);
    ramp(p, CREAM, &[(0.0, (200, 170, 140)), (1.0, (255, 244, 226))]);
    ramp(p, EYE, &[(0.0, (60, 150, 40)), (1.0, (190, 255, 90))]);
    ramp(p, PINK, &[(0.0, (190, 90, 110)), (1.0, (255, 160, 180))]);
    ramp(p, DOG, &[(0.0, (40, 24, 16)), (0.6, (120, 80, 50)), (1.0, (190, 150, 110))]);
    ramp(p, FISH, &[(0.0, (30, 60, 100)), (0.6, (110, 170, 210)), (1.0, (230, 246, 255))]);
    ramp(p, GOLD, &[(0.0, (140, 80, 10)), (0.6, (250, 190, 40)), (1.0, (255, 250, 180))]);
    ramp(p, MOUSE, &[(0.0, (50, 50, 60)), (1.0, (170, 170, 186))]);
    p[EDGE as usize] = rgb(10, 8, 14);
    p[VOID as usize] = rgb(2, 2, 4);
    p[WHITE as usize] = rgb(255, 255, 255);
    p[RED as usize] = rgb(220, 40, 40);
}

/// La soglia 0..1 di Bayer, 8 × 8.
pub(crate) fn dither(x: usize, y: usize) -> f32 {
    (rusty_fx::bayer(x, y) as f32 + 0.5) / 64.0
}

pub(crate) fn h(x: usize, y: usize) -> u32 {
    hash(x as u32, y as u32)
}

pub(crate) trait Lite {
    fn powf_lite(self, e: f32) -> f32;
}
impl Lite for f32 {
    fn powf_lite(self, e: f32) -> f32 {
        libm::powf(self.max(0.0), e)
    }
}

/// Sagome di palazzi con poche finestre accese: la città lontana, e quella a metà strada. `y` dal bordo alto del layer.
pub(crate) struct Skyline {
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
    pub(crate) fn new(seed: usize, width: usize, wide: (u32, u32), tall: (u32, u32), ink: Ink, lit: Ink, cell: (usize, usize, u32), rows: usize) -> Self {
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

    pub(crate) fn at(&self, x: usize, y: usize) -> u8 {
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

pub(crate) trait SinLite {
    fn sin_lite(self) -> f32;
}
impl SinLite for f32 {
    fn sin_lite(self) -> f32 {
        sinf(self)
    }
}

/// Tile in palette, e gli stessi già in RGB565 per la strada veloce della PPU.
pub(crate) struct Tiles {
    indexed: Vec<u8>,
    direct: Vec<DirectTile>,
    info: Vec<TileInfo>,
}

impl Tiles {
    pub(crate) fn new(indexed: Vec<u8>, pal: &[Rgb565; 256]) -> Self {
        let n = indexed.len() / TILE_BYTES;
        let (mut direct, mut info) = (vec![DirectTile::EMPTY; n], vec![TileInfo::default(); n]);
        DirectTiles::convert(&Tileset::new(&indexed), pal, &mut direct, &mut info);
        Self { indexed, direct, info }
    }

    pub(crate) fn set(&self) -> Tileset<'_> {
        Tileset::new(&self.indexed).with_direct(DirectTiles::from_parts(&self.direct, &self.info))
    }
}

/// Un'immagine di `cols` × `rows` tile, tenendo una volta sola quelli uguali. `flags` va su ogni voce.
pub(crate) fn tiled(cols: usize, rows: usize, flags: u16, at: impl Fn(usize, usize) -> u8) -> (Vec<MapEntry>, Vec<u8>) {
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
pub(crate) struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Canvas {
    pub(crate) fn new(w: usize, h: usize) -> Self {
        Self { w, h, px: vec![0; w * h] }
    }

    pub(crate) fn each(&mut self, ink: impl Fn(f32, f32) -> Option<u8>) {
        for (i, p) in self.px.iter_mut().enumerate() {
            if let Some(c) = ink((i % self.w) as f32 + 0.5, (i / self.w) as f32 + 0.5) {
                *p = c;
            }
        }
    }

    /// `ink` riceve la posizione da -1 a 1 sui due assi.
    pub(crate) fn oval(&mut self, (cx, cy): (f32, f32), (rx, ry): (f32, f32), ink: impl Fn(f32, f32) -> u8) {
        self.each(|x, y| {
            let (u, v) = ((x - cx) / rx, (y - cy) / ry);
            (u * u + v * v <= 1.0).then(|| ink(u, v))
        });
    }

    pub(crate) fn poly(&mut self, p: &[(f32, f32)], ink: impl Fn(f32, f32) -> u8) {
        self.each(|x, y| {
            let mut inside = false;
            for (i, &(ax, ay)) in p.iter().enumerate() {
                let (bx, by) = p[(i + 1) % p.len()];
                inside ^= (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax;
            }
            inside.then(|| ink(x, y))
        });
    }

    pub(crate) fn line(&mut self, (ax, ay): (f32, f32), (bx, by): (f32, f32), thick: f32, ink: u8) {
        let (dx, dy) = (bx - ax, by - ay);
        self.each(|x, y| {
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(0.001)).clamp(0.0, 1.0);
            let (ex, ey) = (x - ax - t * dx, y - ay - t * dy);
            (ex * ex + ey * ey <= thick * thick / 4.0).then_some(ink)
        });
    }

    pub(crate) fn rect(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), ink: impl Fn(f32, f32) -> u8) {
        self.each(|x, y| (x >= x0 && x < x1 && y >= y0 && y < y1).then(|| ink(x, y)));
    }

    /// Un filo scuro attorno a ciò che c'è: stacca il disegno dallo sfondo.
    pub(crate) fn outline(&mut self) {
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
    pub(crate) fn cut(&self, tiles: &mut Vec<u8>) -> Piece {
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
pub(crate) fn top(v: f32) -> f32 {
    0.62 - 0.4 * v
}

pub(crate) fn swimmer(gold: bool, wag: bool) -> Canvas {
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

pub(crate) fn mouse(step: bool) -> Canvas {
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

/// Un piano che scorre: la sua mappa e i suoi tile.
pub(crate) struct Plane {
    map: Vec<MapEntry>,
    tiles: Tiles,
    cols: usize,
    rows: usize,
}

impl Plane {
    pub(crate) fn new(cols: usize, rows: usize, flags: u16, pal: &[Rgb565; 256], at: impl Fn(usize, usize) -> u8) -> Self {
        let (map, tiles) = tiled(cols, rows, flags, at);
        Self { map, tiles: Tiles::new(tiles, pal), cols, rows }
    }

    pub(crate) fn layer(&self) -> Layer<'_> {
        Layer::new(self.tiles.set(), &self.map, self.cols, self.rows)
    }
}

/// Ciò che un mondo disegna per sé: tavolozza, i sette piani (cielo, lontano, medio, vicino, piano del gatto, piano sotto,
/// davanti) e gli ostacoli, nell'ordine dei [`Kind`] che sono sprite.
pub(crate) struct Looks {
    pub palette: [Rgb565; 256],
    pub planes: [Plane; 7],
    pub bin: Canvas,
    pub crate_one: Canvas,
    pub stack: Canvas,
    pub fence: Canvas,
    pub ledge: Canvas,
    pub hole: Canvas,
    pub lamp: Canvas,
}

/// Lo scenario di un mondo, pronto per la PPU.
pub struct Scene {
    pub palette: [Rgb565; 256],
    sky: Plane,
    far: Plane,
    mid: Plane,
    near: Plane,
    walk: Plane,
    road: Plane,
    front: Plane,
    /// Il piano sotto, già pronto per il percorso vettoriale della PPU: lo legge riga per riga, ognuna con il suo passo.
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
}

impl Scene {
    pub(crate) fn new(looks: Looks) -> Self {
        let Looks { palette: pal, planes, bin, crate_one, stack, fence, ledge, hole, lamp } = looks;
        let [sky, far, mid, near, walk, road, front] = planes;
        let (len, texels) = PlaneTiles::sizes(&road.layer());
        let (mut road_map, mut road_texels) = (vec![0; len], vec![0; texels]);
        let road_info = PlaneTiles::convert(&road.layer(), &mut road_map, &mut road_texels).expect("il piano sotto è adatto al percorso veloce").info();
        let mut t = Vec::with_capacity(900 * TILE_BYTES);
        let mut cut = |c: Canvas| c.cut(&mut t);
        let (bin, crate_one, stack, fence, ledge, hole) = (cut(bin), cut(crate_one), cut(stack), cut(fence), cut(ledge), cut(hole));
        let fish = [cut(swimmer(false, false)), cut(swimmer(false, true))];
        let gold = [cut(swimmer(true, false)), cut(swimmer(true, true))];
        let mouse = [cut(mouse(false)), cut(mouse(true))];
        let lamp = cut(lamp);
        Self { cast: Tiles::new(t, &pal), palette: pal, sky, far, mid, near, walk, road, front, road_map, road_texels, road_info, bin, crate_one, stack, fence, ledge, hole, fish, gold, mouse, lamp }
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
        let far = at(&self.far, SPEEDS[3], FAR_TOP, (FAR_TOP, FAR_TOP + (self.far.rows * TILE) as i32));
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

/// Le righe della strada, una trasformazione per riga: rifatte a ogni quadro.
pub const ROAD_LINES: usize = (H as i32 - ROAD_TOP) as usize;


/// Tutti i disegni del gioco: lo scenario del mondo di adesso, e i personaggi.
pub struct Art {
    pub scene: Scene,
    pub toons: Toons,
}

impl Art {
    /// Tutto, su un filo solo, nel primo mondo.
    pub fn new() -> Self {
        Self::with(0, Toons::new)
    }

    /// Lo scenario del mondo `world`; poi i personaggi, da `toons`: l'app li fa disegnare intanto all'altro core, e qui li
    /// aspetta.
    pub fn with(world: u8, toons: impl FnOnce() -> Toons) -> Self {
        let scene = crate::world::scene(world);
        let mut toons = toons();
        if world == 1 {
            toons.foe = crate::toon::Critter::crow();
        }
        Self { scene, toons }
    }

    pub fn palette(&self) -> &[Rgb565; 256] {
        &self.scene.palette
    }

    pub fn road_lines(camera: f32, lines: &mut [AffineLine; ROAD_LINES]) {
        Scene::road_lines(camera, lines)
    }

    pub fn layers<'a>(&'a self, camera: f32, shake: (i32, i32), road: &'a [AffineLine; ROAD_LINES]) -> [Option<Layer<'a>>; MAX_LAYERS] {
        self.scene.layers(camera, shake, road)
    }

    pub fn sprites(&self) -> Tileset<'_> {
        self.scene.sprites()
    }

    pub fn thing(&self, kind: Kind, age: u32) -> Option<Piece> {
        self.scene.thing(kind, age)
    }

    pub fn counts(&self) -> [usize; 8] {
        self.scene.counts()
    }
}

impl Default for Art {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ogni_layer_sta_nei_tile_della_ppu() {
        for world in 0..crate::game::WORLDS as u8 {
            let s = crate::world::scene(world);
            std::println!("mondo {world}, tile: {:?}", s.counts());
            assert!(s.counts()[..7].iter().all(|&n| n < 4096), "{:?}", s.counts());
        }
    }
}
