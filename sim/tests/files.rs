//! Sfoglia sul PC, con una microSD finta e un dito guidato dal programma. Ogni momento lascia un'immagine in
//! `target/sim/files-*.png`, da guardare.

mod robot;

use robot::{READER, Robot, put, ready};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::Reader,
};
use std::{
    thread,
    time::{Duration, Instant},
};

/// Una foto inventata: cielo, sole, mare e un molo.
fn photo(w: u32, h: u32) -> Vec<u8> {
    let mut rgb = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let sun = (-((u - 0.68) * w as f32 / h as f32).hypot(v - 0.4).powi(2) * 60.0).exp();
            let wave = ((v * 160.0 + (u * 40.0).sin()).sin() * 18.0).max(0.0);
            let sky = [40.0 + 190.0 * v * 1.6, 70.0 + 70.0 * v, 130.0 - 60.0 * v];
            let sea = [30.0 + wave * 3.0, 50.0 + wave * 2.0, 80.0 + wave];
            let pier = v > 0.55 && (u - 0.2).abs() < (v - 0.55) * 0.5;
            let c = if pier { [52.0, 36.0, 28.0] } else if v < 0.55 { sky } else { sea };
            rgb.extend([c[0] + 255.0 * sun, c[1] + 200.0 * sun, c[2] + 90.0 * sun].map(|c| c.clamp(0.0, 255.0) as u8));
        }
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 88).encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

async fn fill() -> Result<(), Error> {
    for f in ["Musica", "Foto", "Foto/Estate al mare", "Foto/Estate al mare/Il molo", "Documenti", ".nascosta"] {
        files::make_folder(&format!("1/{f}")).await?;
    }
    put("1/Foto/Estate al mare/tramonto.jpg", &photo(3000, 2000)).await?;
    for n in [2, 10, 1] {
        put(&format!("1/Foto/Estate al mare/molo {n}.jpg"), &photo(600, 900)).await?;
    }
    put("1/Foto/Estate al mare/IMG_20260814_184200_raffica_0001.jpeg", &photo(400, 300)).await?;
    for n in 0..30 {
        put(&format!("1/Documenti/nota {n}.txt"), b"Pane, latte, caffe'.\n").await?;
    }
    let letter = "Lista per la gita\n\n- acqua e panini\n- la crema solare, che l'altra volta l'abbiamo dimenticata e siamo tornati rossi\n- ombrellone\n\tquello grande\n\nPartenza alle 7:30, perché poi c'è traffico.\n";
    put("1/Documenti/gita.txt", letter.repeat(3).as_bytes()).await?;
    put("1/programma.bin", &[0x7F, 0, 1, 2, 3].repeat(300_000)).await
}

/// Prima riempie la scheda, poi è l'app vera.
fn main(app: App) {
    files::wait(fill()).unwrap();
    ready();
    ::files::main(app);
}

/// Le righe dell'elenco, e i pulsanti al centro.
const fn row(i: i32) -> (i32, i32) {
    (820, 60 * i + 30)
}
const COPY: (i32, i32) = (330, 260);
const MOVE: (i32, i32) = (530, 260);
const RENAME: (i32, i32) = (330, 360);
const ERASE: (i32, i32) = (530, 360);
const LEFT: (i32, i32) = (328, 478);
const RIGHT: (i32, i32) = (536, 478);
const BACK: (i32, i32) = (48, 48);

#[test]
fn the_whole_app() {
    let (robot, app) = Robot::start(Reader::blank(64), false, main);
    let r = &robot;
    let at = |(x, y): (i32, i32)| r.tap(x, y);
    r.save("root");
    // Documenti, Foto, Musica, programma.bin
    at(row(3));
    r.save("plain");
    r.drag(820, 500, 100);
    r.assert_idle("elenco corto");
    at(row(0));
    r.save("folder");
    r.drag(820, 500, 100);
    r.save("scrolled");
    r.assert_idle("elenco lungo");
    r.drag(820, 100, 590);
    r.drag(820, 100, 590);
    at(row(0));
    r.save("text");
    at(BACK);
    at(row(1));
    at(row(0));
    // Il molo, IMG..., molo 1, molo 2, molo 10, tramonto
    at(row(5));
    r.save("photo");
    at(row(1));
    r.save("small");
    r.hold(row(5).0, row(5).1);
    r.save("choose");
    at(COPY);
    r.save("carry");
    at(row(0));
    at(RIGHT);
    r.save("copied");
    at(BACK);
    r.hold(row(3).0, row(3).1);
    at(RENAME);
    r.save("rename");
    // Un tasto, poi conferma.
    at((60, 276));
    r.save("renamed-typing");
    at((920, 564));
    r.save("renamed");
    r.hold(row(0).0, row(0).1);
    at(ERASE);
    r.save("sure");
    at(RIGHT);
    r.save("erased");
    r.hold(row(0).0, row(0).1);
    at(MOVE);
    at((110, 96 + 28));
    r.save("moving");
    at(RIGHT);
    r.save("moved");
    at(LEFT);
    r.assert_idle("dopo uno spostamento");
    let card = READER.get().unwrap().insert(None);
    thread::sleep(Duration::from_millis(2500));
    r.save("missing");
    let missing = r.0.lock().unwrap().frame.clone();
    READER.get().unwrap().insert(card);
    thread::sleep(Duration::from_millis(2500));
    r.still();
    r.save("back-again");
    assert!(r.0.lock().unwrap().frame != missing, "la scheda rimessa si riconosce da sola");
    at(BACK);
    let start = Instant::now();
    while !app.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(5), "Indietro dalla radice chiude l'app");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(app.join().unwrap(), 0);
}
