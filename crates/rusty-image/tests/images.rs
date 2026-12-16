//! Le stesse immagini viste da noi e da altre librerie.

use image::{DynamicImage, ImageFormat, Rgb, RgbImage, RgbaImage};
use rusty_image::*;
use std::io::Cursor;

const WANT: Want = Want { width: 400, height: 400, under: [16, 16, 16], as_is: false };

/// Sfumature, bordi netti e un po' di rumore: ciò che mette in difficoltà.
fn scene(w: u32, h: u32) -> RgbImage {
    let mut x = 1u32;
    RgbImage::from_fn(w, h, |i, j| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let (u, v) = (i as f32 / w as f32, j as f32 / h as f32);
        let disc = (u - 0.6).hypot(v - 0.4) < 0.2;
        let base = if disc { [240.0, 120.0, 20.0] } else { [255.0 * u, 255.0 * v, 128.0 + 100.0 * (u * 9.0).sin()] };
        Rgb(base.map(|c| (c + (x % 13) as f32 - 6.0).clamp(0.0, 255.0) as u8))
    })
}

/// La media dell'area, fatta senza fretta.
fn average(i: &RgbImage, w: usize, h: usize) -> Vec<[f32; 3]> {
    let (iw, ih) = (i.width() as f32, i.height() as f32);
    let cover = |k: u32, a: f32, b: f32| (b.min(k as f32 + 1.0) - a.max(k as f32)).max(0.0);
    (0..w * h)
        .map(|n| {
            let (x, y) = ((n % w) as f32, (n / w) as f32);
            let (x0, x1, y0, y1) = (x * iw / w as f32, (x + 1.0) * iw / w as f32, y * ih / h as f32, (y + 1.0) * ih / h as f32);
            let (mut sum, mut all) = ([0.0; 3], 0.0);
            for j in y0 as u32..(y1.ceil() as u32).min(i.height()) {
                for k in x0 as u32..(x1.ceil() as u32).min(i.width()) {
                    let a = cover(k, x0, x1) * cover(j, y0, y1);
                    (0..3).for_each(|c| sum[c] += a * i.get_pixel(k, j)[c] as f32);
                    all += a;
                }
            }
            sum.map(|s| s / all)
        })
        .collect()
}

