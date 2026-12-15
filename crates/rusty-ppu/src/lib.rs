//! rusty-ppu: la PPU software di Rusty-thing.
//!
//! Modello in stile console a 16 bit: layer di tile con scroll, sprite con
//! priorità, una palette globale RGB565. Tutto `no_std`, nessuna allocazione:
//! l'app possiede tileset, tilemap e OAM, la PPU li legge e scrive righe nel
//! framebuffer. Questo stesso codice gira sul simulatore (host) e sul P4; sul
//! P4 i cicli interni verranno sostituiti da versioni PIE/SIMD con lo stesso
//! contratto.
//!
//! Formato pixel: RGB565 little-endian, come il pannello via DSI/2D-DMA.
//! Tile: 8×8, 8 bit per pixel (indice nella palette), 64 byte per tile.
//! Indice 0 = trasparente nei layer e negli sprite.

#![cfg_attr(not(feature = "std"), no_std)]

pub const TILE: usize = 8;
pub const TILE_BYTES: usize = TILE * TILE;
pub const MAX_LAYERS: usize = 8;
pub const MAX_SPRITES: usize = 512;
/// Limite di sprite per scanline (come i 32 del SNES, ma più generoso).
pub const SPRITES_PER_LINE: usize = 64;

/// Un pixel RGB565.
pub type Rgb565 = u16;

#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb565 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

/// Voce di tilemap: 12 bit indice tile, bit 12 priorità, bit 14 flip X, bit 15 flip Y.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub struct MapEntry(pub u16);

impl MapEntry {
    pub const FLIP_X: u16 = 1 << 14;
    pub const FLIP_Y: u16 = 1 << 15;
    pub const PRIO: u16 = 1 << 12;

    #[inline]
    pub const fn new(tile: u16) -> Self {
        Self(tile & 0x0FFF)
    }
    #[inline]
    pub const fn with_flags(tile: u16, flags: u16) -> Self {
        Self((tile & 0x0FFF) | flags)
    }
    #[inline]
    pub const fn tile(self) -> usize {
        (self.0 & 0x0FFF) as usize
    }
    #[inline]
    pub const fn flip_x(self) -> bool {
        self.0 & Self::FLIP_X != 0
    }
    #[inline]
    pub const fn flip_y(self) -> bool {
        self.0 & Self::FLIP_Y != 0
    }
    #[inline]
    pub const fn prio(self) -> bool {
        self.0 & Self::PRIO != 0
    }
}

/// Un tileset: `count` tile da 64 byte consecutivi.
#[derive(Clone, Copy)]
pub struct Tileset<'a> {
    pub pixels: &'a [u8],
}

impl<'a> Tileset<'a> {
    pub const fn new(pixels: &'a [u8]) -> Self {
        Self { pixels }
    }
    #[inline]
    pub fn count(&self) -> usize {
        self.pixels.len() / TILE_BYTES
    }
    /// Riga `row` (0..8) del tile `idx`: 8 indici di palette.
    #[inline]
    pub fn row(&self, idx: usize, row: usize) -> &'a [u8] {
        let base = (idx % self.count().max(1)) * TILE_BYTES + row * TILE;
        &self.pixels[base..base + TILE]
    }
}

/// Bit frazionari della virgola fissa usata dai layer affini (16.16).
pub const FP_SHIFT: u32 = 16;
/// 1.0 in virgola fissa 16.16.
pub const FP_ONE: i32 = 1 << FP_SHIFT;

/// Parametri affini di una scanline (Mode 7), in virgola fissa 16.16 e in
/// pixel della mappa: il texel del pixel `x` della riga è `(u0 + x·du, v0 + x·dv)`.
///
/// Le coordinate vivono in un `i32` 16.16, quindi valgono entro ±32767 pixel
/// di mappa; oltre fanno wrap (innocuo sulle mappe con lato potenza di due).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct AffineLine {
    pub u0: i32,
    pub v0: i32,
    pub du: i32,
    pub dv: i32,
}

impl AffineLine {
    /// Nessuna trasformazione: la riga `y` dello schermo legge la riga `y` della mappa.
    #[inline]
    pub const fn identity(y: i32) -> Self {
        Self { u0: 0, v0: y << FP_SHIFT, du: FP_ONE, dv: 0 }
    }

