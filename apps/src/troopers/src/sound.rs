//! Il suono di Rusty-troopers: una marcia nostra in Do minore e gli effetti della battaglia.
//!
//! La marcia dura 32 battute in Do minore a 120 battiti (A, un trio in Fa minore, A, una salita), col rullante da parata
//! sempre sotto. Calma sul titolo, piena mentre si
//! difende il cannone, intensa quando a terra ci sono tre uomini o più: ancora uno e salgono. Ogni ondata nuova ha la sua
//! chiamata di tromba. Il colpo esce dalla parte dove punta la canna.

use crate::game::{Event, Fall, Game, sin};
use rusty_sdk::sound::{self, Envelope, Instrument, Play, Sfx, Song, Track, Wave};

/// La tromba: dente di sega, con un attacco morbido e il vibrato.
const BRASS: Instrument = Instrument { vibrato: (0.1, 5.0, 200.0), echo: 0.2, ..Instrument::new(Wave::Saw, Envelope { attack: 12.0, decay: 200.0, sustain: 0.6, release: 80.0 }, 0.16) };
const BASS: Instrument = Instrument::new(Wave::Pulse(0.5), Envelope { attack: 1.0, decay: 140.0, sustain: 0.3, release: 30.0 }, 0.28);
const PAD: Instrument = Instrument { sweep: 0.2, echo: 0.25, ..Instrument::new(Wave::Pulse(0.35), Envelope::hold(60.0, 260.0), 0.08) };
/// Il timpano: un triangolo basso che cade appena.
const TIMPANI: Instrument = Instrument { slide: -12.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(320.0), 0.6) };
const SNARE: Instrument = Instrument::new(Wave::Noise { metal: false }, Envelope::pluck(70.0), 0.16);
const KICK: Instrument = Instrument { slide: -150.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(90.0), 0.8) };
const HAT: Instrument = Instrument::new(Wave::Noise { metal: true }, Envelope::pluck(25.0), 0.08);
/// La seconda tromba, sotto la prima nello strato intenso: quadra a un quarto che attacca piena, come sui chip.
const SECOND: Instrument = Instrument { duty: &[4, 2], duty_ms: 30.0, vibrato: (0.08, 5.0, 220.0), echo: 0.2, ..Instrument::new(Wave::Pulse(0.25), Envelope { attack: 6.0, decay: 220.0, sustain: 0.5, release: 80.0 }, 0.13) };

/// Il colpo: una quadra sottile che precipita.
const PEW: Instrument = Instrument { slide: -90.0, ..Instrument::new(Wave::Pulse(0.125), Envelope::pluck(70.0), 0.22) };
const BOOM: Instrument = Instrument::new(Wave::Noise { metal: false }, Envelope::pluck(520.0), 0.5);
const RUMBLE: Instrument = Instrument { slide: -30.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(400.0), 0.6) };
/// Il grido di chi cade: una nota che scivola giù tremando.
const CRY: Instrument = Instrument { slide: -26.0, vibrato: (0.5, 9.0, 0.0), ..Instrument::new(Wave::Pulse(0.25), Envelope { attack: 5.0, decay: 500.0, sustain: 0.0, release: 20.0 }, 0.2) };
const THUD: Instrument = Instrument { slide: -50.0, ..Instrument::new(Wave::Triangle, Envelope::pluck(80.0), 0.5) };
const BUGLE: Instrument = Instrument { echo: 0.3, ..Instrument::new(Wave::Saw, Envelope { attack: 8.0, decay: 250.0, sustain: 0.5, release: 100.0 }, 0.2) };

const fn track(instrument: Instrument, notes: &'static str, volume: f32, pan: f32, layer: u8) -> Track {
    Track { instrument, notes, volume, pan, layer, transpose: 0 }
}

const fn sfx(instrument: Instrument, notes: &'static str, step_ms: f32) -> Sfx {
    Sfx { instrument, notes, step_ms, volume: 1.0, pan: 0.0, under: None }
}

