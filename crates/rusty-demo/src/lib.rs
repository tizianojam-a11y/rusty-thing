//! Le scene dimostrative della PPU: asset procedurali, nessun file esterno.
//! Le usano il simulatore (finestra e benchmark) e il firmware `fw/demo` sulla scheda.
//!
//! [`Demo::update`] avanza lo stato, [`Demo::scene`] lo descrive alla PPU: separati, così sulla
//! scheda due core possono comporre insieme righe diverse della stessa scena.

#![no_std]

extern crate alloc;

use alloc::{vec, vec::Vec};
use rusty_hal::TouchPoint;
use rusty_ppu::*;

/// Lato in tile della pista Mode 7 (128 tile = 1024 px: potenza di due, wrap a maschera).
const TRACK: usize = 128;
/// Riga dello schermo su cui sta l'orizzonte della scena Mode 7.
const HORIZON: usize = 220;
/// Prima riga sotto l'orizzonte disegnata dal pavimento: le primissime sono solo moiré.
const FLOOR_FIRST_ROW: usize = 2;
/// Navicelle che girano attorno al dito, e raggio del cerchio in pixel.
const RING: usize = 8;
const RING_RADIUS: f32 = 64.0;
const CAM_HEIGHT: f32 = 96.0;
const CAM_FOCAL: f32 = 300.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SceneKind {
    /// Tre layer in parallasse e 200 sprite 16×16.
    Parallax,
    /// Cielo, pavimento affine in prospettiva e una squadriglia di sprite.
    Mode7,
}

impl SceneKind {
    pub const ALL: [SceneKind; 2] = [SceneKind::Parallax, SceneKind::Mode7];

    pub fn name(self) -> &'static str {
        match self {
            SceneKind::Parallax => "parallasse",
            SceneKind::Mode7 => "mode7",
        }
    }
}

/// Seno in singola precisione, errore sotto 0,0002. `libm::sinf` calcola in doppia, che il P4
/// deve emulare: qui il seno serve centinaia di volte a frame.
fn sin(x: f32) -> f32 {
    use core::f32::consts::{FRAC_PI_2, PI, TAU};
    let turns = x / TAU;
    let mut a = (turns - (turns + if turns < 0.0 { -0.5 } else { 0.5 }) as i32 as f32) * TAU;
    if a > FRAC_PI_2 {
        a = PI - a;
    } else if a < -FRAC_PI_2 {
        a = -PI - a;
    }
    let a2 = a * a;
    a * (1.0 - a2 / 6.0 * (1.0 - a2 / 20.0 * (1.0 - a2 / 42.0)))
}

fn cos(x: f32) -> f32 {
    sin(x + core::f32::consts::FRAC_PI_2)
}

/// Un tileset in RGB565, per il percorso veloce della PPU.
fn convert(tiles: &[u8], pal: &[Rgb565; 256]) -> (Vec<DirectTile>, Vec<TileInfo>) {
    let n = tiles.len() / TILE_BYTES;
    let (mut direct, mut info) = (vec![DirectTile::EMPTY; n], vec![TileInfo::default(); n]);
    DirectTiles::convert(&Tileset::new(tiles), pal, &mut direct, &mut info);
    (direct, info)
}

pub struct Demo {
    kind: SceneKind,
    frame: u32,
    w: usize,
    h: usize,
    pal: [Rgb565; 256],
    tiles: Vec<u8>,
    /// I tile dei layer già in RGB565, per il percorso veloce della PPU.
    direct: Vec<DirectTile>,
    direct_info: Vec<TileInfo>,
    sprite_tiles: Vec<u8>,
    sprite_direct: Vec<DirectTile>,
    sprite_info: Vec<TileInfo>,
    sky: Vec<MapEntry>,
    wall: Vec<MapEntry>,
    ground: Vec<MapEntry>,
    track: Vec<MapEntry>,
    /// La pista convertita in tabelle, per il percorso veloce del Mode 7.
    plane_map: Vec<u32>,
    plane_texels: Vec<u32>,
    plane: PlaneInfo,
    sprites: Vec<Sprite>,
    floor_lines: Vec<AffineLine>,
    cam_x: f32,
    cam_y: f32,
    cam_angle: f32,
}

