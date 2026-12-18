//! Fast path for tile layers: tiles already converted to RGB565, composed in blocks of 8 pixels.
//!
//! The palette costs one read per pixel and no vector instruction avoids it. With the tiles
//! already in RGB565, composing a row becomes "load eight pixels, mask, merge, store": the work
//! a 128-bit register is suited for. In exchange each tile takes 128 bytes instead of 64, and whoever
//! changes the palette must convert again (`convert`).

use core::mem::MaybeUninit;

#[cfg(all(target_arch = "riscv32", feature = "esp32p4"))]
use crate::pie::compose;

use crate::{Layer, MapEntry, Rgb565, TILE, TILE_BYTES, Tileset};

/// Colour that means "transparent" in converted tiles (pure magenta). If the palette
/// contains it as a real colour, [`KEY_REPLACEMENT`], the nearest shade, is drawn instead.
pub const KEY: Rgb565 = 0xF81F;
pub const KEY_REPLACEMENT: Rgb565 = 0xF81E;

/// Maximum width of a row, in blocks of 8 pixels: beyond it the normal path is used.
pub const MAX_BLOCKS: usize = 128;

/// A converted tile. Its alignment is that of the vector registers.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct DirectTile {
    pub rows: [[Rgb565; TILE]; TILE],
}

impl DirectTile {
    pub const EMPTY: Self = Self { rows: [[KEY; TILE]; TILE] };
}

static TRANSPARENT: DirectTile = DirectTile::EMPTY;

/// For each row of a tile (bit 0 = row 0): has no transparent pixels, has no visible pixels.
#[derive(Clone, Copy, Default)]
pub struct TileInfo {
    pub opaque: u8,
    pub empty: u8,
}

/// A tileset converted with a given palette.
#[derive(Clone, Copy)]
pub struct DirectTiles<'a> {
    pub(crate) tiles: &'a [DirectTile],
    pub(crate) info: &'a [TileInfo],
}

impl<'a> DirectTiles<'a> {
    pub const NONE: Self = Self { tiles: &[], info: &[] };

    /// Puts back together two buffers already filled by [`convert`](Self::convert).
    pub fn from_parts(tiles: &'a [DirectTile], info: &'a [TileInfo]) -> Self {
        assert_eq!(tiles.len(), info.len());
        Self { tiles, info }
    }

    /// Converts `src` into the given buffers, which must be large enough for all its tiles.
    pub fn convert(src: &Tileset, pal: &[Rgb565; 256], tiles: &'a mut [DirectTile], info: &'a mut [TileInfo]) -> Self {
        let n = src.count();
        let (tiles, info) = (&mut tiles[..n], &mut info[..n]);
        for (i, (tile, info)) in tiles.iter_mut().zip(info.iter_mut()).enumerate() {
            *info = TileInfo::default();
            for (r, row) in tile.rows.iter_mut().enumerate() {
                let idx = &src.pixels[i * TILE_BYTES + r * TILE..][..TILE];
                for (d, &c) in row.iter_mut().zip(idx) {
                    *d = match (c, pal[c as usize]) {
                        (0, _) => KEY,
                        (_, KEY) => KEY_REPLACEMENT,
                        (_, color) => color,
                    };
                }
                info.opaque |= (idx.iter().all(|&c| c != 0) as u8) << r;
                info.empty |= (idx.iter().all(|&c| c == 0) as u8) << r;
            }
        }
        Self { tiles, info }
    }
}

/// The pointers to the tiles of a layer along one row of tiles. They are not initialised in bulk:
/// zeroing 4 KB per band cost 0.9 ms per frame.
pub(crate) type TilePtrs = [MaybeUninit<*const DirectTile>; MAX_BLOCKS + 1];

/// What is known about a row of tiles that crosses the screen. In the masks bit `r` is row
/// `r` of the tiles.
#[derive(Clone, Copy)]
struct TileRun {
    /// Rows in which all the tiles are opaque.
    opaque: u8,
    /// Range of tiles with something to draw, `first >= last` if none.
    first: usize,
    last: usize,
    has_flips: bool,
    has_prio: bool,
}

impl TileRun {
    const NONE: Self = Self { opaque: 0, first: 0, last: 0, has_flips: false, has_prio: false };