/// La marcia, 32 battute in Do minore a 120 battiti: A (Cm A♭ B♭ G, due volte, la seconda più in alto), un trio in Fa
/// minore che passa per A♭ e Mi♭, A che chiama e risponde, e una salita (A♭ B♭ Mi♭ Cm) fino al Sol alto della tromba. Il
/// rullante da parata è sempre sotto, con gli accenti sui tempi, le note fantasma in mezzo e il giro ogni otto battute; nello
/// strato intenso il timpano, il charleston e una seconda tromba sotto la prima.
const MARCH: Song = Song {
    bpm: 120.0,
    rows: 16,
    echo: 0.2,
    tracks: &[
        track(
            BASS,
            "C2 . . C2 C2 . G1 . C2 . . C2 C2 . G1 . Ab1 . . Ab1 Ab1 . Eb2 . Ab1 . . Ab1 Ab1 . Eb2 .
             Bb1 . . Bb1 Bb1 . F2 . Bb1 . . Bb1 Bb1 . F2 . G1 . . G1 G1 . D2 . G1 . . G1 G1 . D2 .
             C2 . . C2 C2 . G1 . C2 . . C2 C2 . G1 . Ab1 . . Ab1 Ab1 . Eb2 . Ab1 . . Ab1 Ab1 . Eb2 .
             Bb1 . . Bb1 Bb1 . F2 . Bb1 . . Bb1 Bb1 . F2 . G1 . . G1 G1 . D2 . G1 . . G1 B1 . D2 .
             F1 . . F1 F1 . C2 . F1 . . F1 F1 . C2 . C2 . . C2 C2 . G1 . C2 . . C2 C2 . G1 .
             F1 . . F1 F1 . C2 . F1 . . F1 F1 . C2 . G1 . . G1 G1 . D2 . G1 . . G1 G1 . D2 .
             Ab1 . . Ab1 Ab1 . Eb2 . Ab1 . . Ab1 Ab1 . Eb2 . Eb2 . . Eb2 Eb2 . Bb1 . Eb2 . . Eb2 Eb2 . Bb1 .
             F1 . . F1 F1 . C2 . F1 . . F1 F1 . C2 . G1 . . G1 G1 . D2 . G1 . . G1 B1 . D2 .
             C2 . . C2 C2 . G1 . C2 . . C2 C2 . G1 . Ab1 . . Ab1 Ab1 . Eb2 . Ab1 . . Ab1 Ab1 . Eb2 .
             Bb1 . . Bb1 Bb1 . F2 . Bb1 . . Bb1 Bb1 . F2 . G1 . . G1 G1 . D2 . G1 . . G1 G1 . D2 .
             C2 . . C2 C2 . G1 . C2 . . C2 C2 . G1 . Ab1 . . Ab1 Ab1 . Eb2 . Ab1 . . Ab1 Ab1 . Eb2 .
             Bb1 . . Bb1 Bb1 . F2 . Bb1 . . Bb1 Bb1 . F2 . G1 . . G1 G1 . D2 . G1 . . G1 B1 . D2 .
             Ab1 . . Ab1 Ab1 . Eb2 . Ab1 . . Ab1 Ab1 . Eb2 . Bb1 . . Bb1 Bb1 . F2 . Bb1 . . Bb1 Bb1 . F2 .
             Eb2 . . Eb2 Eb2 . Bb1 . Eb2 . . Eb2 Eb2 . Bb1 . C2 . . C2 C2 . G1 . C2 . . C2 C2 . G1 .
             Ab1 . . Ab1 Ab1 . Eb2 . Ab1 . . Ab1 Ab1 . Eb2 . Bb1 . . Bb1 Bb1 . F2 . Bb1 . . Bb1 Bb1 . F2 .
             G1 . . G1 G1 . D2 . G1 . . G1 G1 . D2 . G1 . . G1 G1 . D2 . G1 . . G1 B1 . D2 .",
            1.0,
            0.0,
            0,
        ),
        track(
            SNARE,
            "F#6! . f#6 f#6 F#6 . f#6 . F#6! . f#6 f#6 F#6 . f#6 f#6 F#6! . f#6 f#6 F#6 . f#6 . F#6! . f#6 f#6 F#6 . f#6 f#6
             F#6! . f#6 f#6 F#6 . f#6 . F#6! . f#6 f#6 F#6 . f#6 f#6 F#6! . f#6 f#6 F#6 . f#6 . F#6! . f#6 f#6 F#6 . f#6 f#6
             F#6! . f#6 f#6 F#6 . f#6 . F#6! . f#6 f#6 F#6 . f#6 f#6 F#6! . f#6 f#6 F#6 . f#6 . F#6! . f#6 f#6 F#6 . f#6 f#6
             F#6! . f#6 f#6 F#6 . f#6 . F#6! . f#6 f#6 F#6 . f#6 f#6 F#6 f#6 F#6 f#6 F#6 f#6 F#6 f#6 F#6 F#6 F#6 F#6 F#6! . F#6! .",
            1.0,
            -0.15,
            0,
        ),
        track(
            PAD,
            "Eb4 . . . . . . . . . . . . . . - C4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             Eb4 . . . . . . . . . . . . . . - C4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - Eb4 . . . . . . . . . . . . . . -
             F4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - Eb4 . . . . . . . . . . . . . . -
             F4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             Eb4 . . . . . . . . . . . . . . - C4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             Eb4 . . . . . . . . . . . . . . - C4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             Eb4 . . . . . . . . . . . . . . - Eb4 . . . . . . . . . . . . . . -
             C4 . . . . . . . . . . . . . . - D4 . . . . . . . . . . . . . . -
             D4 . . . . . . . . . . . . . . - F4 . . . . . . . . . . . . . . -",
            1.0,
            0.35,
            0,
        ),
        track(
            BRASS,
            "G4 . . C5 . . Eb5 . G5 . . . F5 . Eb5 . Eb5 . . C5 . . Ab4 . C5 . . . Eb5 . . .
             F5 . . D5 . . Bb4 . D5 . . . F5 . Ab5 . G5 . . . . . D5 . B4 . . . G4 . . .
             C6 . . G5 . . Eb5 . G5 . . . C6 . D6 . Eb6 . . C6 . . Ab5 . C6 . . . Eb6 . . .
             D6 . . Bb5 . . F5 . Ab5 . . . G5 . F5 . G5 . . . F5 . Eb5 . D5 . . . B4 . . .
             F5 . . . . . Ab5 . C6 . . . . . Ab5 . G5 . . . . . Eb5 . C5 . . . . . . .
             F5 . . . Ab5 . C6 . F6 . . . Eb6 . C6 . D6 . . . . . . . B5 . . . G5 . . .
             C6 . . . . . Ab5 . Eb5 . . . Ab5 . C6 . Bb5 . . . . . G5 . Eb5 . . . G5 . Bb5 .
             Ab5 . . . G5 . F5 . Eb5 . . . D5 . C5 . B4 . . . D5 . . . G5 . . . F5 . . .
             C5 . . Eb5 . . G5 . C6 . . . . . G5 . Ab5 . . C6 . . Eb6 . C6 . . . Ab5 . . .
             Bb5 . . D6 . . F6 . D6 . . . Bb5 . F5 . G5 . . . . . . . D5 . . . B4 . . .
             Eb6 . . . D6 . C6 . G5 . . . C6 . Eb6 . C6 . . . Bb5 . Ab5 . Eb5 . . . Ab5 . C6 .
             D6 . . . C6 . Bb5 . F5 . . . Ab5 . G5 . G5 . . . . . . . - . . . . . . .
             Eb5 . . Eb5 Ab5 . . . C6 . . . Ab5 . . . F5 . . F5 Bb5 . . . D6 . . . Bb5 . . .
             G5 . . G5 Bb5 . . . Eb6 . . . D6 . C6 . C6 . . . . . . . G5 . . . . . . .
             Ab5 . . Ab5 C6 . . . Eb6 . . . C6 . Ab5 . Bb5 . . Bb5 D6 . . . F6 . . . D6 . Bb5 .
             B5 . . . . . D6 . . . G6 . . . . . F6 . . . . . D6 . . . B5 . . . G5 .",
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
            1.0,
            0.0,
            1,
        ),
        track(
            TIMPANI,
            "C2 . . . . . . . G2 . . . . . . . Ab1 . . . . . . . Eb2 . . . . . . .
             Bb1 . . . . . . . F2 . . . . . . . G2 . . . . . . . D3 . . . . . . .
             C2 . . . . . . . G2 . . . . . . . Ab1 . . . . . . . Eb2 . . . . . . .
             Bb1 . . . . . . . F2 . . . . . . . G2 . . . . . . . G2 . G2 . G2 . G2 .
             F2 . . . . . . . C3 . . . . . . . C2 . . . . . . . G2 . . . . . . .
             F2 . . . . . . . C3 . . . . . . . G2 . . . . . . . D3 . . . . . . .
             Ab1 . . . . . . . Eb2 . . . . . . . Eb2 . . . . . . . Bb2 . . . . . . .
             F2 . . . . . . . C3 . . . . . . . G2 . . . . . . . G2 . G2 . G2 . G2 .
             C2 . . . . . . . G2 . . . . . . . Ab1 . . . . . . . Eb2 . . . . . . .
             Bb1 . . . . . . . F2 . . . . . . . G2 . . . . . . . D3 . . . . . . .
             C2 . . . . . . . G2 . . . . . . . Ab1 . . . . . . . Eb2 . . . . . . .
             Bb1 . . . . . . . F2 . . . . . . . G2 . . . . . . . G2 . G2 . G2 . G2 .
             Ab1 . . . . . . . Eb2 . . . . . . . Bb1 . . . . . . . F2 . . . . . . .
             Eb2 . . . . . . . Bb2 . . . . . . . C2 . . . . . . . G2 . . . . . . .
             Ab1 . . . . . . . Eb2 . . . . . . . Bb1 . . . . . . . F2 . . . . . . .
             G2 . . . . . . . D3 . . . . . . . G2 . . . . . . . G2 . G2 . G2 . G2 .",
            1.0,
            -0.3,
            2,
        ),
        track(HAT, "D8 - d8 - D8 - d8 - D8 - d8 - D8 - d8 -", 1.0, 0.4, 2),
        track(
            SECOND,
            "Eb4 . . G4 . . C5 . Eb5 . . . C5 . C5 . C5 . . Ab4 . . Eb4 . Ab4 . . . C5 . . .
             D5 . . Bb4 . . F4 . Bb4 . . . D5 . F5 . D5 . . . . . B4 . G4 . . . D4 . . .
             G5 . . Eb5 . . C5 . Eb5 . . . G5 . G5 . C6 . . Ab5 . . Eb5 . Ab5 . . . C6 . . .
             Bb5 . . F5 . . D5 . F5 . . . D5 . D5 . D5 . . . D5 . B4 . B4 . . . G4 . . .
             C5 . . . . . F5 . Ab5 . . . . . F5 . Eb5 . . . . . C5 . G4 . . . . . . .
             C5 . . . F5 . Ab5 . C6 . . . C6 . Ab5 . B5 . . . . . . . G5 . . . D5 . . .
             Ab5 . . . . . Eb5 . C5 . . . Eb5 . Ab5 . G5 . . . . . Eb5 . Bb4 . . . Eb5 . G5 .
             F5 . . . C5 . C5 . C5 . . . Ab4 . Ab4 . G4 . . . B4 . . . D5 . . . D5 . . .
             G4 . . C5 . . Eb5 . G5 . . . . . Eb5 . Eb5 . . Ab5 . . C6 . Ab5 . . . Eb5 . . .
             F5 . . Bb5 . . D6 . Bb5 . . . F5 . D5 . D5 . . . . . . . B4 . . . G4 . . .
             C6 . . . G5 . G5 . Eb5 . . . G5 . C6 . Ab5 . . . Eb5 . Eb5 . C5 . . . Eb5 . Ab5 .
             Bb5 . . . F5 . F5 . D5 . . . F5 . D5 . D5 . . . . . . . - . . . . . . .
             C5 . . C5 Eb5 . . . Ab5 . . . Eb5 . . . D5 . . D5 F5 . . . Bb5 . . . F5 . . .
             Eb5 . . Eb5 G5 . . . Bb5 . . . Bb5 . G5 . G5 . . . . . . . Eb5 . . . . . . .
             Eb5 . . Eb5 Ab5 . . . C6 . . . Ab5 . Eb5 . F5 . . F5 Bb5 . . . D6 . . . Bb5 . F5 .
             G5 . . . . . B5 . . . D6 . . . . . D6 . . . . . B5 . . . G5 . . . D5 .",
            0.8,
            -0.45,
            2,
        ),
    ],
};

