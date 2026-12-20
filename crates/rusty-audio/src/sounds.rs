//! I suoni di Rusty: la firma, gli effetti del sistema e il primo tema a strati.
//!
//! La **firma** è quattro note, Mi–Si–La–Mi all'ottava: sale di una quinta, scende di un tono, e arriva in alto. Si sente
//! intera all'accensione e quando parte la trasmissione; le notifiche ne prendono le prime due. Tutti gli effetti stanno
//! in Mi, la tonalità del sistema, così due suoni insieme non stonano mai.

use crate::seq::{Sfx, Song, Track};
use crate::synth::{Envelope, Instrument, Wave};

/// Una campanella: fondamentale, terza e quinta armonica, disegnata su 32 punti.
const BELL: [i8; 32] = [
    31, 91, 119, 110, 82, 60, 59, 76, 96, 110, 116, 121, 127, 122, 94, 40, -31, -91, -119, -110, -82, -60, -59, -76, -96, -110, -116,
    -121, -127, -122, -94, -40,
];

/// Il tocco: una goccia sottile.
const BLIP: Instrument = Instrument::new(Wave::Pulse(0.125), Envelope::pluck(25.0), 0.35);
/// Le campanelle delle notifiche e della rete.
const CHIME: Instrument = Instrument { vibrato: (0.08, 6.0, 120.0), echo: 0.35, ..Instrument::new(Wave::Table(&BELL), Envelope::pluck(260.0), 0.45) };
/// Le aperture: una quadra a un quarto, breve.
const SNAP: Instrument = Instrument::new(Wave::Pulse(0.25), Envelope::pluck(90.0), 0.3);
/// L'errore: quadra piena, un po' più lunga.
const BUZZ: Instrument = Instrument::new(Wave::Pulse(0.5), Envelope::pluck(150.0), 0.32);
/// La voce della firma e delle melodie: quadra a un quarto, con vibrato che arriva dopo l'attacco.
const LEAD: Instrument = Instrument { vibrato: (0.15, 5.5, 180.0), echo: 0.3, ..Instrument::new(Wave::Pulse(0.25), Envelope::hold(3.0, 90.0), 0.3) };
/// Il basso: triangolo, rotondo.
const BASS: Instrument = Instrument::new(Wave::Triangle, Envelope::hold(2.0, 30.0), 0.55);
/// L'accompagnamento lungo: una quadra che si allarga piano, morbida.
const PAD: Instrument = Instrument { sweep: 0.25, echo: 0.2, ..Instrument::new(Wave::Pulse(0.3), Envelope::hold(60.0, 300.0), 0.13) };
/// L'arpeggio veloce degli strati alti.
const ARP: Instrument = Instrument { echo: 0.4, ..Instrument::new(Wave::Pulse(0.125), Envelope::pluck(70.0), 0.14) };
/// La cassa: un triangolo che cade di un'ottava.
const KICK: Instrument = Instrument { slide: -150.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(90.0), 0.9) };
/// Il rullante: rumore lungo.
const SNARE: Instrument = Instrument::new(Wave::Noise { metal: false }, Envelope::pluck(110.0), 0.3);
/// Il charleston: rumore metallico, cortissimo.
const HAT: Instrument = Instrument::new(Wave::Noise { metal: true }, Envelope::pluck(30.0), 0.14);
/// La batteria scarica: una nota che scende.
const SINK: Instrument = Instrument { slide: -8.0, ..Instrument::new(Wave::Pulse(0.25), Envelope::hold(5.0, 120.0), 0.3) };
/// Il tasto: un graffio di rumore metallico, cortissimo e basso di volume. Cento tasti di fila non stancano.
const TICK: Instrument = Instrument::new(Wave::Noise { metal: true }, Envelope::pluck(12.0), 0.16);
/// Il soffio che scende: il cestino.
const SWOOSH: Instrument = Instrument { slide: -40.0, ..Instrument::new(Wave::Noise { metal: false }, Envelope { attack: 8.0, decay: 220.0, sustain: 0.0, release: 10.0 }, 0.24) };
/// Il soffio che sale: qualcosa che parte.
const RISE: Instrument = Instrument { slide: 48.0, ..Instrument::new(Wave::Noise { metal: false }, Envelope { attack: 30.0, decay: 160.0, sustain: 0.0, release: 10.0 }, 0.18) };
/// Lo scatto: due colpi secchi di rumore, la tendina che si apre e si chiude.
const CLICK: Instrument = Instrument::new(Wave::Noise { metal: false }, Envelope::pluck(22.0), 0.42);
/// Il segnale pieno di registra e ferma.
const BEEP: Instrument = Instrument { echo: 0.2, ..Instrument::new(Wave::Pulse(0.5), Envelope::pluck(140.0), 0.22) };
/// La pagina: un fruscio morbido che scivola giù.
const SWISH: Instrument = Instrument { slide: -24.0, ..Instrument::new(Wave::Noise { metal: false }, Envelope { attack: 25.0, decay: 110.0, sustain: 0.0, release: 10.0 }, 0.1) };

