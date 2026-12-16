//! Ciò che si prepara per il decodificatore del chip, e ciò che si fa con le sue righe.

use image::{ImageFormat, Rgb, RgbImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rusty_abi::jpeg::{FULL, GRAY, HALF, QUARTER};
use rusty_image::{Strips, Want, plan::{Ready, Refusal}};

fn scene(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, ((x / 9 + y / 7) % 2 * 180) as u8]))
}

fn jpeg(i: &RgbImage, s: SamplingFactor, progressive: bool, restart: u16) -> Vec<u8> {
    let mut out = vec![];
    let mut e = Encoder::new(&mut out, 90);
    e.set_sampling_factor(s);
    e.set_progressive(progressive);
    e.set_restart_interval(restart);
    e.encode(i, i.width() as u16, i.height() as u16, ColorType::Rgb).unwrap();
    out
}

#[test]
fn only_what_the_chip_can_read() {
    let i = scene(333, 251);
    for (s, kind, whole) in [(SamplingFactor::F_1_1, FULL, (336, 256)), (SamplingFactor::F_2_1, HALF, (336, 256)), (SamplingFactor::F_2_2, QUARTER, (336, 256))] {
        let file = jpeg(&i, s, false, 9);
        let r = Ready::new(&file).unwrap();
        assert_eq!((r.plan.width, r.plan.height, r.plan.sampling, r.plan.restart, r.plan.whole(), r.turn), (333, 251, kind, 9, whole, 1));
        assert_eq!(file[r.scan..r.scan + 2], [0xFF, 0xDA]);
        // Ogni codice comincia dove finisce quello più corto, e ce ne sono quanti i valori.
        for c in &r.plan.codes {
            assert!(c.total.is_sorted() && c.total[15] > 0 && c.least.iter().filter(|l| **l != 0xFFFF).is_sorted());
        }
    }
    let mut gray = vec![];
    Encoder::new(&mut gray, 90).encode(&[7; 64 * 33], 64, 33, ColorType::Luma).unwrap();
    assert_eq!(Ready::new(&gray).map(|r| (r.plan.sampling, r.plan.whole(), r.plan.line())), Ok((GRAY, (64, 40), 64)));
    // In più passate, o con i colori dimezzati in un modo strano.
    for file in [jpeg(&i, SamplingFactor::F_2_2, true, 0), jpeg(&i, SamplingFactor::F_4_1, false, 0)] {
        assert_eq!(Ready::new(&file).err(), Some(Refusal::Never));
    }
}

#[test]
fn broken_headers_never_panic() {
    let file = jpeg(&scene(64, 64), SamplingFactor::F_2_2, false, 0);
    let scan = Ready::new(&file).unwrap().scan;
    for cut in 0..scan + 10 {
        assert_eq!(Ready::new(&file[..cut]).err(), Some(Refusal::Short), "{cut}");
    }
    let mut x = 1u32;
    for _ in 0..200_000 {
        let mut bad = file.clone();
        for _ in 0..3 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            bad[x as usize % (scan + 14)] = (x >> 24) as u8;
        }
        if let Ok(r) = Ready::new(&bad) {
            assert!(r.plan.whole().0 <= 0x3FFF && r.plan.whole().1 <= 0x3FFF && r.plan.parts.iter().all(|p| p.quant < 4 || r.plan.sampling == GRAY));
        }
    }
}

/// Le righe del chip rimpicciolite, e la stessa foto letta da noi: devono sembrare uguali.
#[test]
fn strips_make_the_same_picture() {
    for (w, h) in [(37, 21), (300, 200), (401, 800), (1000, 750), (1602, 500), (3300, 3301)] {
        let file = jpeg(&scene(w, h), SamplingFactor::F_1_1, false, 0);
        let full = image::load_from_memory_with_format(&file, ImageFormat::Jpeg).unwrap().to_rgb8();
        for gray in [false, true] {
            let want = Want { width: 400, height: 400, under: [0; 3], as_is: false };
            let line = w.next_multiple_of(16) as usize;
            let rows: Vec<u8> = (0..h.next_multiple_of(16) as usize * line)
                .flat_map(|i| {
                    let p = full.get_pixel(((i % line) as u32).min(w - 1), ((i / line) as u32).min(h - 1));
                    let v = (p[0] as u16 >> 3) << 11 | (p[1] as u16 >> 2) << 5 | p[2] as u16 >> 3;
                    if gray { vec![p[1]] } else { v.to_le_bytes().to_vec() }
                })
                .collect();
            let mut s = Strips::new((w, h), line, gray, 1, &want);
            rows.chunks(line * if gray { 1 } else { 2 } * 32).for_each(|r| s.push(r));
            let p = s.finish();
            let small = image::imageops::thumbnail(&full, p.width as u32, p.height as u32);
            assert_eq!(p.full, (w, h));
            assert!(p.width.max(p.height) == 400.min(w.max(h) as usize), "{w}x{h}: {}x{}", p.width, p.height);
            let (mut sum, mut lean) = (0i64, 0i64);
            for (v, t) in p.pixels.iter().zip(small.pixels()) {
                for (a, b) in [((v >> 11) as i64 * 255 / 31, t[if gray { 1 } else { 0 }]), ((v >> 5 & 63) as i64 * 255 / 63, t[1])] {
                    (sum, lean) = (sum + (a - b as i64).abs(), lean + a - b as i64);
                }
            }
            let n = p.pixels.len() as f64 * 2.0;
            println!("{w}x{h} grigia {gray}: scarto {:.2}, tendenza {:.2}", sum as f64 / n, lean as f64 / n);
            assert!(sum as f64 / n < 4.5 && (lean as f64 / n).abs() < 2.5, "{w}x{h} {gray}");
        }
    }
}

#[test]
fn photos_taken_sideways_stand_up() {
    let want = Want { width: 100, height: 100, under: [0; 3], as_is: false };
    let rows: Vec<u8> = (0..64u16 * 32).flat_map(|i| if i % 64 < 32 { 0xF800u16 } else { 0x001F }.to_le_bytes()).collect();
    let mut s = Strips::new((64, 32), 64, false, 6, &want);
    s.push(&rows);
    let p = s.finish();
    assert_eq!((p.width, p.height, p.full, p.pixels[0], p.pixels[32 * 64 - 1]), (32, 64, (32, 64), 0xF800, 0x001F));
}