    /// Riga `y` della trasformazione `u = a·x + b·y + tx`, `v = c·x + d·y + ty`
    /// (tutti i coefficienti in 16.16): rotazione e zoom uniformi su tutto lo schermo.
    #[inline]
    pub const fn from_matrix(a: i32, b: i32, c: i32, d: i32, tx: i32, ty: i32, y: i32) -> Self {
        Self {
            u0: b.wrapping_mul(y).wrapping_add(tx),
            v0: d.wrapping_mul(y).wrapping_add(ty),
            du: a,
            dv: c,
        }
    }

    /// Riga di un pavimento in prospettiva (stile F-Zero).
    ///
    /// La camera sta in `(cam_x, cam_y)` pixel di mappa, guarda nella direzione
    /// `(cos, sin)`, è alta `height` pixel sul piano e ha focale `focal` pixel.
    /// `row` è la distanza in righe sotto l'orizzonte (>= 1), `screen_w` la
    /// larghezza dello schermo. Seno e coseno li calcola il chiamante: `core`
    /// non ha trigonometria e la PPU non vuole dipendenze.
    #[inline]
    pub fn floor(cam_x: f32, cam_y: f32, cos: f32, sin: f32, height: f32, focal: f32, screen_w: usize, row: i32) -> Self {
        let r = if row < 1 { 1.0 } else { row as f32 };
        let scale = height / r; // pixel di mappa per pixel di schermo, su questa riga
        let dist = scale * focal; // distanza della riga lungo lo sguardo
        // Con y verso il basso, la destra di chi guarda (cos, sin) è (-sin, cos).
        let du = -sin * scale;
        let dv = cos * scale;
        let half = screen_w as f32 * 0.5;
        let u0 = cam_x + cos * dist - half * du;
        let v0 = cam_y + sin * dist - half * dv;
        // Vicino all'orizzonte le coordinate superano i 16 bit interi: si passa
        // da i64 perché il troncamento a i32 faccia wrap invece di saturare.
        let fp = |v: f32| (v * FP_ONE as f32) as i64 as i32;
        Self { u0: fp(u0), v0: fp(v0), du: fp(du), dv: fp(dv) }
    }
}

/// Trasformazione affine per riga di un layer: `lines[i]` vale per la riga
/// `y0 + i` dello schermo; fuori da quell'intervallo il layer non disegna
/// (così un pavimento parte dall'orizzonte e non copre il cielo).
#[derive(Clone, Copy)]
pub struct Affine<'a> {
    pub lines: &'a [AffineLine],
    pub y0: i32,
    /// `true`: la mappa si ripete all'infinito. `false`: fuori dalla mappa è trasparente.
    pub wrap: bool,
}

/// Un layer di tile: tilemap `w×h` tile, scroll con wrap. Con `affine`
/// impostato diventa un layer Mode 7 e lo scroll è ignorato.
#[derive(Clone, Copy)]
pub struct Layer<'a> {
    pub tiles: Tileset<'a>,
    pub map: &'a [MapEntry],
    pub map_w: usize,
    pub map_h: usize,
    pub scroll_x: i32,
    pub scroll_y: i32,
    pub enabled: bool,
    pub affine: Option<Affine<'a>>,
}

impl<'a> Layer<'a> {
    pub const fn new(tiles: Tileset<'a>, map: &'a [MapEntry], map_w: usize, map_h: usize) -> Self {
        Self { tiles, map, map_w, map_h, scroll_x: 0, scroll_y: 0, enabled: true, affine: None }
    }
}

/// Uno sprite: posizione, tile di partenza, dimensione in tile (1 o 2), flag.
#[derive(Clone, Copy, Default, Debug)]
pub struct Sprite {
    pub x: i16,
    pub y: i16,
    pub tile: u16,
    /// 0 = 8×8, 1 = 16×16 (quattro tile consecutivi: TL, TR, BL, BR).
    pub size: u8,
    pub flags: u8,
}

