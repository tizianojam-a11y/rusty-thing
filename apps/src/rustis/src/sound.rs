//! Il suono di Rustis: una musica nostra in Re minore, a tre strati, e gli effetti di ogni mossa.
//!
//! La musica dura 32 battute in Re minore a 140 battiti (A, ponte, A con le corse, una parte che spinge), e gira. Calma col pozzo basso,
//! piena mentre si gioca, intensa quando i blocchi arrivano a sei righe dalla cima: il giocatore sente il pericolo prima
//! di vederlo. Le righe piene suonano un arpeggio che cresce con quante sono, e ogni combo lo alza di un semitono. Il pezzo
//! si sente dove sta: a sinistra nel pozzo, a sinistra nelle orecchie.

use crate::game::{COLS, Event, Game, HIDDEN, ROWS};
use rusty_sdk::sound::{self, Envelope, Instrument, Play, Sfx, Song, Track, Wave};

const LEAD: Instrument = Instrument { duty: &[4, 2], duty_ms: 24.0, vibrato: (0.12, 6.0, 140.0), echo: 0.25, ..Instrument::new(Wave::Pulse(0.25), Envelope { attack: 2.0, decay: 160.0, sustain: 0.5, release: 60.0 }, 0.24) };
const BASS: Instrument = Instrument::new(Wave::Pulse(0.5), Envelope { attack: 1.0, decay: 120.0, sustain: 0.3, release: 30.0 }, 0.26);
const PAD: Instrument = Instrument { sweep: 0.3, echo: 0.3, ..Instrument::new(Wave::Pulse(0.3), Envelope::hold(80.0, 300.0), 0.08) };
const ARP: Instrument = Instrument { echo: 0.35, ..Instrument::new(Wave::Pulse(0.125), Envelope::pluck(70.0), 0.08) };
const KICK: Instrument = Instrument { slide: -150.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(90.0), 0.8) };
const SNARE: Instrument = Instrument::new(Wave::Noise { metal: false }, Envelope::pluck(100.0), 0.22);
const HAT: Instrument = Instrument::new(Wave::Noise { metal: true }, Envelope::pluck(25.0), 0.08);

const TICK: Instrument = Instrument::new(Wave::Noise { metal: true }, Envelope::pluck(14.0), 0.14);
const TURN: Instrument = Instrument::new(Wave::Pulse(0.125), Envelope::pluck(45.0), 0.2);
const THUD: Instrument = Instrument { slide: -60.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(110.0), 0.6) };
const DUST: Instrument = Instrument::new(Wave::Noise { metal: false }, Envelope::pluck(90.0), 0.22);
const SET: Instrument = Instrument::new(Wave::Triangle, Envelope::pluck(45.0), 0.4);
const BELL: Instrument = Instrument { echo: 0.35, ..Instrument::new(Wave::Pulse(0.125), Envelope::pluck(260.0), 0.26) };
const LOW: Instrument = Instrument::new(Wave::Triangle, Envelope::hold(3.0, 150.0), 0.5);
const SWAP: Instrument = Instrument { slide: 30.0, ..Instrument::new(Wave::Noise { metal: false }, Envelope { attack: 20.0, decay: 90.0, sustain: 0.0, release: 10.0 }, 0.14) };
const FANFARE: Instrument = Instrument { echo: 0.3, ..Instrument::new(Wave::Pulse(0.25), Envelope { attack: 2.0, decay: 300.0, sustain: 0.6, release: 140.0 }, 0.28) };

const fn track(instrument: Instrument, notes: &'static str, volume: f32, pan: f32, layer: u8) -> Track {
    Track { instrument, notes, volume, pan, layer, transpose: 0 }
}

const fn sfx(instrument: Instrument, notes: &'static str, step_ms: f32) -> Sfx {
    Sfx { instrument, notes, step_ms, volume: 1.0, pan: 0.0, under: None }
}

