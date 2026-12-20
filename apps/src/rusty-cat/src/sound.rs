//! Il suono di Rusty-Cat: tre musiche, una per mondo, tre sigle e gli effetti. Tutto nostro, scritto qui come righe di
//! tracker e suonato dal sintetizzatore del sistema.
//!
//! - **Il vicolo**: jazz di notte in La minore, in swing (12 passi a battuta, le crome lunga-corta), basso che cammina a
//!   semiminime, accordi sul due e sul quattro, il piatto ride. La melodia è un gatto che sgattaiola, poi un ponte e un
//!   assolo blues.
//! - **I tetti**: Mi minore lento, sognante: arpeggi di campanella con tanta eco sotto la luna, il basso lungo, la batteria a
//!   metà tempo, e un ponte in Sol maggiore.
//! - **Il porto**: Re maggiore all'alba, in dodici ottavi come una giga di marinai: basso a salti, melodia che sale col sole.
//!
//! Ogni musica dura 32 battute in forma A-A-B-A, come le canzoni e le musiche delle console: più di un minuto prima di
//! ripetersi. Le tecniche sono quelle dei musicisti dei chip a 8 bit: la quadra della melodia attacca piena e si fa nasale
//! nei primi istanti, il vibrato arriva dopo, le note fantasma piano (minuscole nel testo) fanno il groove, e alla fine di
//! ogni otto battute il rullante fa il giro.
//!
//! Ogni musica ha tre strati: calmo (sul titolo e in pausa), pieno (si corre), intenso (l'ultimo quarto del livello).
//! Gli effetti cadono dove succedono: una moneta a destra dello schermo si sente a destra.

use crate::game::{Event, Game, Kind, LEVELS};
use rusty_sdk::sound::{self, Envelope, Instrument, Play, Sfx, Song, Track, Wave};

// Gli strumenti.

/// La voce della melodia: quadra a un quarto, vibrato che arriva dopo, un po' d'eco.
const LEAD: Instrument = Instrument { duty: &[4, 2], duty_ms: 24.0, vibrato: (0.12, 5.5, 160.0), echo: 0.25, ..Instrument::new(Wave::Pulse(0.25), Envelope { attack: 2.0, decay: 180.0, sustain: 0.55, release: 70.0 }, 0.26) };
/// Il basso che cammina: quadra piena, pizzicata.
const WALK: Instrument = Instrument::new(Wave::Pulse(0.5), Envelope { attack: 1.0, decay: 260.0, sustain: 0.25, release: 40.0 }, 0.3);
/// Il basso lungo: triangolo.
const DEEP: Instrument = Instrument::new(Wave::Triangle, Envelope::hold(4.0, 120.0), 0.55);
/// Gli accordi corti del vicolo.
const STAB: Instrument = Instrument { echo: 0.15, ..Instrument::new(Wave::Pulse(0.35), Envelope::pluck(140.0), 0.11) };
/// L'accordo tenuto.
const PAD: Instrument = Instrument { sweep: 0.2, echo: 0.3, ..Instrument::new(Wave::Pulse(0.3), Envelope::hold(120.0, 400.0), 0.09) };
/// Una campanella disegnata: fondamentale, ottava e dodicesima.
const GLASS: [i8; 32] = [
    0, 48, 86, 108, 112, 100, 80, 60, 46, 42, 46, 52, 54, 48, 32, 12, 0, -12, -32, -48, -54, -52, -46, -42, -46, -60, -80, -100, -112, -108, -86, -48,
];
/// La campanella della luna, con tanta eco.
const MOON: Instrument = Instrument { echo: 0.55, ..Instrument::new(Wave::Table(&GLASS), Envelope::pluck(420.0), 0.2) };
/// La melodia dei tetti: la stessa campanella, tenuta e con vibrato.
const STAR: Instrument = Instrument { vibrato: (0.1, 4.5, 250.0), echo: 0.45, ..Instrument::new(Wave::Table(&GLASS), Envelope { attack: 8.0, decay: 600.0, sustain: 0.4, release: 300.0 }, 0.3) };
/// La seconda voce sotto la melodia, nello strato intenso: quadra sottile, più piano, dall'altra parte.
const SECOND: Instrument = Instrument { duty: &[2, 1], duty_ms: 30.0, vibrato: (0.08, 5.5, 200.0), echo: 0.3, ..Instrument::new(Wave::Pulse(0.125), Envelope { attack: 2.0, decay: 160.0, sustain: 0.45, release: 60.0 }, 0.16) };
/// La seconda campanella dei tetti.
const BELL: Instrument = Instrument { echo: 0.5, ..Instrument::new(Wave::Table(&GLASS), Envelope { attack: 8.0, decay: 500.0, sustain: 0.3, release: 250.0 }, 0.18) };
/// La fisarmonica del porto: quadra che si allarga piano.
const BELLOWS: Instrument = Instrument { sweep: 0.6, vibrato: (0.06, 6.0, 40.0), ..Instrument::new(Wave::Pulse(0.2), Envelope { attack: 15.0, decay: 200.0, sustain: 0.6, release: 90.0 }, 0.1) };
const KICK: Instrument = Instrument { slide: -150.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(90.0), 0.8) };
const SNARE: Instrument = Instrument::new(Wave::Noise { metal: false }, Envelope::pluck(110.0), 0.24);
const RIDE: Instrument = Instrument::new(Wave::Noise { metal: true }, Envelope::pluck(70.0), 0.09);
const HAT: Instrument = Instrument::new(Wave::Noise { metal: true }, Envelope::pluck(28.0), 0.1);

// Gli strumenti degli effetti.

