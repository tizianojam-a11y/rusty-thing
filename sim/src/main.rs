//! rusty-sim: esegue la PPU sull'host. Oggi: scena demo, 120 frame, tempi, PNG.
//! Domani: finestra SDL, touch con il mouse, stessa API del kernel.

use rusty_ppu::*;
use std::fs::File;
use std::io::BufWriter;
use std::time::Instant;

const W: usize = 1024;
const H: usize = 600;

/// Tileset procedurale: 0 vuoto, 1 cielo, 2 mattone, 3 mattone chiaro, 4 erba, 5 terra, 6 stella.
fn build_tiles() -> Vec<u8> {
    let mut t = vec![0u8; 8 * TILE_BYTES];
    // 1: cielo pieno (indice 1)
    t[1 * TILE_BYTES..2 * TILE_BYTES].fill(1);
    // 2: mattone con fuga
    for y in 0..8 {
        for x in 0..8 {
            let fuga = y == 7 || (if y < 4 { x == 7 } else { x == 3 });
            t[2 * TILE_BYTES + y * 8 + x] = if fuga { 3 } else { 2 };
        }
    }
    // 3: mattone chiaro
    t[3 * TILE_BYTES..4 * TILE_BYTES].fill(3);
    // 4: erba (cima irregolare su terra)
    for y in 0..8 {
        for x in 0..8 {
            let top = [1, 0, 2, 1, 0, 1, 2, 0][x];
            t[4 * TILE_BYTES + y * 8 + x] = if y < top { 0 } else if y < 3 { 4 } else { 5 };
        }
    }
    // 5: terra
    t[5 * TILE_BYTES..6 * TILE_BYTES].fill(5);
    // 6: stella: cielo con un punto chiaro
    t[6 * TILE_BYTES..7 * TILE_BYTES].fill(1);
    t[6 * TILE_BYTES + 3 * 8 + 4] = 6;
    t[6 * TILE_BYTES + 4 * 8 + 3] = 6;
    t
}

/// Sprite 16×16: una navicella (4 tile: TL, TR, BL, BR), indici 7-9.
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
            let idx = match ch { 'H' => 7, 'C' => 8, 'W' => 9, 'F' => 10, _ => 0 };
            let tile = (y / 8) * 2 + (x / 8);
            t[tile * TILE_BYTES + (y % 8) * 8 + (x % 8)] = idx;
        }
    }
    t
}

fn save_png(path: &str, fb: &[u16]) {
    let file = File::create(path).unwrap();
    let mut enc = png::Encoder::new(BufWriter::new(file), W as u32, H as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().unwrap();
    let mut rgb8 = Vec::with_capacity(W * H * 3);
    for &p in fb {
        let r = ((p >> 11) & 0x1F) as u8;
        let g = ((p >> 5) & 0x3F) as u8;
        let b = (p & 0x1F) as u8;
        rgb8.push((r << 3) | (r >> 2));
        rgb8.push((g << 2) | (g >> 4));
        rgb8.push((b << 3) | (b >> 2));
    }
    w.write_image_data(&rgb8).unwrap();
}

fn main() {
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

    let tiles = build_tiles();
    let ts = Tileset::new(&tiles);
    let sprite_tiles = build_sprite_tiles();

    // Layer 2 (fondo): cielo con stelle, 64×64 tile.
    let mw = 64;
    let mh = 64;
    let mut sky = vec![MapEntry::new(1); mw * mh];
    let mut seed = 12345u32;
    for e in sky.iter_mut() {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        if (seed >> 16) % 23 == 0 { *e = MapEntry::new(6); }
    }
    // Layer 1 (mezzo): muro di mattoni a fasce, 128×75 tile (1024×600).
    let ww = 128;
    let wh = 75;
    let mut wall = vec![MapEntry::new(0); ww * wh];
    for ty in 40..wh {
        for tx in 0..ww {
            let e = if (tx / 16 + ty / 8) % 3 == 0 { MapEntry::new(2) } else { MapEntry::new(0) };
            wall[ty * ww + tx] = e;
        }
    }
    // Layer 0 (fronte): terreno con erba, con priorità alta nelle ultime 3 righe (passa sopra gli sprite).
    let mut ground = vec![MapEntry::new(0); ww * wh];
    for tx in 0..ww {
        ground[68 * ww + tx] = MapEntry::new(4);
        for ty in 69..wh {
            ground[ty * ww + tx] = MapEntry::with_flags(5, if ty >= 72 { MapEntry::PRIO } else { 0 });
        }
    }

    let mut sprites = vec![Sprite::default(); 200];
    for (i, s) in sprites.iter_mut().enumerate() {
        s.tile = 0;
        s.size = 1;
        s.flags = Sprite::VISIBLE | if i % 7 == 0 { Sprite::FLIP_X } else { 0 };
    }

    let mut fb = vec![0u16; W * H];
    let frames = 120;
    let mut total = 0u128;
    let mut last = FrameStats::default();
    let t_all = Instant::now();
    for f in 0..frames {
        let mut l_sky = Layer::new(ts, &sky, mw, mh);
        l_sky.scroll_x = f / 4;
        let mut l_wall = Layer::new(ts, &wall, ww, wh);
        l_wall.scroll_x = f / 2;
        let mut l_ground = Layer::new(ts, &ground, ww, wh);
        l_ground.scroll_x = f;
        let mut layers = [None; MAX_LAYERS];
        layers[0] = Some(l_ground);
        layers[1] = Some(l_wall);
        layers[2] = Some(l_sky);
        for (i, s) in sprites.iter_mut().enumerate() {
            let ph = (f as f32 + i as f32 * 3.0) * 0.05;
            s.x = (60 + (i % 20) * 48) as i16 + (ph.sin() * 20.0) as i16;
            s.y = (40 + (i / 20) * 50) as i16 + (ph.cos() * 16.0) as i16;
        }
        let scene = Scene { palette: &pal, backdrop: rgb(0, 0, 0), layers, sprites: &sprites, sprite_tiles: Tileset::new(&sprite_tiles) };
        let t0 = Instant::now();
        last = render(&scene, &mut fb, W, H);
        total += t0.elapsed().as_micros();
    }
    let wall = t_all.elapsed();
    let avg_us = total / frames as u128;
    println!("rusty-sim  {W}x{H}  {frames} frame  media {avg_us} us/frame  ({:.1} fps possibili sull'host)", 1e6 / avg_us as f64);
    println!("ultimo frame: {last:?}");
    println!("tempo totale {wall:?}");
    save_png("frame.png", &fb);
    println!("scritto frame.png");
}