const fn sfx(instrument: Instrument, notes: &'static str, step_ms: f32) -> Sfx {
    Sfx { instrument, notes, step_ms, volume: 1.0, pan: 0.0, under: None }
}

/// Un tocco su un tasto o un'icona.
pub const TAP: Sfx = sfx(BLIP, "C7", 20.0);
/// Si apre un'app: quinta e ottava, in su.
pub const OPEN: Sfx = sfx(SNAP, "E6 B6 E7", 30.0);
/// Si chiude: le stesse, in giù.
pub const CLOSE: Sfx = sfx(SNAP, "E7 B6 E6", 30.0);
/// Una notifica: le prime due note della firma, con un basso sotto.
pub const NOTIFY: Sfx = Sfx { under: Some((BASS, "E3 . . -")), ..sfx(CHIME, "E6 B6 . .", 90.0) };
/// Qualcosa non va: due note basse, la seconda più giù.
pub const ERROR: Sfx = sfx(BUZZ, "A3 . E3 . .", 70.0);
/// Wi-Fi o Bluetooth collegati.
pub const CONNECT: Sfx = Sfx { under: Some((BASS, "E3 . . -")), ..sfx(CHIME, "E5 B5 E6 . .", 70.0) };
/// Scollegati.
pub const DISCONNECT: Sfx = sfx(CHIME, "E6 B5 E5 . .", 70.0);
/// La batteria è quasi scarica.
pub const BATTERY: Sfx = sfx(SINK, "E5 . . . . -", 80.0);
/// Parte la trasmissione: la firma, veloce.
pub const CAST: Sfx = Sfx { under: Some((BASS, "E3 . . . . . -")), ..sfx(CHIME, "E5 B5 A5 E6 . . .", 60.0) };
/// L'accensione: la firma intera, sopra un accordo che si apre.
pub const BOOT: Sfx = Sfx { under: Some((PAD, "E4 . . . . . . . -")), ..sfx(LEAD, "E5 B5 A5 E6 . . . . -", 150.0) };

/// Un tasto della tastiera.
pub const KEY: Sfx = sfx(TICK, "G7", 15.0);
/// Un interruttore, acceso o spento.
pub const TOGGLE: Sfx = sfx(BLIP, "E6 B6", 25.0);
/// Qualcosa va nel cestino.
pub const TRASH: Sfx = sfx(SWOOSH, "C8", 60.0);
/// Qualcosa è partito: una lettera, un file. Il soffio sale e arriva su due campanelle.
pub const SEND: Sfx = Sfx { under: Some((CHIME, ". . . E6 B6 . .")), ..sfx(RISE, "C6 . . -", 45.0) };
/// Fatto, salvato: una quarta che sale, piano.
pub const SAVED: Sfx = Sfx { volume: 0.7, ..sfx(CHIME, "B5 E6 . .", 70.0) };
/// Lo scatto della foto.
pub const SHUTTER: Sfx = Sfx { under: Some((CLICK, ". . . C8")), ..sfx(CLICK, "A7 . . .", 20.0) };
/// Comincia a registrare.
pub const RECORD: Sfx = sfx(BEEP, "B5 E6", 70.0);
/// Smette di registrare.
pub const STOP: Sfx = sfx(BEEP, "E6 B5", 70.0);
/// Una pagina che gira, un foglio che scorre via.
pub const PAGE: Sfx = sfx(SWISH, "E8", 60.0);