const SKY_W: usize = 64;
const SKY_H: usize = 64;
const WALL_W: usize = 128;
const WALL_H: usize = 75;

impl Demo {
    pub fn new(w: usize, h: usize) -> Self {
        let mut pal = [0u16; 256];
        pal[1] = rgb(40, 60, 120); // cielo
        pal[2] = rgb(150, 70, 50); // mattone
        pal[3] = rgb(200, 150, 120); // fuga
        pal[4] = rgb(60, 160, 60); // erba
        pal[5] = rgb(100, 70, 40); // terra
        pal[6] = rgb(255, 255, 220); // stella
        pal[7] = rgb(30, 30, 40); // contorno nave
        pal[8] = rgb(200, 210, 230); // scafo
        pal[9] = rgb(120, 220, 255); // vetro
        pal[10] = rgb(255, 140, 30); // fiamma
        pal[11] = rgb(50, 140, 60); // prato chiaro
        pal[12] = rgb(40, 115, 50); // prato scuro
        pal[13] = rgb(70, 70, 80); // asfalto
        pal[14] = rgb(210, 40, 40); // cordolo rosso
        pal[15] = rgb(235, 235, 235); // cordolo bianco
        pal[16] = rgb(240, 200, 40); // mezzeria

        // Layer di fondo: cielo con stelle.
        let mut sky = vec![MapEntry::new(1); SKY_W * SKY_H];
        let mut seed = 12345u32;
        for e in sky.iter_mut() {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            if (seed >> 16) % 23 == 0 {
                *e = MapEntry::new(6);
            }
        }
        // Layer di mezzo: muro di mattoni a fasce.
        let mut wall = vec![MapEntry::new(0); WALL_W * WALL_H];
        for ty in 40..WALL_H {
            for tx in 0..WALL_W {
                if (tx / 16 + ty / 8) % 3 == 0 {
                    wall[ty * WALL_W + tx] = MapEntry::new(2);
                }
            }
        }
        // Layer davanti: terreno con erba; le ultime righe hanno priorità e passano sopra gli sprite.
        let mut ground = vec![MapEntry::new(0); WALL_W * WALL_H];
        for tx in 0..WALL_W {
            ground[68 * WALL_W + tx] = MapEntry::new(4);
            for ty in 69..WALL_H {
                ground[ty * WALL_W + tx] = MapEntry::with_flags(5, if ty >= 72 { MapEntry::PRIO } else { 0 });
            }
        }

        let mut sprites = vec![Sprite::default(); 200];
        for (i, s) in sprites.iter_mut().enumerate() {
            s.size = 1;
            s.flags = Sprite::VISIBLE | if i % 7 == 0 { Sprite::FLIP_X } else { 0 };
        }

        let tiles = build_tiles();
        let (direct, direct_info) = convert(&tiles, &pal);
        let track = build_track();
        let floor = Layer::new(Tileset::new(&tiles).with_direct(DirectTiles::from_parts(&direct, &direct_info)), &track, TRACK, TRACK);
        let (map_len, texel_len) = PlaneTiles::sizes(&floor);
        let (mut plane_map, mut plane_texels) = (vec![0; map_len], vec![0; texel_len]);
        let plane = PlaneTiles::convert(&floor, &mut plane_map, &mut plane_texels).expect("pista convertibile").info();
        let sprite_tiles = build_sprite_tiles();
        let (sprite_direct, sprite_info) = convert(&sprite_tiles, &pal);

        Self {
            kind: SceneKind::Parallax,
            frame: 0,
            w,
            h,
            pal,
            tiles,
            direct,
            direct_info,
            sprite_tiles,
            sprite_direct,
            sprite_info,
            sky,
            wall,
            ground,
            track,
            plane_map,
            plane_texels,
            plane,
            sprites,
            floor_lines: vec![AffineLine::default(); h.saturating_sub(HORIZON + FLOOR_FIRST_ROW)],
            cam_x: 512.0 + 300.0,
            cam_y: 512.0,
            cam_angle: core::f32::consts::FRAC_PI_2,
        }
    }