/// Quanto si somigliano: scarto medio, in 255esimi, su quadratini di 4 × 4 punti, dove i puntini del disegno si compensano.
fn distance(p: &Picture, truth: &RgbImage) -> f32 {
    let want = average(truth, p.width, p.height);
    let off = |n: usize| {
        let (v, t) = (p.pixels[n], want[n]);
        let c = [(v >> 11) as f32 * 255.0 / 31.0, (v >> 5 & 63) as f32 * 255.0 / 63.0, (v & 31) as f32 * 255.0 / 31.0];
        [0, 1, 2].map(|i| c[i] - t[i])
    };
    let (mut sum, mut count) = (0.0, 0.0);
    for y in (0..p.height - 3).step_by(4) {
        for x in (0..p.width - 3).step_by(4) {
            let all = (0..16).map(|k| off((y + k / 4) * p.width + x + k % 4)).fold([0.0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
            (sum, count) = (sum + all.iter().map(|v| v.abs() / 48.0).sum::<f32>(), count + 1.0);
        }
    }
    sum / count
}

/// Come lo legge l'app: una finestra che scorre, e cresce solo se serve.
fn in_pieces(file: &[u8], piece: usize) -> Result<Picture, Error> {
    let mut d = Decoder::new(file, WANT).ok_or(Error::Broken)?;
    let (mut from, mut len) = (0usize, piece);
    for _ in 0..1_000_000 {
        let to = (from + len).min(file.len());
        match d.step(&file[from.min(to)..to], to == file.len())? {
            Step::Going(n) => (from, len) = (from + n as usize, piece),
            Step::More(n) => {
                assert!(to < file.len(), "chiede di più a file finito");
                (from, len) = (from + n as usize, len + piece);
            }
            Step::Done(p) => return Ok(p),
        }
    }
    panic!("non finisce")
}

fn jpeg(i: &RgbImage, quality: u8, sampling: jpeg_encoder::SamplingFactor, progressive: bool, restart: u16) -> Vec<u8> {
    let mut out = vec![];
    let mut e = jpeg_encoder::Encoder::new(&mut out, quality);
    e.set_sampling_factor(sampling);
    e.set_progressive(progressive);
    e.set_restart_interval(restart);
    e.encode(i, i.width() as u16, i.height() as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

#[test]
fn jpegs_look_like_everybody_elses() {
    use jpeg_encoder::SamplingFactor::*;
    for (w, h) in [(37, 21), (300, 200), (401, 800), (1000, 750), (1600, 500), (2500, 1900), (3300, 3301)] {
        let truth = scene(w, h);
        for sampling in [F_1_1, F_2_1, F_1_2, F_2_2, F_4_1] {
            for (progressive, restart) in [(false, 0), (false, 7), (true, 0)] {
                let file = jpeg(&truth, 90, sampling, progressive, restart);
                let p = decode(&file, WANT).unwrap();
                assert_eq!(p.full, (w, h));
                assert!(p.width <= 400 && p.height <= 400 && (w <= 400 || p.width == 400 || p.height == 400), "{w}x{h} {}x{}", p.width, p.height);
                let others = image::load_from_memory_with_format(&file, ImageFormat::Jpeg).unwrap().to_rgb8();
                let d = distance(&p, &others);
                // Da piccola si vedono i colori dimezzati: altri li sfumano, noi li ripetiamo.
                println!("{w}x{h} {sampling:?} {progressive}: {d:.2}");
                assert!(d < if w < 100 { 3.0 } else { 1.0 }, "{w}x{h} {sampling:?} progressivo {progressive} {restart}: {d}");
                if w == 1000 {
                    for piece in [4096, 5000, 65536] {
                        assert!(in_pieces(&file, piece).unwrap() == p, "a pezzi da {piece}");
                    }
                }
            }
        }
    }
}

/// Dieci passate, comprese quelle che aggiungono un bit alla volta: così scrive libjpeg, e quindi quasi tutto il web.
const MANY_PASSES: [&[u8]; 2] = [include_bytes!("data/passate.jpg"), include_bytes!("data/passate-piccola.jpg")];

#[test]
fn many_passes() {
    for file in MANY_PASSES {
        let others = image::load_from_memory_with_format(file, ImageFormat::Jpeg).unwrap().to_rgb8();
        let p = decode(file, WANT).unwrap();
        let d = distance(&p, &others);
        assert!(d < 1.0, "{d}");
        for piece in [1024, 4096, 5000] {
            assert!(in_pieces(file, piece).unwrap() == p, "a pezzi da {piece}");
        }
    }
}

#[test]
fn grey_jpegs_and_photos_taken_sideways() {
    let truth = scene(640, 480);
    let grey = DynamicImage::ImageRgb8(truth.clone()).to_luma8();
    let mut file = vec![];
    jpeg_encoder::Encoder::new(&mut file, 90).encode(&grey, 640, 480, jpeg_encoder::ColorType::Luma).unwrap();
    assert!(distance(&decode(&file, WANT).unwrap(), &DynamicImage::ImageLuma8(grey).to_rgb8()) < 1.0);

    let file = jpeg(&truth, 95, jpeg_encoder::SamplingFactor::F_1_1, false, 0);
    let i = DynamicImage::ImageRgb8(truth);
    // Come va raddrizzata, per ogni valore: è l'inverso di com'era stata girata.
    let turned = [i.clone(), i.fliph(), i.rotate180(), i.flipv(), i.rotate90().fliph(), i.rotate90(), i.rotate270().fliph(), i.rotate270()];
    for (n, want) in turned.iter().enumerate() {
        for small in [false, true] {
            let v = n as u8 + 1;
            let mut exif = b"\xFF\xE1\x00\x00Exif\0\0".to_vec();
            exif.extend(if small { *b"II\x2A\0\x08\0\0\0" } else { *b"MM\0\x2A\0\0\0\x08" });
            exif.extend(if small { [1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, v, 0, 0, 0] } else { [0, 1, 1, 0x12, 0, 3, 0, 0, 0, 1, 0, v, 0, 0] });
            exif.extend([0; 4]);
            let len = exif.len() as u16 - 2;
            exif[2..4].copy_from_slice(&len.to_be_bytes());
            let whole = [&file[..2], &exif, &file[2..]].concat();
            let p = decode(&whole, WANT).unwrap();
            assert_eq!(p.full, (want.width(), want.height()));
            let d = distance(&p, &want.to_rgb8());
            assert!(d < 1.0, "girata {v}: {d}");
        }
    }
}

#[test]
fn pngs_and_bmps_too() {
    let truth = scene(900, 333);
    let i = DynamicImage::ImageRgb8(truth.clone());
    let save = |i: &DynamicImage, f: ImageFormat| {
        let mut out = Cursor::new(vec![]);
        i.write_to(&mut out, f).unwrap();
        out.into_inner()
    };
    // Trasparente a strisce: sotto si vede il colore dello sfondo.
    let clear = RgbaImage::from_fn(900, 333, |x, y| {
        let p = truth.get_pixel(x, y);
        image::Rgba([p[0], p[1], p[2], (x % 256) as u8])
    });
    let under = RgbImage::from_fn(900, 333, |x, y| {
        let a = (x % 256) as f32 / 255.0;
        Rgb(truth.get_pixel(x, y).0.map(|c| (c as f32 * a + 16.0 * (1.0 - a)).round() as u8))
    });
    let luma = DynamicImage::ImageLuma8(i.to_luma8());
    for (what, file, want) in [
        ("png", save(&i, ImageFormat::Png), truth.clone()),
        ("png grigio", save(&luma, ImageFormat::Png), luma.to_rgb8()),
        ("png a 16 bit", save(&DynamicImage::ImageRgb16(i.to_rgb16()), ImageFormat::Png), truth.clone()),
        ("png trasparente", save(&DynamicImage::ImageRgba8(clear), ImageFormat::Png), under),
        ("bmp", save(&i, ImageFormat::Bmp), truth.clone()),
        ("bmp a 8 bit", save(&luma, ImageFormat::Bmp), luma.to_rgb8()),
    ] {
        let p = decode(&file, WANT).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!((p.width, p.height, p.full), (400, 148, (900, 333)), "{what}");
        let d = distance(&p, &want);
        assert!(d < 1.0, "{what}: {d}");
        for piece in [100, 4096, 70_000] {
            assert!(in_pieces(&file, piece).unwrap() == p, "{what} a pezzi da {piece}");
        }
    }
}

#[test]
fn ruined_files_never_stop_us() {
    let truth = scene(500, 400);
    let save = |f: ImageFormat| {
        let mut out = Cursor::new(vec![]);
        DynamicImage::ImageRgb8(truth.clone()).write_to(&mut out, f).unwrap();
        out.into_inner()
    };
    let files = [
        jpeg(&truth, 80, jpeg_encoder::SamplingFactor::F_2_2, false, 5),
        jpeg(&truth, 80, jpeg_encoder::SamplingFactor::F_2_2, true, 0),
        MANY_PASSES[1].to_vec(),
        save(ImageFormat::Png),
        save(ImageFormat::Bmp),
    ];
    let mut x = 88_172_645_463_325_252u64;
    let mut roll = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let mut seen = 0;
    for file in &files {
        // Tronchi: se qualche riga è arrivata si vede.
        for part in 1..20 {
            seen += in_pieces(&file[..file.len() * part / 20], 4096).is_ok() as u32;
        }
        for _ in 0..1500 {
            let mut bad = file.clone();
            for _ in 0..1 + roll(6) {
                let at = if roll(2) == 0 { roll(700.min(bad.len())) } else { roll(bad.len()) };
                bad[at] = roll(256) as u8;
            }
            let _ = in_pieces(&bad, 3000 + roll(9000));
        }
    }
    assert!(seen > 50, "{seen}");
}
