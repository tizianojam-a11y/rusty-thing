//! rusty-ppu: the software PPU of Rusty-thing.
//!
//! A 16-bit-console-style model: tile layers with scrolling, sprites with
//! priority, one global RGB565 palette. Everything is `no_std`, with no allocation:
//! the app owns tilesets, tilemaps and OAM; the PPU reads them and writes rows into the
//! framebuffer. The same code runs on the simulator (host) and on the P4; on the
//! P4 the inner loops are replaced by PIE/SIMD versions with the same contract
//! (feature `esp32p4`).
//!
//! Pixel format: RGB565 little-endian, like the panel via DSI/2D-DMA.
//! Tiles: 8×8, 8 bits per pixel (palette index), 64 bytes per tile.
//! Index 0 = transparent in layers and sprites.
//!
//! Drawing order for every row: backdrop, layer tiles without priority (from the last layer to
//! `layers[0]`), sprites without [`Sprite::PRIO`], layer tiles with [`MapEntry::PRIO`], sprites
//! with [`Sprite::PRIO`]. Among sprites, the first in the slice is in front.
//!
//! [`render`] composes a whole frame; [`render_band`] composes any group of consecutive rows and
//! touches no other state, so a frame can be built in small bands (in fast internal RAM) and split
//! across cores. Converting the tiles once with [`DirectTiles::convert`] and
//! [`PlaneTiles::convert`] enables the fast paths; without conversion everything still works.
//!
//! # Example
//!
//! ```
//! use rusty_ppu::{Layer, MAX_LAYERS, MapEntry, Scene, Sprite, TILE_BYTES, Tileset, render, rgb};
//!
//! // Palette: index 0 is transparent, 1 and 2 are colours.
//! let mut palette = [0; 256];
//! palette[1] = rgb(40, 60, 120);
//! palette[2] = rgb(255, 200, 0);
//!
//! // Two 8x8 tiles, one palette index per pixel: tile 0 is empty, tile 1 is solid colour 1.
//! let mut pixels = [0u8; 2 * TILE_BYTES];
//! pixels[TILE_BYTES..].fill(1);
//!
//! // A 4x4 checkerboard tilemap, scrolled by 3 pixels. It wraps around.
//! let map: [MapEntry; 16] = core::array::from_fn(|i| MapEntry::new(((i + i / 4) % 2) as u16));
//! let mut layer = Layer::new(Tileset::new(&pixels), &map, 4, 4);
//! layer.scroll_x = 3;
//! let mut layers = [None; MAX_LAYERS];
//! layers[0] = Some(layer);
//!
//! // One 8x8 sprite, tile 0 of its own tileset, solid colour 2.
//! let sprite_pixels = [2u8; TILE_BYTES];
//! let sprites = [Sprite { x: 10, y: 4, tile: 0, size: 0, flags: Sprite::VISIBLE }];
//!
//! let scene = Scene {
//!     palette: &palette,
//!     backdrop: rgb(0, 0, 0),
//!     layers,
//!     sprites: &sprites,
//!     sprite_tiles: Tileset::new(&sprite_pixels),
//! };
//! let mut fb = [0u16; 32 * 24]; // RGB565, 32x24 pixels
//! let stats = render(&scene, &mut fb, 32, 24);
//! assert_eq!(stats.sprites_drawn, 1);
//! assert_eq!(fb[4 * 32 + 10], rgb(255, 200, 0));
//! ```

#![cfg_attr(not(feature = "std"), no_std)]

// The examples in the README are compiled and run as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

pub mod direct;
#[cfg(any(test, feature = "esp32p4"))]
pub mod pie;
#[cfg(any(test, feature = "selftest"))]
mod reference;
#[cfg(any(test, feature = "selftest"))]
pub mod selftest;

mod plane;

pub use direct::{DirectTile, DirectTiles, TileInfo};
pub use plane::{PlaneInfo, PlaneTiles};
use core::mem::MaybeUninit;

pub const TILE: usize = 8;
pub const TILE_BYTES: usize = TILE * TILE;
pub const MAX_LAYERS: usize = 8;
/// Maximum row width, in pixels, that can use the fast paths.
pub const MAX_ROW: usize = direct::MAX_BLOCKS * TILE;
pub const MAX_SPRITES: usize = 512;
/// Sprite limit per scanline (like the SNES's 32, but more generous).
pub const SPRITES_PER_LINE: usize = 64;

/// One RGB565 pixel.
pub type Rgb565 = u16;

#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb565 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

/// Tilemap entry: 12-bit tile index, bit 12 priority, bit 14 flip X, bit 15 flip Y.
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

/// A tileset: `count` consecutive 64-byte tiles.
#[derive(Clone, Copy)]
pub struct Tileset<'a> {
    pub pixels: &'a [u8],
    /// The same tiles already in RGB565, if the app converted them: layers take advantage of them.
    pub direct: DirectTiles<'a>,
}

impl<'a> Tileset<'a> {
    pub const fn new(pixels: &'a [u8]) -> Self {
        Self { pixels, direct: DirectTiles::NONE }
    }
    /// Adds the converted version of *this* tileset, made with the scene's palette.
    pub const fn with_direct(self, direct: DirectTiles<'a>) -> Self {
        Self { direct, ..self }
    }
    #[inline]
    pub fn count(&self) -> usize {
        self.pixels.len() / TILE_BYTES
    }
    /// Row `row` (0..8) of tile `idx`: 8 palette indices.
    #[inline]
    pub fn row(&self, idx: usize, row: usize) -> &'a [u8] {
        let base = (idx % self.count().max(1)) * TILE_BYTES + row * TILE;
        &self.pixels[base..base + TILE]
    }
}