    /// Avanza la scena di un frame e la compone in `fb`. `pointer` è il tocco
    /// (o il mouse premuto): guida la squadriglia o sterza la camera.
    pub fn render(&mut self, kind: SceneKind, frame: u32, pointer: Option<TouchPoint>, fb: &mut [u16]) -> FrameStats {
        self.update(kind, frame, pointer);
        rusty_ppu::render(&self.scene(), fb, self.w, self.h)
    }

    /// Avanza lo stato di un frame, senza disegnare.
    pub fn update(&mut self, kind: SceneKind, frame: u32, pointer: Option<TouchPoint>) {
        self.kind = kind;
        self.frame = frame;
        match kind {
            SceneKind::Parallax => self.update_parallax(pointer),
            SceneKind::Mode7 => self.update_mode7(pointer),
        }
    }

    /// Lo stato corrente come lo vuole la PPU.
    pub fn scene(&self) -> Scene<'_> {
        let ts = Tileset::new(&self.tiles).with_direct(DirectTiles::from_parts(&self.direct, &self.direct_info));
        let mut layers = [None; MAX_LAYERS];
        let mut l_sky = Layer::new(ts, &self.sky, SKY_W, SKY_H);
        match self.kind {
            SceneKind::Parallax => {
                let f = self.frame as i32;
                l_sky.scroll_x = f / 4;
                let mut l_wall = Layer::new(ts, &self.wall, WALL_W, WALL_H);
                l_wall.scroll_x = f / 2;
                let mut l_ground = Layer::new(ts, &self.ground, WALL_W, WALL_H);
                l_ground.scroll_x = f;
                layers[0] = Some(l_ground);
                layers[1] = Some(l_wall);
                layers[2] = Some(l_sky);
            }
            SceneKind::Mode7 => {
                let mut l_floor = Layer::new(ts, &self.track, TRACK, TRACK);
                // SAFETY: i tre campi vengono dalla stessa `convert` in `new`, e nessuno li modifica.
                let plane = unsafe { PlaneTiles::from_parts(&self.plane_map, &self.plane_texels, self.plane) };
                l_floor.affine =
                    Some(Affine { lines: &self.floor_lines, y0: (HORIZON + FLOOR_FIRST_ROW) as i32, wrap: true, plane: Some(plane) });
                // Il cielo ruota con la camera: uno scroll proporzionale all'angolo.
                l_sky.scroll_x = (self.cam_angle * 160.0) as i32;
                l_sky.rows.1 = (HORIZON + FLOOR_FIRST_ROW) as i32;
                layers[0] = Some(l_floor);
                layers[1] = Some(l_sky);
            }
        }
        Scene {
            palette: &self.pal,
            backdrop: rgb(0, 0, 0),
            layers,
            sprites: &self.sprites,
            sprite_tiles: Tileset::new(&self.sprite_tiles)
                .with_direct(DirectTiles::from_parts(&self.sprite_direct, &self.sprite_info)),
        }
    }

    fn update_parallax(&mut self, pointer: Option<TouchPoint>) {
        let frame = self.frame as f32;
        for (i, s) in self.sprites.iter_mut().enumerate() {
            let ph = (frame + i as f32 * 3.0) * 0.05;
            s.x = (60 + (i % 20) * 48) as i16 + (sin(ph) * 20.0) as i16;
            s.y = (40 + (i / 20) * 50) as i16 + (cos(ph) * 16.0) as i16;
            s.flags |= Sprite::VISIBLE;
        }
        // I primi sprite sono davanti a tutti: girano in cerchio attorno al dito, così si vedono
        // anche se il dito copre il punto toccato.
        if let Some(p) = pointer {
            for (i, s) in self.sprites.iter_mut().take(RING).enumerate() {
                let a = frame * 0.06 + i as f32 * core::f32::consts::TAU / RING as f32;
                s.x = p.x as i16 - 8 + (cos(a) * RING_RADIUS) as i16;
                s.y = p.y as i16 - 8 + (sin(a) * RING_RADIUS) as i16;
            }
        }
    }

    fn update_mode7(&mut self, pointer: Option<TouchPoint>) {
        // Senza tocco la camera gira in tondo sulla pista; col tocco si sterza.
        let turn = match pointer {
            Some(p) => (p.x as f32 - self.w as f32 * 0.5) / (self.w as f32 * 0.5) * 0.03,
            None => 0.0066,
        };
        self.cam_angle += turn;
        let (sin_a, cos_a) = (sin(self.cam_angle), cos(self.cam_angle));
        self.cam_x += cos_a * 2.0;
        self.cam_y += sin_a * 2.0;

        for (i, line) in self.floor_lines.iter_mut().enumerate() {
            let row = (i + FLOOR_FIRST_ROW) as i32;
            *line = AffineLine::floor(self.cam_x, self.cam_y, cos_a, sin_a, CAM_HEIGHT, CAM_FOCAL, self.w, row);
        }

        // Una squadriglia a V che ondeggia sopra la pista; il resto degli sprite è spento.
        for (i, s) in self.sprites.iter_mut().enumerate() {
            if i >= 9 {
                s.flags &= !Sprite::VISIBLE;
                continue;
            }
            let wing = (i as i32 + 1) / 2;
            let side = if i % 2 == 0 { 1 } else { -1 };
            let bob = sin((self.frame as f32 + i as f32 * 9.0) * 0.08) * 6.0;
            s.x = (self.w as i32 / 2 - 8 + side * wing * 44) as i16;
            s.y = (380 + wing * 26) as i16 + bob as i16;
            s.flags |= Sprite::VISIBLE;
        }
    }
}

