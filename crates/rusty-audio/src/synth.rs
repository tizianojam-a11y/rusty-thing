//! Una voce del sintetizzatore: un'onda, un inviluppo e le modulazioni di uno strumento.
//!
//! La fase è un intero a 32 bit che gira da solo; tutto il resto è `f32`, che il P4 fa in hardware. Le onde con salti
//! (quadra, dente di sega) sono corrette con PolyBLEP: senza, le note alte si sporcano di armoniche che rimbalzano sotto i
//! 24 kHz e suonano stonate. Le modulazioni si aggiornano ogni [`CONTROL`] campioni, 1 ms: abbastanza per un vibrato.

use crate::RATE;
use libm::{exp2f, fabsf, floorf};

/// Campioni tra due aggiornamenti di vibrato, arpeggio, glissato e larghezza dell'onda quadra.
pub const CONTROL: usize = 48;

/// La forma d'onda.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wave {
    /// Onda quadra con la parte alta lunga `duty` (da 0 a 1): 0,5 è piena e calda, 0,125 sottile e nasale.
    Pulse(f32),
    Triangle,
    Saw,
    /// Rumore da un registro a scorrimento: `metal` lo accorcia a un ciclo breve, che suona metallico. La nota ne dà il
    /// passo.
    Noise { metal: bool },
    /// Una forma disegnata, 32 punti da -128 a 127, letti senza smussare: il carattere dei chip a tabella.
    Table(&'static [i8; 32]),
}

/// Inviluppo ADSR: tempi in millisecondi, `sustain` da 0 a 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Envelope {
    /// Un colpo: sale subito e si spegne in `ms`.
    pub const fn pluck(ms: f32) -> Self {
        Self { attack: 1.0, decay: ms, sustain: 0.0, release: 10.0 }
    }

    /// Un suono tenuto, finché la nota non si lascia.
    pub const fn hold(attack: f32, release: f32) -> Self {
        Self { attack, decay: 0.0, sustain: 1.0, release }
    }
}

/// Come suona una nota: tutto ciò che non cambia da una nota all'altra.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instrument {
    pub wave: Wave,
    pub envelope: Envelope,
    /// Da 0 a 1.
    pub volume: f32,
    /// Vibrato: profondità in semitoni, velocità in Hz, e dopo quanti ms comincia.
    pub vibrato: (f32, f32, f32),
    /// Arpeggio: semitoni da aggiungere alla nota, uno ogni `arp_ms`, in giro. Vuoto: niente.
    pub arp: &'static [i8],
    pub arp_ms: f32,
    /// Glissato, in semitoni al secondo: positivo sale.
    pub slide: f32,
    /// Quanto cambia la larghezza della quadra al secondo; si ferma tra 0,05 e 0,95.
    pub sweep: f32,
    /// La larghezza della quadra passo per passo, in ottavi (1 sottile, 4 piena), uno ogni `duty_ms`; poi resta l'ultimo.
    /// È il timbro che cambia nei primi istanti della nota, come facevano i musicisti delle console: `[4, 2]` attacca
    /// pieno e poi si fa nasale. Vuoto: la larghezza dell'onda e `sweep`.
    pub duty: &'static [u8],
    pub duty_ms: f32,
    /// Quanto di questo strumento va nell'eco, da 0 a 1.
    pub echo: f32,
}

impl Instrument {
    pub const fn new(wave: Wave, envelope: Envelope, volume: f32) -> Self {
        Self { wave, envelope, volume, vibrato: (0.0, 0.0, 0.0), arp: &[], arp_ms: 0.0, slide: 0.0, sweep: 0.0, duty: &[], duty_ms: 0.0, echo: 0.0 }
    }