/// Fractional bits of the fixed point used by affine layers (16.16).
pub const FP_SHIFT: u32 = 16;
/// 1.0 in 16.16 fixed point.
pub const FP_ONE: i32 = 1 << FP_SHIFT;

/// Affine parameters of one scanline (Mode 7), in 16.16 fixed point and in
/// map pixels: the texel of pixel `x` of the row is `(u0 + x·du, v0 + x·dv)`.
///
/// Coordinates live in a 16.16 `i32`, so they are valid within ±32767 map
/// pixels; beyond that they wrap (harmless on maps whose sides are a power of two).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct AffineLine {
    pub u0: i32,
    pub v0: i32,
    pub du: i32,
    pub dv: i32,
}

impl AffineLine {
    /// No transformation: screen row `y` reads map row `y`.
    #[inline]
    pub const fn identity(y: i32) -> Self {
        Self { u0: 0, v0: y << FP_SHIFT, du: FP_ONE, dv: 0 }
    }

    /// Row `y` of the transformation `u = a·x + b·y + tx`, `v = c·x + d·y + ty`
    /// (all coefficients in 16.16): uniform rotation and zoom over the whole screen.
    #[inline]
    pub const fn from_matrix(a: i32, b: i32, c: i32, d: i32, tx: i32, ty: i32, y: i32) -> Self {
        Self {
            u0: b.wrapping_mul(y).wrapping_add(tx),
            v0: d.wrapping_mul(y).wrapping_add(ty),
            du: a,
            dv: c,
        }
    }

    /// Row of a floor in perspective (F-Zero style).
    ///
    /// The camera is at `(cam_x, cam_y)` map pixels, looks in the direction
    /// `(cos, sin)`, is `height` pixels above the plane and has a focal length of `focal` pixels.
    /// `row` is the distance in rows below the horizon (>= 1), `screen_w` the
    /// screen width. The caller computes sine and cosine: `core`
    /// has no trigonometry and the PPU wants no dependencies.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn floor(cam_x: f32, cam_y: f32, cos: f32, sin: f32, height: f32, focal: f32, screen_w: usize, row: i32) -> Self {
        let r = if row < 1 { 1.0 } else { row as f32 };
        let scale = height / r; // map pixels per screen pixel, on this row
        let dist = scale * focal; // distance of the row along the line of sight
        // With y pointing down, the right of someone looking along (cos, sin) is (-sin, cos).
        let du = -sin * scale;
        let dv = cos * scale;
        let half = screen_w as f32 * 0.5;
        let u0 = cam_x + cos * dist - half * du;
        let v0 = cam_y + sin * dist - half * dv;
        Self { u0: to_fixed(u0), v0: to_fixed(v0), du: to_fixed(du), dv: to_fixed(dv) }
    }
}

/// From `f32` to 16.16 with wrap: near the horizon the coordinates exceed 16 integer bits and must
/// wrap around, not saturate. Integer part and fraction are converted at 32 bits, because going through
/// `i64` on the P4 calls a software routine (it cost 2.4 ms per frame). The result is the same.
#[inline]
fn to_fixed(v: f32) -> i32 {
    let whole = v as i32;
    (whole << FP_SHIFT).wrapping_add(((v - whole as f32) * FP_ONE as f32) as i32)
}

/// Per-row affine transformation of a layer: `lines[i]` applies to screen row
/// `y0 + i`; outside that range the layer draws nothing
/// (so a floor starts at the horizon and does not cover the sky).
#[derive(Clone, Copy)]
pub struct Affine<'a> {
    pub lines: &'a [AffineLine],
    pub y0: i32,
    /// `true`: the map repeats forever. `false`: outside the map is transparent.
    pub wrap: bool,
    /// Map and tiles of *this* layer, converted, if the app wants the fast path. Applies with `wrap`.
    pub plane: Option<PlaneTiles<'a>>,
}

/// A tile layer: a tilemap of `w×h` tiles, scrolling with wrap. With `affine`
/// set it becomes a Mode 7 layer and the scroll is ignored.
#[derive(Clone, Copy)]
pub struct Layer<'a> {
    pub tiles: Tileset<'a>,
    pub map: &'a [MapEntry],
    pub map_w: usize,
    pub map_h: usize,
    pub scroll_x: i32,
    pub scroll_y: i32,
    pub enabled: bool,
    /// Screen rows where the layer draws, `rows.0 <= y < rows.1`: all of them, unless set
    /// otherwise. Avoids composing what another layer will cover (the sky under the floor).
    pub rows: (i32, i32),
    pub affine: Option<Affine<'a>>,
}

impl<'a> Layer<'a> {
    pub const fn new(tiles: Tileset<'a>, map: &'a [MapEntry], map_w: usize, map_h: usize) -> Self {
        Self { tiles, map, map_w, map_h, scroll_x: 0, scroll_y: 0, enabled: true, rows: (i32::MIN, i32::MAX), affine: None }
    }
}

/// A sprite: position, first tile, size in tiles (1 or 2), flags.
#[derive(Clone, Copy, Default, Debug)]
pub struct Sprite {
    pub x: i16,
    pub y: i16,
    pub tile: u16,
    /// 0 = 8×8, 1 = 16×16 (four consecutive tiles: TL, TR, BL, BR).
    pub size: u8,
    pub flags: u8,
}

impl Sprite {
    pub const FLIP_X: u8 = 1 << 0;
    pub const FLIP_Y: u8 = 1 << 1;
    /// Above the layers' tiles with priority.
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

/// The complete state that the PPU reads to compose a frame.
pub struct Scene<'a> {
    pub palette: &'a [Rgb565; 256],
    pub backdrop: Rgb565,
    pub layers: [Option<Layer<'a>>; MAX_LAYERS],
    pub sprites: &'a [Sprite],
    pub sprite_tiles: Tileset<'a>,
}

/// Counters of one frame: what the debug overlay shows.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FrameStats {
    pub lines: u32,
    pub sprites_drawn: u32,
    pub sprites_dropped: u32,
}