/// Il tema, 32 battute in Re minore a 140 battiti: A (Dm B♭ C A, due volte, la seconda all'ottava sopra), un ponte su
/// Gm che respira e chiude sulla dominante con E7 e A7, A con le corse di semicrome, e una parte che spinge in alto (B♭ C
/// Am Dm) prima di ricominciare. Il basso rimbalza d'ottava a crome, le due voci dell'organo tengono le note guida; nello
/// strato intenso l'arpeggio, il rullante col giro ogni otto battute e il charleston con le note fantasma.
const THEME: Song = Song {
    bpm: 140.0,
    rows: 16,
    echo: 0.25,
    tracks: &[
        track(
            BASS,
            "D2 . D3 . D2 . D3 . D2 . D3 . D2 . D3 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 .
             C2 . C3 . C2 . C3 . C2 . C3 . C2 . C3 . A1 . A2 . A1 . A2 . A1 . A2 . A1 . A2 .
             D2 . D3 . D2 . D3 . D2 . D3 . D2 . D3 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 .
             C2 . C3 . C2 . C3 . C2 . C3 . C2 . C3 . A1 . A2 . A1 . A2 . A1 . A2 . C#3 . E3 .
             G1 . G2 . G1 . G2 . G1 . G2 . G1 . G2 . D2 . D3 . D2 . D3 . D2 . D3 . D2 . D3 .
             Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . A1 . A2 . A1 . A2 . A1 . A2 . A1 . A2 .
             G1 . G2 . G1 . G2 . G1 . G2 . G1 . G2 . D2 . D3 . D2 . D3 . D2 . D3 . D2 . D3 .
             E2 . E3 . E2 . E3 . E2 . E3 . E2 . E3 . A1 . A2 . A1 . A2 . A1 . A2 . C#3 . E3 .
             D2 . D3 . D2 . D3 . D2 . D3 . D2 . D3 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 .
             C2 . C3 . C2 . C3 . C2 . C3 . C2 . C3 . A1 . A2 . A1 . A2 . A1 . A2 . A1 . A2 .
             D2 . D3 . D2 . D3 . D2 . D3 . D2 . D3 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 .
             C2 . C3 . C2 . C3 . C2 . C3 . C2 . C3 . A1 . A2 . A1 . A2 . A1 . A2 . C#3 . E3 .
             Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . C2 . C3 . C2 . C3 . C2 . C3 . C2 . C3 .
             A1 . A2 . A1 . A2 . A1 . A2 . A1 . A2 . D2 . D3 . D2 . D3 . D2 . D3 . D2 . D3 .
             Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . Bb1 . Bb2 . C2 . C3 . C2 . C3 . C2 . C3 . C2 . C3 .
             A1 . A2 . A1 . A2 . A1 . A2 . A1 . A2 . A1 . A2 . A1 . A2 . A1 . A2 . C#3 . E3 .",
            1.0,
            0.0,
            0,
        ),
        track(
            PAD,
            "F4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             E4 . . . . . . . . . . . . . . - Db4 . . . . . . . . . . . . . . -
             F4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             E4 . . . . . . . . . . . . . . - Db4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - F4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - Db4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - F4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - Db4 . . . . . . . . . . . . . . -
             F4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             E4 . . . . . . . . . . . . . . - Db4 . . . . . . . . . . . . . . -
             F4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             E4 . . . . . . . . . . . . . . - Db4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - E4 . . . . . . . . . . . . . . -
             E4 . . . . . . . . . . . . . . - F4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - E4 . . . . . . . . . . . . . . -
             Db4 . . . . . . . . . . . . . . - Db4 . . . . . . . . . . . . . . -",
            1.0,
            -0.35,
            0,
        ),
        track(
            PAD,
            "A4 . . . . . . . . . . . . . . - Bb4 . . . . . . . . . . . . . . -
             G4 . . . . . . . . . . . . . . - A4 . . . . . . . . . . . . . . -
             A4 . . . . . . . . . . . . . . - Bb4 . . . . . . . . . . . . . . -
             G4 . . . . . . . . . . . . . . - A4 . . . . . . . . . . . . . . -
             Bb4 . . . . . . . . . . . . . . - A4 . . . . . . . . . . . . . . -
             Bb4 . . . . . . . . . . . . . . - A4 . . . . . . . . . . . . . . -
             Bb4 . . . . . . . . . . . . . . - A4 . . . . . . . . . . . . . . -
             Ab4 . . . . . . . . . . . . . . - G4 . . . . . . . . . . . . . . -
             A4 . . . . . . . . . . . . . . - Bb4 . . . . . . . . . . . . . . -
             G4 . . . . . . . . . . . . . . - A4 . . . . . . . . . . . . . . -
             A4 . . . . . . . . . . . . . . - Bb4 . . . . . . . . . . . . . . -
             G4 . . . . . . . . . . . . . . - A4 . . . . . . . . . . . . . . -
             Bb4 . . . . . . . . . . . . . . - G4 . . . . . . . . . . . . . . -
             A4 . . . . . . . . . . . . . . - A4 . . . . . . . . . . . . . . -
             Bb4 . . . . . . . . . . . . . . - G4 . . . . . . . . . . . . . . -
             A4 . . . . . . . . . . . . . . - G4 . . . . . . . . . . . . . . -",
            1.0,
            0.35,
            0,
        ),
        track(
            LEAD,
            "D5 . . . F5 . A5 . . . G5 . F5 . E5 . F5 . . . D5 . . . Bb4 . . . D5 . F5 .
             G5 . . . E5 . C5 . . . E5 . G5 . C6 . A5 . . . . . . . C#5 . . . E5 . . .
             D6 . . . C6 . A5 . . . F5 . A5 . D6 . D6 . . . Bb5 . F5 . . . D5 . F5 . Bb5 .
             C6 . . . G5 . E5 . . . G5 . C6 . E6 . C#6 . . . A5 . . . E5 . . . C#5 . . .
             Bb5 . . . . . A5 . G5 . . . D5 . . . F5 . . . . . E5 . D5 . . . A4 . . .
             D5 . . . F5 . . . Bb5 . . . A5 . G5 . A5 . . . . . . . . . . . - . . .
             G5 . . . Bb5 . . . D6 . . . C6 . Bb5 . A5 . . . . . F5 . D5 . . . F5 . A5 .
             G#5 . . . B5 . . . D6 . . . B5 . G#5 . A5 . . . C#6 . . . E6 . . . C#6 . A5 .
             D5 E5 F5 . A5 . . . D6 . C6 . A5 . F5 . G5 . F5 . D5 . . . Bb4 . D5 . F5 . Bb5 .
             C6 . . . G5 . E5 . C5 . E5 . G5 . C6 . C#6 . . . . . . . E6 . . . - . . .
             F6 . . . E6 . D6 . . . A5 . F5 . D5 . F5 . . . D6 . . . . . C6 . Bb5 . . .
             E5 . G5 . C6 . E6 . . . D6 . C6 . . . C#6 . . . . . . . . . . . - . . .
             D6 . . D6 . . F6 . . . D6 . Bb5 . . . E6 . . E6 . . G6 . . . E6 . C6 . . .
             C6 . . C6 . . E6 . . . C6 . A5 . . . D6 . . . . . . . F6 . . . . . . .
             F6 . . . . . D6 . . . Bb5 . . . F5 . G5 . . . . . C6 . . . E6 . . . G6 .
             E6 . . . . . . . C#6 . . . A5 . . . A5 . . . . . . . - . . . C#5 . E5 .",
            1.0,
            0.1,
            1,
        ),
        track(
            KICK,
            "C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . .
             C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . .
             C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . .
             C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - . . C3 - C3 - C3 - C3 -",
            1.0,
            0.0,
            1,
        ),
        track(
            SNARE,
            "- . . . F#6 - . . - . . . F#6 - . f#6 - . . . F#6 - . . - . . . F#6 - . f#6
             - . . . F#6 - . . - . . . F#6 - . f#6 - . . . F#6 - . . - . . . F#6 - . f#6
             - . . . F#6 - . . - . . . F#6 - . f#6 - . . . F#6 - . . - . . . F#6 - . f#6
             - . . . F#6 - . . - . . . F#6 - . f#6 - . . . F#6 - . . F#6 f#6 F#6 f#6 F#6 F#6 F#6 F#6!",
            1.0,
            -0.1,
            2,
        ),
        track(HAT, "D8 - d8 d8 D8 - d8 d8 D8 - d8 d8 D8 - d8 d8", 1.0, 0.4, 2),
        track(
            ARP,
            "D5 F5 A5 D6 A5 F5 D5 F5 A5 D6 A5 F5 D5 F5 A5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 F5
             C5 E5 G5 C6 G5 E5 C5 E5 G5 C6 G5 E5 C5 E5 G5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 E5
             D5 F5 A5 D6 A5 F5 D5 F5 A5 D6 A5 F5 D5 F5 A5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 F5
             C5 E5 G5 C6 G5 E5 C5 E5 G5 C6 G5 E5 C5 E5 G5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 E5
             D5 G5 Bb5 D6 Bb5 G5 D5 G5 Bb5 D6 Bb5 G5 D5 G5 Bb5 G5 D5 F5 A5 D6 A5 F5 D5 F5 A5 D6 A5 F5 D5 F5 A5 F5
             D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 F5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 E5
             D5 G5 Bb5 D6 Bb5 G5 D5 G5 Bb5 D6 Bb5 G5 D5 G5 Bb5 G5 D5 F5 A5 D6 A5 F5 D5 F5 A5 D6 A5 F5 D5 F5 A5 F5
             D5 E5 Ab5 B5 Ab5 E5 D5 E5 Ab5 B5 Ab5 E5 D5 E5 Ab5 E5 Db5 E5 G5 A5 G5 E5 Db5 E5 G5 A5 G5 E5 Db5 E5 G5 E5
             D5 F5 A5 D6 A5 F5 D5 F5 A5 D6 A5 F5 D5 F5 A5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 F5
             C5 E5 G5 C6 G5 E5 C5 E5 G5 C6 G5 E5 C5 E5 G5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 E5
             D5 F5 A5 D6 A5 F5 D5 F5 A5 D6 A5 F5 D5 F5 A5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 F5
             C5 E5 G5 C6 G5 E5 C5 E5 G5 C6 G5 E5 C5 E5 G5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 E5
             D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 F5 C5 E5 G5 C6 G5 E5 C5 E5 G5 C6 G5 E5 C5 E5 G5 E5
             C5 E5 A5 C6 A5 E5 C5 E5 A5 C6 A5 E5 C5 E5 A5 E5 D5 F5 A5 D6 A5 F5 D5 F5 A5 D6 A5 F5 D5 F5 A5 F5
             D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 D6 Bb5 F5 D5 F5 Bb5 F5 C5 E5 G5 C6 G5 E5 C5 E5 G5 C6 G5 E5 C5 E5 G5 E5
             Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 Db6 A5 E5 Db5 E5 A5 E5 Db5 E5 G5 A5 G5 E5 Db5 E5 G5 A5 G5 E5 Db5 E5 G5 E5",
            1.0,
            -0.45,
            2,
        ),
    ],
};

