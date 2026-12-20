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
    /// Quadri B non decodificati, per recuperare il ritardo.
    pub dropped: u32,
    /// In ritardo: i quadri che nessuno usa come riferimento non si decodificano finché non si recupera.
    late: bool,
    /// Il tempo dell'ultimo quadro mostrato.
    last: u64,
    fed: u32,
    /// Misure, per il registro.
    pub stats: Stats,
    /// Copie per il PPA riservate: dicono quanti quadri possono aspettare d'essere mostrati.
    packs: usize,
}

/// Dove va il tempo del lettore.
#[derive(Default, Debug)]
pub struct Stats {
    /// Il tempo passato a dare i campioni al decodificatore, in microsecondi: le immagini di riferimento si decodificano
    /// lì, le altre si mettono solo da parte.
    pub here_us: u64,
    /// Immagini date al secondo core, e quelle riprese e fatte qui col loro tempo.
    pub sent: u32,
    pub helped: u32,
    pub helped_us: u64,
    /// Durata dei campioni letti, nei tic della traccia.
    pub ticks: u64,
}

/// Oltre quanti microsecondi dal suo momento un quadro è in ritardo.
const LATE: u64 = 80_000;
/// Il tempo fra due quadri, finché non lo si sa: 25 al secondo.
const FRAME_GAP: u64 = 40_000;

/// Memoria lasciata a tutto il resto dell'app mentre si guarda: rete, indice dei campioni, interfaccia. I posti per i
/// pezzi scaricati chi guarda li prende prima di cominciare.
#[cfg_attr(not(target_os = "none"), allow(dead_code))]
const SPARE: usize = 900 << 10;

/// Quanti quadri e quante copie per il PPA riservare: al più 6 e 10, almeno 5 e 7 (senza, si tenta lo stesso).
fn plan(bytes: Option<(usize, usize)>) -> (usize, usize) {
    let Some((set, pack)) = bytes else { return (0, 0) };
    #[cfg(target_os = "none")]
    let free = {
        let (used, total) = rusty_sdk::memory();
        total.saturating_sub(used + SPARE)
    };
    #[cfg(not(target_os = "none"))]
    let free = usize::MAX;
    let mut plan = (5, 7);
    for more in [(5, 8), (6, 8), (6, 9), (6, 10)] {
        if more.0 * set + more.1 * pack <= free {
            plan = more;
        }
    }
    plan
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
        // Tutti i quadri che servono, subito (vedi `Decoder::reserve`): 3 di riferimento, quello in corso e uno o due al
        // secondo core; le copie per il PPA anche per i quadri in uscita e quello sullo schermo. Quanti ne entrano, lasciando
        // posto ai pezzi scaricati.
        let t = rusty_sdk::now();
        let (sets, packs) = plan(d.frame_bytes());
        let bytes = d.reserve(sets, packs);
        rusty_sdk::log!("video: {sets} quadri e {packs} copie per il PPA, {} KB in {} ms", bytes / 1024, (rusty_sdk::now() - t) / 1000);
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
            dropped: 0,
            late: false,
            last: 0,
            fed: 0,
            stats: Stats::default(),
            packs,
        })
    }

    /// Decodifica un campione di `piece`, il pezzo scaricato (i byte di `moof` + `mdat`).
    pub fn sample(&mut self, piece: &[u8], s: &Sample) {
        let Some(bytes) = piece.get(s.at..s.at + s.len as usize) else { return };
        let t = rusty_sdk::now();
        for nal in rusty_mp4::nals(bytes, self.nal_length) {
            // Una NAL rotta perde un pezzo di quadro, non il video.
            let _ = self.d.nal(nal);
        }
        self.stats.here_us += rusty_sdk::now() - t;
        self.stats.ticks += s.duration as u64;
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

    /// Quadri al secondo del video, dalle durate dei campioni letti.
    pub fn fps(&self) -> f32 {
        if self.stats.ticks == 0 { 0.0 } else { self.fed as f32 * self.timescale as f32 / self.stats.ticks as f32 }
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

    /// Quanti quadri possono essere usciti e non ancora mostrati con la memoria riservata: ogni copia per il PPA serve a uno
    /// di loro, oltre a quelle dei 3 quadri di riferimento, di quello in corso e di quello sullo schermo.
    pub fn room(&self) -> usize {
        self.packs.saturating_sub(5).max(2)
    }

    /// Raccoglie le immagini finite dal secondo core: anche quando non si decodifica, perché chi aspetta di decodificare
    /// aspetta proprio loro.
    pub fn collect(&mut self) {
        self.pump(false);
    }

    /// Se il secondo core ha immagini in coda e non ancora iniziate, ne fa una qui. Per chi altrimenti aspetterebbe: nei
    /// video di YouTube i quadri B sono quasi tutti, e da solo il secondo core resta indietro (misurato col profilatore:
    /// 64% del lavoro a lui, il primo quasi sempre fermo).
    pub fn help(&mut self) -> bool {
        let Some(job) = TALK.with(|t| t.todo.pop_back()) else { return false };
        let t = rusty_sdk::now();
        let done = job.run_with(self.d.mover.as_mut());
        self.stats.helped += 1;
        self.stats.helped_us += rusty_sdk::now() - t;
        self.d.done(done);
        self.out -= 1;
        self.pump(false);
        true
    }

    /// Quadri già usciti dal buffer di riordino e non ancora mostrati: pronti, in coda nel decodificatore o al secondo
    /// core. Ognuno tiene memoria: chi decodifica si ferma quando sono abbastanza.
    pub fn in_flight(&self) -> usize {
        self.ready.len() + self.d.held().1
    }

    /// Quando va mostrato il prossimo quadro, in microsecondi dal primo.
    pub fn due(&self) -> Option<u64> {
        self.ready.front().map(|r| r.0)
    }

    /// Mette a schermo l'ultimo quadro il cui tempo è arrivato (`clock`, microsecondi dal primo) e butta quelli prima,
    /// in ritardo. `screen` è la misura dello schermo. Vero se ha disegnato: allora va chiamato `Screen::show`.
    pub fn show(&mut self, clock: u64, screen: (usize, usize)) -> bool {
        let before = self.skipped;
        while self.ready.len() > 1 && self.ready[1].0 <= clock {
            let (_, late) = self.ready.pop_front().unwrap();
            self.d.recycle(late);
            self.skipped += 1;
        }
        // In ritardo se si è appena saltato un quadro, o se il prossimo (o, senza, quello che manca) andava mostrato da un po'.
        let since = self.ready.front().map_or(self.last + FRAME_GAP, |r| r.0);
        self.late = self.skipped > before || clock > since + LATE;
        match self.ready.front() {
            Some(&(t, _)) if t <= clock => {}
            _ => return false,
        }
        let (t, frame) = self.ready.pop_front().unwrap();
        self.last = t;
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
            if self.late {
                self.d.done(job.skip());
                self.dropped += 1;
                continue;
            }
            TALK.with(|t| t.todo.push_back(job));
            self.out += 1;
            self.stats.sent += 1;
            aside::ring();
        }
        if self.late {
            // Anche quelle in coda e non ancora iniziate.
            for job in TALK.with(|t| core::mem::take(&mut t.todo)) {
                self.d.done(job.skip());
                self.dropped += 1;
                self.out -= 1;
            }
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
            if frame.dropped {
                self.d.recycle(frame);
                continue;
            }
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