/// Il salto: una quadra che sale.
const HOP: Instrument = Instrument { slide: 34.0, ..Instrument::new(Wave::Pulse(0.25), Envelope::pluck(150.0), 0.34) };
/// I piedi a terra: un triangolo basso che cade.
const THUD: Instrument = Instrument { slide: -70.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(70.0), 0.5) };
/// La botta: quadra piena e rauca.
const OUCH: Instrument = Instrument { slide: -20.0, ..Instrument::new(Wave::Pulse(0.5), Envelope::pluck(120.0), 0.34) };
/// La moneta: quadra sottile e lucida.
const SHINE: Instrument = Instrument { echo: 0.2, ..Instrument::new(Wave::Pulse(0.125), Envelope::pluck(220.0), 0.28) };
/// Lo schianto: rumore.
const SMASH: Instrument = Instrument::new(Wave::Noise { metal: false }, Envelope::pluck(260.0), 0.4);
/// La caduta nel vuoto: una nota lunga che scende.
const FALL: Instrument = Instrument { slide: -22.0, vibrato: (0.3, 7.0, 0.0), ..Instrument::new(Wave::Pulse(0.25), Envelope::hold(4.0, 200.0), 0.3) };
/// Le sigle: la voce della melodia, più piena.
const FANFARE: Instrument = Instrument { echo: 0.3, ..Instrument::new(Wave::Pulse(0.25), Envelope { attack: 2.0, decay: 300.0, sustain: 0.6, release: 120.0 }, 0.3) };

const fn track(instrument: Instrument, notes: &'static str, volume: f32, pan: f32, layer: u8) -> Track {
    Track { instrument, notes, volume, pan, layer, transpose: 0 }
}

const fn sfx(instrument: Instrument, notes: &'static str, step_ms: f32) -> Sfx {
    Sfx { instrument, notes, step_ms, volume: 1.0, pan: 0.0, under: None }
}