/// La fine: la melodia che scende piano e si ferma su Re.
const OVER: Song = Song {
    bpm: 90.0,
    rows: 16,
    echo: 0.4,
    tracks: &[
        track(FANFARE, "A5 . . . F5 . . . E5 . . . C#5 . . . D5 . . . . . . . . . . . . . . -", 0.8, 0.1, 0),
        track(LOW, "D3 . . . Bb2 . . . A2 . . . A2 . . . D2 . . . . . . . . . . . . . . -", 1.0, 0.0, 0),
        track(PAD, "F4 . . . . . . . E4 . . . . . . . D4 . . . . . . . . . . . . . . -", 1.0, -0.3, 0),
    ],
};

const MOVE: Sfx = sfx(TICK, "A7", 15.0);
const SPIN: Sfx = sfx(TURN, "A5 E6", 18.0);
const DROP: Sfx = Sfx { under: Some((DUST, "C6 . -")), ..sfx(THUD, "E3 . . -", 30.0) };
const LOCK: Sfx = Sfx { volume: 0.7, ..sfx(SET, "D4", 30.0) };
const ONE: Sfx = sfx(BELL, "D6 A6 . .", 50.0);
const TWO: Sfx = sfx(BELL, "D6 F6 A6 . .", 45.0);
const THREE: Sfx = sfx(BELL, "D6 F6 A6 D7 . .", 40.0);
const FOUR: Sfx = Sfx { under: Some((LOW, "D3 . . . A2 . . D3 . . . -")), ..sfx(BELL, "D6 F6 A6 D7 A6 D7 F7 . . .", 50.0) };
const LEVEL: Sfx = Sfx { under: Some((LOW, "D3 . . . . -")), ..sfx(BELL, "D5 F5 A5 D6 F6 A6 . . .", 45.0) };
const HOLD: Sfx = sfx(SWAP, "C7", 50.0);

