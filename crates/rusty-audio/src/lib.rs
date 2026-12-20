//! Il suono del sistema: un sintetizzatore chiptune nostro, un mixer, i brani e gli effetti (tappa E, piano T5).
//!
//! Tutto si calcola qui, a 48 kHz stereo, a blocchi da [`BLOCK`] coppie (5 ms): lo stesso blocco va alla cassa e alla
//! trasmissione. Le prime [`MUSIC`] voci sono delle tracce del brano, le altre degli effetti, così un tocco non toglie mai
//! una nota alla musica. Niente memoria dinamica: il testo dei brani si legge mentre suona.

#![no_std]

#[cfg(test)]
extern crate alloc;

pub mod bank;
pub mod seq;
pub mod sounds;
pub mod synth;
pub mod wav;

use core::ops::Range;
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
/// L'eco più lunga, in campioni per lato: mezzo secondo, una croma col punto a 90 battiti al minuto.
pub const ECHO: usize = RATE as usize / 2;
/// L'eco senza brano: 150 ms, che torna piano.
const ECHO_ALONE: (usize, f32) = (RATE as usize * 3 / 20, 0.25);
/// Quanto dell'eco si sente, rispetto a quanto ci entra.
const WET: f32 = 0.6;

/// Come suona un effetto questa volta: più piano o più forte, spostato a destra o a sinistra, più alto o più basso. Un
/// gioco così dà a ogni passo e a ogni moneta la sua nota e il suo posto, invece di ripetere sempre lo stesso suono.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play {
    /// Da 0 a 2, moltiplica quello dell'effetto.
    pub volume: f32,
    /// Da -1 a 1, si somma a quello dell'effetto.
    pub pan: f32,
    /// Semitoni.
    pub transpose: f32,
}

impl Play {
    pub const NORMAL: Self = Self { volume: 1.0, pan: 0.0, transpose: 0.0 };
}

struct Playing {
    song: &'static Song,
    cursors: [Cursor; MUSIC],
    row: u32,
    /// Campioni al prossimo passo.
    until: f32,
    /// Una volta sola, una sigla: finisce con la traccia più lunga.
    once: bool,
    ended: [bool; MUSIC],
}

#[derive(Clone, Copy)]
struct Effect {
    sfx: &'static Sfx,
    play: Play,
    cursors: [Cursor; 2],
    until: f32,
    done: bool,
}