impl core::ops::AddAssign for FrameStats {
    fn add_assign(&mut self, o: Self) {
        self.lines += o.lines;
        self.sprites_drawn += o.sprites_drawn;
        self.sprites_dropped += o.sprites_dropped;
    }
}

/// Composes the whole frame into `fb` (`w×h`, RGB565, stride = w).
pub fn render(scene: &Scene, fb: &mut [u16], w: usize, h: usize) -> FrameStats {
    debug_assert!(fb.len() >= w * h);
    render_band(scene, &mut fb[..w * h], w, 0)
}

/// Composes the consecutive rows contained in `rows`, the first of which is screen row `y0`.
/// It touches no other state: two cores can compose different bands at the same time.
pub fn render_band(scene: &Scene, rows: &mut [u16], w: usize, y0: usize) -> FrameStats {
    let mut stats = FrameStats::default();
    if w == 0 {
        return stats;
    }
    for (i, rows) in rows.chunks_mut(w * STRIP).enumerate() {
        render_strip(scene, rows, w, (y0 + i * STRIP) as i32, &mut stats);
    }
    stats
}

/// Rows composed together: as many as a tile, so each layer touches at most two rows of tiles.
const STRIP: usize = TILE;

/// The indices of the set bits, lowest first.
fn bits(mut mask: u8) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        let i = (mask != 0).then(|| mask.trailing_zeros() as usize);
        mask &= mask.wrapping_sub(1);
        i
    })
}

/// Mask of the rows `y0 + l` (with `l < lines`) that fall within `from..to`.
fn line_mask(y0: i32, lines: usize, from: i32, to: i32) -> u8 {
    let clip = |y: i32| y.saturating_sub(y0).clamp(0, lines as i32) as u32;
    let (a, b) = (clip(from), clip(to));
    if a >= b { 0 } else { ((1u32 << b) - (1u32 << a)) as u8 }
}

/// Composes up to [`STRIP`] rows. Order: backdrop, layers without priority (back to front), normal
/// sprites, tiles with priority, sprites with priority. In the masks bit `l` is row `y0 + l`.
fn render_strip(scene: &Scene, rows: &mut [u16], w: usize, y0: i32, stats: &mut FrameStats) {
    let lines = rows.len() / w;
    stats.lines += lines as u32;
    let row_at = |l: usize| l * w..(l + 1) * w;

    /// A layer visible in this band.
    struct Plan<'s, 'p> {
        layer: &'s Layer<'s>,
        strip: Option<direct::Strip<'p>>,
        plane: Option<(&'s Affine<'s>, PlaneTiles<'s>)>,
        /// Rows to draw: visible and not covered by a layer further in front.
        todo: u8,
        /// Visible rows with high-priority tiles.
        prio: u8,
    }
    let mut ptrs = [const { [[MaybeUninit::uninit(); direct::MAX_BLOCKS + 1]; 2] }; MAX_LAYERS];
    let mut ptrs = ptrs.iter_mut();
    let mut plans: [Option<Plan>; MAX_LAYERS] = [const { None }; MAX_LAYERS];
    let mut n = 0;
    let mut covered = 0u8;
    for layer in scene.layers.iter().flatten().filter(|l| l.enabled) {
        let visible = line_mask(y0, lines, layer.rows.0, layer.rows.1);
        if visible == 0 {
            continue;
        }
        let mut plan = Plan { layer, strip: None, plane: None, todo: visible & !covered, prio: 0 };
        if direct::usable(layer, &rows[row_at(0)]) {
            let strip = direct::Strip::new(layer, ptrs.next().unwrap(), w, y0);
            covered |= strip.opaque & visible;
            plan.prio = strip.prio & visible;
            plan.strip = Some(strip);
        } else if let Some((aff, p)) = layer.affine.as_ref().and_then(|a| Some((a, plane::usable(a, &rows[row_at(0)])?))) {
            let inside = visible & line_mask(y0, lines, aff.y0, aff.y0.saturating_add(aff.lines.len() as i32));
            plan.todo &= inside;
            plan.plane = Some((aff, p));
            if p.info.opaque {
                covered |= inside;
            }
            if p.info.has_prio {
                plan.prio = inside;
            }
        } else if covered & visible != 0 {
            // Whether it has tiles with priority is only found out by drawing it: while it is covered, assume it does.
            plan.prio = covered & visible;
        }
        plans[n] = Some(plan);
        n += 1;
    }
    let plans = &mut plans[..n];

    for l in bits(line_mask(0, lines, 0, lines as i32) & !covered) {
        fill(&mut rows[row_at(l)], scene.backdrop);
    }
    for plan in plans.iter_mut().rev().flatten() {
        if let Some((aff, p)) = &plan.plane {
            for l in bits(plan.todo) {
                let line = &aff.lines[(y0 + l as i32 - aff.y0) as usize];
                plane::draw(p, line, &mut rows[row_at(l)]);
            }
            continue;
        }
        match &plan.strip {
            Some(strip) => {
                for l in bits(plan.todo) {
                    strip.draw(&mut rows[row_at(l)], l);
                }
                for l in bits(plan.todo & strip.flips) {
                    draw_layer_line(plan.layer, scene.palette, &mut rows[row_at(l)], y0 + l as i32, Only::Flipped);
                }
            }
            None => {
                for l in bits(plan.todo) {
                    let prio = draw_layer(plan.layer, scene.palette, &mut rows[row_at(l)], y0 + l as i32, false);
                    plan.prio |= (prio as u8) << l;
                }
            }
        }
    }

    // The sprites that touch the band are selected only once.
    let mut active = [const { MaybeUninit::<u16>::uninit() }; MAX_SPRITES];
    let mut n = 0;
    let mut has_prio = false;
    for (i, s) in scene.sprites.iter().take(MAX_SPRITES).enumerate() {
        let y = s.y as i32;
        if s.visible() && y < y0 + lines as i32 && y + s.px() > y0 {
            active[n].write(i as u16);
            n += 1;
            has_prio |= s.flags & Sprite::PRIO != 0;
        }
    }
    // SAFETY: the loop above wrote the first `n` entries.
    let active = unsafe { core::slice::from_raw_parts(active.as_ptr().cast::<u16>(), n) };

    draw_sprites(scene, active, rows, w, y0, false, stats);
    for plan in plans.iter().rev().flatten() {
        for l in bits(plan.prio) {
            draw_layer(plan.layer, scene.palette, &mut rows[row_at(l)], y0 + l as i32, true);
        }
    }
    if has_prio {
        draw_sprites(scene, active, rows, w, y0, true, stats);
    }
}

/// Draws the tiles with the requested priority. Returns `true` if it skipped some for high priority.
#[inline]
fn draw_layer(layer: &Layer, pal: &[Rgb565; 256], row: &mut [u16], y: i32, want_prio: bool) -> bool {
    if layer.map_w == 0 || layer.map_h == 0 {
        return false;
    }
    match &layer.affine {
        Some(aff) => draw_affine_line(layer, aff, pal, row, y, want_prio),
        None => draw_layer_line(layer, pal, row, y, if want_prio { Only::Prio } else { Only::Normal }),
    }
}

/// Eight palette indices in two 32-bit words, the first pixel in the low byte of `.0`.
/// The shortcuts of [`blit8`] are decided with a couple of operations on these two words.
type Row8 = (u32, u32);

/// The pixels of a tileset, read as 32-bit words when the memory is aligned: on the P4 assembling
/// eight bytes one at a time costs more than drawing the tile.
#[derive(Clone, Copy)]
struct Rows<'a> {
    words: &'a [u32],
    bytes: &'a [u8],
    count: usize,
}

