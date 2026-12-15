//! rusty-sim: Rusty-thing sul PC. Una finestra 1024×600 al posto del pannello,
//! il mouse al posto del touch, la stessa PPU che gira sul P4.
//!
//!     cargo run --release -p rusty-sim              finestra interattiva
//!     cargo run --release -p rusty-sim -- --bench   benchmark senza finestra, PNG in target/sim
//!
//! In finestra: [1] parallasse, [2] Mode 7, mouse premuto = touch, [Esc] esce.

mod demo;
mod panel;

use demo::{Demo, SceneKind};
use minifb::Key;
use panel::{SimPanel, rgb565_to_rgb888};
use rusty_hal::{Display, SCREEN_H, SCREEN_W, Touch};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Args {
    bench: bool,
    /// Numero di frame: durata del benchmark, o uscita automatica dalla finestra (per i test).
    frames: Option<u32>,
    out: PathBuf,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args { bench: false, frames: None, out: PathBuf::from("target/sim") };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--bench" => args.bench = true,
            "--frames" => {
                let v = it.next().ok_or("--frames vuole un numero")?;
                args.frames = Some(v.parse().map_err(|_| format!("--frames: '{v}' non è un numero"))?);
            }
            "--out" => args.out = PathBuf::from(it.next().ok_or("--out vuole una cartella")?),
            other => return Err(format!("argomento sconosciuto: {other}\nuso: rusty-sim [--bench] [--frames N] [--out CARTELLA]")),
        }
    }
    Ok(args)
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let result = if args.bench { run_bench(&args) } else { run_window(&args) };
    if let Err(e) = result {
        eprintln!("rusty-sim: {e}");
        std::process::exit(1);
    }
}

/// Finestra interattiva: il ciclo vero del sistema, input → PPU → present a 60 Hz.
fn run_window(args: &Args) -> Result<(), String> {
    let mut panel = SimPanel::open("rusty-sim", SCREEN_W, SCREEN_H).map_err(|e| format!("finestra: {e}"))?;
    let (w, h) = panel.size();
    let mut demo = Demo::new(w, h);
    let mut kind = SceneKind::Parallax;
    let mut frame = 0u32;
    let mut ppu_time = Duration::ZERO;
    let mut dropped = 0u32;

    while panel.is_open() {
        if panel.key_pressed(Key::Key1) {
            kind = SceneKind::Parallax;
        }
        if panel.key_pressed(Key::Key2) {
            kind = SceneKind::Mode7;
        }
        let touch = panel.read().unwrap_or_default();

        let t0 = Instant::now();
        let stats = demo.render(kind, frame, touch.primary(), panel.back_buffer());
        ppu_time += t0.elapsed();
        dropped += stats.sprites_dropped;
        panel.present().map_err(|e| format!("present: {e}"))?;

        frame += 1;
        if frame % 30 == 0 {
            let ms = ppu_time.as_secs_f64() * 1000.0 / 30.0;
            panel.set_title(&format!(
                "rusty-sim | {} | PPU {ms:.2} ms/frame | sprite scartati {dropped} | [1] parallasse  [2] Mode 7  [Esc] esci",
                kind.name()
            ));
            ppu_time = Duration::ZERO;
            dropped = 0;
        }
        if args.frames.is_some_and(|n| frame >= n) {
            break;
        }
    }
    Ok(())
}

/// Benchmark senza finestra: tempo medio di compositing per scena e un PNG dell'ultimo frame.
fn run_bench(args: &Args) -> Result<(), String> {
    let (w, h) = (SCREEN_W, SCREEN_H);
    let frames = args.frames.unwrap_or(120).max(1);
    std::fs::create_dir_all(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    let mut fb = vec![0u16; w * h];
    for kind in SceneKind::ALL {
        let mut demo = Demo::new(w, h);
        let mut total = Duration::ZERO;
        let mut best = Duration::MAX;
        let mut last = Default::default();
        for f in 0..frames {
            let t0 = Instant::now();
            last = demo.render(kind, f, None, &mut fb);
            let dt = t0.elapsed();
            total += dt;
            best = best.min(dt);
        }
        let avg_us = total.as_secs_f64() * 1e6 / frames as f64;
        println!(
            "{:<11} {w}x{h}  {frames} frame  media {avg_us:.0} us  minimo {} us  ({:.0} fps sull'host)  {last:?}",
            kind.name(),
            best.as_micros(),
            1e6 / avg_us
        );
        let path = args.out.join(format!("frame-{}.png", kind.name()));
        save_png(&path, &fb, w, h).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("            scritto {}", path.display());
    }
    Ok(())
}

fn save_png(path: &Path, fb: &[u16], w: usize, h: usize) -> Result<(), Box<dyn std::error::Error>> {
    let mut enc = png::Encoder::new(BufWriter::new(File::create(path)?), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    let rgb8: Vec<u8> = fb.iter().flat_map(|&p| rgb565_to_rgb888(p)).collect();
    writer.write_image_data(&rgb8)?;
    Ok(())
}
