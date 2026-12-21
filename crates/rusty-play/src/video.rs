//! Il video: decodifica su due core e quadri al loro tempo.
//!
//! I tempi vengono dall'MP4: ogni campione ha il suo tempo di visione (`Sample::shown`). Il decodificatore restituisce i
//! quadri proprio in quell'ordine, quindi a ogni quadro che esce va il più piccolo dei tempi non ancora usati.

use crate::stage::{self, Look};
use alloc::{collections::VecDeque, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use rusty_h264::{Decoder, Done, Job, packed::Mover};
use rusty_mp4::{Codec, Sample, Track};
use rusty_sdk::{
    aside::{self, Shared},
    video,
};

/// Il lavoro passato al secondo core e ciò che torna.
struct Talk {
    /// Col momento in cui il quadro va mostrato, in microsecondi dal primo.
    todo: VecDeque<(u64, Job)>,
    done: VecDeque<Done>,
}

static TALK: Shared<Talk> = Shared::new(Talk { todo: VecDeque::new(), done: VecDeque::new() });
/// Il secondo core lavora per il video finché questo resta acceso.
static ON: AtomicBool = AtomicBool::new(false);
/// La memoria interna del secondo core, ridata quando smette.
static BACK: Shared<Option<&'static mut [u8]>> = Shared::new(None);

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
    /// Quadri B non decodificati, per recuperare il ritardo.
    pub dropped: u32,
    fed: u32,
    /// Misure, per il registro.
    pub stats: Stats,
    /// Copie per il PPA riservate: dicono quanti quadri possono aspettare d'essere mostrati.
    packs: usize,
    /// Quante immagini al secondo core al massimo: oltre, una la si fa qui. Ognuna tiene un quadro.
    queue: usize,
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
    /// Quadri persi (saltati o non decodificati) ogni due secondi, per il primo minuto, e quanti se ne sono contati.
    pub lost: [u8; 30],
    /// Il tempo passato fermi ad aspettare il secondo core: senza un quadro libero, o con la sua coda piena.
    pub wait_us: u64,
    counted: u32,
}

/// Il tempo fra due quadri a 25 al secondo: tanto un quadro resta buono dopo il suo momento.
const FRAME_US: i64 = 40_000;
/// Quanto ci mette in media, ultimamente, un'immagine che si può saltare: in microsecondi.
static SPARE_US: AtomicU32 = AtomicU32::new(0);

/// Un'immagine da saltare: serve solo a sé stessa, e a cominciarla adesso sarebbe pronta quando tocca già alla prossima.
/// Decodificarla lo stesso toglierebbe tempo a quelle che ce la fanno (nelle scene pesanti era un quadro su cinque).
fn spent(at: u64, job: &Job) -> bool {
    job.spare() && stage::past(at as i64 + FRAME_US - SPARE_US.load(Ordering::Relaxed) as i64)
}

/// Un'immagine da fare in fretta, senza il filtro dei bordi: serve solo a sé stessa e, cominciata adesso, finirebbe con meno
/// di due quadri di anticipo. Quando si è in pari sono quattro o cinque, e l'immagine è quella piena.
fn tight(at: u64, job: &Job) -> bool {
    job.spare() && stage::past(at as i64 - 2 * FRAME_US - SPARE_US.load(Ordering::Relaxed) as i64)
}

/// Quante se ne sono fatte così dall'inizio del video.
static LIGHT: AtomicU32 = AtomicU32::new(0);

/// Decodifica o salta un'immagine, e tiene il conto del tempo. Lo fanno tutti e due i core.
fn finish(at: u64, mut job: Job, mover: Option<&mut Mover>, each: &mut rusty_h264::Each) -> Done {
    if spent(at, &job) {
        // Se le scene tornano leggere bisogna accorgersene: la stima cala un po' a ogni salto.
        SPARE_US.try_update(Ordering::Relaxed, Ordering::Relaxed, |old| Some(old - old / 16)).ok();
        return job.skip();
    }
    let (t, spare) = (rusty_sdk::now(), job.spare());
    if tight(at, &job) {
        job.light();
        LIGHT.fetch_add(1, Ordering::Relaxed);
    }
    let done = job.run_between(mover, each);
    if spare {
        let us = (rusty_sdk::now() - t) as u32;
        SPARE_US.try_update(Ordering::Relaxed, Ordering::Relaxed, |old| Some(old - old / 4 + us / 4)).ok();
    }
    done
}

/// Quanto ha lavorato il secondo core, in microsecondi.
static SIDE_US: AtomicU32 = AtomicU32::new(0);

