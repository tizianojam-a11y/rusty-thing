//! Brani ed effetti scritti come righe di tracker.
//!
//! Una traccia è una riga di testo, un passo per parola: `C4`, `F#5`, `Bb3` suonano una nota; `.` lascia suonare quella
//! di prima; `-` la lascia andare; `x` ripete l'ultima. Con l'iniziale minuscola la nota è piano (`c4`, `bb3`: le note
//! fantasma e l'eco finta dei chip, la stessa nota più piano un passo dopo); con `!` in fondo è accentata (`C4!`). I passi vanno a tempo: nei brani `rows` per battuta, negli
//! effetti `step_ms` l'uno. Il testo resta nel programma e si legge mentre suona: nessuna memoria in più.

use crate::synth::Instrument;

/// Un passo della traccia.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Una nota nuova, in semitoni MIDI, e quanto forte: 1 com'è scritta, [`SOFT`] piano, [`ACCENT`] accentata.
    Note(f32, f32),
    Hold,
    Off,
    Again,
}

/// Il volume delle note con l'iniziale minuscola.
pub const SOFT: f32 = 0.5;
/// Il volume delle note con `!`.
pub const ACCENT: f32 = 1.3;

/// Legge una parola: `None` se non è un passo.
pub fn step(word: &str) -> Option<Step> {
    match word {
        "." => return Some(Step::Hold),
        "-" => return Some(Step::Off),
        "x" => return Some(Step::Again),
        _ => {}
    }
    let (word, accent) = match word.strip_suffix('!') {
        Some(w) => (w, true),
        None => (word, false),
    };
    let b = word.as_bytes();
    let soft = b.first()?.is_ascii_lowercase();
    let base = match b.first()?.to_ascii_uppercase() {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let (shift, rest) = match b.get(1)? {
        b'#' => (1, &word[2..]),
        b'b' => (-1, &word[2..]),
        _ => (0, &word[1..]),
    };
    let octave: i32 = rest.parse().ok()?;
    let velocity = match (soft, accent) {
        (true, _) => SOFT,
        (false, true) => ACCENT,
        (false, false) => 1.0,
    };
    Some(Step::Note(((octave + 1) * 12 + base + shift) as f32, velocity))
}

/// Una traccia di un brano: uno strumento e le sue note, sempre in giro.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    pub instrument: Instrument,
    pub notes: &'static str,
    pub volume: f32,
    /// Da -1 a 1.
    pub pan: f32,
    /// Da quale intensità si sente: 0 sempre, 1 da "piena", 2 solo in "intensa".
    pub layer: u8,
    /// Semitoni da aggiungere a tutte le note.
    pub transpose: i8,
}

/// Un brano a strati, in giro senza fine.
#[derive(Clone, Copy, Debug)]
pub struct Song {
    pub bpm: f32,
    /// Passi per battuta (in 4/4: 16 sono semicrome).
    pub rows: u32,
    pub tracks: &'static [Track],
    /// Quanto torna l'eco a ogni ripetizione, da 0 a 0,8. L'eco cade a tempo: una croma col punto.
    pub echo: f32,
}

impl Song {
    /// Campioni per passo.
    pub fn samples_per_row(&self) -> f32 {
        crate::RATE as f32 * 60.0 * 4.0 / (self.bpm * self.rows as f32)
    }

    /// Campioni fra l'eco e il suono: tre sedicesimi di battuta.
    pub fn echo_samples(&self) -> usize {
        (crate::RATE as f32 * 60.0 * 4.0 / self.bpm * 3.0 / 16.0) as usize
    }
}

/// Un effetto: note veloci su uno strumento, una volta sola.
#[derive(Clone, Copy, Debug)]
pub struct Sfx {
    pub instrument: Instrument,
    pub notes: &'static str,
    pub step_ms: f32,
    pub volume: f32,
    pub pan: f32,
    /// Un secondo strato, insieme al primo: per esempio un basso sotto una campanella.
    pub under: Option<(Instrument, &'static str)>,
}

/// Dove si è arrivati in una traccia di testo, senza copiarla.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    at: usize,
    pub last: Option<f32>,
}

impl Cursor {
    /// Il prossimo passo; `None` alla fine del testo (o se è vuoto). `wrap` ricomincia dall'inizio.
    pub fn next(&mut self, text: &str, wrap: bool) -> Option<Step> {
        for _ in 0..2 {
            let rest = &text[self.at.min(text.len())..];
            let start = rest.len() - rest.trim_start().len();
            let rest = &rest[start..];
            if !rest.is_empty() {
                let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
                self.at += start + len;
                return step(&rest[..len]).or(Some(Step::Hold));
            }
            if !wrap {
                return None;
            }
            self.at = 0;
        }
        None
    }

    /// Quanti passi ha il testo.
    pub fn count(text: &str) -> usize {
        text.split_whitespace().count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_note() {
        assert_eq!(step("A4"), Some(Step::Note(69.0, 1.0)));
        assert_eq!(step("C4"), Some(Step::Note(60.0, 1.0)));
        assert_eq!(step("F#5"), Some(Step::Note(78.0, 1.0)));
        assert_eq!(step("Bb3"), Some(Step::Note(58.0, 1.0)));
        assert_eq!(step("C-1"), Some(Step::Note(0.0, 1.0)));
        assert_eq!(step("."), Some(Step::Hold));
        assert_eq!(step("H4"), None);
        assert_eq!(step("bb3"), Some(Step::Note(58.0, SOFT)));
        assert_eq!(step("f#5"), Some(Step::Note(78.0, SOFT)));
        assert_eq!(step("E5!"), Some(Step::Note(76.0, ACCENT)));
        assert_eq!(step("!"), None);
        assert_eq!(step("x!"), None);
    }

    #[test]
    fn il_cursore_gira() {
        let mut c = Cursor::default();
        let t = " C4  .\n- ";
        let got: alloc::vec::Vec<_> = (0..5).map(|_| c.next(t, true)).collect();
        assert_eq!(got, [Some(Step::Note(60.0, 1.0)), Some(Step::Hold), Some(Step::Off), Some(Step::Note(60.0, 1.0)), Some(Step::Hold)]);
        let mut c = Cursor::default();
        assert_eq!((0..4).map(|_| c.next("E5 B5", false)).collect::<alloc::vec::Vec<_>>(), [Some(Step::Note(76.0, 1.0)), Some(Step::Note(83.0, 1.0)), None, None]);
        assert_eq!(Cursor::default().next("   ", true), None);
    }
}