const EFFECTS: [&Sfx; 10] = [&MOVE, &SPIN, &DROP, &LOCK, &ONE, &TWO, &THREE, &FOUR, &LEVEL, &HOLD];
const SONGS: [&Song; 2] = [&THEME, &OVER];
const E_MOVE: usize = 0;
const E_SPIN: usize = 1;
const E_DROP: usize = 2;
const E_LOCK: usize = 3;
const E_CLEAR: usize = 4;
const E_LEVEL: usize = 8;
const E_HOLD: usize = 9;
const S_THEME: usize = 0;
const S_OVER: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tune {
    /// La musica, e quanti strati.
    Theme(u8),
    Over,
}

pub struct Score {
    now: Option<Tune>,
}

impl Score {
    pub fn new() -> Self {
        if let Err(e) = sound::bank(&EFFECTS, &SONGS) {
            rusty_sdk::log!("suono: la banca non va, {e:?}");
        }
        Self { now: None }
    }

    pub fn set(&mut self, tune: Tune) {
        let was = self.now.replace(tune);
        if was == Some(tune) {
            return;
        }
        match tune {
            Tune::Theme(layers) => {
                sound::intensity(layers);
                if !matches!(was, Some(Tune::Theme(_))) {
                    sound::music(S_THEME);
                }
            }
            Tune::Over => sound::jingle(S_OVER),
        }
    }

