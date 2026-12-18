//! Renders one frame of a small parallax scene and writes it as a PPM image.
//!
//! ```text
//! cargo run -p rusty-ppu --example parallax --features std [-- out.ppm]
//! ```
//!
//! Everything is generated in code: three tile layers (sky, mountains, ground) and 48 sprites.
//! The frame is composed in bands of 8 rows by two threads, the way the two cores of the
//! ESP32-P4 do it: each band is small enough to live in fast internal RAM.

use rusty_ppu::*;

const W: usize = 512;
const H: usize = 288;
/// Rows composed per call to `render_band`.
const BAND: usize = 8;
/// Every map is 64 x 36 tiles: as wide as the screen, then it wraps around.
const MAP_W: usize = 64;
const MAP_H: usize = H / TILE;
/// Tile row of the grass line; dirt below it, priority dirt from `BURY` down.
const GROUND: usize = 29;
const BURY: usize = 33;

// Palette indices. Index 0 is always transparent.
const SKY: u8 = 1; // 1..=8: sky gradient, top to bottom
const STAR: u8 = 9;
const ROCK: u8 = 10;
const ROCK_DARK: u8 = 11;
const SNOW: u8 = 12;
const GRASS: u8 = 13;
const DIRT: u8 = 14;
const BRICK: u8 = 15;
const MORTAR: u8 = 16;
const HULL: u8 = 17;
const GLASS: u8 = 18;
const FLAME: u8 = 19;
const OUTLINE: u8 = 20;

// Layer tiles.
const T_SKY: u16 = 1; // 1..=8, one per sky shade
const T_STAR: u16 = 9;
const T_ROCK: u16 = 10;
const T_UP: u16 = 11; // slope rising to the right
const T_DOWN: u16 = 12; // slope falling to the right
const T_PEAK: u16 = 13;
const T_GRASS: u16 = 14;
const T_DIRT: u16 = 15;
const T_BRICK: u16 = 16;

fn palette() -> [Rgb565; 256] {
    let mut pal = [0; 256];
    for i in 0..8u8 {
        // From night blue at the top to a warm orange at the horizon.
        pal[(SKY + i) as usize] = rgb(16 + i * 30, 16 + i * 16, 64 + i * 6);
    }
    let colours = [
        (STAR, rgb(255, 255, 210)), (ROCK, rgb(96, 90, 110)), (ROCK_DARK, rgb(70, 64, 86)),
        (SNOW, rgb(235, 240, 255)), (GRASS, rgb(70, 170, 60)), (DIRT, rgb(110, 76, 44)),
        (BRICK, rgb(170, 80, 50)), (MORTAR, rgb(210, 170, 130)), (HULL, rgb(200, 210, 230)),
        (GLASS, rgb(110, 210, 255)), (FLAME, rgb(255, 150, 30)), (OUTLINE, rgb(30, 30, 40)),
    ];
    for (i, c) in colours {
        pal[i as usize] = c;
    }
    pal
}

/// One 8x8 tile from a function of the pixel position.
fn tile(f: impl Fn(usize, usize) -> u8) -> [u8; TILE_BYTES] {
    core::array::from_fn(|i| f(i % TILE, i / TILE))
}

fn layer_tiles() -> Vec<u8> {
    let rock = |x: usize, y: usize| if (x + 2 * y).is_multiple_of(5) { ROCK_DARK } else { ROCK };
    let mut tiles = vec![tile(|_, _| 0)];
    tiles.extend((0..8).map(|i| tile(move |_, _| SKY + i)));
    tiles.push(tile(|x, y| if (x == 3 && (2..5).contains(&y)) || (y == 3 && (2..5).contains(&x)) { STAR } else { SKY }));
    tiles.push(tile(rock));
    tiles.push(tile(move |x, y| if x + y >= 7 { rock(x, y) } else { 0 }));
    tiles.push(tile(move |x, y| if y >= x { rock(x, y) } else { 0 }));
    tiles.push(tile(move |x, y| match (2 * y + 1).cmp(&(7usize.abs_diff(2 * x))) {
        std::cmp::Ordering::Less => 0,
        _ if y < 4 => SNOW,
        _ => rock(x, y),
    }));
    tiles.push(tile(|x, y| if y < 3 || (y == 3 && x % 3 == 0) { GRASS } else { DIRT }));
    tiles.push(tile(|x, y| if (x + y) % 7 == 0 { ROCK_DARK } else { DIRT }));
    tiles.push(tile(|x, y| if y % 4 == 3 || (x + if y < 4 { 0 } else { 4 }) % 8 == 7 { MORTAR } else { BRICK }));
    tiles.concat()
}

