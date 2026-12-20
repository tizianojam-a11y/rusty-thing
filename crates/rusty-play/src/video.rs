//! Il video: decodifica su due core e quadri al loro tempo.
//!
//! I tempi vengono dall'MP4: ogni campione ha il suo tempo di visione (`Sample::shown`). Il decodificatore restituisce i
//! quadri proprio in quell'ordine, quindi a ogni quadro che esce va il più piccolo dei tempi non ancora usati.

use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};
use rusty_h264::{Decoder, Done, Frame, Job, packed::Mover};
use rusty_mp4::{Codec, Sample, Track};
use rusty_sdk::{
    aside::{self, Shared},
    video,
};

/// Il lavoro passato al secondo core e ciò che torna.
struct Talk {
    todo: VecDeque<Job>,
    done: VecDeque<Done>,
}

static TALK: Shared<Talk> = Shared::new(Talk { todo: VecDeque::new(), done: VecDeque::new() });
/// Il secondo core lavora per il video finché questo resta acceso.
static ON: AtomicBool = AtomicBool::new(false);
/// La memoria interna del secondo core, ridata quando smette.
static BACK: Shared<Option<&'static mut [u8]>> = Shared::new(None);
/// Quante immagini al secondo core al massimo: oltre, una la si fa qui. Ognuna tiene un quadro (circa 1 MB).
const QUEUE: usize = 1;

/// Un video che si sta guardando.
pub struct Video {
    d: Decoder,
    nal_length: u8,
    timescale: u64,
    /// I tempi di visione dei campioni dati e non ancora usciti, in unità della traccia.
    times: Vec<i64>,
    /// Il tempo del primo quadro: i tempi dei quadri contano da lì.
    first: Option<i64>,
    /// Immagini date al secondo core e non ancora tornate.
    out: usize,
    /// I quadri pronti, col tempo in microsecondi dal primo.
    ready: VecDeque<(u64, Arc<Frame>)>,
    /// Il quadro a schermo: la sua memoria torna al decodificatore quando lo sostituisce il prossimo.
    shown: Option<Arc<Frame>>,
    /// Quadri mostrati e saltati perché in ritardo.
    pub drawn: u32,
    pub skipped: u32,
    fed: u32,
}

impl Video {
    /// Prepara il decodificatore per la traccia, che deve essere H.264. `here` e `there` sono memoria interna dell'app,
    /// una per core, per copiare i quadri nel formato del PPA: le ridà [`Video::close`].
    pub fn new(track: &Track, here: &'static mut [u8], there: &'static mut [u8]) -> Result<Self, (&'static mut [u8], &'static mut [u8])> {
        let Codec::Avc { nal_length, sps, pps, .. } = &track.codec else { return Err((here, there)) };
        let mut other = Mover::new(there, video::copy, video::sync);
        ON.store(true, Ordering::Release);
        aside::start(move |side| {
            while ON.load(Ordering::Acquire) {
                match TALK.with(|t| t.todo.pop_front()) {
                    Some(job) => {
                        let done = side.work(|| job.run_with(Some(&mut other)));
                        TALK.with(|t| t.done.push_back(done));
                        side.ring();
                    }
                    None => side.rest(),
                }
            }
            BACK.with(|b| *b = Some(other.into_room()));
        });
        let mut d = Decoder::new();
        d.parallel = true;
        d.packed = true;
        d.slim = true;
        d.mover = Some(Mover::new(here, video::copy, video::sync));
        for n in sps.iter().chain(pps) {
            // Una testa rotta la si vede dal primo quadro che non esce.
            let _ = d.nal(n);
        }
        // Tutti i quadri che servono, subito (vedi `Decoder::reserve`): 3 di riferimento, quello in corso e quello al
        // secondo core; le copie per il PPA anche per i quadri in uscita e quello sullo schermo.
        let t = rusty_sdk::now();
        let bytes = d.reserve(5, 8);
        rusty_sdk::log!("video: {} KB per i quadri in {} ms", bytes / 1024, (rusty_sdk::now() - t) / 1000);
        Ok(Self {
            d,
            nal_length: *nal_length,
            timescale: track.timescale.max(1) as u64,
            times: Vec::new(),
            first: None,
            out: 0,
            ready: VecDeque::new(),
            shown: None,
            drawn: 0,
            skipped: 0,
            fed: 0,
        })
    }

    /// Decodifica un campione di `piece`, il pezzo scaricato (i byte di `moof` + `mdat`).
    pub fn sample(&mut self, piece: &[u8], s: &Sample) {
        let Some(bytes) = piece.get(s.at..s.at + s.len as usize) else { return };
        for nal in rusty_mp4::nals(bytes, self.nal_length) {
            // Una NAL rotta perde un pezzo di quadro, non il video.
            let _ = self.d.nal(nal);
        }
        self.times.push(s.shown());
        self.pump(false);
        self.fed += 1;
        if self.fed % 250 == 1 {
            #[cfg(target_os = "none")]
            let memory = rusty_sdk::memory().0 / 1024;
            #[cfg(not(target_os = "none"))]
            let memory = 0;
            rusty_sdk::log!("video: campione {}, pronti {}, al secondo core {}, nel decodificatore {:?}, memoria in uso {memory} KB", self.fed, self.ready.len(), self.out, self.d.held());
        }
    }