fn busy<R>(f: impl FnOnce() -> R) -> R {
    let t = rusty_sdk::now();
    let r = f();
    SIDE_US.fetch_add((rusty_sdk::now() - t) as u32, Ordering::Relaxed);
    r
}

/// Il lavoro del secondo core dall'inizio del video.
pub fn side_us() -> u32 {
    SIDE_US.load(Ordering::Relaxed)
}

/// Le immagini fatte senza il filtro dei bordi, per non perderle.
pub fn light() -> u32 {
    LIGHT.load(Ordering::Relaxed)
}

/// Memoria lasciata a tutto il resto dell'app mentre si guarda: rete, indice dei campioni, interfaccia. I posti per i
/// pezzi scaricati chi guarda li prende prima di cominciare.
const SPARE: usize = 500 << 10;

/// La memoria libera dell'app; sul PC non si sa.
fn free() -> Option<usize> {
    #[cfg(target_os = "none")]
    {
        let (used, total) = rusty_sdk::memory();
        Some(total.saturating_sub(used))
    }
    #[cfg(not(target_os = "none"))]
    None
}

/// Quanti quadri e quante copie per il PPA riservare. I quadri sono quelli di riferimento (`refs`, lo dice il flusso),
/// quello in corso e uno al secondo core; meglio con uno o due in più, così i due core non si aspettano. Le copie, da 6 a 9, sono di
/// chi aspetta di essere mostrato.
/// `rest` sono i byte che servono a chi guarda, oltre a [`SPARE`].
fn plan(bytes: Option<(usize, usize)>, refs: usize, rest: usize) -> (usize, usize) {
    let Some((set, pack)) = bytes else { return (0, 0) };
    let free = free().map_or(usize::MAX, |f| f.saturating_sub(SPARE + rest));
    let least = refs + 2;
    let mut plan = (least, 6);
    for more in [(least, 7), (least + 1, 7), (least + 1, 8), (least + 1, 9), (least + 2, 9)] {
        if more.0 * set + more.1 * pack <= free {
            plan = more;
        }
    }
    plan
}

/// Perché un video non si può guardare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// Non è H.264, o usa strumenti che il decodificatore non ha.
    Unsupported,
    /// I quadri che servono non stanno in memoria.
    Memory,
}

/// Un decodificatore coi parametri della traccia, se li sa leggere tutti.
fn decoder(track: &Track) -> Option<Decoder> {
    let Codec::Avc { sps, pps, .. } = &track.codec else { return None };
    let mut d = Decoder::new();
    let all = !sps.is_empty() && !pps.is_empty() && sps.iter().chain(pps).all(|n| d.nal(n).is_ok());
    all.then_some(d)
}

/// Un'immagine sola: decodifica `data`, un campione della traccia che è un quadro chiave, e la rimpicciolisce (o ingrandisce)
/// quanto sta in `w` × `h`. Larghezza, altezza e punti RGB565.
pub fn still(track: &Track, data: &[u8], w: usize, h: usize) -> Option<(usize, usize, Vec<u16>)> {
    let Codec::Avc { nal_length, .. } = &track.codec else { return None };
    let mut d = decoder(track)?;
    for nal in rusty_mp4::nals(data, *nal_length) {
        let _ = d.nal(nal);
    }
    d.flush();
    let f = d.take()?;
    let [l, r, t, b] = d.crop.map(|c| c as usize);
    let (fw, fh) = ((f.planes[0].width - l - r) as u32, (f.planes[0].height - t - b) as u32);
    // Il lato che riempie il suo posto, e l'altro in proporzione.
    let (ow, oh) = if fw * h as u32 > fh * w as u32 { (w, (fh as usize * w / fw as usize).max(1)) } else { ((fw as usize * h / fh as usize).max(1), h) };
    let (kr, kb) = if d.bt709 { (0.2126f32, 0.0722f32) } else { (0.299, 0.114) };
    let (black, luma, chroma) = if d.full_range { (0, 1.0, 1.0) } else { (16, 255.0 / 219.0, 255.0 / 224.0) };
    let fixed = |x: f32| (x * 65536.0) as i32;
    let y_k = fixed(luma);
    let (rv, bu) = (fixed(2.0 * (1.0 - kr) * chroma), fixed(2.0 * (1.0 - kb) * chroma));
    let (gv, gu) = (fixed(2.0 * (1.0 - kr) * kr / (1.0 - kr - kb) * chroma), fixed(2.0 * (1.0 - kb) * kb / (1.0 - kr - kb) * chroma));
    let mut out = Vec::with_capacity(ow * oh);
    // Ogni punto è la media di quattro, presi dentro il suo pezzo di quadro.
    let step = [fw * 256 / ow as u32, fh * 256 / oh as u32];
    let pick = |i: usize, s: u32, k: u32, most: u32| ((i as u32 * s + s * (1 + 2 * k) / 4) / 256).min(most - 1) as usize;
    for oy in 0..oh {
        let rows = [0, 1].map(|k| pick(oy, step[1], k, fh) + t);
        for ox in 0..ow {
            let cols = [0, 1].map(|k| pick(ox, step[0], k, fw) + l);
            let mean = |p: usize, shift: usize| {
                let p = &f.planes[p];
                let at = |r: usize, c: usize| p.data[(rows[r] >> shift) * p.width + (cols[c] >> shift)] as i32;
                (at(0, 0) + at(0, 1) + at(1, 0) + at(1, 1) + 2) >> 2
            };
            let y = (mean(0, 0) - black) * y_k + 32768;
            let (u, v) = (mean(1, 1) - 128, mean(2, 1) - 128);
            let c = |x: i32| (x >> 16).clamp(0, 255) as u16;
            let (r, g, b) = (c(y + rv * v), c(y - gv * v - gu * u), c(y + bu * u));
            out.push((r >> 3) << 11 | (g >> 2) << 5 | b >> 3);
        }
    }
    Some((ow, oh, out))
}

