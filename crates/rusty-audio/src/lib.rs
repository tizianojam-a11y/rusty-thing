//! Il suono del sistema: un sintetizzatore chiptune nostro, un mixer, i brani e gli effetti (tappa E, piano T5).
//!
//! Tutto si calcola qui, a 48 kHz stereo, a blocchi da [`BLOCK`] coppie (5 ms): lo stesso blocco va alla cassa e alla
//! trasmissione. Le prime [`MUSIC`] voci sono delle tracce del brano, le altre degli effetti, così un tocco non toglie mai
//! una nota alla musica. Niente memoria dinamica: il testo dei brani si legge mentre suona.

#![no_std]

#[cfg(test)]
extern crate alloc;

pub mod seq;
pub mod sounds;
pub mod synth;

use seq::{Cursor, Sfx, Song, Step};
use synth::Voice;

/// Campioni al secondo, per lato.
pub const RATE: u32 = 48_000;
/// Coppie di campioni per blocco: 5 ms, un pacchetto della trasmissione (`rusty_cast::audio::BLOCK`).
pub const BLOCK: usize = 240;
/// Voci per il brano: una per traccia.
pub const MUSIC: usize = 8;
/// Effetti che suonano insieme; ognuno ha due voci (la nota e lo strato sotto).
pub const EFFECTS: usize = 3;
const VOICES: usize = MUSIC + 2 * EFFECTS;

struct Playing {
    song: &'static Song,
    cursors: [Cursor; MUSIC],
    row: u32,
    /// Campioni al prossimo passo.
    until: f32,
}

#[derive(Clone, Copy)]
struct Effect {
    sfx: &'static Sfx,
    cursors: [Cursor; 2],
    until: f32,
    done: bool,
}

/// Il mixer e chi suona.
pub struct Audio {
    voices: [Voice; VOICES],
    playing: Option<Playing>,
    intensity: u8,
    wanted: u8,
    effects: [Option<Effect>; EFFECTS],
    clock: u32,
    /// Da 0 a 1.
    pub volume: f32,
    /// Il filtro che toglie la corrente continua, per lato: ingresso e uscita di prima.
    dc: [(f32, f32); 2],
    mix: [f32; 2 * BLOCK],
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}

impl Audio {
    pub const fn new() -> Self {
        Self {
            voices: [Voice::silent(); VOICES],
            playing: None,
            intensity: 0,
            wanted: 0,
            effects: [None; EFFECTS],
            clock: 0,
            volume: 0.6,
            dc: [(0.0, 0.0); 2],
            mix: [0.0; 2 * BLOCK],
        }
    }

    /// Fa partire un brano da capo, al posto di quello che suonava.
    pub fn play(&mut self, song: &'static Song) {
        for v in &mut self.voices[..MUSIC] {
            v.release();
        }
        self.intensity = self.wanted;
        self.playing = Some(Playing { song, cursors: [Cursor::default(); MUSIC], row: 0, until: 0.0 });
    }

    /// Ferma il brano: le note si spengono col loro rilascio.
    pub fn stop(&mut self) {
        self.playing = None;
        for v in &mut self.voices[..MUSIC] {
            v.release();
        }
    }

    /// Da 0 (calma) a 2 (intensa). Cambia all'inizio della prossima battuta, così non si sente la cucitura.
    pub fn intensity(&mut self, level: u8) {
        self.wanted = level.min(2);
    }

    /// Suona un effetto. Se ne suonano già [`EFFECTS`], prende il posto del più vecchio.
    pub fn effect(&mut self, sfx: &'static Sfx) {
        let slot = self.effects.iter().position(|e| e.is_none()).unwrap_or_else(|| {
            (0..EFFECTS).min_by_key(|&i| self.voices[MUSIC + 2 * i].started).unwrap_or(0)
        });
        self.effects[slot] = Some(Effect { sfx, cursors: [Cursor::default(); 2], until: 0.0, done: false });
    }

    /// Suona qualcosa, o sta per? Un effetto appena chiesto conta: le sue voci partono al primo blocco.
    pub fn busy(&self) -> bool {
        self.playing.is_some() || self.effects.iter().any(Option::is_some) || self.voices.iter().any(Voice::busy)
    }

    fn row(&mut self) {
        let Some(p) = &mut self.playing else { return };
        if p.row % p.song.rows == 0 {
            self.intensity = self.wanted;
        }
        for (i, track) in p.song.tracks.iter().enumerate().take(MUSIC) {
            let step = p.cursors[i].next(track.notes, true);
            let voice = &mut self.voices[i];
            if track.layer > self.intensity {
                voice.release();
                continue;
            }
            let note = match step {
                Some(Step::Note(n)) => Some(n + track.transpose as f32),
                Some(Step::Again) => p.cursors[i].last,
                Some(Step::Off) => {
                    voice.release();
                    None
                }
                _ => None,
            };
            if let Some(n) = note {
                p.cursors[i].last = Some(n);
                self.clock += 1;
                voice.start(&track.instrument, n, track.volume, track.pan, self.clock);
            }
        }
        p.row += 1;
        p.until += p.song.samples_per_row();
    }

