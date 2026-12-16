//! Il banco di prova: l'app gira qualche secondo sul PC, con un dito finto, e si guarda che cosa ha mostrato.
//!
//! Argomenti: l'immagine prima dei tocchi, quella alla fine, e quanti millisecondi dura.

use rusty_sdk::{
    App,
    abi::{Finger, Input},
    pc,
};
use std::{
    path::{Path, PathBuf},
    process,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// Le righe del banco, in mezzo al registro dell'app: quanti quadri finora.
pub const MARK: &str = "banco: quadri ";

const SIZE: (usize, usize) = (1024, 600);

struct Stage {
    frame: Vec<u16>,
    frames: u32,
    born: Instant,
}

struct Board(Arc<Mutex<Stage>>);

/// Dov'è il dito, in un momento della prova fra 0 e 1: fermo all'inizio, poi tre tocchi, poi una strisciata.
fn finger(t: f32) -> Option<(u16, u16)> {
    Some(match t {
        0.30..0.33 => (512, 300),
        0.40..0.43 => (200, 450),
        0.50..0.53 => (820, 150),
        0.60..0.80 => ((200.0 + (t - 0.6) * 3000.0) as u16, 320),
        _ => return None,
    })
}

impl pc::Board for Board {
    fn show(&mut self, frame: &[u16]) -> bool {
        {
            let mut s = self.0.lock().unwrap();
            s.frame.copy_from_slice(frame);
            s.frames += 1;
        }
        // Al passo del pannello, più o meno.
        thread::sleep(Duration::from_millis(15));
        true
    }

    fn input(&mut self) -> Input {
        let s = self.0.lock().unwrap();
        let mut i = Input::default();
        if let Some((x, y)) = finger(s.born.elapsed().as_secs_f32() / length().as_secs_f32()) {
            (i.count, i.fingers[0]) = (1, Finger { id: 0, x, y });
        }
        i
    }
}

fn argument(n: usize) -> String {
    std::env::args().nth(n).expect("lo lancia l'officina: prima.png dopo.png millisecondi")
}

fn length() -> Duration {
    Duration::from_millis(argument(3).parse().expect("millisecondi"))
}

fn save(path: &Path, frame: &[u16]) -> Result<(), png::EncodingError> {
    let rgb: Vec<u8> = frame.iter().flat_map(|p| [(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]).collect();
    let mut e = png::Encoder::new(std::fs::File::create(path)?, SIZE.0 as u32, SIZE.1 as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header()?.write_image_data(&rgb)
}

/// Prova l'app e finisce il processo: zero se è rimasta in piedi.
pub fn run(main: fn(App)) -> ! {
    let pictures = [1, 2].map(|n| PathBuf::from(argument(n)));
    let stage = Arc::new(Mutex::new(Stage { frame: vec![0; SIZE.0 * SIZE.1], frames: 0, born: Instant::now() }));
    let shoot = |stage: &Mutex<Stage>, path: &Path| {
        let s = stage.lock().unwrap();
        println!("{MARK}{}", s.frames);
        if s.frames > 0 && let Err(e) = save(path, &s.frame) {
            eprintln!("l'immagine non si salva: {e}");
        }
    };
    let watch = stage.clone();
    let [before, after] = pictures.clone();
    thread::spawn(move || {
        thread::sleep(length().mul_f32(0.28));
        shoot(&watch, &before);
        thread::sleep(length().mul_f32(0.72));
        shoot(&watch, &after);
        process::exit(0);
    });
    let code = pc::run(main, false, Box::new(Board(stage.clone())));
    shoot(&stage, &pictures[1]);
    process::exit(code as i32)
}
