//! Il Registratore aperto da Sfoglia per una registrazione: si vede subito quella, e indietro torna fuori dall'app.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::Reader,
};

const TAKE: &str = "1/Altre/Prova del microfono.WAV";

/// Un secondo di tono a 440 Hz, mono, 48 kHz, 16 bit: un WAV come quelli del Registratore.
fn tone() -> Vec<u8> {
    let samples: Vec<i16> = (0..48_000).map(|i| ((i as f32 * 440.0 * core::f32::consts::TAU / 48_000.0).sin() * 12_000.0) as i16).collect();
    let data = samples.len() as u32 * 2;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&96_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    samples.iter().for_each(|s| out.extend_from_slice(&s.to_le_bytes()));
    out
}

async fn fill() -> Result<(), Error> {
    files::make_folder("1/Altre").await?;
    put(TAKE, &tone()).await
}

fn main(app: App) {
    files::wait(fill()).unwrap();
    ready();
    ::rec::main(app);
}

#[test]
fn a_recording_opens_from_the_file_browser() {
    let (r, app) = Robot::open(Reader::blank(64), main, TAKE);
    r.still();
    r.save("rec-opened");
    // La modifica: il nome del file senza `.WAV` e l'onda, non la lista delle registrazioni.
    let frame = r.0.lock().unwrap().frame.clone();
    let lit = frame.iter().filter(|&&p| p != frame[0]).count();
    assert!(lit > 20_000, "la schermata è vuota: {lit} punti");
    // Indietro: si esce dall'app, si torna a Sfoglia.
    r.tap(40, 44);
    assert_eq!(app.join().unwrap(), 0);
    assert!(r.0.lock().unwrap().state.is_empty(), "la cartella del file non si salva");
}