    fn effects(&mut self) {
        for (slot, e) in self.effects.iter_mut().enumerate() {
            let Some(effect) = e else { continue };
            while effect.until <= 0.0 && !effect.done {
                let sfx = effect.sfx;
                let layers = [Some((sfx.instrument, sfx.notes)), sfx.under];
                let mut more = false;
                for (k, layer) in layers.iter().enumerate() {
                    let Some((instrument, notes)) = layer else { continue };
                    let voice = &mut self.voices[MUSIC + 2 * slot + k];
                    match effect.cursors[k].next(notes, false) {
                        Some(Step::Note(n)) => {
                            effect.cursors[k].last = Some(n);
                            self.clock += 1;
                            voice.start(instrument, n, sfx.volume, sfx.pan, self.clock);
                            more = true;
                        }
                        Some(Step::Again) => {
                            if let Some(n) = effect.cursors[k].last {
                                self.clock += 1;
                                voice.start(instrument, n, sfx.volume, sfx.pan, self.clock);
                            }
                            more = true;
                        }
                        Some(Step::Off) => {
                            voice.release();
                            more = true;
                        }
                        Some(Step::Hold) => more = true,
                        None => voice.release(),
                    }
                }
                effect.done = !more;
                effect.until += sfx.step_ms * RATE as f32 / 1000.0;
            }
            if effect.done && !self.voices[MUSIC + 2 * slot].busy() && !self.voices[MUSIC + 2 * slot + 1].busy() {
                *e = None;
            }
        }
    }

    /// Riempie `out`, stereo alternato (sinistra, destra), con i prossimi campioni.
    pub fn render(&mut self, out: &mut [i16]) {
        let mut out = out;
        while out.len() >= 2 {
            if self.playing.as_ref().is_some_and(|p| p.until <= 0.0) {
                self.row();
            }
            self.effects();
            // Fino al prossimo passo, del brano o di un effetto: lì qualcosa cambia.
            let mut n = (out.len() / 2).min(BLOCK);
            if let Some(p) = &self.playing {
                n = n.min(libm::ceilf(p.until).max(1.0) as usize);
            }
            for e in self.effects.iter().flatten().filter(|e| !e.done) {
                n = n.min(libm::ceilf(e.until).max(1.0) as usize);
            }
            let mix = &mut self.mix[..2 * n];
            mix.fill(0.0);
            for v in &mut self.voices {
                v.add(mix);
            }
            let (here, rest) = out.split_at_mut(2 * n);
            for (pair, o) in mix.as_chunks::<2>().0.iter().zip(here.as_chunks_mut::<2>().0) {
                for side in 0..2 {
                    // Passa-alto a 10 Hz: la corrente continua scalda la cassa e toglie spazio al resto.
                    let (x1, y1) = self.dc[side];
                    let x = pair[side] * self.volume;
                    let y = x - x1 + 0.9987 * y1;
                    self.dc[side] = (x, y);
                    o[side] = (soft(y) * 32_767.0) as i16;
                }
            }
            if let Some(p) = &mut self.playing {
                p.until -= n as f32;
            }
            for e in self.effects.iter_mut().flatten() {
                e.until -= n as f32;
            }
            out = rest;
        }
    }
}

/// Saturazione morbida: dritta per i suoni normali, curva verso ±1 quando la somma esagera, mai un taglio netto.
fn soft(x: f32) -> f32 {
    let x = x.clamp(-1.5, 1.5);
    x - x * x * x * (4.0 / 27.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(samples: &[i16]) -> i32 {
        samples.iter().map(|s| (*s as i32).abs()).max().unwrap_or(0)
    }

    #[test]
    fn un_effetto_chiesto_e_gia_suono() {
        let mut a = Audio::new();
        assert!(!a.busy());
        a.effect(&sounds::TAP);
        assert!(a.busy(), "chi dorme nel silenzio deve svegliarsi prima del primo blocco");
        let mut block = [0i16; 2 * BLOCK];
        for _ in 0..200 {
            a.render(&mut block);
        }
        assert!(!a.busy(), "finito l'effetto si torna al silenzio");
    }

    #[test]
    fn la_saturazione_non_supera_mai_uno() {
        for i in -300..=300 {
            let y = soft(i as f32 / 100.0);
            assert!(y.abs() <= 1.0 + 1e-6);
        }
        assert!((soft(0.1) - 0.1).abs() < 0.001);
    }

    #[test]
    fn un_effetto_suona_e_finisce() {
        let mut a = Audio::new();
        a.effect(&sounds::TAP);
        let mut out = [0i16; 2 * BLOCK];
        a.render(&mut out);
        assert!(peak(&out) > 1000);
        for _ in 0..200 {
            a.render(&mut out);
        }
        assert!(!a.busy());
        assert!(peak(&out) < 50);
    }

    #[test]
    fn il_brano_gira_e_cambia_intensita_a_fine_battuta() {
        let mut a = Audio::new();
        a.play(&sounds::THEME);
        let mut out = alloc::vec![0i16; 2 * RATE as usize];
        a.render(&mut out);
        let calm = peak(&out);
        assert!(calm > 1000);
        a.intensity(2);
        assert_eq!(a.intensity, 0, "aspetta la battuta");
        a.render(&mut out);
        a.render(&mut out);
        assert_eq!(a.intensity, 2);
        assert!(a.busy());
    }

    /// Tanti effetti insieme: il più vecchio cede il posto, niente si rompe e niente esce dai limiti.
    #[test]
    fn troppi_effetti() {
        let mut a = Audio::new();
        a.play(&sounds::THEME);
        a.intensity(2);
        let mut out = [0i16; 2 * BLOCK];
        for (i, s) in sounds::ALL.iter().cycle().take(40).enumerate() {
            a.effect(s.1);
            if i % 3 == 0 {
                a.render(&mut out);
            }
        }
        for _ in 0..100 {
            a.render(&mut out);
        }
    }
}