impl Sprite {
    pub const FLIP_X: u8 = 1 << 0;
    pub const FLIP_Y: u8 = 1 << 1;
    /// Sopra i layer con priorità.
    pub const PRIO: u8 = 1 << 2;
    pub const VISIBLE: u8 = 1 << 7;

    #[inline]
    pub const fn px(&self) -> i32 {
        if self.size == 0 { 8 } else { 16 }
    }
    #[inline]
    pub const fn visible(&self) -> bool {
        self.flags & Self::VISIBLE != 0
    }
}

/// Stato completo che la PPU legge per comporre un frame.
pub struct Scene<'a> {
    pub palette: &'a [Rgb565; 256],
    pub backdrop: Rgb565,
    pub layers: [Option<Layer<'a>>; MAX_LAYERS],
    pub sprites: &'a [Sprite],
    pub sprite_tiles: Tileset<'a>,
}

/// Contatori di un frame: quello che l'overlay di debug mostra.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FrameStats {
    pub lines: u32,
    pub sprites_drawn: u32,
    pub sprites_dropped: u32,
}

/// Compone l'intero frame in `fb` (`w×h`, RGB565, stride = w).
pub fn render(scene: &Scene, fb: &mut [u16], w: usize, h: usize) -> FrameStats {
    debug_assert!(fb.len() >= w * h);
    let mut stats = FrameStats::default();
    for y in 0..h {
        let row = &mut fb[y * w..(y + 1) * w];
        render_line(scene, row, y as i32, &mut stats);
    }
    stats.lines = h as u32;
    stats
}

/// Compone una sola scanline. Ordine: backdrop, layer prio 0 (dal fondo),
/// sprite normali, layer prio 1, sprite prio.
pub fn render_line(scene: &Scene, row: &mut [u16], y: i32, stats: &mut FrameStats) {
    let w = row.len();
    row.fill(scene.backdrop);

    // Passo 1: tile a priorità bassa, dal layer più in fondo (indice alto) a quello davanti.
    for pass in 0..2u8 {
        let want_prio = pass == 1;
        for li in (0..MAX_LAYERS).rev() {
            if let Some(layer) = &scene.layers[li] {
                if layer.enabled {
                    match &layer.affine {
                        Some(aff) => draw_affine_line(layer, aff, scene.palette, row, y, want_prio),
                        None => draw_layer_line(layer, scene.palette, row, y, want_prio),
                    }
                }
            }
        }
        draw_sprites_line(scene, row, y, want_prio, stats, w);
    }
}

#[inline]
fn draw_layer_line(layer: &Layer, pal: &[Rgb565; 256], row: &mut [u16], y: i32, want_prio: bool) {
    if layer.map_w == 0 || layer.map_h == 0 {
        return;
    }
    let w = row.len() as i32;
    let map_px_w = (layer.map_w * TILE) as i32;
    let map_px_h = (layer.map_h * TILE) as i32;
    let sy = (y + layer.scroll_y).rem_euclid(map_px_h);
    let ty = (sy / TILE as i32) as usize;
    let in_tile_y = (sy % TILE as i32) as usize;

    let mut x = 0i32;
    while x < w {
        let sx = (x + layer.scroll_x).rem_euclid(map_px_w);
        let tx = (sx / TILE as i32) as usize;
        let in_tile_x = (sx % TILE as i32) as usize;
        let entry = layer.map[ty * layer.map_w + tx];
        let run = (TILE - in_tile_x).min((w - x) as usize);
        if entry.prio() == want_prio {
            let r = if entry.flip_y() { TILE - 1 - in_tile_y } else { in_tile_y };
            let src = layer.tiles.row(entry.tile(), r);
            let dst = &mut row[x as usize..x as usize + run];
            if entry.flip_x() {
                for (i, d) in dst.iter_mut().enumerate() {
                    let idx = src[TILE - 1 - (in_tile_x + i)];
                    if idx != 0 {
                        *d = pal[idx as usize];
                    }
                }
            } else {
                for (d, &idx) in dst.iter_mut().zip(&src[in_tile_x..in_tile_x + run]) {
                    if idx != 0 {
                        *d = pal[idx as usize];
                    }
                }
            }
        }
        x += run as i32;
    }
}

