//! Scrive i suoni del sistema in file WAV, per sentirli sul PC: `cargo run --release -p rusty-audio --example ascolta --
//! <cartella> [banca.rsb ...]`.
//!
//! Ogni effetto da solo, la firma, e il tema che passa da calmo a pieno a intenso, otto battute ciascuno. Dice anche quanto
//! costa calcolare un secondo di suono su questo PC. Le banche delle app (le scrivono i loro test con `RUSTY_BANCHE`) le
//! suona come il sistema: ogni effetto, ogni brano quattro battute per strato, e l'ultimo strato con gli effetti sopra; per
//! ogni file dice picco, livello medio e campioni tagliati.

use rusty_audio::{Audio, BLOCK, ECHO, RATE, bank::Bank, sounds};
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

/// Un mixer con l'eco, come quello del sistema.
fn mixer() -> Audio {
    let mut a = Audio::new();
    a.give_echo(vec![[0i16; 2]; ECHO].leak());
    a
}

/// Picco, livello medio (in decibel sotto il massimo) e campioni al massimo.
fn measure(samples: &[i16]) -> String {
    let peak = samples.iter().map(|s| (*s as i32).abs()).max().unwrap_or(0);
    let rms = (samples.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / samples.len().max(1) as f64).sqrt();
    let clipped = samples.iter().filter(|s| (**s as i32).abs() >= 32767).count();
    format!("picco {peak:5}, medio {:6.1} dB, tagliati {clipped}", 20.0 * (rms / 32767.0).max(1e-9).log10())
}

fn bank(dir: &Path, path: &Path) {
    let name = path.file_stem().unwrap().to_string_lossy().to_string();
    let bytes = fs::read(path).expect("banca");
    let memory = vec![0u64; Bank::BYTES / 8 + 1].leak();
    // SAFETY: memoria appena presa e lasciata andare, che nessuno usa più.
    let memory = unsafe { std::slice::from_raw_parts_mut(memory.as_mut_ptr().cast::<u8>(), memory.len() * 8) };
    let b = Bank::new(memory).unwrap();
    // SAFETY: banca nuova, che nessuno usa.
    let (effects, songs) = unsafe { b.load(&bytes) }.expect("banca valida");
    println!("{name}: {} byte, {effects} effetti, {songs} brani", bytes.len());
    for i in 0..effects {
        let mut a = mixer();
        a.effect(b.effect(i).unwrap());
        let out = until_quiet(&mut a, 4.0);
        println!("  effetto {i:2}: {:.2} s, {}", out.len() as f32 / 2.0 / RATE as f32, measure(&out));
        wav(&dir.join(format!("{name}-effetto-{i}.wav")), &out);
    }
    let mut block = [0i16; 2 * BLOCK];
    for i in 0..songs {
        let song = b.song(i).unwrap();
        let mut a = mixer();
        a.play(song);
        let bar = (song.samples_per_row() * song.rows as f32) as usize;
        let mut all = Vec::new();
        let start = Instant::now();
        for level in 0..3 {
            a.intensity(level);
            let mut out = vec![0i16; 2 * 4 * bar];
            a.render(&mut out);
            all.extend_from_slice(&out);
        }
        let took = start.elapsed().as_secs_f64() / (all.len() as f64 / 2.0 / RATE as f64) * 100.0;
        // L'ultimo strato con gli effetti sopra, uno ogni 300 ms.
        let mut mix = Vec::new();
        for k in 0..24 {
            if effects > 0 {
                a.effect(b.effect(k % effects).unwrap());
            }
            for _ in 0..(RATE as usize * 3 / 10 / BLOCK) {
                a.render(&mut block);
                mix.extend_from_slice(&block);
            }
        }
        println!("  brano {i}: {} bpm, {:.1} s; strati {}; con gli effetti {}; {took:.2}% di un core del PC", song.bpm, all.len() as f32 / 2.0 / RATE as f32, measure(&all), measure(&mix));
        all.extend_from_slice(&mix);
        wav(&dir.join(format!("{name}-brano-{i}.wav")), &all);
        // Il brano intero, pieno e poi intenso, una volta: la traccia più lunga dice quanto dura.
        let rows = song.tracks.iter().map(|t| rusty_audio::seq::Cursor::count(t.notes)).max().unwrap_or(0);
        let mut a = mixer();
        a.play(song);
        let mut whole = Vec::new();
        for level in [1, 2] {
            a.intensity(level);
            let mut out = vec![0i16; 2 * (song.samples_per_row() * rows as f32) as usize];
            a.render(&mut out);
            whole.extend_from_slice(&out);
        }
        println!("    intero: {} battute, {:.1} s per giro, {}", rows / song.rows as usize, whole.len() as f32 / 4.0 / RATE as f32, measure(&whole));
        wav(&dir.join(format!("{name}-brano-{i}-intero.wav")), &whole);
    }
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let dir = Path::new(&dir);
    fs::create_dir_all(dir).unwrap();
    let banks: Vec<String> = std::env::args().skip(2).collect();
    if !banks.is_empty() {
        for path in &banks {
            bank(dir, Path::new(path));
        }
        return;
    }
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