/// Tileset procedurale. 0 vuoto, 1 cielo, 2 mattone, 3 fuga, 4 erba, 5 terra,
/// 6 stella, 7-8 prato, 9 asfalto, 10-11 cordolo, 12 mezzeria.
fn build_tiles() -> Vec<u8> {
    let mut t = vec![0u8; 16 * TILE_BYTES];
    let fill = |t: &mut Vec<u8>, tile: usize, idx: u8| t[tile * TILE_BYTES..(tile + 1) * TILE_BYTES].fill(idx);
    fill(&mut t, 1, 1);
    // 2: mattone con fuga
    for y in 0..8 {
        for x in 0..8 {
            let fuga = y == 7 || (if y < 4 { x == 7 } else { x == 3 });
            t[2 * TILE_BYTES + y * 8 + x] = if fuga { 3 } else { 2 };
        }
    }
    fill(&mut t, 3, 3);
    // 4: erba (cima irregolare su terra)
    for y in 0..8 {
        for x in 0..8 {
            let top = [1, 0, 2, 1, 0, 1, 2, 0][x];
            t[4 * TILE_BYTES + y * 8 + x] = if y < top { 0 } else if y < 3 { 4 } else { 5 };
        }
    }
    fill(&mut t, 5, 5);
    // 6: stella: cielo con un punto chiaro
    fill(&mut t, 6, 1);
    t[6 * TILE_BYTES + 3 * 8 + 4] = 6;
    t[6 * TILE_BYTES + 4 * 8 + 3] = 6;
    // 7-8: prato chiaro e scuro, 9: asfalto, 10-11: cordolo
    fill(&mut t, 7, 11);
    fill(&mut t, 8, 12);
    fill(&mut t, 9, 13);
    fill(&mut t, 10, 14);
    fill(&mut t, 11, 15);
    // 12: asfalto con mezzeria (due colonne gialle)
    fill(&mut t, 12, 13);
    for y in 0..8 {
        t[12 * TILE_BYTES + y * 8 + 3] = 16;
        t[12 * TILE_BYTES + y * 8 + 4] = 16;
    }
    t
}

