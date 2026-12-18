//! Comparison between the fast PPU and the reference one on random scenes.
//!
//! It runs in the tests on the PC and, with the `selftest` feature, on the board: the P4 vector code
//! only exists there, so only there can it be tested.

use crate::*;

/// First differing pixel. With `y == h` the pixels are right but the counters are not.
#[derive(Debug)]
pub struct Mismatch {
    pub case: u32,
    pub w: usize,
    pub h: usize,
    pub x: usize,
    pub y: usize,
    pub want: u16,
    pub got: u16,
}

/// Pseudo-random generator for the tests: different scenes, but always the same ones.
pub(crate) struct Rng(pub u32);
impl Rng {
    pub(crate) fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    pub(crate) fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
    pub(crate) fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo) as u32) as i32
    }
}

/// Random scenes (scroll, flips, priority, affine, sprites off screen and beyond the per-row
/// limit, tiles beyond the tileset): the fast version must give the same pixels and the same
/// counters as the reference one.
pub fn run(cases: core::ops::Range<u32>) -> Result<(), Mismatch> {
    let mut g = Rng(0x1234_5678);
    let mut pal = [0u16; 256];
    for p in pal.iter_mut() {
        *p = g.next() as u16;
    }
    for case in cases {
        // Half of the cases start at an odd address: both ways of reading the tiles are tested.
        #[repr(align(4))]
        struct Aligned([u8; 12 * TILE_BYTES + 1]);
        let mut store = Aligned([0; 12 * TILE_BYTES + 1]);
        let shift = case as usize % 2;
        let tiles = &mut store.0[shift..shift + 12 * TILE_BYTES];
        for tile in tiles.as_chunks_mut::<TILE_BYTES>().0 {
            let kind = g.below(5);
            let solid = g.next() as u8;
            for p in tile.iter_mut() {
                *p = match kind {
                    0 => 0,
                    1 => solid,
                    2 => g.next() as u8 | 1,
                    _ => if g.below(2) == 0 { 0 } else { g.next() as u8 },
                };
            }
        }
        let (map_w, map_h) = if g.below(2) == 0 { (8, 4) } else { (7, 5) };
        let mut map = [MapEntry::default(); 35];
        for e in map.iter_mut() {
            let flags = if g.below(3) == 0 { g.next() as u16 & 0xF000 } else { 0 };
            *e = MapEntry::with_flags(g.below(16) as u16, flags);
        }
        // One case in two has a width that is a multiple of 8: the condition for the fast path.
        let w = if g.below(2) == 0 { g.range(1, 16) as usize * 8 } else { g.range(1, 120) as usize };
        let h = g.range(1, 40) as usize;
        // Steps from a quarter of a pixel (zoom) to thirty pixels (horizon).
        let step = [1, 4, 12, 120][g.below(4) as usize];
        let mut lines = [AffineLine::default(); 40];
        for l in lines.iter_mut() {
            *l = AffineLine {
                u0: g.next() as i32,
                v0: g.next() as i32,
                du: g.range(-FP_ONE, FP_ONE) * step / 4,
                dv: g.range(-FP_ONE, FP_ONE) * step / 4,
            };
        }
        let (mut dt, mut di) = ([DirectTile::EMPTY; 12], [TileInfo::default(); 12]);
        let mut ts = Tileset::new(tiles);
        if g.below(4) != 0 {
            ts = ts.with_direct(DirectTiles::convert(&ts, &pal, &mut dt, &mut di));
        }
        // Half of the affine layers with wrap use the converted tables.
        let (mut pm, mut pt) = ([0u32; 64 * 4], [0u32; 13 * TILE_BYTES]);
        let plane = PlaneTiles::convert(&Layer::new(ts, &map, map_w, map_h), &mut pm, &mut pt);
        let mut layers = [None; MAX_LAYERS];
        for slot in layers.iter_mut().take(g.below(5) as usize) {
            let mut l = Layer::new(ts, &map, map_w, map_h);
            l.scroll_x = g.range(-300, 300);
            l.scroll_y = g.range(-300, 300);
            l.enabled = g.below(8) != 0;
            if g.below(4) == 0 {
                l.rows = (g.range(-5, 20), g.range(0, 45));
            }
            if g.below(3) == 0 {
                let n = g.range(1, 41) as usize;
                l.affine = Some(Affine { lines: &lines[..n], y0: g.range(-5, 20), wrap: g.below(3) != 0, plane: if g.below(2) == 0 { plane } else { None } });
            }
            *slot = Some(l);
        }
        let mut sprites = [Sprite::default(); 150];
        for s in sprites.iter_mut() {
            *s = Sprite {
                x: g.range(-20, 130) as i16,
                y: g.range(-20, 45) as i16,
                tile: g.below(14) as u16,
                size: g.below(2) as u8,
                flags: g.next() as u8,
            };
        }
        let scene = Scene {
            palette: &pal,
            backdrop: g.next() as u16,
            layers,
            sprites: &sprites[..g.below(151) as usize],
            sprite_tiles: ts,
        };
        #[repr(align(16))]
        struct Fb([u16; 120 * 40]);
        let (mut a, mut b) = (Fb([0; 120 * 40]), Fb([0; 120 * 40]));
        let (a, b) = (&mut a.0, &mut b.0);
        let sa = reference::render(&scene, &mut a[..w * h], w, h);
        let sb = render(&scene, &mut b[..w * h], w, h);
        if let Some(at) = (0..w * h).find(|&i| a[i] != b[i]) {
            return Err(Mismatch { case, w, h, x: at % w, y: at / w, want: a[at], got: b[at] });
        }
        if sa != sb {
            return Err(Mismatch { case, w, h, x: 0, y: h, want: sa.sprites_dropped as u16, got: sb.sprites_dropped as u16 });
        }
    }
    Ok(())
}