/// L'eco: una linea di ritardo stereo a 16 bit, che rimbalza da un lato all'altro e a ogni giro perde gli acuti, come i
/// nastri. Vive fuori da `Audio`, in memoria data da chi la usa: mezzo secondo stereo sono 94 KB.
struct Echo {
    line: &'static mut [[i16; 2]],
    at: usize,
    len: usize,
    back: f32,
    soft: [f32; 2],
    /// Campioni scritti a zero di fila: quando arrivano a `len`, l'eco è finita.
    silent: usize,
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
    /// Quello che va nell'eco.
    wet: [f32; 2 * BLOCK],
    echo: Option<Echo>,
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
            wet: [0.0; 2 * BLOCK],
            echo: None,
        }
    }

    /// Dà all'eco la sua memoria, al più [`ECHO`] coppie di campioni. Senza, l'eco non c'è.
    pub fn give_echo(&mut self, line: &'static mut [[i16; 2]]) {
        line.fill([0; 2]);
        let len = ECHO_ALONE.0.min(line.len());
        self.echo = (!line.is_empty()).then_some(Echo { line, at: 0, len, back: ECHO_ALONE.1, soft: [0.0; 2], silent: usize::MAX });
    }

    fn echo_for(&mut self, song: Option<&Song>) {
        if let Some(e) = &mut self.echo {
            let (len, back) = song.map_or(ECHO_ALONE, |s| (s.echo_samples(), s.echo));
            e.len = len.clamp(1, e.line.len());
            e.back = back.clamp(0.0, 0.8);
            e.at %= e.len;
        }
    }

    /// Fa partire un brano da capo, al posto di quello che suonava.
    pub fn play(&mut self, song: &'static Song) {
        self.start(song, false);
    }

    /// Suona un brano una volta sola, al posto di quello che suonava: una sigla. Poi silenzio, finché non si chiede
    /// altro.
    pub fn jingle(&mut self, song: &'static Song) {
        self.start(song, true);
    }

    fn start(&mut self, song: &'static Song, once: bool) {
        for v in &mut self.voices[..MUSIC] {
            v.release();
        }
        self.intensity = self.wanted;
        self.playing = Some(Playing { song, cursors: [Cursor::default(); MUSIC], row: 0, until: 0.0, once, ended: [false; MUSIC] });
        self.echo_for(Some(song));
    }

    /// Ferma il brano: le note si spengono col loro rilascio.
    pub fn stop(&mut self) {
        self.playing = None;
        for v in &mut self.voices[..MUSIC] {
            v.release();
        }
    }

    /// Il brano che suona, se c'è.
    pub fn song(&self) -> Option<&'static Song> {
        self.playing.as_ref().map(|p| p.song)
    }

    /// Lascia andare tutto ciò che viene dalla memoria in `span` (brano ed effetti), col suo rilascio: un'app che si
    /// chiude.
    pub fn quiet(&mut self, span: &Range<usize>) {
        let inside = |p: *const u8| span.contains(&(p as usize));
        if self.playing.as_ref().is_some_and(|p| inside((p.song as *const Song).cast())) {
            self.stop();
        }
        for (slot, e) in self.effects.iter_mut().enumerate() {
            if let Some(effect) = e
                && inside((effect.sfx as *const Sfx).cast())
            {
                effect.done = true;
                self.voices[MUSIC + 2 * slot].release();
                self.voices[MUSIC + 2 * slot + 1].release();
            }
        }
    }

    /// Dimentica subito tutto ciò che viene dalla memoria in `span`, anche le note che stanno finendo: dopo, quella
    /// memoria si può riscrivere. Per non sentire uno scatto, prima [`Audio::quiet`] e poi un po' di tempo.
    pub fn forget(&mut self, span: &Range<usize>) {
        self.quiet(span);
        let inside = |p: *const u8| span.contains(&(p as usize));
        for e in &mut self.effects {
            if e.as_ref().is_some_and(|e| inside((e.sfx as *const Sfx).cast())) {
                *e = None;
            }
        }
        for v in &mut self.voices {
            if v.inside(span) {
                v.cut();
            }
        }
    }

    /// Da 0 (calma) a 2 (intensa). Cambia all'inizio della prossima battuta, così non si sente la cucitura.
    pub fn intensity(&mut self, level: u8) {
        self.wanted = level.min(2);
    }

    /// Suona un effetto. Se ne suonano già [`EFFECTS`], prende il posto del più vecchio.
    pub fn effect(&mut self, sfx: &'static Sfx) {
        self.effect_with(sfx, Play::NORMAL);
    }

    /// Suona un effetto come dice `play`.
    pub fn effect_with(&mut self, sfx: &'static Sfx, play: Play) {
        let slot = self.effects.iter().position(|e| e.is_none()).unwrap_or_else(|| {
            (0..EFFECTS).min_by_key(|&i| self.voices[MUSIC + 2 * i].started).unwrap_or(0)
        });
        let play = Play { volume: play.volume.clamp(0.0, 2.0), pan: play.pan.clamp(-1.0, 1.0), transpose: play.transpose.clamp(-48.0, 48.0) };
        self.effects[slot] = Some(Effect { sfx, play, cursors: [Cursor::default(); 2], until: 0.0, done: false });
    }

    /// Suona qualcosa, o sta per? Un effetto appena chiesto conta: le sue voci partono al primo blocco. Anche l'eco che
    /// deve ancora tornare conta.
    pub fn busy(&self) -> bool {
        self.playing.is_some()
            || self.effects.iter().any(Option::is_some)
            || self.voices.iter().any(Voice::busy)
            || self.echo.as_ref().is_some_and(|e| e.silent < e.len)
    }

    fn row(&mut self) {
        let Some(p) = &mut self.playing else { return };
        if p.row % p.song.rows == 0 {
            self.intensity = self.wanted;
        }
        for (i, track) in p.song.tracks.iter().enumerate().take(MUSIC) {
            let step = p.cursors[i].next(track.notes, !p.once);
            let voice = &mut self.voices[i];
            if step.is_none() {
                p.ended[i] = true;
                voice.release();
                continue;
            }
            if track.layer > self.intensity {
                voice.release();
                continue;
            }
            let note = match step {
                Some(Step::Note(n, v)) => Some((n + track.transpose as f32, v)),
                Some(Step::Again) => p.cursors[i].last.map(|n| (n, 1.0)),
                Some(Step::Off) => {
                    voice.release();
                    None
                }
                _ => None,
            };
            if let Some((n, v)) = note {
                p.cursors[i].last = Some(n);
                self.clock += 1;
                voice.start(&track.instrument, n, track.volume * v, track.pan, self.clock);
            }
        }
        p.row += 1;
        p.until += p.song.samples_per_row();
        let tracks = p.song.tracks.len().min(MUSIC);
        if p.once && p.ended[..tracks].iter().all(|e| *e) {
            self.playing = None;
            self.echo_for(None);
        }
    }

    fn effects(&mut self) {
        for (slot, e) in self.effects.iter_mut().enumerate() {
            let Some(effect) = e else { continue };
            while effect.until <= 0.0 && !effect.done {
                let sfx = effect.sfx;
                let layers = [Some((sfx.instrument, sfx.notes)), sfx.under];
                let mut more = false;
                let Play { volume, pan, transpose } = effect.play;
                let (volume, pan) = (sfx.volume * volume, (sfx.pan + pan).clamp(-1.0, 1.0));
                for (k, layer) in layers.iter().enumerate() {
                    let Some((instrument, notes)) = layer else { continue };
                    let voice = &mut self.voices[MUSIC + 2 * slot + k];
                    match effect.cursors[k].next(notes, false) {
                        Some(Step::Note(n, v)) => {
                            effect.cursors[k].last = Some(n);
                            self.clock += 1;
                            voice.start(instrument, n + transpose, volume * v, pan, self.clock);
                            more = true;
                        }
                        Some(Step::Again) => {
                            if let Some(n) = effect.cursors[k].last {
                                self.clock += 1;
                                voice.start(instrument, n + transpose, volume, pan, self.clock);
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
            let wet = &mut self.wet[..2 * n];
            mix.fill(0.0);
            wet.fill(0.0);
            for v in &mut self.voices {
                v.add(mix, wet);
            }
            if let Some(e) = &mut self.echo {
                e.run(mix, wet);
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

impl Echo {
    /// Aggiunge a `mix` quello che torna, e mette nella linea `wet` più il ritorno, girato di lato e un po' più scuro.
    #[cfg_attr(feature = "ram", unsafe(link_section = ".rwtext.audio.echo"))]
    #[inline(never)]
    fn run(&mut self, mix: &mut [f32], wet: &[f32]) {
        let (back, len) = (self.back, self.len);
        for (pair, send) in mix.as_chunks_mut::<2>().0.iter_mut().zip(wet.as_chunks::<2>().0) {
            let d = self.line[self.at];
            let (l, r) = (d[0] as f32 / 32_768.0, d[1] as f32 / 32_768.0);
            pair[0] += l * WET;
            pair[1] += r * WET;
            // Passa-basso a un polo, circa 5 kHz: ogni giro un po' più scuro. I lati si scambiano: l'eco rimbalza.
            self.soft[0] += (r - self.soft[0]) * 0.5;
            self.soft[1] += (l - self.soft[1]) * 0.5;
            let write = [send[0] + self.soft[0] * back, send[1] + self.soft[1] * back];
            let write = write.map(|x| (x.clamp(-1.0, 1.0) * 32_767.0) as i16);
            self.silent = if write == [0; 2] { self.silent.saturating_add(1) } else { 0 };
            self.line[self.at] = write;
            self.at += 1;
            if self.at >= len {
                self.at = 0;
            }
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

    #[test]
    fn la_sigla_suona_una_volta() {
        let mut a = Audio::new();
        a.jingle(&sounds::THEME);
        assert!(a.song().is_some());
        // Il tema è di quattro battute: a 112 battiti 8,6 secondi.
        let mut out = alloc::vec![0i16; 2 * RATE as usize];
        for _ in 0..10 {
            a.render(&mut out);
        }
        assert!(a.song().is_none());
        for _ in 0..2 {
            a.render(&mut out);
        }
        assert!(!a.busy());
    }

    /// Un tocco con l'eco: finito il tocco torna, più piano, dopo 150 ms; e poi tutto tace, anche l'eco.
    #[test]
    fn l_eco_torna_e_finisce() {
        static SHORT: Sfx = Sfx { instrument: synth::Instrument { echo: 1.0, ..synth::Instrument::new(synth::Wave::Triangle, synth::Envelope::pluck(20.0), 1.0) }, notes: "A5", step_ms: 10.0, volume: 1.0, pan: 0.0, under: None };
        let mut a = Audio::new();
        a.give_echo(alloc::vec![[0i16; 2]; ECHO].leak());
        a.effect(&SHORT);
        let mut out = alloc::vec![0i16; 2 * RATE as usize / 5];
        a.render(&mut out);
        let at = |ms: usize| peak(&out[2 * RATE as usize * ms / 1000..2 * RATE as usize * (ms + 20) / 1000]);
        let (first, gap, back) = (at(0), at(80), at(150));
        assert!(first > 5000 && gap < 50 && back > first / 4 && back < first, "{first} {gap} {back}");
        assert!(a.busy(), "l'eco deve ancora tornare");
        for _ in 0..40 {
            a.render(&mut out);
        }
        assert!(!a.busy() && peak(&out) == 0);
    }

    #[test]
    fn un_effetto_a_destra_e_piu_alto() {
        let mut a = Audio::new();
        a.effect_with(&sounds::TAP, Play { volume: 1.0, pan: 1.0, transpose: 12.0 });
        let mut out = [0i16; 2 * BLOCK];
        a.render(&mut out);
        let (left, right) = (peak(&out.iter().step_by(2).copied().collect::<alloc::vec::Vec<_>>()), peak(&out.iter().skip(1).step_by(2).copied().collect::<alloc::vec::Vec<_>>()));
        assert!(left < 50 && right > 1000, "{left} {right}");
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