impl Video {
    /// La memoria senza cui la traccia non si guarda: i quadri di riferimento, due per lavorarci e sei copie per il PPA. `None`
    /// se non si sa decodificare.
    pub fn least(track: &Track) -> Option<usize> {
        let d = decoder(track)?;
        d.frame_bytes().map(|(set, pack)| (d.references() + 2) * set + 6 * pack)
    }

    /// Prepara il decodificatore per la traccia, che deve essere H.264. `here` e `there` sono memoria interna dell'app,
    /// una per core, per copiare i quadri nel formato del PPA: le ridà [`Video::close`]. `rest` è la memoria che servirà a chi
    /// guarda per i pezzi scaricati.
    pub fn new(track: &Track, rest: usize, here: &'static mut [u8], there: &'static mut [u8]) -> Result<Self, (Refusal, &'static mut [u8], &'static mut [u8])> {
        let (Codec::Avc { nal_length, .. }, Some(mut d), Some(least)) = (&track.codec, decoder(track), Self::least(track)) else {
            return Err((Refusal::Unsupported, here, there));
        };
        // Prima di prenderla: senza, l'app finirebbe lì.
        if free().is_some_and(|f| least + SPARE + rest > f) {
            rusty_sdk::log!("video: servono {} KB per {} quadri di riferimento, e ce ne sono {}", (least + SPARE + rest) / 1024, d.references(), free().unwrap_or(0) / 1024);
            return Err((Refusal::Memory, here, there));
        }
        let mut other = Mover::new(there, video::copy, video::sync);
        stage::with(|s| s.clear());
        ON.store(true, Ordering::Release);
        SIDE_US.store(0, Ordering::Relaxed);
        SPARE_US.store(0, Ordering::Relaxed);
        LIGHT.store(0, Ordering::Relaxed);
        aside::start(move |side| {
            while ON.load(Ordering::Acquire) {
                match TALK.with(|t| t.todo.pop_front()) {
                    Some((at, job)) => {
                        let done = side.work(|| busy(|| finish(at, job, Some(&mut other), &mut |_, _| {})));
                        TALK.with(|t| t.done.push_back(done));
                        side.ring();
                    }
                    None => side.rest(),
                }
            }
            BACK.with(|b| *b = Some(other.into_room()));
        });
        d.parallel = true;
        d.packed = true;
        d.slim = true;
        d.mover = Some(Mover::new(here, video::copy, video::sync));
        d.relay = true;
        // Tutti i quadri che servono, subito (vedi `Decoder::reserve`); le copie per il PPA anche per i quadri in uscita e
        // quello sullo schermo.
        let t = rusty_sdk::now();
        let d_refs = d.references();
        let (sets, packs) = plan(d.frame_bytes(), d.references(), rest);
        let bytes = d.reserve(sets, packs);
        rusty_sdk::log!("video: {} quadri di riferimento; riservati {sets} quadri e {packs} copie per il PPA, {} KB in {} ms", d.references(), bytes / 1024, (rusty_sdk::now() - t) / 1000);
        Ok(Self {
            d,
            nal_length: *nal_length,
            timescale: track.timescale.max(1) as u64,
            times: Vec::new(),
            first: None,
            out: 0,
            dropped: 0,
            fed: 0,
            stats: Stats::default(),
            packs,
            // Oltre ai riferimenti, uno resta libero per il prossimo.
            queue: sets.saturating_sub(d_refs + 1).clamp(1, 3),
        })
    }

