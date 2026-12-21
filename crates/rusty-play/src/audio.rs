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

pub struct Audio {
    dec: rusty_aac::Decoder,
    /// Senza, se il suono è già a 48 kHz.
    rs: Option<Resampler>,
    frame: Vec<i16>,
    /// Il blocco decodificato in coppie, e a 48 kHz in attesa di posto sul nastro ([`pair`]).
    pairs: Vec<u32>,
    pending: Vec<u32>,
    /// Coppie prese dal nastro da quando si suona.
    put: u64,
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
            frame: alloc::vec![0; rusty_aac::FRAME * dec.channels()],
            pairs: Vec::with_capacity(rusty_aac::FRAME),
            pending: Vec::with_capacity(RATE as usize / 2),
            dec,
            put: 0,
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
        let n = match self.dec.decode(bytes, &mut self.frame) {
            Ok(n) => n,
            Err(_) => {
                // Un blocco rotto: al suo posto silenzio, così il tempo resta giusto.
                self.broken += 1;
                self.frame.fill(0);
                rusty_aac::FRAME
            }
        };
        let t1 = rusty_sdk::now();
        self.pairs.clear();
        if self.dec.channels() == 2 {
            self.pairs.extend(self.frame[..n * 2].chunks_exact(2).map(|p| pair(p[0], p[1])));
        } else {
            self.pairs.extend(self.frame[..n].iter().map(|&v| pair(v, v)));
        }
        match &mut self.rs {
            Some(rs) => rs.run(&self.pairs, &mut self.pending),
            None => self.pending.extend_from_slice(&self.pairs),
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
        (self.pending.len() as u64 + tape) * 1_000_000 / RATE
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
        let dry = rusty_sdk::sound::tape_left() == 0;
        if dry && !self.was_dry {
            self.dry += 1;
        }
        self.was_dry = dry && self.pending.is_empty();
        if self.pending.is_empty() {
            return;
        }
        // SAFETY: `u32` non ha buchi ed è allineato almeno quanto `i16`; ogni parola sono due campioni ([`pair`]).
        let values = unsafe { core::slice::from_raw_parts(self.pending.as_ptr().cast::<i16>(), self.pending.len() * 2) };
        let taken = rusty_sdk::sound::tape_stereo(values) / 2;
        self.pending.drain(..taken);
        self.put += taken as u64;
    }

    /// Microsecondi di suono sentiti da quando suona.
    pub fn clock(&self) -> u64 {
        let heard = self.put.saturating_sub(rusty_sdk::sound::tape_left() as u64);
        heard * 1_000_000 / RATE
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
