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

/// Un layer di tile: tilemap `w×h` tile, scroll con wrap.
#[derive(Clone, Copy)]
pub struct Layer<'a> {
    pub tiles: Tileset<'a>,
    pub map: &'a [MapEntry],
    pub map_w: usize,
    pub map_h: usize,
    pub scroll_x: i32,
    pub scroll_y: i32,
    pub enabled: bool,
}

impl<'a> Layer<'a> {
    pub const fn new(tiles: Tileset<'a>, map: &'a [MapEntry], map_w: usize, map_h: usize) -> Self {
        Self { tiles, map, map_w, map_h, scroll_x: 0, scroll_y: 0, enabled: true }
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
                    draw_layer_line(layer, scene.palette, row, y, want_prio);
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