    /// Decodifica un campione di `piece`, il pezzo scaricato (i byte di `moof` + `mdat`).
    pub fn sample(&mut self, piece: &[u8], s: &Sample) {
        let Some(bytes) = piece.get(s.at..s.at + s.len as usize) else { return };
        // Senza un quadro libero la prossima immagine lo prenderebbe dalla memoria, che non ne ha: prima si finisce ciò che
        // è al secondo core, che ne ridà uno.
        while self.d.spare() == 0 && self.out > 0 {
            if !self.help() {
                let t = rusty_sdk::now();
                self.pump(false);
                stage::turn();
                self.stats.wait_us += rusty_sdk::now() - t;
            }
        }
        let t = rusty_sdk::now();
        for nal in rusty_mp4::nals(bytes, self.nal_length) {
            // Una NAL rotta perde un pezzo di quadro, non il video.
            let _ = self.d.nal(nal);
        }
        // Un campione è un'immagine intera.
        self.d.close_picture();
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
            rusty_sdk::log!("video: campione {}, pronti {}, al secondo core {}, nel decodificatore {:?}, memoria in uso {memory} KB", self.fed, self.ahead(), self.out, self.d.held());
        }
    }

    /// Quadri al secondo del video, dalle durate dei campioni letti.
    pub fn fps(&self) -> f32 {
        if self.stats.ticks == 0 { 0.0 } else { self.fed as f32 * self.timescale as f32 / self.stats.ticks as f32 }
    }

    /// Il tempo zero del video, nei tic della traccia, quando non è il primo quadro che esce.
    pub fn count_from(&mut self, zero: i64) {
        self.first = Some(zero);
    }

    /// Butta tutto ciò che è in corso: i prossimi campioni vengono da un altro punto, e cominciano con un quadro chiave. Il
    /// quadro a schermo resta.
    pub fn restart(&mut self) {
        stage::with(|s| s.restart());
        while let Some((at, job)) = TALK.with(|t| t.todo.pop_front()) {
            let done = if job.spare() { job.skip() } else { self.run((at, job)) };
            self.d.done(done);
            self.out -= 1;
        }
        self.d.flush();
        self.pump(true);
        stage::with(|s| s.restart());
        self.times.clear();
        self.pump(false);
    }

    /// Il video è finito: escono anche gli ultimi quadri.
    pub fn end(&mut self) {
        self.d.flush();
        self.pump(true);
    }

    /// Quadri pronti e non ancora mostrati.
    pub fn ahead(&self) -> usize {
        stage::with(|s| s.ready.len())
    }

    /// Quanti quadri possono essere usciti e non ancora mostrati con la memoria riservata: ogni copia per il PPA serve a uno
    /// di loro, oltre a quella del quadro in corso, a quella sullo schermo e a due per chi aspetta il suo turno di uscire.
    pub fn room(&self) -> usize {
        self.packs.saturating_sub(4).max(2)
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
        let Some(job) = TALK.with(|t| t.todo.pop_front()) else { return false };
        let done = self.run(job);
        self.d.done(done);
        self.out -= 1;
        self.pump(false);
        true
    }

    /// Decodifica un'immagine su questo core, guardando intanto se c'è un quadro da mandare a schermo.
    fn run(&mut self, (at, mut job): (u64, Job)) -> Done {
        let t = rusty_sdk::now();
        job.idle = || _ = stage::turn();
        let done = finish(at, job, self.d.mover.as_mut(), &mut |_, _| _ = stage::turn());
        self.stats.helped += 1;
        self.stats.helped_us += rusty_sdk::now() - t;
        done
    }

    /// Quadri già usciti dal buffer di riordino e non ancora mostrati: pronti, in coda nel decodificatore o al secondo
    /// core. Ognuno tiene memoria: chi decodifica si ferma quando sono abbastanza.
    pub fn in_flight(&self) -> usize {
        self.ahead() + self.d.held().1
    }

    /// Quando va mostrato il prossimo quadro, in microsecondi dal primo.
    pub fn due(&self) -> Option<u64> {
        stage::with(|s| s.ready.front().map(|r| r.0))
    }

    /// Dice che ora è nel video (`clock`, microsecondi dal primo quadro) e manda a schermo ciò che è ora di mandare. Da qui in
    /// poi lo si fa anche mentre si decodifica. `still`: il tempo è fermo. `screen` è la misura dello schermo. Vero se ha fatto
    /// qualcosa.
    pub fn show(&mut self, clock: u64, still: bool, screen: (usize, usize)) -> bool {
        let lost = stage::with(|s| {
            let colors = if self.d.bt709 { video::BT709 } else { 0 } | if self.d.full_range { video::FULL } else { 0 };
            s.look = Look { crop: self.d.crop.map(|c| c as usize), colors, screen };
            s.set_clock(clock, still);
            s.skipped
        }) + self.dropped;
        if let Some(l) = self.stats.lost.get_mut((clock / 2_000_000) as usize) {
            *l += (lost - self.stats.counted) as u8;
        }
        self.stats.counted = lost;
        stage::turn()
    }

    /// Da qui in poi i quadri che il PPA ha finito li manda al pannello chi chiama ([`Video::waiting`], [`Video::presented`]),
    /// perché ci disegna sopra; o di nuovo no.
    pub fn by_hand(&mut self, yes: bool) {
        stage::with(|s| s.by_hand = yes);
    }

    /// Un quadro è stato dato al PPA e aspetta chi lo mandi al pannello.
    pub fn waiting(&self) -> bool {
        stage::with(|s| s.waiting())
    }

    /// Ridà al PPA il quadro che c'è a schermo, per disegnarci sopra altro.
    pub fn again(&mut self) {
        stage::with(|s| s.again());
    }

    /// Un quadro è già andato a schermo, e il rettangolo che occupa.
    pub fn showing(&self) -> bool {
        stage::with(|s| s.showing())
    }

    /// Quando [`Video::show`] ha qualcosa da fare prima del prossimo quadro (tempo della scheda).
    pub fn wake(&self) -> Option<u64> {
        stage::with(|s| s.wake())
    }

    /// Quadri mostrati e saltati.
    pub fn counts(&self) -> (u32, u32) {
        stage::with(|s| (s.drawn, s.skipped))
    }

    /// Microsecondi dal primo quadro.
    fn us(&self, t: i64) -> u64 {
        (t - self.first.unwrap_or(t)).max(0) as u64 * 1_000_000 / self.timescale
    }

    /// Passa al secondo core le immagini che può fare lui, raccoglie quelle fatte, e mette in fila i quadri usciti.
    /// Con `all` aspetta anche le ultime.
    fn pump(&mut self, all: bool) {
        let back = stage::with(|s| core::mem::take(&mut s.back));
        back.into_iter().for_each(|f| self.d.recycle(f));
        while let Some(job) = self.d.job() {
            // Il lavoro è del campione appena dato.
            let at = self.times.last().map_or(0, |&t| self.us(t));
            TALK.with(|t| t.todo.push_back((at, job)));
            self.out += 1;
            self.stats.sent += 1;
            aside::ring();
        }
        loop {
            for done in TALK.with(|t| core::mem::take(&mut t.done)) {
                self.d.done(done);
                self.out -= 1;
            }
            if self.out <= self.queue && !(all && self.out > 0) {
                break;
            }
            // Il secondo core ne ha abbastanza: la prossima la si fa qui.
            if let Some(job) = TALK.with(|t| t.todo.pop_front()) {
                let done = self.run(job);
                self.d.done(done);
                self.out -= 1;
            } else {
                let t = rusty_sdk::now();
                stage::turn();
                self.stats.wait_us += rusty_sdk::now() - t;
            }
        }
        while let Some(frame) = self.d.take() {
            let Some(i) = (0..self.times.len()).min_by_key(|&i| self.times[i]) else {
                self.d.recycle(frame);
                continue;
            };
            let t = self.times.swap_remove(i);
            if frame.dropped {
                self.dropped += 1;
                self.d.recycle(frame);
                continue;
            }
            self.first.get_or_insert(t);
            let us = self.us(t);
            stage::with(|s| s.ready.push_back((us, frame)));
        }
    }
}

impl Video {
    /// Chiude il video: il secondo core finisce l'immagine che ha e torna a comporre lo schermo. Ridà la memoria interna
    /// dei due core.
    pub fn close(mut self) -> (&'static mut [u8], &'static mut [u8]) {
        stage::with(|s| s.clear());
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
