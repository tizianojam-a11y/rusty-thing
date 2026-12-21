//! Un file aperto da un'altra app: si vede subito, i vicini di cartella stanno di fianco, e indietro si esce.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{App, files, pc::Reader};

const COLOURS: [[u8; 3]; 3] = [[200, 40, 40], [40, 200, 40], [40, 40, 200]];

/// Una foto di un colore solo.
fn photo([r, g, b]: [u8; 3]) -> Vec<u8> {
    use jpeg_encoder::{ColorType, Encoder};
    let mut out = Vec::new();
    Encoder::new(&mut out, 90).encode(&[r, g, b].repeat(1024 * 600), 1024, 600, ColorType::Rgb).unwrap();
    out
}

fn main(app: App) {
    files::wait(async {
        files::make_folder("1/Gita").await.unwrap();
        for (n, c) in COLOURS.into_iter().enumerate() {
            put(&format!("1/Gita/{n}.jpg"), &photo(c)).await.unwrap();
        }
    });
    ready();
    foto::photo(app);
}

fn colour(r: &Robot) -> usize {
    let p = r.0.lock().unwrap().frame[300 * 1024 + 300];
    let v = [p >> 11, p >> 6 & 31, p & 31];
    (0..3).max_by_key(|&i| v[i]).unwrap()
}

#[test]
fn vicini() {
    let (r, app) = Robot::open(Reader::blank(64), main, "1/Gita/1.jpg");
    r.save("foto-da-file");
    assert_eq!(colour(&r), 1);
    // Di fianco c'è un'altra foto della cartella.
    for n in 0..=20 {
        r.finger(Some((900 - 35 * n, 300)), 10);
    }
    r.finger(None, 60);
    r.still();
    assert_ne!(colour(&r), 1);
    r.finger(Some((52, 52)), 60);
    r.finger(None, 60);
    assert_eq!(app.join().unwrap(), 0);
}