/// Il vicolo, 32 battute in swing (12 passi a battuta, le crome lunga-corta): A, A con la risposta in alto, un ponte in Do
/// maggiore (Dm7 G7 Cmaj7 Fmaj7, poi Bm7♭5 E7), A che sale, e un assolo blues sulla scala di La. Il basso cammina a
/// semiminime e si avvicina a ogni accordo di un semitono; gli accordi sono le note guida (terza e settima) sul due e sul
/// quattro, il Charleston ogni quarta battuta. Nello strato intenso la seconda voce sotto la melodia e il rullante con le
/// note fantasma e il giro alla fine di ogni otto battute.
const ALLEY: Song = Song {
    bpm: 132.0,
    rows: 12,
    echo: 0.25,
    tracks: &[
        track(
            WALK,
            "A2 . . C3 . . E3 . . G3 . . F#3 . . E3 . . D3 . . C3 . .
             A2 . . B2 . . C3 . . D#3 . . E3 . . D3 . . B2 . . G#2 . .
             A2 . . C3 . . E3 . . Eb3 . . D3 . . F#2 . . A2 . . C3 . .
             F2 . . A2 . . E2 . . G#2 . . A2 . . E2 . . F#2 . . C#3 . .
             D3 . . F3 . . A2 . . Ab2 . . G2 . . B2 . . D3 . . B2 . .
             C3 . . E3 . . G3 . . E3 . . F3 . . E3 . . D3 . . C3 . .
             B2 . . D3 . . F3 . . D#3 . . E3 . . B2 . . G#2 . . E2 . .
             A2 . . C3 . . D3 . . D#3 . . E3 . . D3 . . B2 . . G#2 . .
             A2 . . C3 . . E3 . . G3 . . F#3 . . E3 . . D3 . . C3 . .
             A2 . . B2 . . C3 . . D#3 . . E3 . . D3 . . B2 . . G#2 . .
             A2 . . C3 . . E3 . . Eb3 . . D3 . . F#2 . . A2 . . C3 . .
             F2 . . A2 . . E2 . . G#2 . . A2 . . E2 . . G2 . . G#2 . .
             A2 . . C3 . . E3 . . G3 . . D3 . . C3 . . B2 . . Bb2 . .
             A2 . . E3 . . G3 . . E3 . . D3 . . F#3 . . A2 . . E2 . .
             F2 . . A2 . . C3 . . Eb3 . . E3 . . D3 . . B2 . . G#2 . .
             A2 . . C3 . . E3 . . G3 . . E3 . . D3 . . B2 . . G#2 . .",
            1.0,
            0.0,
            0,
        ),
        track(
            STAB,
            ". . . G4 - . . . . G4 - . . . . F#4 - . . . . F#4 - .
             . . . G4 - . . . . G4 - . G#4 - . . . G#4 - . . . . .
             . . . G4 - . . . . G4 - . . . . F#4 - . . . . F#4 - .
             . . . A4 - . . . . G#4 - . F#4 - . . . F#4 - . . . . .
             . . . F4 - . . . . F4 - . . . . F4 - . . . . F4 - .
             . . . E4 - . . . . E4 - . E4 - . . . E4 - . . . . .
             . . . A4 - . . . . A4 - . . . . G#4 - . . . . G#4 - .
             . . . G4 - . . . . G4 - . G#4 - . . . G#4 - . . . . .
             . . . G4 - . . . . G4 - . . . . F#4 - . . . . F#4 - .
             . . . G4 - . . . . G4 - . G#4 - . . . G#4 - . . . . .
             . . . G4 - . . . . G4 - . . . . F#4 - . . . . F#4 - .
             . . . A4 - . . . . G#4 - . F#4 - . . . F#4 - . . . . .
             . . . G4 - . . . . G4 - . . . . F#4 - . . . . F#4 - .
             . . . G4 - . . . . G4 - . F#4 - . . . F#4 - . . . . .
             . . . A4 - . . . . A4 - . . . . G#4 - . . . . G#4 - .
             . . . G4 - . . . . G4 - . G#4 - . . . G#4 - . . . . .",
            1.0,
            -0.3,
            0,
        ),
        track(
            STAB,
            ". . . C5 - . . . . C5 - . . . . C5 - . . . . C5 - .
             . . . C5 - . . . . C5 - . D5 - . . . D5 - . . . . .
             . . . C5 - . . . . C5 - . . . . C5 - . . . . C5 - .
             . . . Eb5 - . . . . D5 - . C5 - . . . C5 - . . . . .
             . . . C5 - . . . . C5 - . . . . B4 - . . . . B4 - .
             . . . B4 - . . . . B4 - . A4 - . . . A4 - . . . . .
             . . . D5 - . . . . D5 - . . . . D5 - . . . . D5 - .
             . . . C5 - . . . . C5 - . D5 - . . . D5 - . . . . .
             . . . C5 - . . . . C5 - . . . . C5 - . . . . C5 - .
             . . . C5 - . . . . C5 - . D5 - . . . D5 - . . . . .
             . . . C5 - . . . . C5 - . . . . C5 - . . . . C5 - .
             . . . Eb5 - . . . . D5 - . C5 - . . . C5 - . . . . .
             . . . C5 - . . . . C5 - . . . . C5 - . . . . C5 - .
             . . . C5 - . . . . C5 - . C5 - . . . C5 - . . . . .
             . . . Eb5 - . . . . Eb5 - . . . . D5 - . . . . D5 - .
             . . . C5 - . . . . C5 - . D5 - . . . D5 - . . . . .",
            1.0,
            0.3,
            0,
        ),
        track(
            LEAD,
            "E5 . G5 A5 . . C6 . A5 G5 . E5 F#5 . . A5 . F#5 D5 . . - . .
             E5 . G5 A5 . C6 B5 . A5 G5 . . G#5 . . B5 . . E5 . . - . .
             A5 . C6 E6 . . D6 . C6 A5 . . F#5 . A5 C6 . . A5 . F#5 D5 . .
             Eb5 . F5 A5 . C6 B5 . G#5 E5 . . A5 . . . . . - . . D5 . E5
             F5 . . A5 . . C6 . . . . . B5 . . . . . A5 . G5 F5 . .
             E5 . . G5 . . B5 . . . . . A5 . . . . . G5 . F5 E5 . .
             D5 . . F5 . . A5 . . . . . G#5 . . . . . F5 . E5 D5 . .
             C5 . . E5 . . A5 . . C6 . . B5 . . . . . G#5 . . E5 . .
             E5 . G5 A5 . . C6 . A5 G5 . E5 F#5 . A5 C6 . . D6 . C6 A5 . .
             E5 . G5 A5 . C6 E6 . D6 C6 . A5 B5 . . G#5 . . E5 . . - . .
             A5 . C6 E6 . . G6 . E6 C6 . . D6 . . C6 . . A5 . F#5 D5 . .
             C6 . A5 F5 . Eb5 D5 . B4 G#4 . . A4 . . . . . - . . . . .
             A5 C6 D6 Eb6 D6 C6 A5 . G5 A5 . . F#5 . A5 C6 . D6 . . C6 A5 . F#5
             E6 . D6 C6 . A5 G5 . A5 C6 . . D6 . . . . . C6 A5 F#5 D5 . .
             Eb6 . . C6 . . A5 . F5 Eb5 . . D5 . E5 G#5 . B5 D6 . . B5 . .
             C6 . B5 A5 . G5 E5 . . A5 . . G#5 . . . . . B5! . . - . .",
            1.0,
            0.1,
            1,
        ),
        track(
            KICK,
            "C3 - . . . . C3 - . . . . C3 - . . . . C3 - . . . .
             C3 - . . . . C3 - . . . . C3 - . . . . C3 - . . . .
             C3 - . . . . C3 - . . . . C3 - . . . . C3 - . . . .
             C3 - . . . . C3 - . . . . C3 - . . . . C3 - . C3 - .",
            1.0,
            0.0,
            1,
        ),
        track(RIDE, "D8 - . D8 - d8 D8 - . D8 - d8", 1.0, 0.35, 1),
        track(
            SNARE,
            ". . . F#6 - . . . f#6 F#6 - . . . . F#6 - . . . f#6 F#6 - .
             . . . F#6 - . . . f#6 F#6 - . . . . F#6 - . . . f#6 F#6 - .
             . . . F#6 - . . . f#6 F#6 - . . . . F#6 - . . . f#6 F#6 - .
             . . . F#6 - . . . f#6 F#6 - . . . . F#6 - . f#6 f#6 F#6 F#6 F#6 F#6!",
            1.0,
            -0.1,
            2,
        ),
        track(
            SECOND,
            "C5 . E5 E5 . . A5 . E5 E5 . C5 D5 . . F#5 . D5 A4 . . - . .
             C5 . E5 E5 . A5 G5 . E5 E5 . . E5 . . G#5 . . B4 . . - . .
             E5 . A5 C6 . . A5 . A5 E5 . . D5 . F#5 A5 . . F#5 . D5 A4 . .
             C5 . C5 F5 . A5 G#5 . E5 B4 . . F#5 . . . . . - . . A4 . C5
             D5 . . F5 . . A5 . . . . . G5 . . . . . F5 . D5 D5 . .
             C5 . . E5 . . G5 . . . . . F5 . . . . . E5 . C5 C5 . .
             B4 . . D5 . . F5 . . . . . E5 . . . . . D5 . B4 B4 . .
             A4 . . C5 . . E5 . . A5 . . G#5 . . . . . E5 . . B4 . .
             C5 . E5 E5 . . A5 . E5 E5 . C5 D5 . F#5 A5 . . A5 . A5 F#5 . .
             C5 . E5 E5 . A5 C6 . A5 A5 . E5 G#5 . . E5 . . B4 . . - . .
             E5 . A5 C6 . . E6 . C6 A5 . . A5 . . A5 . . F#5 . D5 A4 . .
             A5 . F5 C5 . C5 B4 . G#4 E4 . . F#4 . . . . . - . . . . .
             E5 A5 A5 C6 A5 A5 E5 . E5 E5 . . D5 . F#5 A5 . A5 . . A5 F#5 . D5
             C6 . A5 A5 . E5 E5 . E5 A5 . . A5 . . . . . A5 F#5 D5 A4 . .
             C6 . . A5 . . F5 . C5 C5 . . B4 . B4 E5 . G#5 B5 . . G#5 . .
             A5 . G5 E5 . E5 C5 . . E5 . . E5 . . . . . G#5 . . - . .",
            0.8,
            -0.45,
            2,
        ),
    ],
};

