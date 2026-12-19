//! Scrive i suoni del sistema in file WAV, per sentirli sul PC: `cargo run --release -p rusty-audio --example ascolta -- <cartella>`.
//!
//! Ogni effetto da solo, la firma, e il tema che passa da calmo a pieno a intenso, otto battute ciascuno. Dice anche quanto
//! costa calcolare un secondo di suono su questo PC.

use rusty_audio::{Audio, BLOCK, RATE, sounds};
use std::{fs, io::Write, path::Path, time::Instant};

fn wav(path: &Path, samples: &[i16]) {
    let bytes = samples.len() as u32 * 2;
    let mut f = fs::File::create(path).expect("file");
    let mut head = Vec::new();
    head.extend_from_slice(b"RIFF");
    head.extend_from_slice(&(36 + bytes).to_le_bytes());
    head.extend_from_slice(b"WAVEfmt ");
    head.extend_from_slice(&16u32.to_le_bytes());
    head.extend_from_slice(&1u16.to_le_bytes());
    head.extend_from_slice(&2u16.to_le_bytes());
    head.extend_from_slice(&RATE.to_le_bytes());
    head.extend_from_slice(&(RATE * 4).to_le_bytes());
    head.extend_from_slice(&4u16.to_le_bytes());
    head.extend_from_slice(&16u16.to_le_bytes());
    head.extend_from_slice(b"data");
    head.extend_from_slice(&bytes.to_le_bytes());
    f.write_all(&head).unwrap();
    f.write_all(&samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<_>>()).unwrap();
}

/// Suona finché c'è qualcosa, più un po' di coda.
fn until_quiet(audio: &mut Audio, most: f32) -> Vec<i16> {
    let mut out = Vec::new();
    let mut block = [0i16; 2 * BLOCK];
    while audio.busy() && out.len() < (most * RATE as f32) as usize * 2 {
        audio.render(&mut block);
        out.extend_from_slice(&block);
    }
    for _ in 0..20 {
        audio.render(&mut block);
        out.extend_from_slice(&block);
    }
    out
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let dir = Path::new(&dir);
    fs::create_dir_all(dir).unwrap();
    for (name, sfx) in sounds::ALL {
        let mut a = Audio::new();
        a.effect(sfx);
        wav(&dir.join(format!("{name}.wav")), &until_quiet(&mut a, 4.0));
    }
    // Il tema: otto battute per intensità.
    let mut a = Audio::new();
    a.play(&sounds::THEME);
    let bar = (sounds::THEME.samples_per_row() * sounds::THEME.rows as f32) as usize;
    let mut out = vec![0i16; 2 * 8 * bar];
    let mut all = Vec::new();
    let start = Instant::now();
    for level in 0..3 {
        a.intensity(level);
        a.render(&mut out);
        all.extend_from_slice(&out);
    }
    let took = start.elapsed();
    let seconds = all.len() as f64 / 2.0 / RATE as f64;
    wav(&dir.join("tema.wav"), &all);
    // Il tema intenso con sopra gli effetti del sistema, uno ogni mezzo secondo: la somma non deve tagliare.
    let mut mix = Vec::new();
    let mut block = [0i16; 2 * BLOCK];
    for (i, (_, sfx)) in sounds::ALL.iter().cycle().take(20).enumerate() {
        a.effect(sfx);
        for _ in 0..100 {
            a.render(&mut block);
            mix.extend_from_slice(&block);
        }
        let _ = i;
    }
    wav(&dir.join("tema-con-effetti.wav"), &mix);
    let peak = all.iter().chain(&mix).map(|s| (*s as i32).abs()).max().unwrap_or(0);
    println!("{seconds:.1} s di tema calcolati in {:.1} ms sul PC ({:.2}% di un core); picco {peak} su 32767", took.as_secs_f64() * 1000.0, took.as_secs_f64() / seconds * 100.0);
}