impl<'a> Rows<'a> {
    #[inline]
    fn new(tiles: &Tileset<'a>) -> Self {
        // SAFETY: any group of four bytes is a valid u32.
        let (before, words, _) = unsafe { tiles.pixels.align_to::<u32>() };
        let words = if before.is_empty() { words } else { &[] };
        Self { words, bytes: tiles.pixels, count: tiles.count() }
    }

    /// Row `row` of tile `tile`, mirrored if `flip_x`.
    #[inline(always)]
    fn get(&self, mut tile: usize, row: usize, flip_x: bool) -> Row8 {
        if tile >= self.count {
            // Outside the tileset it starts again from the beginning. The remainder is expensive: computed only when needed.
            tile %= self.count.max(1);
        }
        let at = tile * TILE + row;
        let (lo, hi) = match self.words.get(at * 2..at * 2 + 2) {
            Some(w) => (u32::from_le(w[0]), u32::from_le(w[1])),
            None => {
                let b: &[u8; TILE] = self.bytes[at * TILE..at * TILE + TILE].first_chunk().unwrap();
                (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u32::from_le_bytes([b[4], b[5], b[6], b[7]]))
            }
        };
        if flip_x { (hi.swap_bytes(), lo.swap_bytes()) } else { (lo, hi) }
    }
}

/// Fills a row with 32-bit words, two pixels per write.
#[inline]
fn fill(row: &mut [u16], color: Rgb565) {
    #[cfg(all(target_arch = "riscv32", feature = "esp32p4"))]
    if (row.as_ptr() as usize).is_multiple_of(16) {
        let (blocks, rest) = row.as_chunks_mut::<TILE>();
        // SAFETY: alignment just checked; `pie::enable` is required by the feature.
        unsafe { pie::fill(blocks, color) };
        rest.fill(color);
        return;
    }
    // SAFETY: any two u16 form a valid u32, and vice versa.
    let (before, words, after) = unsafe { row.align_to_mut::<u32>() };
    before.fill(color);
    after.fill(color);
    let pair = (color as u32) << 16 | color as u32;
    let (groups, rest) = words.as_chunks_mut::<8>();
    for g in groups {
        *g = [pair; 8];
    }
    rest.fill(pair);
}

/// `true` if at least one of the four bytes is zero, i.e. if there is a transparent pixel.
#[inline(always)]
const fn has_zero_byte(v: u32) -> bool {
    v.wrapping_sub(0x0101_0101) & !v & 0x8080_8080 != 0
}

/// Eight pixels of a whole tile. Three frequent cases avoid the pixel-by-pixel work:
/// fully transparent row, single-colour row, row without transparency.
#[inline(always)]
fn blit8(dst: &mut [u16; TILE], (lo, hi): Row8, pal: &[Rgb565; 256]) {
    if lo | hi == 0 {
        return;
    }
    if lo == hi && lo == lo.rotate_left(8) {
        *dst = [pal[(lo & 0xFF) as usize]; TILE];
        return;
    }
    let (d_lo, d_hi) = dst.split_at_mut(4);
    for (d, v) in [(d_lo, lo), (d_hi, hi)] {
        let d: &mut [u16; 4] = d.try_into().unwrap();
        let idx = [v & 0xFF, v >> 8 & 0xFF, v >> 16 & 0xFF, v >> 24];
        if !has_zero_byte(v) {
            *d = idx.map(|i| pal[i as usize]);
        } else {
            for (d, i) in d.iter_mut().zip(idx) {
                if i != 0 {
                    *d = pal[i as usize];
                }
            }
        }
    }
}