/// A 16x16 ship pointing right, as the four 8x8 tiles a sprite of size 1 expects: TL, TR, BL, BR.
fn ship_tiles() -> Vec<u8> {
    let pixel = |x: f32, y: f32| {
        let body = ((x - 9.0) / 6.0).powi(2) + ((y - 8.0) / 3.5).powi(2);
        if (x - 11.0).powi(2) + (y - 7.0).powi(2) <= 3.0 {
            GLASS
        } else if body <= 0.6 {
            HULL
        } else if body <= 1.0 || ((4.0..=7.0).contains(&x) && (2.0..=5.0).contains(&y) && y >= 9.0 - x) {
            OUTLINE
        } else if x <= 3.0 && (y - 8.0).abs() <= x / 2.0 {
            FLAME
        } else {
            0
        }
    };
    let mut tiles = vec![0u8; 4 * TILE_BYTES];
    for y in 0..16 {
        for x in 0..16 {
            tiles[(y / 8 * 2 + x / 8) * TILE_BYTES + y % 8 * TILE + x % 8] = pixel(x as f32, y as f32);
        }
    }
    tiles
}

fn maps() -> (Vec<MapEntry>, Vec<MapEntry>, Vec<MapEntry>) {
    let at = |tx: usize, ty: usize| ty * MAP_W + tx;
    // Sky: dark for the first rows, then eight shades down to the horizon, with a few stars.
    let mut sky = vec![MapEntry::default(); MAP_W * MAP_H];
    for ty in 0..MAP_H {
        for tx in 0..MAP_W {
            let shade = (ty.saturating_sub(8) * 8 / (MAP_H - 8)).min(7) as u16;
            let star = ty < 8 && (tx * 7 + ty * 13) % 17 == 0;
            sky[at(tx, ty)] = MapEntry::new(if star { T_STAR } else { T_SKY + shade });
        }
    }
    // Mountains: the highest of a few cones, so neighbouring columns differ by at most one tile.
    let peaks = [(5, 9), (17, 13), (30, 8), (44, 12), (56, 7)];
    let height = |tx: usize| {
        let cone = |&(px, h): &(usize, usize)| h.saturating_sub(tx.abs_diff(px).min(MAP_W - tx.abs_diff(px)));
        peaks.iter().map(cone).max().unwrap()
    };
    let mut hills = vec![MapEntry::default(); MAP_W * MAP_H];
    for tx in 0..MAP_W {
        let h = height(tx);
        let (left, right) = (height((tx + MAP_W - 1) % MAP_W), height((tx + 1) % MAP_W));
        let top = match (left < h, right < h) {
            (true, true) => T_PEAK,
            (true, false) => T_UP,
            (false, true) => T_DOWN,
            _ => T_ROCK,
        };
        hills[at(tx, GROUND - h)] = MapEntry::new(top);
        for ty in GROUND - h + 1..MAP_H {
            hills[at(tx, ty)] = MapEntry::new(T_ROCK);
        }
    }
    // Ground: grass, dirt, two brick platforms. The lowest rows have priority: sprites go behind them.
    let mut ground = vec![MapEntry::default(); MAP_W * MAP_H];
    for tx in (10..16).chain(38..46) {
        ground[at(tx, 21)] = MapEntry::new(T_BRICK);
    }
    for tx in 0..MAP_W {
        ground[at(tx, GROUND)] = MapEntry::new(T_GRASS);
        for ty in GROUND + 1..MAP_H {
            ground[at(tx, ty)] = MapEntry::with_flags(T_DIRT, if ty >= BURY { MapEntry::PRIO } else { 0 });
        }
    }
    (sky, hills, ground)
}