/// La fine: la tromba scende, il timpano chiude.
const LOST: Song = Song {
    bpm: 80.0,
    rows: 16,
    echo: 0.4,
    tracks: &[
        track(BUGLE, "G4 . . . Eb4 . . . D4 . . . B3 . . . C4 . . . . . . . . . . -", 0.9, 0.1, 0),
        track(TIMPANI, "C3 . . . . . . . Ab2 . . . G2 . . . C2 . . . . . . .", 1.0, 0.0, 0),
        track(PAD, "Eb4 . . . . . . . D4 . . . . . . . C4 . . . . . . . . . . -", 1.0, -0.3, 0),
    ],
};

const SHOT: Sfx = sfx(PEW, "C7", 20.0);
const BLAST: Sfx = Sfx { under: Some((RUMBLE, "C3 . . . . . . . . . -")), ..sfx(BOOM, "G4 . . . . . . . . . . . -", 40.0) };
const SCREAM: Sfx = sfx(CRY, "E5 . . . . . . -", 60.0);
const LANDED: Sfx = Sfx { volume: 0.7, ..sfx(THUD, "D3", 30.0) };
/// La chiamata dell'ondata: tre note di tromba e la cassa.
const WAVE: Sfx = Sfx { under: Some((TIMPANI, "C3 . . G2 . . C3 . . .")), ..sfx(BUGLE, "G4 . C5 . . E5 . . . G5 . . . . .", 70.0) };