    /// Quanti strati mentre si gioca: intenso se i blocchi fermi arrivano a sei righe dalla cima.
    pub fn layers(game: &Game) -> u8 {
        let top = game.well.iter().position(|row| row.iter().any(|&c| c != 0)).unwrap_or(ROWS);
        if top < HIDDEN + 6 { 2 } else { 1 }
    }
}

/// Gli effetti degli eventi dell'ultimo passo.
pub fn hear(game: &Game) {
    let pan = |x: i8| (((x as f32 + 1.5) / COLS as f32) * 2.0 - 1.0).clamp(-0.8, 0.8) * 0.8;
    let here = Play { pan: pan(game.piece.x), ..Play::NORMAL };
    for e in &game.events {
        match *e {
            Event::Move => sound::effect_with(E_MOVE, here),
            Event::Spin => sound::effect_with(E_SPIN, here),
            // Più è caduto, più forte batte.
            Event::Drop { from, to, piece } => {
                let fall = (to - from).max(0) as f32;
                sound::effect_with(E_DROP, Play { volume: 0.6 + fall / 30.0, pan: pan(piece.x), ..Play::NORMAL });
            }
            Event::Lock(piece) => sound::effect_with(E_LOCK, Play { pan: pan(piece.x), ..Play::NORMAL }),
            Event::Clear { count, combo, back_to_back, .. } => {
                let which = E_CLEAR + (count.clamp(1, 4) - 1) as usize;
                let lift = combo.min(7) as f32 + if back_to_back { 2.0 } else { 0.0 };
                sound::effect_with(which, Play { transpose: lift, ..Play::NORMAL });
            }
            Event::Level(_) => sound::effect(E_LEVEL),
            Event::Hold => sound::effect(E_HOLD),
            Event::Over => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_banca_va() {
        sound::check("rustis", &EFFECTS, &SONGS, 1).unwrap();
    }
}
