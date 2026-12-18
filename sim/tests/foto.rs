//! Foto sul PC: la camera non c'è, ma la microSD finta ha già sei foto. Galleria, vista, scorrimento, ingrandimento,
//! cestino. Le immagini restano in `target/sim/files-foto-*.png`.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{App, files, pc::Reader};
use std::{thread, time::Duration};

/// Una foto inventata, 1288 × 728 come quelle della camera: un tramonto che cambia con `n`.
pub fn photo(n: u32) -> Vec<u8> {
    let (w, h) = (1288u32, 728u32);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let sun = (-((u - 0.2 - n as f32 * 0.12) * 1.77).hypot(v - 0.45).powi(2) * 40.0).exp();
            let sky = [60.0 + 160.0 * v + n as f32 * 10.0, 50.0 + 90.0 * v, 140.0 - 70.0 * v];
            let hill = v > 0.62 + 0.08 * (u * 9.0 + n as f32).sin();
            let c = if hill { [30.0, 50.0 + 30.0 * v, 40.0] } else { sky };
            rgb.extend([c[0] + 255.0 * sun, c[1] + 190.0 * sun, c[2] + 80.0 * sun].map(|c| c.clamp(0.0, 255.0) as u8));
        }
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

fn main(app: App) {
    files::wait(async {
        files::make_folder("1/Foto").await.unwrap();
        for n in 0..6 {
            put(&format!("1/Foto/2026-12-17 22.0{n}.01.jpg"), &photo(n)).await.unwrap();
        }
    });
    ready();
    foto::photo(app);
}

#[test]
fn photos() {
    let (robot, app) = Robot::start(Reader::blank(64), false, main);
    let r = &robot;
    r.save("foto-camera");
    // L'ultimo scatto apre la galleria.
    r.tap(95, 294);
    thread::sleep(Duration::from_millis(1500));
    r.still();
    r.save("foto-galleria");
    // La prima foto.
    r.tap(140, 170);
    thread::sleep(Duration::from_millis(800));
    r.still();
    r.save("foto-vista");
    // Verso la prossima, col dito.
    for n in 0..=12 {
        r.finger(Some((800 - n * 50, 300)), 12);
    }
    r.finger(None, 60);
    thread::sleep(Duration::from_millis(600));
    r.still();
    r.save("foto-seconda");
    // Due tocchi: ingrandita.
    for _ in 0..2 {
        r.finger(Some((600, 260)), 50);
        r.finger(None, 80);
    }
    thread::sleep(Duration::from_millis(1200));
    r.still();
    r.save("foto-zoom");
    for _ in 0..2 {
        r.finger(Some((600, 260)), 50);
        r.finger(None, 80);
    }
    r.still();
    // Il cestino, due volte: la foto se ne va.
    r.tap(1024 - 52, 52);
    r.save("foto-cestino");
    r.tap(1024 - 52, 52);
    thread::sleep(Duration::from_millis(600));
    r.still();
    r.save("foto-dopo");
    // Indietro: la galleria ne ha una di meno; e indietro ancora si esce.
    r.tap(52, 52);
    r.save("foto-galleria-dopo");
    r.tap(52, 52);
    assert_eq!(app.join().unwrap(), 0);
}