const EFFECTS: [&Sfx; 5] = [&SHOT, &BLAST, &SCREAM, &LANDED, &WAVE];
const SONGS: [&Song; 2] = [&MARCH, &LOST];
const E_SHOT: usize = 0;
const E_BLAST: usize = 1;
const E_SCREAM: usize = 2;
const E_LANDED: usize = 3;
const E_WAVE: usize = 4;
const S_MARCH: usize = 0;
const S_LOST: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tune {
    March(u8),
    Lost,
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
            Tune::March(layers) => {
                sound::intensity(layers);
                if !matches!(was, Some(Tune::March(_))) {
                    sound::music(S_MARCH);
                }
            }
            Tune::Lost => sound::jingle(S_LOST),
        }
    }

    /// Intensa con tre uomini a terra o più.
    pub fn layers(game: &Game) -> u8 {
        if game.men.iter().filter(|m| m.fall == Fall::Landed).count() >= 3 { 2 } else { 1 }
    }
}

pub fn hear(game: &Game) {
    let aim = Play { pan: (sin(game.angle) * 0.7).clamp(-0.7, 0.7), ..Play::NORMAL };
    for e in &game.events {
        match e {
            Event::Shot => sound::effect_with(E_SHOT, aim),
            Event::Blast => sound::effect(E_BLAST),
            Event::Scream => sound::effect(E_SCREAM),
            Event::Landed => sound::effect(E_LANDED),
            Event::Wave => sound::effect(E_WAVE),
            Event::Over => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_banca_va() {
        sound::check("troopers", &EFFECTS, &SONGS, 1).unwrap();
    }
}