/// I tetti, 32 battute lente in Mi minore sotto la luna: A (Em Cmaj7 Am7 B7), un ponte in Sol maggiore che si apre, A con la
/// melodia che parte dall'alto, e una coda che scende (Cmaj7 Bm7 Am7 D) e torna a casa. La campanella arpeggia le quattro
/// note di ogni accordo, il triangolo tiene il basso con l'ottava e la quinta, e nello strato intenso una seconda
/// campanella canta sotto la melodia.
const ROOFS: Song = Song {
    bpm: 100.0,
    rows: 16,
    echo: 0.45,
    tracks: &[
        track(
            DEEP,
            "E2 . . . . . . . E3 . . . B2 . . . C2 . . . . . . . C3 . . . G2 . . .
             A1 . . . . . . . A2 . . . E2 . . . B1 . . . . . . . B2 . . . F#2 . . .
             E2 . . . . . . . E3 . . . B2 . . . C2 . . . . . . . C3 . . . G2 . . .
             A1 . . . . . . . A2 . . . E2 . . . B1 . . . . . . . B2 . . . F#2 . D#2 .
             G1 . . . . . . . G2 . . . D2 . . . D2 . . . . . . . D3 . . . A2 . . .
             E2 . . . . . . . E3 . . . B2 . . . C2 . . . . . . . C3 . . . G2 . . .
             A1 . . . . . . . A2 . . . E2 . . . D2 . . . . . . . D3 . . . A2 . . .
             G1 . . . . . . . G2 . . . D2 . . . B1 . . . . . . . B2 . . . F#2 . D#2 .
             E2 . . . . . . . E3 . . . B2 . . . C2 . . . . . . . C3 . . . G2 . . .
             A1 . . . . . . . A2 . . . E2 . . . B1 . . . . . . . B2 . . . F#2 . . .
             E2 . . . . . . . E3 . . . B2 . . . C2 . . . . . . . C3 . . . G2 . . .
             A1 . . . . . . . A2 . . . E2 . . . B1 . . . . . . . B2 . . . F#2 . D#2 .
             C2 . . . . . . . C3 . . . G2 . . . B1 . . . . . . . B2 . . . F#2 . . .
             A1 . . . . . . . A2 . . . E2 . . . D2 . . . . . . . D3 . . . A2 . . .
             C2 . . . . . . . C3 . . . G2 . . . B1 . . . . . . . B2 . . . F#2 . . .
             E2 . . . . . . . E3 . . . B2 . . . B1 . . . . . . . B2 . . . F#2 . D#2 .",
            1.0,
            0.0,
            0,
        ),
        track(
            MOON,
            "B3 . E4 . G4 . B4 . E5 . B4 . G4 . E4 . B3 . C4 . E4 . G4 . B4 . G4 . E4 . C4 .
             A3 . C4 . E4 . G4 . A4 . G4 . E4 . C4 . A3 . B3 . D#4 . F#4 . A4 . F#4 . D#4 . B3 .
             B3 . E4 . G4 . B4 . E5 . B4 . G4 . E4 . B3 . C4 . E4 . G4 . B4 . G4 . E4 . C4 .
             A3 . C4 . E4 . G4 . A4 . G4 . E4 . C4 . A3 . B3 . D#4 . F#4 . A4 . F#4 . D#4 . B3 .
             B3 . D4 . F#4 . G4 . B4 . G4 . F#4 . D4 . A3 . D4 . F#4 . A4 . D5 . A4 . F#4 . D4 .
             B3 . D4 . E4 . G4 . B4 . G4 . E4 . D4 . B3 . C4 . E4 . G4 . B4 . G4 . E4 . C4 .
             A3 . C4 . E4 . G4 . A4 . G4 . E4 . C4 . A3 . D4 . F#4 . A4 . D5 . A4 . F#4 . D4 .
             B3 . D4 . F#4 . G4 . B4 . G4 . F#4 . D4 . A3 . B3 . D#4 . F#4 . A4 . F#4 . D#4 . B3 .
             B3 . E4 . G4 . B4 . E5 . B4 . G4 . E4 . B3 . C4 . E4 . G4 . B4 . G4 . E4 . C4 .
             A3 . C4 . E4 . G4 . A4 . G4 . E4 . C4 . A3 . B3 . D#4 . F#4 . A4 . F#4 . D#4 . B3 .
             B3 . E4 . G4 . B4 . E5 . B4 . G4 . E4 . B3 . C4 . E4 . G4 . B4 . G4 . E4 . C4 .
             A3 . C4 . E4 . G4 . A4 . G4 . E4 . C4 . A3 . B3 . D#4 . F#4 . A4 . F#4 . D#4 . B3 .
             B3 . C4 . E4 . G4 . B4 . G4 . E4 . C4 . A3 . B3 . D4 . F#4 . A4 . F#4 . D4 . B3 .
             A3 . C4 . E4 . G4 . A4 . G4 . E4 . C4 . A3 . D4 . F#4 . A4 . D5 . A4 . F#4 . D4 .
             B3 . C4 . E4 . G4 . B4 . G4 . E4 . C4 . A3 . B3 . D#4 . F#4 . A4 . F#4 . D#4 . B3 .
             B3 . E4 . G4 . B4 . E5 . B4 . G4 . E4 . A3 . B3 . D#4 . F#4 . A4 . F#4 . D#4 . B3 .",
            1.0,
            -0.35,
            0,
        ),
        track(
            PAD,
            "G3 . . . . . . . . . . . . . . - B3 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             G3 . . . . . . . . . . . . . . - B3 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             B3 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             G3 . . . . . . . . . . . . . . - B3 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             B3 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             G3 . . . . . . . . . . . . . . - B3 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             G3 . . . . . . . . . . . . . . - B3 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             B3 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             G3 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             B3 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -
             G3 . . . . . . . . . . . . . . - A3 . . . . . . . . . . . . . . -",
            1.0,
            0.35,
            0,
        ),
        track(
            STAR,
            "B4 . . . E5 . . . G5 . . . F#5 . E5 . G5 . . . . . . . E5 . . . - . . .
             A5 . . . G5 . . . E5 . . . C5 . . . D#5 . . . F#5 . . . B5 . . . A5 . . .
             G5 . . . B5 . . . E6 . . . D6 . B5 . C6 . . . B5 . . . G5 . . . E5 . . .
             A5 . . . C6 . . . B5 . . . A5 . G5 . F#5 . . . . . . . D#5 . . . - . . .
             D5 . . . F#5 . . . A5 . . . B5 . . . A5 . . . . . . . F#5 . . . D5 . . .
             G5 . . . B5 . . . D6 . . . B5 . . . E6 . . . . . . . . . . . - . . .
             C6 . . . B5 . . . A5 . . . E5 . . . F#5 . . . A5 . . . D6 . . . C6 . . .
             B5 . . . . . . . A5 . . . G5 . F#5 . F#5 . . . . . . . D#5 . . . B4 . . .
             E6 . . . . . . . B5 . . . G5 . . . E5 . . . G5 . . . B5 . . . - . . .
             C6 . . . . . . . B5 . A5 . G5 . E5 . F#5 . . . . . . . A5 . . . - . . .
             G5 . . . F#5 . . . E5 . . . B4 . . . C5 . . . E5 . . . G5 . . . B5 . . .
             A5 . . . . . . . C6 . . . B5 . A5 . B5 . . . . . . . - . . . . . . .
             G5 . . . . . E5 . . . G5 . B5 . . . A5 . . . . . F#5 . . . D5 . F#5 . . .
             G5 . . . . . E5 . . . C5 . E5 . . . F#5 . . . . . . . A5 . . . D6 . . .
             E6 . . . . . . . D6 . . . B5 . . . D#6 . . . . . . . B5 . . . A5 . F#5 .
             G5 . . . . . . . . . . . E5 . . . F#5 . . . . . . . . . . . - . . .",
            1.0,
            0.1,
            1,
        ),
        track(
            KICK,
            "C3 - . . . . . . C3 - . . . . . . C3 - . . . . . . C3 - . . . . . .
             C3 - . . . . . . C3 - . . . . . . C3 - . . . . . . C3 - . . . . . .
             C3 - . . . . . . C3 - . . . . . . C3 - . . . . . . C3 - . . . . . .
             C3 - . . . . . . C3 - . . . . . . C3 - . . . . . . C3 - . . C3 - C3 -",
            0.8,
            0.0,
            1,
        ),
        track(
            SNARE,
            ". . . . . . . . F#6 - . . . . . . . . . . . . . . F#6 - . . . . . .
             . . . . . . . . F#6 - . . . . . . . . . . . . . . F#6 - . . . . . .
             . . . . . . . . F#6 - . . . . . . . . . . . . . . F#6 - . . . . . .
             . . . . . . . . F#6 - . . . . . . . . . . . . . . F#6 - . f#6 F#6 f#6 F#6 F#6",
            1.0,
            -0.1,
            2,
        ),
        track(HAT, "D8 - d8 - D8 - d8 - D8 - d8 - D8 - d8 d8", 0.8, 0.4, 2),
        track(
            BELL,
            "G4 . . . B4 . . . E5 . . . B4 . B4 . E5 . . . . . . . C5 . . . - . . .
             E5 . . . E5 . . . C5 . . . A4 . . . B4 . . . D#5 . . . F#5 . . . F#5 . . .
             E5 . . . G5 . . . B5 . . . B5 . G5 . G5 . . . G5 . . . E5 . . . C5 . . .
             E5 . . . A5 . . . G5 . . . E5 . E5 . D#5 . . . . . . . B4 . . . - . . .
             B4 . . . D5 . . . F#5 . . . G5 . . . F#5 . . . . . . . D5 . . . A4 . . .
             E5 . . . G5 . . . B5 . . . G5 . . . C6 . . . . . . . . . . . - . . .
             A5 . . . G5 . . . E5 . . . C5 . . . D5 . . . F#5 . . . A5 . . . A5 . . .
             G5 . . . . . . . F#5 . . . D5 . D5 . D#5 . . . . . . . B4 . . . F#4 . . .
             B5 . . . . . . . G5 . . . E5 . . . C5 . . . E5 . . . G5 . . . - . . .
             A5 . . . . . . . G5 . E5 . E5 . C5 . D#5 . . . . . . . F#5 . . . - . . .
             E5 . . . B4 . . . B4 . . . G4 . . . G4 . . . C5 . . . E5 . . . G5 . . .
             E5 . . . . . . . A5 . . . G5 . E5 . F#5 . . . . . . . - . . . . . . .
             E5 . . . . . C5 . . . E5 . G5 . . . F#5 . . . . . D5 . . . B4 . D5 . . .
             E5 . . . . . C5 . . . A4 . C5 . . . D5 . . . . . . . F#5 . . . A5 . . .
             C6 . . . . . . . B5 . . . G5 . . . B5 . . . . . . . F#5 . . . F#5 . D#5 .
             E5 . . . . . . . . . . . B4 . . . D#5 . . . . . . . . . . . - . . .",
            0.7,
            -0.4,
            2,
        ),
    ],
};