    /// Il video è finito: escono anche gli ultimi quadri.
    pub fn end(&mut self) {
        self.d.flush();
        self.pump(true);
    }

    /// Quadri pronti e non ancora mostrati.
    pub fn ahead(&self) -> usize {
        self.ready.len()
    }

    /// Raccoglie le immagini finite dal secondo core: anche quando non si decodifica, perché chi aspetta di decodificare
    /// aspetta proprio loro.
    pub fn collect(&mut self) {
        self.pump(false);
    }

    /// Quadri già usciti dal buffer di riordino e non ancora mostrati: pronti, in coda nel decodificatore o al secondo
    /// core. Ognuno tiene memoria: chi decodifica si ferma quando sono abbastanza.
    pub fn in_flight(&self) -> usize {
        self.ready.len() + self.out + self.d.held().1
    }

    /// Quando va mostrato il prossimo quadro, in microsecondi dal primo.
    pub fn due(&self) -> Option<u64> {
        self.ready.front().map(|r| r.0)
    }

    /// Mette a schermo l'ultimo quadro il cui tempo è arrivato (`clock`, microsecondi dal primo) e butta quelli prima,
    /// in ritardo. `screen` è la misura dello schermo. Vero se ha disegnato: allora va chiamato `Screen::show`.
    pub fn show(&mut self, clock: u64, screen: (usize, usize)) -> bool {
        while self.ready.len() > 1 && self.ready[1].0 <= clock {
            let (_, late) = self.ready.pop_front().unwrap();
            self.d.recycle(late);
            self.skipped += 1;
        }
        match self.ready.front() {
            Some(&(t, _)) if t <= clock => {}
            _ => return false,
        }
        let (_, frame) = self.ready.pop_front().unwrap();
        let Some(packed) = &frame.packed else { return false };
        let crop = self.d.crop.map(|c| c as usize);
        let (w, h) = (packed.width - crop[0] - crop[1], packed.height - crop[2] - crop[3]);
        let (sw, sh) = (screen.0 as u32, screen.1 as u32);
        let scale = video::fit(w as u32, h as u32, (sw, sh));
        let (ow, oh) = (video::scaled(w as u32, scale), video::scaled(h as u32, scale));
        let at = [((sw - ow) / 2 & !1) as u16, ((sh - oh) / 2 & !1) as u16];
        let colors = if self.d.bt709 { video::BT709 } else { 0 } | if self.d.full_range { video::FULL } else { 0 };
        let rect = [crop[0] as u16, crop[2] as u16, w as u16, h as u16];
        let ok = video::show(packed.bytes(), (packed.width, packed.height), rect, at, [scale as u16; 2], colors).is_ok();
        if let Some(old) = self.shown.replace(frame) {
            self.d.recycle(old);
        }
        self.drawn += ok as u32;
        ok
    }

    /// Passa al secondo core le immagini che può fare lui, raccoglie quelle fatte, e mette in fila i quadri usciti.
    /// Con `all` aspetta anche le ultime.
    fn pump(&mut self, all: bool) {
        while let Some(job) = self.d.job() {
            TALK.with(|t| t.todo.push_back(job));
            self.out += 1;
            aside::ring();
        }
        loop {
            for done in TALK.with(|t| core::mem::take(&mut t.done)) {
                self.d.done(done);
                self.out -= 1;
            }
            if self.out <= QUEUE && !(all && self.out > 0) {
                break;
            }
            // Se il secondo core resta indietro, l'ultima immagine data la si fa qui.
            if let Some(job) = TALK.with(|t| if all { None } else { t.todo.pop_back() }) {
                let done = job.run_with(self.d.mover.as_mut());
                self.d.done(done);
                self.out -= 1;
            } else {
                core::hint::spin_loop();
            }
        }
        while let Some(frame) = self.d.take() {
            let Some(i) = (0..self.times.len()).min_by_key(|&i| self.times[i]) else {
                self.d.recycle(frame);
                continue;
            };
            let t = self.times.swap_remove(i);
            let first = *self.first.get_or_insert(t);
            let us = (t - first).max(0) as u64 * 1_000_000 / self.timescale;
            self.ready.push_back((us, frame));
        }
    }
}

impl Video {
    /// Chiude il video: il secondo core finisce l'immagine che ha e torna a comporre lo schermo. Ridà la memoria interna
    /// dei due core.
    pub fn close(mut self) -> (&'static mut [u8], &'static mut [u8]) {
        while self.out > 0 {
            if let Some(job) = TALK.with(|t| t.todo.pop_back()) {
                drop(job);
                self.out -= 1;
            }
            for _ in TALK.with(|t| core::mem::take(&mut t.done)) {
                self.out -= 1;
            }
            core::hint::spin_loop();
        }
        ON.store(false, Ordering::Release);
        aside::ring();
        let there = loop {
            if let Some(m) = BACK.with(Option::take) {
                break m;
            }
            aside::ring();
            core::hint::spin_loop();
        };
        let here = self.d.mover.take().map(Mover::into_room).unwrap_or_default();
        (here, there)
    }
}