/// Like [`blit8`] for part of a row: `dst` receives the pixels from `skip` onwards.
fn blit_part(dst: &mut [u16], (lo, hi): Row8, skip: usize, pal: &[Rgb565; 256]) {
    let mut v = (hi as u64) << 32 | lo as u64;
    v >>= 8 * skip;
    for d in dst {
        let i = (v & 0xFF) as usize;
        if i != 0 {
            *d = pal[i];
        }
        v >>= 8;
    }
}

/// Which tiles a pass of [`draw_layer_line`] draws.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Only {
    /// Those without priority.
    Normal,
    /// Those with priority.
    Prio,
    /// Those without priority but mirrored, which the fast path leaves behind.
    Flipped,
}

impl Only {
    #[inline(always)]
    fn skips(self, e: MapEntry) -> bool {
        match self {
            Only::Normal => e.prio(),
            Only::Prio => !e.prio(),
            Only::Flipped => e.prio() || !(e.flip_x() || e.flip_y()),
        }
    }
}

#[inline]
fn draw_layer_line(layer: &Layer, pal: &[Rgb565; 256], row: &mut [u16], y: i32, only: Only) -> bool {
    let sy = (y + layer.scroll_y).rem_euclid((layer.map_h * TILE) as i32) as usize;
    let sx = layer.scroll_x.rem_euclid((layer.map_w * TILE) as i32) as usize;
    let map_row = &layer.map[sy / TILE * layer.map_w..][..layer.map_w];
    let in_y = sy % TILE;
    let tiles = Rows::new(&layer.tiles);
    let mut skipped_prio = false;

    // A piece of a tile on the left, the whole tiles, a piece on the right.
    let skip = sx % TILE;
    let head = if skip == 0 { 0 } else { (TILE - skip).min(row.len()) };
    let (left, rest) = row.split_at_mut(head);
    let mut tx = sx / TILE;
    if head > 0 {
        skipped_prio |= part(left, &tiles, map_row[tx], in_y, skip, pal, only);
        tx = (tx + 1) % map_row.len();
    }
    let (mut whole, right) = rest.as_chunks_mut::<TILE>();
    // The map is walked in contiguous runs: wrapping around is decided once per run.
    while !whole.is_empty() {
        let n = whole.len().min(map_row.len() - tx);
        let (now, later) = whole.split_at_mut(n);
        for (dst, &entry) in now.iter_mut().zip(&map_row[tx..tx + n]) {
            if only.skips(entry) {
                skipped_prio |= entry.prio();
                continue;
            }
            let r = if entry.flip_y() { TILE - 1 - in_y } else { in_y };
            blit8(dst, tiles.get(entry.tile(), r, entry.flip_x()), pal);
        }
        whole = later;
        tx += n;
        if tx == map_row.len() {
            tx = 0;
        }
    }
    if !right.is_empty() {
        skipped_prio |= part(right, &tiles, map_row[tx], in_y, 0, pal, only);
    }
    skipped_prio
}

/// A tile cut by the edge: `dst` receives the pixels from `skip` onwards. `true` if skipped for priority.
fn part(
    dst: &mut [u16],
    tiles: &Rows,
    entry: MapEntry,
    in_y: usize,
    skip: usize,
    pal: &[Rgb565; 256],
    only: Only,
) -> bool {
    if only.skips(entry) {
        return entry.prio();
    }
    let r = if entry.flip_y() { TILE - 1 - in_y } else { in_y };
    blit_part(dst, tiles.get(entry.tile(), r, entry.flip_x()), skip, pal);
    false
}

/// One scanline of an affine layer: one texel per pixel, nearest-neighbour
/// sampling (no filtering, as the PPU wants).
#[inline]
fn draw_affine_line(
    layer: &Layer,
    aff: &Affine,
    pal: &[Rgb565; 256],
    row: &mut [u16],
    y: i32,
    want_prio: bool,
) -> bool {
    let i = y.wrapping_sub(aff.y0);
    if i < 0 || i as usize >= aff.lines.len() {
        return false;
    }
    let line = aff.lines[i as usize];
    let map = &layer.map[..layer.map_w * layer.map_h];
    let (map_px_w, map_px_h) = ((layer.map_w * TILE) as i32, (layer.map_h * TILE) as i32);
    let pow2 = layer.map_w.is_power_of_two() && layer.map_h.is_power_of_two();
    let (mut u, mut v) = (line.u0, line.v0);
    let mut skipped_prio = false;

    if aff.wrap && pow2 {
        let direct = &layer.tiles.direct;
        return if direct.tiles.is_empty() {
            draw_affine_wrapped(layer, &line, &Indexed::new(&layer.tiles, pal), row, want_prio)
        } else {
            draw_affine_wrapped(layer, &line, direct, row, want_prio)
        };
    }
    for d in row {
        let (mut px, mut py) = (u >> FP_SHIFT, v >> FP_SHIFT);
        u = u.wrapping_add(line.du);
        v = v.wrapping_add(line.dv);
        if aff.wrap {
            px = px.rem_euclid(map_px_w);
            py = py.rem_euclid(map_px_h);
        } else if px < 0 || px >= map_px_w || py < 0 || py >= map_px_h {
            continue;
        }
        let (px, py) = (px as usize, py as usize);
        let entry = map[py / TILE * layer.map_w + px / TILE];
        skipped_prio |= plot_texel(d, layer, entry, px, py, pal, want_prio);
    }
    skipped_prio
}

/// Where the pixels of an affine layer come from: indices plus palette, or tiles already converted.
trait Texels {
    type Tile: Copy;
    fn tile(&self, n: usize) -> Self::Tile;
    /// Writes into `d[k]` pixel `at[k]` (0..64) of tile `t[k]`, if it is not transparent.
    fn put<const N: usize>(&self, t: [Self::Tile; N], at: [usize; N], d: &mut [u16; N]);
}