/// I suoni del sistema, col loro numero: le app li chiamano così (`rusty_abi::sound::SYSTEM`), senza portarseli dietro. I
/// numeri non cambiano: uno nuovo va in fondo, anche in [`ALL`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Cue {
    Tap,
    Open,
    Close,
    Notify,
    Error,
    Connect,
    Disconnect,
    Battery,
    Cast,
    Boot,
    Key,
    Toggle,
    Trash,
    Send,
    Saved,
    Shutter,
    Record,
    Stop,
    Page,
}

impl Cue {
    pub fn sfx(self) -> &'static Sfx {
        ALL[self as usize].1
    }
}

/// Tutti gli effetti, col loro nome, nell'ordine di [`Cue`]: per provarli e farli sentire.
pub const ALL: [(&str, &Sfx); 19] = [
    ("tocco", &TAP),
    ("apertura", &OPEN),
    ("chiusura", &CLOSE),
    ("notifica", &NOTIFY),
    ("errore", &ERROR),
    ("rete-collegata", &CONNECT),
    ("rete-persa", &DISCONNECT),
    ("batteria", &BATTERY),
    ("trasmissione", &CAST),
    ("accensione", &BOOT),
    ("tasto", &KEY),
    ("interruttore", &TOGGLE),
    ("cestino", &TRASH),
    ("inviato", &SEND),
    ("salvato", &SAVED),
    ("scatto", &SHUTTER),
    ("registra", &RECORD),
    ("ferma", &STOP),
    ("pagina", &PAGE),
];
const _: () = assert!(Cue::Page as usize + 1 == ALL.len());

const fn track(instrument: Instrument, notes: &'static str, volume: f32, pan: f32, layer: u8) -> Track {
    Track { instrument, notes, volume, pan, layer, transpose: 0 }
}

/// Il primo tema, in Mi minore, quattro battute in giro (Mi–Do–Sol–Re). Calma: basso e accordo. Piena: la melodia e la
/// cassa. Intensa: arpeggio, rullante e charleston.
pub const THEME: Song = Song {
    bpm: 112.0,
    rows: 16,
    tracks: &[
        track(
            BASS,
            "E2 . . - E2 . E3 - E2 . . - B1 . D2 -
             C2 . . - C2 . C3 - C2 . . - G1 . B1 -
             G1 . . - G1 . G2 - G1 . . - D2 . F#2 -
             D2 . . - D2 . D3 - D2 . . - A1 . C#2 -",
            1.0,
            0.0,
            0,
        ),
        track(
            PAD,
            "G3 . . . . . . . . . . . . . . -
             G3 . . . . . . . . . . . . . . -
             B3 . . . . . . . . . . . . . . -
             A3 . . . . . . . . . . . . . . -",
            1.0,
            -0.4,
            0,
        ),
        track(
            PAD,
            "B3 . . . . . . . . . . . . . . -
             E4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . -
             F#4 . . . . . . . . . . . . . . -",
            1.0,
            0.4,
            0,
        ),
        track(
            LEAD,
            "B4 . . . E5 . . . G5 . F#5 . E5 . D5 -
             E5 . . . . . G5 . C5 . . . . . - .
             B4 . D5 . G5 . . . F#5 . G5 . A5 . . -
             F#5 . . . A5 . . . D5 . . . E5 . . -",
            1.0,
            0.1,
            1,
        ),
        track(KICK, "C3 - . . - . . . C3 - . C3 - . . .", 1.0, 0.0, 1),
        track(
            ARP,
            "E4 G4 B4 E5 E4 G4 B4 E5 E4 G4 B4 E5 E4 G4 B4 E5
             C4 E4 G4 C5 C4 E4 G4 C5 C4 E4 G4 C5 C4 E4 G4 C5
             G4 B4 D5 G5 G4 B4 D5 G5 G4 B4 D5 G5 G4 B4 D5 G5
             D4 F#4 A4 D5 D4 F#4 A4 D5 D4 F#4 A4 D5 D4 F#4 A4 D5",
            1.0,
            -0.3,
            2,
        ),
        track(SNARE, "- . . . F#6 - . . - . . . F#6 - . F#6", 1.0, 0.15, 2),
        track(HAT, "D8 - D8 - D8 - D8 - D8 - D8 - D8 - D8 -", 1.0, 0.35, 2),
    ],
    echo: 0.3,
};