fn sprites() -> Vec<Sprite> {
    let mut sprites: Vec<Sprite> = (0..44)
        .map(|i| {
            let (row, col) = (i / 11, i % 11);
            let y = 40.0 + row as f32 * 42.0 + 14.0 * (col as f32 * 0.7 + row as f32).sin();
            // The second and fourth rows fly to the left.
            let flip = if row % 2 == 1 { Sprite::FLIP_X } else { 0 };
            Sprite { x: (col * 46 + row * 12) as i16, y: y as i16, tile: 0, size: 1, flags: Sprite::VISIBLE | flip }
        })
        .collect();
    // Four ships half buried in the priority dirt; the last one has priority itself and stays in front.
    for (k, x) in [60, 180, 300, 420].into_iter().enumerate() {
        let prio = if k == 3 { Sprite::PRIO } else { 0 };
        sprites.push(Sprite { x, y: (BURY * TILE - 8) as i16, tile: 0, size: 1, flags: Sprite::VISIBLE | prio });
    }
    sprites
}

/// Tiles converted to RGB565 for the fast path, which then needs 16-byte aligned rows.
fn convert(tiles: &[u8], pal: &[Rgb565; 256]) -> (Vec<DirectTile>, Vec<TileInfo>) {
    let n = tiles.len() / TILE_BYTES;
    let (mut direct, mut info) = (vec![DirectTile::EMPTY; n], vec![TileInfo::default(); n]);
    DirectTiles::convert(&Tileset::new(tiles), pal, &mut direct, &mut info);
    (direct, info)
}

/// One band of rows, aligned for the fast path.
#[repr(C, align(16))]
struct Band([Rgb565; W * BAND]);

/// Composes the rows of `out`, the first of which is screen row `y0`, one band at a time.
fn render_rows(scene: &Scene, out: &mut [Rgb565], y0: usize) -> FrameStats {
    let mut band = Box::new(Band([0; W * BAND]));
    let mut stats = FrameStats::default();
    for (i, dst) in out.chunks_mut(W * BAND).enumerate() {
        let rows = &mut band.0[..dst.len()];
        stats += render_band(scene, rows, W, y0 + i * BAND);
        dst.copy_from_slice(rows);
    }
    stats
}

fn main() -> std::io::Result<()> {
    let path = std::env::args().nth(1).unwrap_or_else(|| "parallax.ppm".into());
    let pal = palette();
    let (tiles, ship) = (layer_tiles(), ship_tiles());
    let ((direct, info), (ship_direct, ship_info)) = (convert(&tiles, &pal), convert(&ship, &pal));
    let tileset = Tileset::new(&tiles).with_direct(DirectTiles::from_parts(&direct, &info));
    let (sky, hills, ground) = maps();
    let sprites = sprites();

    // Layer 0 is in front. Each layer scrolls by a different amount: that is the parallax.
    let mut layers = [None; MAX_LAYERS];
    for (slot, (map, scroll)) in layers.iter_mut().zip([(&ground, 96), (&hills, 40), (&sky, 8)]) {
        let mut layer = Layer::new(tileset, map, MAP_W, MAP_H);
        layer.scroll_x = scroll;
        *slot = Some(layer);
    }
    let scene = Scene {
        palette: &pal,
        backdrop: rgb(0, 0, 0),
        layers,
        sprites: &sprites,
        sprite_tiles: Tileset::new(&ship).with_direct(DirectTiles::from_parts(&ship_direct, &ship_info)),
    };

    let mut fb = vec![0; W * H];
    let start = std::time::Instant::now();
    let (top, bottom) = fb.split_at_mut(W * H / 2);
    let stats = std::thread::scope(|s| {
        let upper = s.spawn(|| render_rows(&scene, top, 0));
        let mut stats = render_rows(&scene, bottom, H / 2);
        stats += upper.join().unwrap();
        stats
    });
    println!("{W}x{H} in {:?} on two threads: {stats:?}", start.elapsed());

    // RGB565 to the 8-bit RGB of a binary PPM.
    let mut ppm = format!("P6\n{W} {H}\n255\n").into_bytes();
    for p in fb {
        let (r, g, b) = (p >> 11, p >> 5 & 63, p & 31);
        ppm.extend([(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8]);
    }
    std::fs::write(&path, ppm)?;
    println!("wrote {path}");
    Ok(())
}