/// Il porto, 32 battute in Re maggiore all'alba, in dodici ottavi come una giga di marinai: A, A che risponde e chiude su
/// Re, un ponte in Si minore più largo, e A che torna e sale fino al Fa# alto. Il basso salta fra fondamentale e quinta, la
/// fisarmonica batte i contrattempi con le note guida, e nello strato intenso una seconda voce sotto la melodia.
const HARBOUR: Song = Song {
    bpm: 108.0,
    rows: 12,
    echo: 0.2,
    tracks: &[
        track(
            WALK,
            "D2 . . A2 . . D2 . . A2 . . G1 . . D2 . . G1 . . D2 . .
             D2 . . A2 . . D2 . . A2 . . A1 . . E2 . . A1 . . E2 . .
             D2 . . A2 . . D2 . . A2 . . B1 . . F#2 . . B1 . . F#2 . .
             G1 . . D2 . . G1 . . D2 . . A1 . . E2 . . A1 . . C#2 . .
             D2 . . A2 . . D2 . . A2 . . G1 . . D2 . . G1 . . D2 . .
             D2 . . A2 . . D2 . . A2 . . A1 . . E2 . . A1 . . E2 . .
             D2 . . A2 . . D2 . . A2 . . B1 . . F#2 . . B1 . . F#2 . .
             G1 . . D2 . . A1 . . C#2 . . D2 . . A2 . . D2 . . A2 . .
             B1 . . F#2 . . B1 . . F#2 . . G1 . . D2 . . G1 . . D2 . .
             D2 . . A2 . . D2 . . A2 . . A1 . . E2 . . A1 . . E2 . .
             B1 . . F#2 . . B1 . . F#2 . . E2 . . B2 . . E2 . . B2 . .
             G1 . . D2 . . G1 . . D2 . . A1 . . E2 . . A1 . . C#2 . .
             D2 . . A2 . . D2 . . A2 . . G1 . . D2 . . G1 . . D2 . .
             D2 . . A2 . . D2 . . A2 . . A1 . . E2 . . A1 . . E2 . .
             D2 . . A2 . . D2 . . A2 . . B1 . . F#2 . . B1 . . F#2 . .
             G1 . . D2 . . A1 . . C#2 . . D2 . . A2 . . D2 . . A2 . .",
            1.0,
            0.0,
            0,
        ),
        track(
            BELLOWS,
            ". F#4 - . F#4 - . F#4 - . F#4 - . G4 - . G4 - . G4 - . G4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . E4 - . E4 - . E4 - . E4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . D4 - . D4 - . D4 - . D4 -
             . D4 - . D4 - . D4 - . D4 - . E4 - . E4 - . E4 - . E4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . G4 - . G4 - . G4 - . G4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . E4 - . E4 - . E4 - . E4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . D4 - . D4 - . D4 - . D4 -
             . D4 - . D4 - . E4 - . E4 - . F#4 - . F#4 - . F#4 - . F#4 -
             . D4 - . D4 - . D4 - . D4 - . D4 - . D4 - . D4 - . D4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . E4 - . E4 - . E4 - . E4 -
             . D4 - . D4 - . D4 - . D4 - . G4 - . G4 - . G4 - . G4 -
             . G4 - . G4 - . G4 - . G4 - . E4 - . E4 - . E4 - . E4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . G4 - . G4 - . G4 - . G4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . E4 - . E4 - . E4 - . E4 -
             . F#4 - . F#4 - . F#4 - . F#4 - . D4 - . D4 - . D4 - . D4 -
             . D4 - . D4 - . E4 - . E4 - . F#4 - . F#4 - . F#4 - . F#4 -",
            1.0,
            -0.3,
            0,
        ),
        track(
            BELLOWS,
            ". A4 - . A4 - . A4 - . A4 - . B4 - . B4 - . B4 - . B4 -
             . A4 - . A4 - . A4 - . A4 - . C#5 - . C#5 - . C#5 - . C#5 -
             . A4 - . A4 - . A4 - . A4 - . B4 - . B4 - . B4 - . B4 -
             . B4 - . B4 - . B4 - . B4 - . C#5 - . C#5 - . C#5 - . C#5 -
             . A4 - . A4 - . A4 - . A4 - . B4 - . B4 - . B4 - . B4 -
             . A4 - . A4 - . A4 - . A4 - . C#5 - . C#5 - . C#5 - . C#5 -
             . A4 - . A4 - . A4 - . A4 - . B4 - . B4 - . B4 - . B4 -
             . B4 - . B4 - . C#5 - . C#5 - . A4 - . A4 - . A4 - . A4 -
             . B4 - . B4 - . B4 - . B4 - . B4 - . B4 - . B4 - . B4 -
             . A4 - . A4 - . A4 - . A4 - . C#5 - . C#5 - . C#5 - . C#5 -
             . B4 - . B4 - . B4 - . B4 - . B4 - . B4 - . B4 - . B4 -
             . B4 - . B4 - . B4 - . B4 - . C#5 - . C#5 - . C#5 - . C#5 -
             . A4 - . A4 - . A4 - . A4 - . B4 - . B4 - . B4 - . B4 -
             . A4 - . A4 - . A4 - . A4 - . C#5 - . C#5 - . C#5 - . C#5 -
             . A4 - . A4 - . A4 - . A4 - . B4 - . B4 - . B4 - . B4 -
             . B4 - . B4 - . C#5 - . C#5 - . A4 - . A4 - . A4 - . A4 -",
            1.0,
            0.3,
            0,
        ),
        track(
            LEAD,
            "A4 D5 F#5 A5 . F#5 D5 . F#5 A5 . . B5 . A5 G5 . B5 D6 . B5 G5 . .
             F#5 . E5 D5 . F#5 A5 . F#5 D5 . F#5 E5 . . C#5 . E5 A5 . . - . .
             D6 . C#6 D6 . A5 F#5 . A5 D6 . . B5 . A5 B5 . F#5 D5 . F#5 B5 . .
             G5 . A5 B5 . G5 E5 . F#5 G5 . E5 C#5 . E5 A5 . G5 F#5 . E5 C#5 . .
             A5 . F#5 D5 . F#5 A5 . D6 A5 . F#5 G5 . B5 D6 . . B5 . G5 D5 . .
             F#5 . A5 D6 . C#6 B5 . A5 F#5 . . E5 . F#5 G5 . E5 C#5 . . A4 . .
             D5 . F#5 A5 . D6 F#6 . . E6 . D6 C#6 . . B5 . . F#5 . . D5 . .
             E5 . G5 B5 . A5 G5 . E5 C#5 . . D5 . . . . . - . . F#5 G5 A5
             B5 . . . . . F#5 . . D5 . . G5 . . . . . B5 . . D6 . .
             A5 . . . . . F#5 . E5 D5 . . E5 . . . . . C#5 . . A4 . .
             D5 . . F#5 . . B5 . . A5 . . G5 . . . . . E5 . F#5 G5 . .
             B5 . . A5 . . G5 . . F#5 . . E5 . . . . . . . . - . .
             A4 D5 F#5 A5 . F#5 D5 . F#5 A5 . . B5 . A5 G5 . B5 D6 . B5 G5 . .
             F#5 . E5 D5 . F#5 A5 . F#5 D5 . F#5 E5 . . C#5 . E5 A5 . . - . .
             D6 . C#6 D6 . A5 F#5 . A5 D6 . . B5 . A5 B5 . D6 F#6 . . D6 . .
             G5 . A5 B5 . D6 C#6 . A5 E5 . . D5 . . . . . - . . A4 . .",
            1.0,
            0.1,
            1,
        ),
        track(
            KICK,
            "C3 - . . . . C3 - . . . . C3 - . . . . C3 - . . . .
             C3 - . . . . C3 - . . . . C3 - . . . . C3 - . . . .
             C3 - . . . . C3 - . . . . C3 - . . . . C3 - . . . .
             C3 - . . . . C3 - . . . . C3 - . . . . C3 - . C3 - .",
            0.9,
            0.0,
            1,
        ),
        track(HAT, "D8 - d8 D8 - d8 D8 - d8 D8 - d8", 0.8, 0.35, 1),
        track(
            SNARE,
            ". . . F#6 - . . . . F#6 - . . . . F#6 - . . . . F#6 - .
             . . . F#6 - . . . . F#6 - . . . . F#6 - . . . . F#6 - .
             . . . F#6 - . . . . F#6 - . . . . F#6 - . . . . F#6 - .
             . . . F#6 - . . . . F#6 - . . . . F#6 - . F#6 f#6 F#6 F#6 F#6 F#6!",
            1.0,
            -0.1,
            2,
        ),
        track(
            SECOND,
            "F#4 A4 D5 F#5 . D5 A4 . D5 F#5 . . G5 . D5 D5 . G5 B5 . G5 D5 . .
             D5 . A4 A4 . D5 F#5 . D5 A4 . D5 C#5 . . A4 . C#5 E5 . . - . .
             A5 . A5 A5 . F#5 D5 . F#5 A5 . . F#5 . F#5 F#5 . D5 B4 . D5 F#5 . .
             D5 . D5 G5 . D5 B4 . D5 D5 . B4 A4 . C#5 E5 . E5 C#5 . C#5 A4 . .
             F#5 . D5 A4 . D5 F#5 . A5 F#5 . D5 D5 . G5 B5 . . G5 . D5 B4 . .
             D5 . F#5 A5 . A5 F#5 . F#5 D5 . . C#5 . C#5 E5 . C#5 A4 . . E4 . .
             A4 . D5 F#5 . A5 D6 . . A5 . A5 F#5 . . F#5 . . D5 . . B4 . .
             B4 . D5 G5 . D5 E5 . C#5 A4 . . A4 . . . . . - . . D5 D5 F#5
             F#5 . . . . . D5 . . B4 . . D5 . . . . . G5 . . B5 . .
             F#5 . . . . . D5 . A4 A4 . . C#5 . . . . . A4 . . E4 . .
             B4 . . D5 . . F#5 . . F#5 . . E5 . . . . . B4 . B4 E5 . .
             G5 . . D5 . . D5 . . D5 . . C#5 . . . . . . . . - . .
             F#4 A4 D5 F#5 . D5 A4 . D5 F#5 . . G5 . D5 D5 . G5 B5 . G5 D5 . .
             D5 . A4 A4 . D5 F#5 . D5 A4 . D5 C#5 . . A4 . C#5 E5 . . - . .
             A5 . A5 A5 . F#5 D5 . F#5 A5 . . F#5 . F#5 F#5 . B5 D6 . . B5 . .
             D5 . D5 G5 . B5 A5 . E5 C#5 . . A4 . . . . . - . . F#4 . .",
            0.8,
            -0.45,
            2,
        ),
    ],
};

