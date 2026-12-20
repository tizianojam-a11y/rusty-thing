//! Banco della compensazione del moto sul PC: quanto costa un blocco di croma 8x8 e uno di luma 16x16 per ogni tipo
//! di posizione frazionaria. `cargo run --release --example banco`

use rusty_h264::{Plane, inter};
use std::{hint::black_box, time::Instant};

fn main() {
    let mut p = Plane::new(320, 192);
    for (i, v) in p.data.iter_mut().enumerate() {
        *v = (i * 7 % 251) as u8;
    }
    let mut out = [0u8; 256];
    let mut sc = inter::Scratch::default();
    let n = 1_000_000u32;
    for (name, mv) in [("croma piena", [0i16, 0]), ("croma orizzontale", [3, 0]), ("croma verticale", [0, 5]), ("croma bilineare", [3, 5])] {
        let t = Instant::now();
        for k in 0..n {
            let x = (k % 30) as i32 * 8 + 8;
            inter::chroma(black_box(&p), x, 40, black_box(mv), 8, 8, &mut out, 16, &mut sc);
            black_box(&out);
        }
        println!("{name}: {:.1} ns a blocco 8x8", t.elapsed().as_nanos() as f64 / n as f64);
    }
    let mut big = Plane::new(640, 384);
    for (i, v) in big.data.iter_mut().enumerate() {
        *v = (i * 13 % 251) as u8;
    }
    for (name, mv) in [("luma piena", [0i16, 0]), ("luma mezzo orizzontale", [2, 0]), ("luma quarto", [1, 0]), ("luma centro", [2, 2]), ("luma diagonale", [1, 1]), ("luma j+quarto", [2, 1])] {
        let t = Instant::now();
        for k in 0..n {
            let x = (k % 30) as i32 * 16 + 16;
            inter::luma(black_box(&big), x, 80, black_box(mv), 16, 16, &mut out, 16, &mut sc);
            black_box(&out);
        }
        println!("{name}: {:.1} ns a blocco 16x16", t.elapsed().as_nanos() as f64 / n as f64);
    }
}