/// Pista ad anello su prato a scacchi, con cordoli bianchi e rossi e mezzeria tratteggiata.
fn build_track() -> Vec<MapEntry> {
    let mut map = vec![MapEntry::new(0); TRACK * TRACK];
    let c = TRACK as f32 * 0.5;
    for ty in 0..TRACK {
        for tx in 0..TRACK {
            let (dx, dy) = (tx as f32 + 0.5 - c, ty as f32 + 0.5 - c);
            let r = libm::sqrtf(dx * dx + dy * dy);
            // Settore angolare: alterna i colori del cordolo e i tratti della mezzeria.
            let sector = ((libm::atan2f(dy, dx) + core::f32::consts::PI) * 24.0 / core::f32::consts::PI) as usize;
            let tile = if (31.0..33.0).contains(&r) || (43.0..45.0).contains(&r) {
                if sector % 2 == 0 { 10 } else { 11 }
            } else if (37.5..38.5).contains(&r) && sector % 2 == 0 {
                11
            } else if (33.0..43.0).contains(&r) {
                9
            } else if (tx / 4 + ty / 4) % 2 == 0 {
                7
            } else {
                8
            };
            map[ty * TRACK + tx] = MapEntry::new(tile);
        }
    }
    map
}

/// Sprite 16×16: una navicella (4 tile: TL, TR, BL, BR), indici di palette 7-10.
fn build_sprite_tiles() -> Vec<u8> {
    let art = [
        "......HHHH......",
        ".....HHCCHH.....",
        "....HHCCCCHH....",
        "...HHCCWWCCHH...",
        "...HCCCWWCCCH...",
        "..HHCCCCCCCCHH..",
        "..HCCHHCCHHCCH..",
        ".HHCCHHCCHHCCHH.",
        ".HCCCCCCCCCCCCH.",
        "HHCCCCCCCCCCCCHH",
        "HCCHHHHCCHHHHCCH",
        "HHHH..HCCH..HHHH",
        "......HCCH......",
        ".....HFFFFH.....",
        "......FFFF......",
        ".......FF.......",
    ];
    let mut t = vec![0u8; 4 * TILE_BYTES];
    for (y, line) in art.iter().enumerate() {
        for (x, ch) in line.chars().enumerate() {
            let idx = match ch {
                'H' => 7,
                'C' => 8,
                'W' => 9,
                'F' => 10,
                _ => 0,
            };
            let tile = (y / 8) * 2 + (x / 8);
            t[tile * TILE_BYTES + (y % 8) * 8 + (x % 8)] = idx;
        }
    }
    t
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn sine_is_close_to_std() {
        for i in -4000..4000 {
            let x = i as f32 * 0.01;
            assert!((sin(x) - x.sin()).abs() < 4e-4, "sin({x}) = {} invece di {}", sin(x), x.sin());
            assert!((cos(x) - x.cos()).abs() < 4e-4, "cos({x})");
        }
    }

    #[test]
    fn ring_follows_the_finger() {
        let mut d = Demo::new(1024, 600);
        d.update(SceneKind::Parallax, 10, Some(TouchPoint { id: 0, x: 500, y: 300 }));
        for s in d.scene().sprites.iter().take(RING) {
            let (dx, dy) = (s.x as i32 + 8 - 500, s.y as i32 + 8 - 300);
            let r = dx * dx + dy * dy;
            assert!((61 * 61..=66 * 66).contains(&r), "raggio^2 {r}");
        }
    }
}