/// Traguardo: sale in Re e si ferma alto, con la cassa sotto.
const CLEARED: Song = Song {
    bpm: 150.0,
    rows: 16,
    echo: 0.3,
    tracks: &[
        track(FANFARE, "D5 . F#5 . A5 . D6 . . . A5 . D6 . . . . . . . -", 1.0, 0.1, 0),
        track(FANFARE, "A4 . D5 . F#5 . A5 . . . F#5 . A5 . . . . . . . -", 0.7, -0.2, 0),
        track(DEEP, "D3 . . . A2 . . . D3 . . . . . . . . . . . -", 1.0, 0.0, 0),
        track(KICK, "C3 - . . C3 - . . C3 - C3 - C3 - . .", 1.0, 0.0, 0),
    ],
};

/// Partita finita: scende in La minore, piano.
const LOST: Song = Song {
    bpm: 96.0,
    rows: 16,
    echo: 0.35,
    tracks: &[
        track(FANFARE, "E5 . . . D5 . . . C5 . . . B4 . . . A4 . . . . . . . . . . -", 0.8, 0.1, 0),
        track(DEEP, "A2 . . . . . . . F2 . . . E2 . . . A1 . . . . . . . . . . -", 1.0, 0.0, 0),
        track(PAD, "C4 . . . . . . . A3 . . . G#3 . . . A3 . . . . . . . . . . -", 1.0, -0.3, 0),
    ],
};