    fn scan(ptrs: &mut TilePtrs, direct: &DirectTiles, map_row: &[MapEntry], mut tx: usize, n: usize) -> Self {
        let mut run = Self { opaque: 0xFF, first: n, ..Self::NONE };
        if n <= MAX_BLOCKS {
            ptrs[n].write(&raw const TRANSPARENT);
        }
        for (i, slot) in ptrs[..n].iter_mut().enumerate() {
            let slot = slot.write(&raw const TRANSPARENT);
            let entry = map_row[tx];
            tx += 1;
            if tx == map_row.len() {
                tx = 0;
            }
            // Priority and mirrored tiles are rare: the normal path draws them.
            if entry.0 > 0x0FFF && (entry.prio() || entry.flip_x() || entry.flip_y()) {
                run.has_prio |= entry.prio();
                run.has_flips |= !entry.prio();
                run.opaque = 0;
                continue;
            }
            let mut tile = entry.tile();
            if tile >= direct.tiles.len() {
                tile %= direct.tiles.len();
            }
            let info = direct.info[tile];
            run.opaque &= info.opaque;
            if info.empty != 0xFF {
                *slot = &direct.tiles[tile];
                run.first = run.first.min(i);
                run.last = i + 1;
            }
        }
        run
    }
}

/// A tile layer prepared for the [`STRIP`](crate::STRIP) rows of a band, which touch at most two
/// rows of tiles. In the public masks bit `l` is row `l` of the band.
pub(crate) struct Strip<'p> {
    ptrs: &'p [TilePtrs; 2],
    runs: [TileRun; 2],
    /// Row inside the tile of the first row of the band.
    in_y: usize,
    skip: usize,
    pub opaque: u8,
    pub prio: u8,
    pub flips: u8,
}

impl<'p> Strip<'p> {
    /// Prepares the layer for the rows from `y` onwards. `layer` and `w` must be suitable ([`usable`]).
    pub(crate) fn new(layer: &Layer, ptrs: &'p mut [TilePtrs; 2], w: usize, y: i32) -> Self {
        let sy = wrap(y + layer.scroll_y, layer.map_h * TILE);
        let sx = wrap(layer.scroll_x, layer.map_w * TILE);
        let (ty, in_y, skip) = (sy / TILE, sy % TILE, sx % TILE);
        // With the scroll not on a tile boundary the row touches one more tile.
        let n = w / TILE + (skip != 0) as usize;
        let mut runs = [TileRun::NONE; 2];
        for (k, (run, ptrs)) in runs.iter_mut().zip(ptrs.iter_mut()).enumerate() {
            if k == 1 && in_y == 0 {
                break;
            }
            let ty = if ty + k == layer.map_h { 0 } else { ty + k };
            *run = TileRun::scan(ptrs, &layer.tiles.direct, &layer.map[ty * layer.map_w..][..layer.map_w], sx / TILE, n);
        }
        // The rows of the band: first those of tile row 0 from `in_y` on, then those of tile row 1.
        let lines = |a: u8, b: u8| a >> in_y | ((b as u32) << (TILE - in_y)) as u8;
        let all = |b: bool| if b { 0xFF } else { 0 };
        Self {
            ptrs,
            in_y,
            skip,
            opaque: lines(runs[0].opaque, runs[1].opaque),
            prio: lines(all(runs[0].has_prio), all(runs[1].has_prio)),
            flips: lines(all(runs[0].has_flips), all(runs[1].has_flips)),
            runs,
        }
    }

    /// Draws row `line` of the band, except the tiles with priority or mirrored.
    pub(crate) fn draw(&self, row: &mut [u16], line: usize) {
        let k = (self.in_y + line) / TILE;
        let run = &self.runs[k];
        if run.first >= run.last {
            return;
        }
        // With `skip`, block `i` takes pixels from tiles `i` and `i + 1`.
        let from = run.first.saturating_sub((self.skip > 0) as usize);
        let to = run.last.min(row.len() / TILE);
        if from >= to {
            return;
        }
        let dst = &mut row.as_chunks_mut::<TILE>().0[from..to];
        let src = &self.ptrs[k][from..to + 1];
        // SAFETY: `scan` wrote the first `blocks + 1` entries, and `to <= blocks`.
        let src = unsafe { core::slice::from_raw_parts(src.as_ptr().cast::<*const DirectTile>(), src.len()) };
        // SAFETY: every pointer comes from the layer's tiles, which live as long as the scene, or from
        // `TRANSPARENT`; the indices are less than 8; `usable` checked the alignment.
        unsafe { compose(dst, src, (self.in_y + line) % TILE, self.skip, self.opaque >> line & 1 == 1) };
    }
}