    /// Lo strumento usa memoria in `span` (onda disegnata o arpeggio)? Serve a chi cambia quella memoria.
    pub fn inside(&self, span: &core::ops::Range<usize>) -> bool {
        let table = match self.wave {
            Wave::Table(t) => span.contains(&(t.as_ptr() as usize)),
            _ => false,
        };
        table || (!self.arp.is_empty() && span.contains(&(self.arp.as_ptr() as usize))) || (!self.duty.is_empty() && span.contains(&(self.duty.as_ptr() as usize)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Attack,
    Decay,
    Sustain,
    Release,
    Off,
}

/// Una voce che suona uno strumento.
#[derive(Clone, Copy, Debug)]
pub struct Voice {
    instrument: Instrument,
    /// La nota, in semitoni MIDI (69 = La a 440 Hz).
    note: f32,
    phase: u32,
    step: u32,
    level: f32,
    stage: Stage,
    /// Millisecondi dall'inizio della nota.
    age: f32,
    duty: f32,
    noise: u16,
    /// Quanto aggiungere a sinistra e a destra.
    gains: (f32, f32),
    /// Quanto mandare all'eco, oltre ai `gains`.
    send: f32,
    /// Chi l'ha accesa per ultimo, per rubare la più vecchia.
    pub started: u32,
}

/// Seno per `x` tra -π e π: parabola corretta (errore sotto 0,001). Quello di `libm` porta con sé la riduzione degli
/// argomenti grandi, 700 byte di pila che qui non servono.
pub fn sine(x: f32) -> f32 {
    use core::f32::consts::PI;
    let y = 4.0 / PI * x - 4.0 / (PI * PI) * x * fabsf(x);
    0.225 * (y * fabsf(y) - y) + y
}

/// La nota MIDI come frequenza.
pub fn hertz(note: f32) -> f32 {
    440.0 * exp2f((note - 69.0) / 12.0)
}

/// PolyBLEP: toglie il gradino ideale e lascia quello che un'onda senza armoniche oltre metà frequenza farebbe.
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

impl Voice {
    pub const fn silent() -> Self {
        Self {
            instrument: Instrument::new(Wave::Triangle, Envelope::pluck(1.0), 0.0),
            note: 0.0,
            phase: 0,
            step: 0,
            level: 0.0,
            stage: Stage::Off,
            age: 0.0,
            duty: 0.5,
            noise: 1,
            gains: (0.0, 0.0),
            send: 0.0,
            started: 0,
        }
    }

    /// Comincia una nota. `pan` da -1 (sinistra) a 1 (destra), `volume` da 0 a 1 oltre a quello dello strumento.
    pub fn start(&mut self, instrument: &Instrument, note: f32, volume: f32, pan: f32, started: u32) {
        let duty = if let Wave::Pulse(d) = instrument.wave { d } else { 0.5 };
        // Potenza costante: al centro ogni lato ha 0,71, non 0,5.
        let angle = (pan.clamp(-1.0, 1.0) + 1.0) * core::f32::consts::FRAC_PI_4;
        let v = instrument.volume * volume;
        *self = Self {
            instrument: *instrument,
            note,
            phase: 0,
            step: 0,
            level: 0.0,
            stage: Stage::Attack,
            age: 0.0,
            duty,
            noise: 0x7fff,
            gains: (v * sine(core::f32::consts::FRAC_PI_2 - angle), v * sine(angle)),
            send: instrument.echo.clamp(0.0, 1.0),
            started,
        };
        self.control();
    }

    /// Lascia la nota: l'inviluppo va al rilascio.
    pub fn release(&mut self) {
        if self.stage != Stage::Off {
            self.stage = Stage::Release;
        }
    }

    /// Si sente ancora?
    pub fn busy(&self) -> bool {
        self.stage != Stage::Off
    }

    /// Zitta subito, senza rilascio: per chi deve cambiare la memoria del suo strumento.
    pub fn cut(&mut self) {
        *self = Self { started: self.started, ..Self::silent() };
    }

    /// La voce suona uno strumento che usa memoria in `span`?
    pub fn inside(&self, span: &core::ops::Range<usize>) -> bool {
        self.busy() && self.instrument.inside(span)
    }

    /// Ricalcola il passo dalla nota e dalle modulazioni, ogni [`CONTROL`] campioni.
    fn control(&mut self) {
        let i = &self.instrument;
        let mut note = self.note + i.slide * self.age / 1000.0;
        if !i.arp.is_empty() && i.arp_ms > 0.0 {
            note += i.arp[(self.age / i.arp_ms) as usize % i.arp.len()] as f32;
        }
        let (depth, rate, delay) = i.vibrato;
        if depth > 0.0 && self.age > delay {
            // Dentro un giro: il seno con argomenti grandi passa dalla riduzione lunga, lenta e con 700 byte di pila.
            let turns = (self.age - delay) / 1000.0 * rate;
            note -= depth * sine((turns - floorf(turns)) * core::f32::consts::TAU - core::f32::consts::PI);
        }
        if !i.duty.is_empty() {
            let k = if i.duty_ms > 0.0 { (self.age / i.duty_ms) as usize } else { 0 };
            self.duty = (i.duty[k.min(i.duty.len() - 1)] as f32 / 8.0).clamp(0.05, 0.95);
        } else if i.sweep != 0.0 {
            self.duty = (self.duty + i.sweep * CONTROL as f32 / RATE as f32).clamp(0.05, 0.95);
        }
        // Il rumore scorre 16 volte la frequenza della nota, al più una volta per campione: così il La 4 è già un fruscio,
        // e le note alte sono soffi e piatti.
        let f = match i.wave {
            Wave::Noise { .. } => (hertz(note) * 16.0).min(RATE as f32 * 0.99),
            _ => hertz(note).min(RATE as f32 * 0.45),
        };
        self.step = (f / RATE as f32 * 4_294_967_296.0) as u32;
    }

    /// Quanto cambia il livello a ogni campione per percorrere `ms`.
    fn rate(ms: f32) -> f32 {
        1000.0 / (ms.max(0.05) * RATE as f32)
    }

    /// Aggiunge a `out` (stereo alternato) i prossimi campioni di questa voce, e la sua parte d'eco a `echo`, lungo
    /// quanto `out`.
    ///
    /// È il ciclo più caldo del suono: le pendenze dell'inviluppo e la forma d'onda si scelgono una volta ogni
    /// [`CONTROL`] campioni, non a ogni campione (prima una divisione e una scelta dell'onda per campione).
    #[cfg_attr(feature = "ram", unsafe(link_section = ".rwtext.audio.add"))]
    #[inline(never)]
    pub fn add(&mut self, out: &mut [f32], echo: &mut [f32]) {
        for (chunk, echo) in out.chunks_mut(2 * CONTROL).zip(echo.chunks_mut(2 * CONTROL)) {
            if self.stage == Stage::Off {
                return;
            }
            self.control();
            let e = self.instrument.envelope;
            let slopes = Slopes { attack: Self::rate(e.attack), decay: Self::rate(e.decay) * (1.0 - e.sustain), sustain: e.sustain, release: Self::rate(e.release) };
            let dt = self.step as f32 / 4_294_967_296.0;
            match self.instrument.wave {
                Wave::Pulse(_) => {
                    let d = self.duty;
                    // Togliendo la media la quadra stretta non sposta lo zero.
                    let mean = 2.0 * d - 1.0;
                    self.fill::<false>(chunk, echo, &slopes, |p, _| {
                        let t = p as f32 / 4_294_967_296.0;
                        let naive = if t < d { 1.0 } else { -1.0 };
                        naive + blep(t, dt) - blep((t - d + 1.0) % 1.0, dt) - mean
                    });
                }
                Wave::Triangle => self.fill::<false>(chunk, echo, &slopes, |p, _| 4.0 * fabsf(p as f32 / 4_294_967_296.0 - 0.5) - 1.0),
                Wave::Saw => self.fill::<false>(chunk, echo, &slopes, |p, _| {
                    let t = p as f32 / 4_294_967_296.0;
                    2.0 * t - 1.0 - blep(t, dt)
                }),
                Wave::Noise { .. } => self.fill::<true>(chunk, echo, &slopes, |_, noise| if noise & 1 != 0 { 1.0 } else { -1.0 }),
                Wave::Table(table) => self.fill::<false>(chunk, echo, &slopes, |p, _| table[(p >> 27) as usize] as f32 / 128.0),
            }
            self.age += CONTROL as f32 * 1000.0 / RATE as f32;
        }
    }

    /// I campioni di un pezzo da [`CONTROL`]: `wave` dà l'onda dalla fase (un giro in 2³²) e dal registro del rumore.
    #[inline(always)]
    fn fill<const NOISE: bool>(&mut self, chunk: &mut [f32], echo: &mut [f32], s: &Slopes, wave: impl Fn(u32, u16) -> f32) {
        let send = self.send;
        let metal = matches!(self.instrument.wave, Wave::Noise { metal: true });
        for (pair, wet) in chunk.as_chunks_mut::<2>().0.iter_mut().zip(echo.as_chunks_mut::<2>().0) {
            match self.stage {
                Stage::Attack => {
                    self.level += s.attack;
                    if self.level >= 1.0 {
                        self.level = 1.0;
                        self.stage = Stage::Decay;
                    }
                }
                Stage::Decay => {
                    self.level -= s.decay;
                    if self.level <= s.sustain {
                        self.level = s.sustain;
                        self.stage = if s.sustain > 0.0 { Stage::Sustain } else { Stage::Off };
                    }
                }
                Stage::Sustain => {}
                Stage::Release => {
                    self.level -= s.release;
                    if self.level <= 0.0 {
                        self.level = 0.0;
                        self.stage = Stage::Off;
                    }
                }
                Stage::Off => break,
            }
            let y = wave(self.phase, self.noise);
            let (next, wrapped) = self.phase.overflowing_add(self.step);
            self.phase = next;
            if NOISE && wrapped {
                // Registro a 15 bit: il bit nuovo è lo XOR dei due più bassi, o del più basso e del settimo per il ciclo
                // breve, quello metallico.
                let feedback = (self.noise ^ (self.noise >> if metal { 6 } else { 1 })) & 1;
                self.noise = self.noise >> 1 | feedback << 14;
            }
            let s = y * self.level;
            let (l, r) = (s * self.gains.0, s * self.gains.1);
            pair[0] += l;
            pair[1] += r;
            if send > 0.0 {
                wet[0] += l * send;
                wet[1] += r * send;
            }
        }
    }
}

/// Di quanto si muove il livello a ogni campione, in ogni fase dell'inviluppo.
struct Slopes {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(i: &Instrument, note: f32, n: usize) -> alloc::vec::Vec<f32> {
        let mut v = Voice::silent();
        v.start(i, note, 1.0, 0.0, 0);
        let mut out = alloc::vec![0.0; 2 * n];
        let mut echo = out.clone();
        v.add(&mut out, &mut echo);
        out
    }

    /// La larghezza a passi: piena all'attacco, poi quella dopo, e l'ultima resta.
    #[test]
    fn duty_steps_then_holds() {
        let i = Instrument { duty: &[4, 2, 1], duty_ms: 10.0, ..Instrument::new(Wave::Pulse(0.3), Envelope::hold(1.0, 10.0), 1.0) };
        let mut v = Voice::silent();
        v.start(&i, 69.0, 1.0, 0.0, 0);
        let mut seen = alloc::vec::Vec::new();
        for _ in 0..40 {
            let mut out = [0.0; 2 * CONTROL];
            let mut echo = [0.0; 2 * CONTROL];
            v.add(&mut out, &mut echo);
            v.age += 1.0;
            seen.push(v.duty);
        }
        assert_eq!(seen[0], 0.5);
        assert!(seen.contains(&0.25) && seen.contains(&0.125));
        assert_eq!(*seen.last().unwrap(), 0.125);
        // Senza passi resta la larghezza dell'onda.
        let mut v = Voice::silent();
        v.start(&Instrument::new(Wave::Pulse(0.3), Envelope::hold(1.0, 10.0), 1.0), 69.0, 1.0, 0.0, 0);
        assert_eq!(v.duty, 0.3);
    }

    #[test]
    fn il_seno() {
        for i in -100..=100 {
            let x = i as f32 / 100.0 * core::f32::consts::PI;
            assert!((sine(x) - libm::sinf(x)).abs() < 0.0011, "{x}");
        }
    }

    #[test]
    fn la_a_440() {
        assert!((hertz(69.0) - 440.0).abs() < 1e-3);
        assert!((hertz(81.0) - 880.0).abs() < 1e-2);
    }

    /// Contando gli attraversamenti dello zero si ritrova la frequenza della nota.
    #[test]
    fn la_quadra_suona_la_nota() {
        let i = Instrument::new(Wave::Pulse(0.5), Envelope::hold(1.0, 10.0), 1.0);
        let out = render(&i, 69.0, RATE as usize);
        let left: alloc::vec::Vec<f32> = out.chunks(2).map(|p| p[0]).collect();
        let ups = left.windows(2).skip(RATE as usize / 10).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((ups as i32 - 396).abs() <= 2, "{ups}");
    }

    /// Una nota che si spegne finisce: la voce torna libera, e non resta corrente continua.
    #[test]
    fn il_colpo_si_spegne() {
        let i = Instrument::new(Wave::Pulse(0.125), Envelope::pluck(50.0), 1.0);
        let mut v = Voice::silent();
        v.start(&i, 72.0, 1.0, 0.0, 0);
        let mut out = alloc::vec![0.0; 2 * RATE as usize / 10];
        let mut echo = out.clone();
        v.add(&mut out, &mut echo);
        assert!(!v.busy());
        let mean: f32 = out.iter().step_by(2).sum::<f32>() / (out.len() / 2) as f32;
        assert!(mean.abs() < 0.02, "{mean}");
    }

    #[test]
    fn il_rumore_non_e_muto_ne_fisso() {
        let i = Instrument::new(Wave::Noise { metal: false }, Envelope::hold(1.0, 10.0), 1.0);
        let out = render(&i, 100.0, 4800);
        let ups = out.chunks(2).map(|p| p[0]).collect::<alloc::vec::Vec<_>>().windows(2).filter(|w| w[0] < 0.0 && w[1] > 0.0).count();
        assert!(ups > 100, "{ups}");
    }

    /// Al centro i due lati hanno la stessa potenza; tutto a sinistra, a destra non arriva niente.
    #[test]
    fn la_posizione() {
        let i = Instrument::new(Wave::Triangle, Envelope::hold(0.1, 10.0), 1.0);
        let mut v = Voice::silent();
        v.start(&i, 60.0, 1.0, -1.0, 0);
        let mut out = alloc::vec![0.0; 960];
        let mut echo = out.clone();
        v.add(&mut out, &mut echo);
        assert!(out.iter().skip(1).step_by(2).all(|s| s.abs() < 1e-6));
        assert!(out.iter().step_by(2).any(|s| s.abs() > 0.5));
    }
}