/// A casa: la melodia del porto, larga, e un accordo che resta.
const HOME: Song = Song {
    bpm: 120.0,
    rows: 12,
    echo: 0.35,
    tracks: &[
        track(FANFARE, "A4 D5 F#5 A5 . . D6 . . . . . C#6 . . E6 . . D6 . . . . . . . . . . -", 1.0, 0.1, 0),
        track(FANFARE, "F#4 A4 D5 F#5 . . A5 . . . . . A5 . . C#6 . . A5 . . . . . . . . . . -", 0.6, -0.2, 0),
        track(DEEP, "D3 . . . . . . . . . . . A2 . . . . . D2 . . . . . . . . . . -", 1.0, 0.0, 0),
        track(MOON, "D5 . F#5 . A5 . D6 . A5 . F#5 . E5 . A5 . C#6 . D6 . . . . . . . . .", 1.0, -0.4, 0),
        track(KICK, "C3 - . . . . C3 - . . . . C3 - . . . . C3 - . . . .", 0.9, 0.0, 0),
    ],
};

const JUMP: Sfx = sfx(HOP, "G4 . . -", 35.0);
const LAND: Sfx = Sfx { volume: 0.6, ..sfx(THUD, "C3", 30.0) };
const BONK: Sfx = Sfx { under: Some((SMASH, "C5 . -")), ..sfx(OUCH, "E3 . C3 . . . -", 45.0) };
const FISH: Sfx = sfx(SHINE, "B5 E6 . . .", 45.0);
const MOUSE: Sfx = sfx(SHINE, "E6 G6 B6 . . .", 35.0);
const STOMP: Sfx = Sfx { under: Some((THUD, "C3")), ..sfx(SHINE, "C6 E6 G6 C7 . . .", 30.0) };
const GOLD: Sfx = Sfx { under: Some((DEEP, "E3 . . . . -")), ..sfx(SHINE, "E6 G#6 B6 E7 B6 E7 . . .", 45.0) };
const CRASH: Sfx = Sfx { under: Some((THUD, "G2 . .")), ..sfx(SMASH, "A4 . . . . . -", 40.0) };
const FELL: Sfx = sfx(FALL, "E5 . . . . . . . . . . -", 60.0);

