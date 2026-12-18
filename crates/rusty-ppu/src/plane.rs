//! Fast path for affine layers (Mode 7): map and tiles converted into tables of u32.
//!
//! The cost per pixel no longer depends on how many tiles are crossed: coordinates, map entry and
//! colour are computed with the same operations for every pixel, eight at a time on the P4. The tables
//! are of u32 because the indexed loads of the P4 (`esp.ldxq.32`) only work on 32 bits.

use crate::{Affine, AffineLine, DirectTiles, Layer, TILE, TILE_BYTES, direct::KEY};

/// Minimum width of the converted map, in tiles: narrower maps are repeated.
const MIN_W: usize = 64;
/// The converted entry fits in 16 bits: 10 for the tile, 6 for the position inside the tile.
const MAX_TILES: usize = 1023;

/// Map and tiles of an affine layer, already converted. If the map, tiles or palette change, it must be redone.
#[derive(Clone, Copy)]
pub struct PlaneTiles<'a> {
    /// `tile * 64`, with the 6 low bits to be combined by XOR with the position in the tile: this way
    /// mirroring a tile costs nothing.
    pub(crate) map: &'a [u32],
    /// The colours, 64 per tile. At the end there is a transparent tile, for the entries with priority.
    pub(crate) texels: &'a [u32],
    pub(crate) info: PlaneInfo,
}

/// What `convert` found out about the map: needed to put the buffers back together with
/// [`PlaneTiles::from_parts`].
#[derive(Clone, Copy)]
pub struct PlaneInfo {
    /// Base-2 logarithm of the width in tiles.
    pub(crate) log2_w: u32,
    pub(crate) h: usize,
    pub(crate) has_prio: bool,
    /// No transparent pixel in the whole map.
    pub(crate) opaque: bool,
}

impl<'a> PlaneTiles<'a> {
    /// Elements needed in the two buffers (map, colours) for [`convert`](Self::convert).
    pub fn sizes(layer: &Layer) -> (usize, usize) {
        (layer.map_w.max(MIN_W) * layer.map_h, (layer.tiles.direct.tiles.len() + 1) * TILE_BYTES)
    }

    /// Converts `layer`, which must already have its tiles in RGB565. `None` if the map is unsuitable: sides
    /// not a power of two, more than 65,536 entries or more than 1023 tiles.
    pub fn convert(layer: &Layer, map: &'a mut [u32], texels: &'a mut [u32]) -> Option<Self> {
        let direct: &DirectTiles = &layer.tiles.direct;
        let n = direct.tiles.len();
        let (map_len, texel_len) = Self::sizes(layer);
        if n == 0 || n > MAX_TILES || !layer.map_w.is_power_of_two() || !layer.map_h.is_power_of_two() || map_len > 1 << 16 {
            return None;
        }
        let w = layer.map_w.max(MIN_W);
        let (map, texels) = (map.get_mut(..map_len)?, texels.get_mut(..texel_len)?);
        let (colors, empty) = texels.split_at_mut(n * TILE_BYTES);
        for (d, s) in colors.iter_mut().zip(direct.tiles.iter().flat_map(|t| t.rows.as_flattened())) {
            *d = *s as u32;
        }
        empty.fill(KEY as u32);

        let (mut has_prio, mut opaque) = (false, true);
        for (y, row) in map.chunks_exact_mut(w).enumerate() {
            for (x, d) in row.iter_mut().enumerate() {
                let e = layer.map[y * layer.map_w + x % layer.map_w];
                if e.prio() {
                    has_prio = true;
                    opaque = false;
                    *d = (n * TILE_BYTES) as u32;
                    continue;
                }
                let tile = e.tile() % n;
                opaque &= direct.info[tile].opaque == 0xFF;
                let flip = if e.flip_x() { TILE - 1 } else { 0 } | if e.flip_y() { TILE_BYTES - TILE } else { 0 };
                *d = ((tile * TILE_BYTES) | flip) as u32;
            }
        }
        Some(Self { map, texels, info: PlaneInfo { log2_w: w.trailing_zeros(), h: layer.map_h, has_prio, opaque } })
    }

    pub fn info(&self) -> PlaneInfo {
        self.info
    }

    /// Puts back together two buffers filled by [`convert`](Self::convert), with its information.
    ///
    /// # Safety
    /// `map` and `texels` must be the buffers passed to *that* call of `convert`, not modified
    /// since: the vector loop reads from the tables without checking the indices.
    pub unsafe fn from_parts(map: &'a [u32], texels: &'a [u32], info: PlaneInfo) -> Self {
        debug_assert_eq!(map.len(), info.h << info.log2_w);
        Self { map, texels, info }
    }
}

/// `Some` if `row` suits the fast path.
pub(crate) fn usable<'a>(aff: &Affine<'a>, row: &[u16]) -> Option<PlaneTiles<'a>> {
    aff.plane.filter(|_| aff.wrap && row.len().is_multiple_of(TILE) && row.len() <= crate::MAX_ROW && (row.as_ptr() as usize).is_multiple_of(16))
}

/// Draws one row, except the tiles with priority.
pub(crate) fn draw(p: &PlaneTiles, line: &AffineLine, row: &mut [u16]) {
    #[cfg(all(target_arch = "riscv32", feature = "esp32p4"))]
    // SAFETY: `usable` checked the alignment and length of `row`; the indices are masked
    // to the sizes of the tables built by `convert`.
    unsafe {
        crate::pie::plane_row(p, line, row)
    };
    #[cfg(not(all(target_arch = "riscv32", feature = "esp32p4")))]
    {
        use crate::FP_SHIFT;
        const SHIFT: u32 = FP_SHIFT + TILE.trailing_zeros();
        let (mut u, mut v) = (line.u0, line.v0);
        for d in row {
            let (tx, ty) = ((u >> SHIFT) as usize & ((1 << p.info.log2_w) - 1), (v >> SHIFT) as usize & (p.info.h - 1));
            let inside = (((v >> FP_SHIFT) as usize & (TILE - 1)) * TILE) | ((u >> FP_SHIFT) as usize & (TILE - 1));
            let c = p.texels[p.map[ty << p.info.log2_w | tx] as usize ^ inside] as u16;
            if c != KEY {
                *d = c;
            }
            u = u.wrapping_add(line.du);
            v = v.wrapping_add(line.dv);
        }
    }
}