/// Una scanline di un layer affine: un texel per pixel, campionamento al più
/// vicino (nessun filtro, come vuole la PPU). Sul P4 questo ciclo passa al PPA.
#[inline]
fn draw_affine_line(layer: &Layer, aff: &Affine, pal: &[Rgb565; 256], row: &mut [u16], y: i32, want_prio: bool) {
    if layer.map_w == 0 || layer.map_h == 0 {
        return;
    }
    let i = y - aff.y0;
    if i < 0 || i as usize >= aff.lines.len() {
        return;
    }
    let line = aff.lines[i as usize];
    let map_px_w = (layer.map_w * TILE) as i32;
    let map_px_h = (layer.map_h * TILE) as i32;
    // Lato potenza di due: il wrap è una maschera invece di una divisione per pixel.
    let pow2 = (map_px_w as u32).is_power_of_two() && (map_px_h as u32).is_power_of_two();
    let (mut u, mut v) = (line.u0, line.v0);
    for d in row.iter_mut() {
        let mut px = u >> FP_SHIFT;
        let mut py = v >> FP_SHIFT;
        u = u.wrapping_add(line.du);
        v = v.wrapping_add(line.dv);
        if aff.wrap {
            if pow2 {
                px &= map_px_w - 1;
                py &= map_px_h - 1;
            } else {
                px = px.rem_euclid(map_px_w);
                py = py.rem_euclid(map_px_h);
            }
        } else if px < 0 || px >= map_px_w || py < 0 || py >= map_px_h {
            continue;
        }
        let (px, py) = (px as usize, py as usize);
        let entry = layer.map[(py / TILE) * layer.map_w + px / TILE];
        if entry.prio() != want_prio {
            continue;
        }
        let in_x = if entry.flip_x() { TILE - 1 - px % TILE } else { px % TILE };
        let in_y = if entry.flip_y() { TILE - 1 - py % TILE } else { py % TILE };
        let idx = layer.tiles.row(entry.tile(), in_y)[in_x];
        if idx != 0 {
            *d = pal[idx as usize];
        }
    }
}