/// I numeri degli effetti e dei brani nella banca: il loro posto qui sotto.
const EFFECTS: [&Sfx; 9] = [&JUMP, &LAND, &BONK, &FISH, &MOUSE, &STOMP, &GOLD, &CRASH, &FELL];
const SONGS: [&Song; 6] = [&ALLEY, &ROOFS, &HARBOUR, &CLEARED, &LOST, &HOME];
const E_JUMP: usize = 0;
const E_LAND: usize = 1;
const E_BONK: usize = 2;
const E_FISH: usize = 3;
const E_MOUSE: usize = 4;
const E_STOMP: usize = 5;
const E_GOLD: usize = 6;
const E_CRASH: usize = 7;
const E_FELL: usize = 8;
const S_CLEARED: usize = 3;
const S_LOST: usize = 4;
const S_HOME: usize = 5;

/// Che cosa suona, per non richiederlo a ogni passo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tune {
    /// La musica di un mondo, e quanti strati.
    World(u8, u8),
    Cleared,
    Lost,
    Home,
}

pub struct Score {
    now: Option<Tune>,
}

impl Score {
    /// Consegna la banca al sistema.
    pub fn new() -> Self {
        if let Err(e) = sound::bank(&EFFECTS, &SONGS) {
            rusty_sdk::log!("suono: la banca non va, {e:?}");
        }
        Self { now: None }
    }

    /// Quello che deve suonare adesso: cambia solo se è diverso. Fra due strati dello stesso brano non si ricomincia, cambia
    /// l'intensità alla battuta dopo.
    pub fn set(&mut self, tune: Tune) {
        let was = self.now.replace(tune);
        if was == Some(tune) {
            return;
        }
        match tune {
            Tune::World(w, layers) => {
                sound::intensity(layers);
                if !matches!(was, Some(Tune::World(v, _)) if v == w) {
                    sound::music(w as usize);
                }
            }
            Tune::Cleared => sound::jingle(S_CLEARED),
            Tune::Lost => sound::jingle(S_LOST),
            Tune::Home => sound::jingle(S_HOME),
        }
    }

    /// Quanti strati mentre si corre: l'ultimo quarto del livello è intenso.
    pub fn layers(game: &Game) -> u8 {
        let length = LEVELS[game.level as usize].length;
        if game.dist > length * 0.75 && !game.cleared { 2 } else { 1 }
    }
}

/// Gli effetti degli eventi dell'ultimo passo.
pub fn hear(game: &Game) {
    // Lo schermo è largo 1024: chi è a destra del gatto si sente a destra.
    let pan = |x: f32| (((x - game.dist) / 1024.0) * 1.4 - 0.5).clamp(-0.7, 0.7);
    for e in &game.events {
        match *e {
            Event::Jump { double } => sound::effect_with(E_JUMP, Play { transpose: if double { 5.0 } else { 0.0 }, ..Play::NORMAL }),
            Event::Land => sound::effect(E_LAND),
            Event::Bonk => sound::effect(E_BONK),
            Event::Got { kind, x, .. } => {
                let which = match kind {
                    Kind::Mouse => E_MOUSE,
                    Kind::Dog => E_STOMP,
                    Kind::Gold => E_GOLD,
                    _ => E_FISH,
                };
                sound::effect_with(which, Play { pan: pan(x), ..Play::NORMAL });
            }
            Event::Crash { x, .. } => sound::effect_with(E_CRASH, Play { pan: pan(x), ..Play::NORMAL }),
            Event::Fell => sound::effect(E_FELL),
            // Una vita in più ha già il suo suono, quello dell'oro; il traguardo e la fine hanno la loro sigla.
            Event::Life(_) | Event::Over | Event::Cleared { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La banca entra nel formato e nei limiti del sistema, e ogni traccia di un brano dura un numero intero di battute,
    /// così gli strati non scivolano uno sull'altro.
    #[test]
    fn la_banca_va() {
        sound::check("rusty-cat", &EFFECTS, &SONGS, 3).unwrap();
    }
}
