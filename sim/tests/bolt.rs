//! Il lampo dell'apertura sopra la home vera: foto di alcuni quadri e il tempo che costa ognuno.

use rusty_hal::{SCREEN_H, SCREEN_W, TouchState};
use rusty_ui::{
    Painter,
    bolt::{Bolt, Row, SPANS, erase},
    home::{HomeScreen, SYSTEM},
    strings::Lang,
    theme::DARK,
};
use std::path::PathBuf;

fn save(name: &str, fb: &[u16]) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sim");
    std::fs::create_dir_all(&dir).unwrap();
    let rgb: Vec<u8> = fb.iter().flat_map(|p| [(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]).collect();
    let file = std::fs::File::create(dir.join(format!("bolt-{name}.png"))).unwrap();
    let mut e = png::Encoder::new(file, SCREEN_W as u32, SCREEN_H as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&rgb).unwrap();
}

#[test]
fn il_lampo_sulla_home() {
    let mut h = HomeScreen::new(Lang::It, 80);
    h.set_items(&SYSTEM);
    let mut now = 1_000_000;
    for _ in 0..200 {
        now += 16_667;
        h.handle(&TouchState::default(), now);
    }
    let mut clean = vec![0u16; SCREEN_W * SCREEN_H];
    h.paint(&mut Painter::new(&mut clean, SCREEN_W, 0, &DARK));
    // L'icona nel fuoco a destra, e il centro dello schermo.
    let bolt = Bolt::new((788, 300), 44, (512, 300), 0x5EED);
    let mut out = clean.clone();
    let (mut before, mut now) = (vec![[[0u16; 2]; SPANS]; SCREEN_H], vec![[[0u16; 2]; SPANS]; SCREEN_H]);
    let mut glow = vec![0u8; SCREEN_W * SCREEN_H];
    let (mut worst, mut worst_t, mut most) = (0u128, 0, 0usize);
    let shots = [40u64, 70, 100, 140, 200, 300, 600, 900];
    for t in (0..1_200_000u64).step_by(16_667).chain(shots.iter().map(|&s| s * 1000)) {
        let start = std::time::Instant::now();
        bolt.paint(t, &mut out, &clean, SCREEN_W, 0..SCREEN_H as i32, &before, &mut now, &mut glow);
        let took = start.elapsed().as_micros();
        if took > worst {
            (worst, worst_t) = (took, t / 1000);
        }
        // Pixel rimessi a posto più pixel accesi: quanto il quadro muove nella PSRAM.
        let pixels = |rows: &[Row]| rows.iter().flatten().map(|s| (s[1] - s[0]) as usize).sum::<usize>();
        let n = pixels(&before) + pixels(&now);
        most = most.max(n);
        core::mem::swap(&mut before, &mut now);
        if shots.contains(&(t / 1000)) && t % 1000 == 0 {
            save(&format!("{:03}", t / 1000), &out);
        }
    }
    println!("il quadro più caro sul PC: {worst} us a {worst_t} ms; al più {most} pixel toccati (lo schermo ne ha {})", SCREEN_W * SCREEN_H);
    // Tolto il lampo, la home è com'era.
    erase(&mut out, &clean, SCREEN_W, 0..SCREEN_H as i32, &before);
    assert!(out == clean);
}

/// Quanto costa un quadro del nucleo che pulsa, in media su molti quadri: è quello che dura finché l'app non arriva.
#[test]
fn pulse_cost() {
    let clean = vec![0x1082u16; SCREEN_W * SCREEN_H];
    let mut out = clean.clone();
    let bolt = Bolt::new((788, 300), 44, (512, 300), 0x5EED);
    let (mut before, mut now) = (vec![[[0u16; 2]; SPANS]; SCREEN_H], vec![[[0u16; 2]; SPANS]; SCREEN_H]);
    let mut glow = vec![0u8; SCREEN_W * SCREEN_H];
    let start = std::time::Instant::now();
    let n = 600u64;
    for k in 0..n {
        bolt.paint(800_000 + k * 16_667, &mut out, &clean, SCREEN_W, 0..SCREEN_H as i32, &before, &mut now, &mut glow);
        core::mem::swap(&mut before, &mut now);
    }
    println!("il nucleo che pulsa sul PC: {} us a quadro", start.elapsed().as_micros() as u64 / n);
}