#[inline]
fn draw_sprites_line(scene: &Scene, row: &mut [u16], y: i32, want_prio: bool, stats: &mut FrameStats, w: usize) {
    let mut on_line = 0usize;
    // Ordine OAM: lo sprite 0 è davanti a tutti, quindi si disegna per ultimo.
    for s in scene.sprites.iter().rev() {
        if !s.visible() {
            continue;
        }
        let size = s.px();
        let sy = y - s.y as i32;
        if sy < 0 || sy >= size {
            continue;
        }
        if (s.flags & Sprite::PRIO != 0) != want_prio {
            continue;
        }
        if on_line >= SPRITES_PER_LINE {
            stats.sprites_dropped += 1;
            continue;
        }
        on_line += 1;
        if want_prio || sy == 0 {
            // conta una volta per sprite visibile (alla sua prima riga)
            if sy == 0 {
                stats.sprites_drawn += 1;
            }
        }
        let flip_x = s.flags & Sprite::FLIP_X != 0;
        let flip_y = s.flags & Sprite::FLIP_Y != 0;
        let ly = if flip_y { size - 1 - sy } else { sy };
        let tiles_across = (size / TILE as i32) as usize;
        for tcol in 0..tiles_across {
            let tile_row = (ly / TILE as i32) as usize;
            let in_row = (ly % TILE as i32) as usize;
            let tile_idx = s.tile as usize + tile_row * tiles_across + tcol;
            let src = scene.sprite_tiles.row(tile_idx, in_row);
            let col_x0 = if flip_x { tiles_across - 1 - tcol } else { tcol } as i32 * TILE as i32;
            for i in 0..TILE {
                let px = if flip_x { TILE - 1 - i } else { i };
                let idx = src[px];
                if idx == 0 {
                    continue;
                }
                let x = s.x as i32 + col_x0 + i as i32;
                if x >= 0 && (x as usize) < w {
                    row[x as usize] = scene.palette[idx as usize];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_tile(idx: u8) -> [u8; 64] {
        [idx; 64]
    }

    #[test]
    fn backdrop_only() {
        let pal = [0u16; 256];
        let scene = Scene { palette: &pal, backdrop: rgb(255, 0, 0), layers: [None; 8], sprites: &[], sprite_tiles: Tileset::new(&[]) };
        let mut fb = [0u16; 16 * 2];
        let st = render(&scene, &mut fb, 16, 2);
        assert!(fb.iter().all(|&p| p == rgb(255, 0, 0)));
        assert_eq!(st.lines, 2);
    }

    #[test]
    fn layer_scroll_wraps_and_transparent_index_zero() {
        let mut pal = [0u16; 256];
        pal[1] = rgb(0, 255, 0);
        let mut tiles = [0u8; 128];
        tiles[64..].copy_from_slice(&solid_tile(1)); // tile 1 = verde pieno, tile 0 = trasparente
        let map = [MapEntry::new(0), MapEntry::new(1)]; // 2×1 tile = 16 px
        let mut layer = Layer::new(Tileset::new(&tiles), &map, 2, 1);
        layer.scroll_x = 4;
        let mut layers = [None; 8];
        layers[0] = Some(layer);
        let scene = Scene { palette: &pal, backdrop: 0x1234, layers, sprites: &[], sprite_tiles: Tileset::new(&[]) };
        let mut fb = [0u16; 16];
        render(&scene, &mut fb, 16, 1);
        // Con scroll 4: px 0..4 = tile0 (trasp.), 4..12 = tile1 (verde), 12..16 = tile0 (wrap)
        assert!(fb[0..4].iter().all(|&p| p == 0x1234));
        assert!(fb[4..12].iter().all(|&p| p == rgb(0, 255, 0)));
        assert!(fb[12..16].iter().all(|&p| p == 0x1234));
    }

    #[test]
    fn sprite_draws_and_flips() {
        let mut pal = [0u16; 256];
        pal[2] = rgb(0, 0, 255);
        let mut tile = [0u8; 64];
        tile[0] = 2; // solo il pixel in alto a sinistra
        let sprites = [Sprite { x: 3, y: 0, tile: 0, size: 0, flags: Sprite::VISIBLE | Sprite::FLIP_X }];
        let scene = Scene { palette: &pal, backdrop: 0, layers: [None; 8], sprites: &sprites, sprite_tiles: Tileset::new(&tile) };
        let mut fb = [0u16; 16];
        let st = render(&scene, &mut fb, 16, 1);
        // flip X: il pixel finisce a x = 3 + 7
        assert_eq!(fb[10], rgb(0, 0, 255));
        assert_eq!(fb.iter().filter(|&&p| p != 0).count(), 1);
        assert_eq!(st.sprites_drawn, 1);
    }

    /// Mappa 4×4 tile (32×32 px) in cui ogni tile è pieno del proprio indice + 1.
    fn numbered_map() -> ([u8; 17 * 64], [MapEntry; 16], [u16; 256]) {
        let mut tiles = [0u8; 17 * 64];
        let mut map = [MapEntry::new(0); 16];
        let mut pal = [0u16; 256];
        for t in 1..17 {
            tiles[t * 64..(t + 1) * 64].fill(t as u8);
            map[t - 1] = MapEntry::new(t as u16);
            pal[t] = 0x100 + t as u16;
        }
        (tiles, map, pal)
    }

    fn render_one(layer: Layer, pal: &[u16; 256], w: usize, h: usize) -> [u16; 32 * 32] {
        let mut layers = [None; 8];
        layers[0] = Some(layer);
        let scene = Scene { palette: pal, backdrop: 0xBEEF, layers, sprites: &[], sprite_tiles: Tileset::new(&[]) };
        let mut fb = [0u16; 32 * 32];
        render(&scene, &mut fb[..w * h], w, h);
        fb
    }

    #[test]
    fn affine_identity_matches_plain_layer() {
        let (tiles, map, pal) = numbered_map();
        let plain = Layer::new(Tileset::new(&tiles), &map, 4, 4);
        let mut lines = [AffineLine::default(); 32];
        for (y, l) in lines.iter_mut().enumerate() {
            *l = AffineLine::identity(y as i32);
        }
        let mut affine = plain;
        affine.affine = Some(Affine { lines: &lines, y0: 0, wrap: true });
        assert_eq!(render_one(plain, &pal, 32, 32), render_one(affine, &pal, 32, 32));
    }

    #[test]
    fn affine_zoom_and_rotation() {
        let (tiles, map, pal) = numbered_map();
        let base = Layer::new(Tileset::new(&tiles), &map, 4, 4);

        // Zoom 2×: mezzo texel per pixel, quindi il primo tile copre 16 pixel.
        let zoom = [AffineLine::from_matrix(FP_ONE / 2, 0, 0, FP_ONE / 2, 0, 0, 0)];
        let mut l = base;
        l.affine = Some(Affine { lines: &zoom, y0: 0, wrap: true });
        let fb = render_one(l, &pal, 32, 1);
        assert!(fb[0..16].iter().all(|&p| p == pal[1]));
        assert!(fb[16..32].iter().all(|&p| p == pal[2]));

        // Rotazione di 90°: lungo la riga dello schermo si scende nella mappa (tile 1, 5, 9, 13).
        let rot = [AffineLine::from_matrix(0, -FP_ONE, FP_ONE, 0, 0, 0, 0)];
        let mut l = base;
        l.affine = Some(Affine { lines: &rot, y0: 0, wrap: true });
        let fb = render_one(l, &pal, 32, 1);
        for (col, tile) in [1usize, 5, 9, 13].into_iter().enumerate() {
            assert!(fb[col * 8..col * 8 + 8].iter().all(|&p| p == pal[tile]));
        }
    }

    #[test]
    fn affine_clips_outside_map_and_outside_lines() {
        let (tiles, map, pal) = numbered_map();
        let mut l = Layer::new(Tileset::new(&tiles), &map, 4, 4);
        // Una sola riga affine, valida per y = 1, spostata di 8 px a sinistra della mappa.
        let lines = [AffineLine { u0: -8 * FP_ONE, v0: 0, du: FP_ONE, dv: 0 }];
        l.affine = Some(Affine { lines: &lines, y0: 1, wrap: false });
        let fb = render_one(l, &pal, 32, 3);
        // Righe 0 e 2: fuori dall'intervallo delle righe affini, resta il backdrop.
        assert!(fb[0..32].iter().all(|&p| p == 0xBEEF));
        assert!(fb[64..96].iter().all(|&p| p == 0xBEEF));
        // Riga 1: 8 px fuori mappa (backdrop), poi i tile 1, 2, 3.
        assert!(fb[32..40].iter().all(|&p| p == 0xBEEF));
        assert!(fb[40..48].iter().all(|&p| p == pal[1]));
        assert!(fb[56..64].iter().all(|&p| p == pal[3]));
    }

    #[test]
    fn floor_line_looks_ahead_of_the_camera() {
        // Camera in (100, 100) che guarda verso +x, alta 32 px, focale 64: alla
        // riga 8 sotto l'orizzonte la distanza è 32·64/8 = 256 px e ogni pixel
        // di schermo copre 4 px di mappa, verso +y (la destra di chi guarda).
        let l = AffineLine::floor(100.0, 100.0, 1.0, 0.0, 32.0, 64.0, 64, 8);
        assert_eq!(l.du, 0);
        assert_eq!(l.dv, 4 * FP_ONE);
        assert_eq!(l.u0, 356 * FP_ONE);
        assert_eq!(l.v0, (100 - 32 * 4) * FP_ONE);
    }

    #[test]
    fn per_line_sprite_limit_drops() {
        let pal = [0u16; 256];
        let tile = [1u8; 64];
        let sprites = [Sprite { x: 0, y: 0, tile: 0, size: 0, flags: Sprite::VISIBLE }; SPRITES_PER_LINE + 5];
        let scene = Scene { palette: &pal, backdrop: 0, layers: [None; 8], sprites: &sprites, sprite_tiles: Tileset::new(&tile) };
        let mut fb = [0u16; 8];
        let st = render(&scene, &mut fb, 8, 1);
        assert_eq!(st.sprites_dropped, 5);
    }
}