struct Indexed<'a> {
    pixels: &'a [[u8; TILE_BYTES]],
    pal: &'a [Rgb565; 256],
}

impl<'a> Indexed<'a> {
    fn new(tiles: &Tileset<'a>, pal: &'a [Rgb565; 256]) -> Self {
        Self { pixels: tiles.pixels.as_chunks().0, pal }
    }
}

impl<'a> Texels for Indexed<'a> {
    type Tile = &'a [u8; TILE_BYTES];
    #[inline(always)]
    fn tile(&self, mut n: usize) -> Self::Tile {
        if n >= self.pixels.len() {
            n %= self.pixels.len().max(1);
        }
        &self.pixels[n]
    }
    #[inline(always)]
    fn put<const N: usize>(&self, t: [Self::Tile; N], at: [usize; N], d: &mut [u16; N]) {
        // All the reads first, then the colours: in sequence they do not wait for each other.
        let c: [usize; N] = core::array::from_fn(|k| t[k][at[k] & (TILE_BYTES - 1)] as usize);
        for (d, c) in d.iter_mut().zip(c) {
            if c != 0 {
                *d = self.pal[c];
            }
        }
    }
}

impl<'a> Texels for DirectTiles<'a> {
    /// The tile, and whether it is fully opaque.
    type Tile = (&'a [u16; TILE_BYTES], bool);
    #[inline(always)]
    fn tile(&self, mut n: usize) -> Self::Tile {
        if n >= self.tiles.len() {
            n %= self.tiles.len().max(1);
        }
        (self.tiles[n].rows.as_flattened().try_into().unwrap(), self.info[n].opaque == 0xFF)
    }
    #[inline(always)]
    fn put<const N: usize>(&self, t: [Self::Tile; N], at: [usize; N], d: &mut [u16; N]) {
        let c: [u16; N] = core::array::from_fn(|k| t[k].0[at[k] & (TILE_BYTES - 1)]);
        if t.iter().all(|t| t.1) {
            *d = c;
            return;
        }
        for (d, c) in d.iter_mut().zip(c) {
            if c != direct::KEY {
                *d = c;
            }
        }
    }
}

/// Affine row on a repeating map whose sides are powers of two: the wrap is a mask instead
/// of a division per pixel.
#[inline]
fn draw_affine_wrapped<T: Texels>(layer: &Layer, line: &AffineLine, texels: &T, row: &mut [u16], want_prio: bool) -> bool {
    const TILE_SHIFT: u32 = FP_SHIFT + TILE.trailing_zeros();
    const IN_TILE: u32 = (1 << TILE_SHIFT) - 1;
    let map = &layer.map[..layer.map_w * layer.map_h];
    let (mask_x, mask_y) = (layer.map_w - 1, layer.map_h - 1);
    let shift = layer.map_w.trailing_zeros();
    let cell = |u: i32, v: i32| map[((v >> TILE_SHIFT) as usize & mask_y) << shift | ((u >> TILE_SHIFT) as usize & mask_x)];
    let (mut u, mut v) = (line.u0, line.v0);
    let mut skipped_prio = false;

    // Towards the horizon the tile changes every couple of pixels: computing the runs would cost more
    // than the pixels, so the map is looked up at every pixel, four at a time.
    if !want_prio && line.du.unsigned_abs().max(line.dv.unsigned_abs()) > FP_ONE as u32 * 5 / 4 {
        let mut step = || {
            let at = (u, v);
            u = u.wrapping_add(line.du);
            v = v.wrapping_add(line.dv);
            let in_x = (at.0 >> FP_SHIFT) as usize & (TILE - 1);
            let in_y = (at.1 >> (FP_SHIFT - TILE.trailing_zeros())) as usize & (TILE_BYTES - TILE);
            (cell(at.0, at.1), in_y | in_x)
        };
        let mut one = |d: &mut u16, (e, at): (MapEntry, usize)| {
            if e.prio() {
                skipped_prio = true;
                return;
            }
            let flip = if e.flip_x() { TILE - 1 } else { 0 } | if e.flip_y() { TILE_BYTES - TILE } else { 0 };
            texels.put([texels.tile(e.tile())], [at ^ flip], core::array::from_mut(d));
        };
        let (groups, rest) = row.as_chunks_mut::<4>();
        for d in groups {
            let p = [step(), step(), step(), step()];
            // Entries without any flag (the normal case): one comparison for all four.
            if p[0].0.0 | p[1].0.0 | p[2].0.0 | p[3].0.0 <= 0x0FFF {
                texels.put(p.map(|p| texels.tile(p.0.0 as usize)), p.map(|p| p.1), d);
            } else {
                for (d, p) in d.iter_mut().zip(p) {
                    one(d, p);
                }
            }
        }
        for d in rest {
            one(d, step());
        }
        return skipped_prio;
    }

    // Reciprocals of the steps in 0.32, rounded down: one division per row, not per tile.
    let inverse = |d: i32| match d.unsigned_abs() {
        0 | 1 => u32::MAX,
        // Less than 2^32 / d by at most one: the 32-bit division, which the hardware can do, is enough.
        d => u32::MAX / d,
    };
    let (inv_u, inv_v) = (inverse(line.du), inverse(line.dv));
    // Steps still possible before leaving the tile. It may report a few too few, never too many:
    // in that case we simply re-enter the same tile.
    let steps = |c: i32, d: i32, inv: u32| {
        let c = c as u32 & IN_TILE;
        let dist = if d < 0 { c } else { IN_TILE - c };
        ((dist as u64 * inv as u64) >> 32) as usize
    };
    let mut rest = row;
    while !rest.is_empty() {
        let n = steps(u, line.du, inv_u).min(steps(v, line.dv, inv_v)) + 1;
        let len = n.min(rest.len());
        let (run, later) = core::mem::take(&mut rest).split_at_mut(len);
        rest = later;
        let entry = cell(u, v);
        if entry.prio() == want_prio {
            // Only the part inside the tile, moved to the top of the word. Mirroring 7-x means
            // negating the bits, and the step changes sign.
            let local = |c: i32, d: i32, flip: bool| {
                let (c, d) = ((c as u32) << (32 - TILE_SHIFT), (d as u32) << (32 - TILE_SHIFT));
                if flip { (!c, d.wrapping_neg()) } else { (c, d) }
            };
            let (cu, du) = local(u, line.du, entry.flip_x());
            let (cv, dv) = local(v, line.dv, entry.flip_y());
            draw_run(run, texels, texels.tile(entry.tile()), (cu, cv), (du, dv));
        } else {
            skipped_prio |= entry.prio();
        }
        u = u.wrapping_add(line.du.wrapping_mul(len as i32));
        v = v.wrapping_add(line.dv.wrapping_mul(len as i32));
    }
    skipped_prio
}

/// Consecutive pixels of an affine row that all fall in the same tile. The coordinates have the
/// three integer bits at the top of the word.
#[inline(always)]
fn draw_run<T: Texels>(run: &mut [u16], texels: &T, tile: T::Tile, (mut u, mut v): (u32, u32), (du, dv): (u32, u32)) {
    const TOP: u32 = 32 - TILE.trailing_zeros();
    let mut next = || {
        let at = (v >> (TOP - TILE.trailing_zeros()) & (TILE_BYTES - TILE) as u32) | u >> TOP;
        u = u.wrapping_add(du);
        v = v.wrapping_add(dv);
        at as usize
    };
    let (groups, rest) = run.as_chunks_mut::<4>();
    for d in groups {
        texels.put([tile; 4], [next(), next(), next(), next()], d);
    }
    for d in rest {
        texels.put([tile], [next()], core::array::from_mut(d));
    }
}

/// Writes texel `(px, py)` of the map into `d`. `true` if it skipped it for high priority.
#[inline(always)]
fn plot_texel(
    d: &mut u16,
    layer: &Layer,
    entry: MapEntry,
    px: usize,
    py: usize,
    pal: &[Rgb565; 256],
    want_prio: bool,
) -> bool {
    let (mut tile, mut in_x, mut in_y) = (entry.0 as usize, px % TILE, py % TILE);
    // Entry without any flag (the normal case): a single comparison.
    if tile > 0x0FFF || want_prio {
        if entry.prio() != want_prio {
            return entry.prio();
        }
        tile = entry.tile();
        if entry.flip_x() {
            in_x = TILE - 1 - in_x;
        }
        if entry.flip_y() {
            in_y = TILE - 1 - in_y;
        }
    }
    let mut at = tile * TILE_BYTES + in_y * TILE + in_x;
    let pixels = layer.tiles.pixels;
    if at >= pixels.len() {
        at %= (layer.tiles.count() * TILE_BYTES).max(1);
    }
    let idx = pixels[at];
    if idx != 0 {
        *d = pal[idx as usize];
    }
    false
}

/// Draws onto a band the `active` sprites (in OAM order) with the requested priority.
fn draw_sprites(scene: &Scene, active: &[u16], rows: &mut [u16], w: usize, y0: i32, want_prio: bool, stats: &mut FrameStats) {
    if active.is_empty() {
        return;
    }
    let lines = rows.len() / w;
    let tiles = Rows::new(&scene.sprite_tiles);
    let fast = direct::row_fits(&scene.sprite_tiles.direct, &rows[..w]);
    let mut on_line = [0u16; STRIP];
    // OAM order: sprite 0 is in front of all the others, so it is drawn last.
    for &i in active.iter().rev() {
        let s = &scene.sprites[i as usize];
        if (s.flags & Sprite::PRIO != 0) != want_prio {
            continue;
        }
        let size = s.px();
        let flip_x = s.flags & Sprite::FLIP_X != 0;
        let across = size as usize / TILE;
        let top = s.y as i32;
        // The row of tiles already prepared, and which one: it changes at most once per band.
        let mut ready: (usize, Option<direct::SpriteRow>) = (usize::MAX, None);
        for l in (top - y0).max(0) as usize..((top + size - y0) as usize).min(lines) {
            let sy = y0 + l as i32 - top;
            if on_line[l] as usize >= SPRITES_PER_LINE {
                stats.sprites_dropped += 1;
                continue;
            }
            on_line[l] += 1;
            // Counted once per visible sprite, on its first row.
            stats.sprites_drawn += (sy == 0) as u32;

            let ly = if s.flags & Sprite::FLIP_Y != 0 { size - 1 - sy } else { sy } as usize;
            let row = &mut rows[l * w..(l + 1) * w];
            if fast && !flip_x {
                let first = s.tile as usize + ly / TILE * across;
                if ready.0 != first {
                    ready = (first, direct::SpriteRow::new(&scene.sprite_tiles.direct, first, across, s.x as i32, w));
                }
                if let Some(sprite) = &ready.1 {
                    sprite.draw(ly % TILE, row);
                }
                continue;
            }
            for tcol in 0..across {
                let tile = s.tile as usize + ly / TILE * across + tcol;
                let r = tiles.get(tile, ly % TILE, flip_x);
                let col = if flip_x { across - 1 - tcol } else { tcol };
                let x = s.x as i32 + (col * TILE) as i32;
                if x <= -(TILE as i32) || x >= w as i32 {
                    continue;
                }
                if x < 0 {
                    let skip = -x as usize;
                    let n = (TILE - skip).min(w);
                    blit_part(&mut row[..n], r, skip, scene.palette);
                } else {
                    let dst = &mut row[x as usize..];
                    match dst.first_chunk_mut::<TILE>() {
                        Some(dst) => blit8(dst, r, scene.palette),
                        None => blit_part(dst, r, 0, scene.palette),
                    }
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
        tiles[64..].copy_from_slice(&solid_tile(1)); // tile 1 = solid green, tile 0 = transparent
        let map = [MapEntry::new(0), MapEntry::new(1)]; // 2×1 tiles = 16 px
        let mut layer = Layer::new(Tileset::new(&tiles), &map, 2, 1);
        layer.scroll_x = 4;
        let mut layers = [None; 8];
        layers[0] = Some(layer);
        let scene = Scene { palette: &pal, backdrop: 0x1234, layers, sprites: &[], sprite_tiles: Tileset::new(&[]) };
        let mut fb = [0u16; 16];
        render(&scene, &mut fb, 16, 1);
        // With scroll 4: px 0..4 = tile0 (transp.), 4..12 = tile1 (green), 12..16 = tile0 (wrap)
        assert!(fb[0..4].iter().all(|&p| p == 0x1234));
        assert!(fb[4..12].iter().all(|&p| p == rgb(0, 255, 0)));
        assert!(fb[12..16].iter().all(|&p| p == 0x1234));
    }

    #[test]
    fn sprite_draws_and_flips() {
        let mut pal = [0u16; 256];
        pal[2] = rgb(0, 0, 255);
        let mut tile = [0u8; 64];
        tile[0] = 2; // only the top-left pixel
        let sprites = [Sprite { x: 3, y: 0, tile: 0, size: 0, flags: Sprite::VISIBLE | Sprite::FLIP_X }];
        let scene = Scene { palette: &pal, backdrop: 0, layers: [None; 8], sprites: &sprites, sprite_tiles: Tileset::new(&tile) };
        let mut fb = [0u16; 16];
        let st = render(&scene, &mut fb, 16, 1);
        // flip X: the pixel ends up at x = 3 + 7
        assert_eq!(fb[10], rgb(0, 0, 255));
        assert_eq!(fb.iter().filter(|&&p| p != 0).count(), 1);
        assert_eq!(st.sprites_drawn, 1);
    }

    /// A 4×4-tile map (32×32 px) in which every tile is filled with its own index + 1.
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
        affine.affine = Some(Affine { lines: &lines, y0: 0, wrap: true, plane: None });
        assert_eq!(render_one(plain, &pal, 32, 32), render_one(affine, &pal, 32, 32));
    }

    #[test]
    fn affine_zoom_and_rotation() {
        let (tiles, map, pal) = numbered_map();
        let base = Layer::new(Tileset::new(&tiles), &map, 4, 4);

        // 2× zoom: half a texel per pixel, so the first tile covers 16 pixels.
        let zoom = [AffineLine::from_matrix(FP_ONE / 2, 0, 0, FP_ONE / 2, 0, 0, 0)];
        let mut l = base;
        l.affine = Some(Affine { lines: &zoom, y0: 0, wrap: true, plane: None });
        let fb = render_one(l, &pal, 32, 1);
        assert!(fb[0..16].iter().all(|&p| p == pal[1]));
        assert!(fb[16..32].iter().all(|&p| p == pal[2]));

        // 90° rotation: along the screen row we move down the map (tiles 1, 5, 9, 13).
        let rot = [AffineLine::from_matrix(0, -FP_ONE, FP_ONE, 0, 0, 0, 0)];
        let mut l = base;
        l.affine = Some(Affine { lines: &rot, y0: 0, wrap: true, plane: None });
        let fb = render_one(l, &pal, 32, 1);
        for (col, tile) in [1usize, 5, 9, 13].into_iter().enumerate() {
            assert!(fb[col * 8..col * 8 + 8].iter().all(|&p| p == pal[tile]));
        }
    }

    #[test]
    fn affine_clips_outside_map_and_outside_lines() {
        let (tiles, map, pal) = numbered_map();
        let mut l = Layer::new(Tileset::new(&tiles), &map, 4, 4);
        // A single affine line, valid for y = 1, shifted 8 px to the left of the map.
        let lines = [AffineLine { u0: -8 * FP_ONE, v0: 0, du: FP_ONE, dv: 0 }];
        l.affine = Some(Affine { lines: &lines, y0: 1, wrap: false, plane: None });
        let fb = render_one(l, &pal, 32, 3);
        // Rows 0 and 2: outside the range of the affine lines, the backdrop remains.
        assert!(fb[0..32].iter().all(|&p| p == 0xBEEF));
        assert!(fb[64..96].iter().all(|&p| p == 0xBEEF));
        // Row 1: 8 px outside the map (backdrop), then tiles 1, 2, 3.
        assert!(fb[32..40].iter().all(|&p| p == 0xBEEF));
        assert!(fb[40..48].iter().all(|&p| p == pal[1]));
        assert!(fb[56..64].iter().all(|&p| p == pal[3]));
    }

    #[test]
    fn floor_line_looks_ahead_of_the_camera() {
        // Camera at (100, 100) looking towards +x, 32 px high, focal length 64: at
        // row 8 below the horizon the distance is 32·64/8 = 256 px and each screen
        // pixel covers 4 map pixels, towards +y (the viewer's right).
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

    #[test]
    fn to_fixed_matches_64_bit_conversion() {
        let mut g = selftest::Rng(99);
        for _ in 0..200_000 {
            let v = g.range(-2_000_000, 2_000_000) as f32 / (1 << g.below(20)) as f32;
            assert_eq!(to_fixed(v), (v * FP_ONE as f32) as i64 as i32, "{v}");
        }
    }

    #[test]
    fn fast_path_matches_reference() {
        if let Err(e) = selftest::run(0..4000) {
            panic!("{e:?}");
        }
    }
}