/// Positive remainder, without a division when the side is a power of two.
#[inline]
fn wrap(v: i32, side: usize) -> usize {
    if side.is_power_of_two() { v as usize & (side - 1) } else { v.rem_euclid(side as i32) as usize }
}

/// `true` if the fast path can draw this layer on rows like `row`.
#[inline]
pub(crate) fn usable(layer: &Layer, row: &[u16]) -> bool {
    layer.affine.is_none() && layer.map_w > 0 && layer.map_h > 0 && row_fits(&layer.tiles.direct, row)
}

/// `true` if the row suits the fast path and the tiles are converted.
#[inline]
pub(crate) fn row_fits(tiles: &DirectTiles, row: &[u16]) -> bool {
    !tiles.tiles.is_empty() && row.len().is_multiple_of(TILE) && row.len() <= MAX_BLOCKS * TILE && (row.as_ptr() as usize).is_multiple_of(16)
}

/// A sprite (or one of its rows of tiles) ready to be drawn on several rows.
pub(crate) struct SpriteRow {
    src: [*const DirectTile; 5],
    base: usize,
    block: usize,
    blocks: usize,
    skip: usize,
}

impl SpriteRow {
    /// `across` side-by-side tiles (1 or 2) starting from `first`, with the left edge at `x`, on a
    /// row `w` pixels wide. `None` if it is entirely outside.
    #[inline]
    pub(crate) fn new(tiles: &DirectTiles, first: usize, across: usize, x: i32, w: usize) -> Option<Self> {
        let (block, shift) = (x >> 3, (x & 7) as usize);
        // Off the grid the sprite touches one more block: it starts halfway through the empty tile on the left.
        let (base, blocks, skip) = if shift == 0 { (1, across as i32, 0) } else { (0, across as i32 + 1, TILE - shift) };
        let (from, to) = ((-block).max(0), blocks.min((w / TILE) as i32 - block));
        if from >= to {
            return None;
        }
        let mut src: [*const DirectTile; 5] = [&raw const TRANSPARENT; 5];
        for (k, slot) in src[1..].iter_mut().take(across).enumerate() {
            let mut t = first + k;
            if t >= tiles.tiles.len() {
                t %= tiles.tiles.len();
            }
            *slot = &tiles.tiles[t];
        }
        Some(Self { src, base: base + from as usize, block: (block + from) as usize, blocks: (to - from) as usize, skip })
    }

    /// `row` must have passed [`row_fits`] and be as wide as the `w` given to `new`.
    #[inline]
    pub(crate) fn draw(&self, in_y: usize, row: &mut [u16]) {
        let dst = &mut row.as_chunks_mut::<TILE>().0[self.block..self.block + self.blocks];
        let src = &self.src[self.base..self.base + self.blocks + 1];
        // SAFETY: pointers to tiles that live as long as the scene, or to `TRANSPARENT`; `src` has one
        // element more than `dst`; `in_y` and `skip` are less than 8; alignment is guaranteed by `row_fits`.
        unsafe { compose(dst, src, in_y, self.skip, false) };
    }
}

/// Overlays onto `dst` row `in_y` of the tiles `src`, shifted `skip` pixels to the left.
///
/// # Safety
/// `src.len() == dst.len() + 1`, valid pointers, `in_y < 8`, `skip < 8`, `dst` aligned to 16.
/// With `opaque`, no pixel used may be transparent.
#[cfg(not(all(target_arch = "riscv32", feature = "esp32p4")))]
unsafe fn compose(dst: &mut [[u16; TILE]], src: &[*const DirectTile], in_y: usize, skip: usize, opaque: bool) {
    for (i, d) in dst.iter_mut().enumerate() {
        // SAFETY: guaranteed by the caller.
        let (a, b) = unsafe { (&(*src[i]).rows[in_y], &(*src[i + 1]).rows[in_y]) };
        for (x, d) in d.iter_mut().enumerate() {
            let at = x + skip;
            let c = if at < TILE { a[at] } else { b[at - TILE] };
            if opaque || c != KEY {
                *d = c;
            }
        }
    }
}
