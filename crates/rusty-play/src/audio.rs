//! Il suono di un video: i campioni AAC dell'MP4, decodificati (`rusty-aac`), portati a 48 kHz stereo e messi sul nastro
//! del sistema, che li somma al mix (cassa e trasmissione).
//!
//! Il suo tempo è l'orologio del video: [`Audio::clock`] dice a che punto del suono si è davvero, contando i campioni
//! che il sistema ha già preso dal nastro. Se il suono resta senza dati, l'orologio si ferma e il video aspetta con lui.

use crate::resample::{Resampler, pair};
use alloc::vec::Vec;
use rusty_mp4::{Codec, Sample, Track};

/// La frequenza del sistema.
const RATE: u64 = 48_000;
/// Le coppie già sentite che si tolgono per volta: un quarto di secondo.
const HEARD: usize = RATE as usize / 4;

pub struct Audio {
    dec: rusty_aac::Decoder,
    /// Senza, se il suono è già a 48 kHz.
    rs: Option<Resampler>,
    /// A 48 kHz ([`pair`]): prima ciò che è già sul nastro, `on` coppie, poi ciò che aspetta il suo posto. Quelle sul nastro si
    /// tengono finché non si sono sentite: fermandosi il nastro si butta, e ripartendo ci tornano.
    pending: Vec<u32>,
    on: usize,
    /// Coppie prese dal nastro da quando si suona, e il momento del video in cui si è cominciato (microsecondi).
    put: u64,
    base: i64,
    /// Il primo blocco dopo un salto si somma alla coda di quello che c'era prima: esce muto.
    fresh: bool,
    playing: bool,
    /// Quante volte il nastro è rimasto vuoto suonando, e se lo è adesso.
    pub dry: u32,
    was_dry: bool,
    /// Misure, per il registro.
    pub frames: u32,
    pub broken: u32,
    /// Tempo in tutto e il più breve per un blocco, decodifica e cambio di frequenza a parte: il più breve è quello senza
    /// interruzioni di altri task, cioè il costo vero.
    pub decode_us: u64,
    pub decode_least: u64,
    pub resample_us: u64,
    pub resample_least: u64,
}

impl Audio {
    /// Il cambio di frequenza usa le istruzioni vettoriali (le ha provate contro Rust e danno gli stessi numeri).
    pub fn vector(&self) -> bool {
        self.rs.as_ref().is_some_and(|r| r.vector)
    }

    /// Per una traccia AAC; `None` se non lo è o non si sa leggere.
    pub fn new(track: &Track) -> Option<Self> {
        let Codec::Aac { config, .. } = &track.codec else { return None };
        let dec = rusty_aac::Decoder::new(config).ok()?;
        let rate = dec.rate();
        Some(Self {
            rs: (rate as u64 != RATE).then(|| Resampler::new(rate, RATE as u32)),
            pending: Vec::with_capacity(RATE as usize),
            on: 0,
            dec,
            put: 0,
            base: 0,
            fresh: false,
            playing: false,
            dry: 0,
            was_dry: false,
            frames: 0,
            broken: 0,
            decode_us: 0,
            decode_least: u64::MAX,
            resample_us: 0,
            resample_least: u64::MAX,
        })
    }

    /// Decodifica un campione del pezzo (un blocco AAC) e lo mette in attesa.
    #[inline(never)]
    pub fn sample(&mut self, piece: &[u8], s: &Sample) {
        let t = rusty_sdk::now();
        let Some(bytes) = piece.get(s.at..s.at + s.len as usize) else {
            self.broken += 1;
            return;
        };
        const SILENCE: &[i16; rusty_aac::FRAME] = &[0; rusty_aac::FRAME];
        let [left, right] = self.dec.planes(bytes).unwrap_or_else(|_| {
            // Un blocco rotto: al suo posto silenzio, così il tempo resta giusto.
            self.broken += 1;
            [SILENCE; 2]
        });
        let [left, right] = if core::mem::take(&mut self.fresh) { [SILENCE; 2] } else { [left, right] };
        let t1 = rusty_sdk::now();
        match &mut self.rs {
            Some(rs) => rs.run(left, right, &mut self.pending),
            None => self.pending.extend(left.iter().zip(right).map(|(l, r)| pair(*l, *r))),
        }
        let t2 = rusty_sdk::now();
        self.frames += 1;
        self.decode_us += t1 - t;
        self.decode_least = self.decode_least.min(t1 - t);
        self.resample_us += t2 - t1;
        self.resample_least = self.resample_least.min(t2 - t1);
    }

    /// Microsecondi di suono pronti: in attesa e sul nastro.
    pub fn ahead_us(&self) -> u64 {
        let tape = if self.playing { rusty_sdk::sound::tape_left() as u64 } else { 0 };
        ((self.pending.len() - self.on) as u64 + tape) * 1_000_000 / RATE
    }

    /// Da qui il suono va al nastro.
    pub fn play(&mut self) {
        self.playing = true;
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// Mette sul nastro quello che c'è in attesa e ci sta.
    pub fn feed(&mut self) {
        if !self.playing {
            return;
        }
        let left = rusty_sdk::sound::tape_left() as usize;
        if left == 0 && !self.was_dry {
            self.dry += 1;
        }
        // Ciò che si è sentito non serve più; si toglie un po' per volta, perché il resto si sposta.
        let heard = self.on.saturating_sub(left);
        if heard >= HEARD {
            self.pending.drain(..heard);
            self.on -= heard;
        }
        let waiting = &self.pending[self.on..];
        self.was_dry = left == 0 && waiting.is_empty();
        if waiting.is_empty() {
            return;
        }
        // SAFETY: `u32` non ha buchi ed è allineato almeno quanto `i16`; ogni parola sono due campioni ([`pair`]).
        let values = unsafe { core::slice::from_raw_parts(waiting.as_ptr().cast::<i16>(), waiting.len() * 2) };
        let taken = rusty_sdk::sound::tape_stereo(values) / 2;
        self.on += taken;
        self.put += taken as u64;
    }

    /// Si ferma: ciò che era sul nastro ci tornerà con [`Audio::play`].
    pub fn pause(&mut self) {
        if core::mem::take(&mut self.playing) {
            let left = (rusty_sdk::sound::tape_left() as usize).min(self.on);
            rusty_sdk::sound::tape_stop();
            self.on -= left;
            self.put -= left as u64;
        }
    }

    /// Ricomincia da un altro punto: il prossimo campione è dell'istante `from`, e il video parte da `at` (microsecondi). Se il
    /// suono comincia dopo, prima c'è silenzio.
    pub fn restart(&mut self, from: i64, at: u64) {
        if core::mem::take(&mut self.playing) {
            rusty_sdk::sound::tape_stop();
        }
        self.pending.clear();
        (self.on, self.put, self.was_dry, self.fresh) = (0, 0, false, at > 0);
        let late = (from - at as i64).clamp(0, 5_000_000);
        self.base = from - late;
        self.pending.resize((late as u64 * RATE / 1_000_000) as usize, 0);
    }

    /// L'istante del video che si sente, in microsecondi.
    pub fn clock(&self) -> u64 {
        let left = if self.playing { rusty_sdk::sound::tape_left() as u64 } else { 0 };
        let heard = self.put.saturating_sub(left);
        (self.base + (heard * 1_000_000 / RATE) as i64).max(0) as u64
    }
}

impl Drop for Audio {
    /// Chi chiude il video non deve sentirne la coda.
    fn drop(&mut self) {
        if self.playing {
            rusty_sdk::sound::tape_stop();
        }
    }
}
