//! Un video che si guarda, dall'inizio alla fine: prende i pezzi da una [`Source`] (la rete per YouTube, la microSD per i
//! file), li dà a [`Video`] e [`Audio`], e porta i quadri a schermo al loro tempo, con sopra i comandi dell'app se ci sono.
//!
//! Il tempo lo dà il suono: i quadri vanno a schermo quando il suono che si sente arriva al loro tempo. Senza suono (manca, o
//! è finito) lo dà l'orologio della scheda.

use crate::{Audio, Video, stage, video};
use alloc::{string::String, vec::Vec};
use core::ops::Deref;
use rusty_mp4::{Sample, Track};
use rusty_sdk::{BAND, Picture, Screen, abi::FRAMES, files::Task, log, now};

/// Quadri pronti prima di partire, o quanti ce ne stanno se la memoria è poca. Poi se ne tengono pronti quanti la memoria riservata ne permette ([`Video::room`]).
const START_AHEAD: usize = 4;
/// Il suono pronto che si tiene (in attesa e sul nastro, che ne tiene al più un secondo), e quello per partire.
const SOUND_AHEAD_US: u64 = 700_000;
const SOUND_START_US: u64 = 200_000;

/// Da dove arriva una traccia, un pezzo alla volta.
pub trait Source {
    /// Il posto di un pezzo: due per traccia, presi all'inizio e poi solo riusati. Prenderne uno nuovo ogni volta frammentava
    /// la memoria fino a finirla.
    type Room: Deref<Target = [u8]>;
    /// Ciò che torna dalla richiesta di un pezzo.
    type Got;
    /// Il pezzo dopo si comincia a chiedere quando restano da decodificare meno di tanti microsecondi.
    const BEFORE_US: u64;

    fn track(&self) -> &Track;
    fn room(&self) -> Self::Room;
    /// Ci sono altri pezzi da chiedere.
    fn more(&self) -> bool;
    /// Chiede il pezzo dopo, nel posto `room` se ce n'è uno libero.
    fn fetch(&mut self, room: Option<Self::Room>) -> Task<Self::Got>;
    /// Che cosa è arrivato: il pezzo e i suoi campioni. `None` se è andata male: se [`Source::more`] resta vero si riprova.
    /// `how` dice com'è andata, per il registro.
    fn arrived(&mut self, got: Self::Got, how: Trip) -> Option<(Self::Room, Vec<Sample>)>;
    /// Non è finita: qualcuno non lascia andare oltre.
    fn blocked(&self) -> bool {
        false
    }
}

/// Una richiesta: quanto ci ha messo, quanto restava da decodificare all'arrivo, e quante volte si è guardato se c'era.
#[derive(Clone, Copy, Debug)]
pub struct Trip {
    pub took_us: u64,
    pub left_us: u64,
    pub polls: u32,
}

/// Un pezzo arrivato e il prossimo campione da decodificare.
struct Piece<R> {
    room: R,
    samples: Vec<Sample>,
    next: usize,
}

/// Una traccia: il pezzo che si decodifica e quello già arrivato dopo.
struct Flow<S: Source> {
    source: S,
    rooms: Vec<S::Room>,
    now: Option<Piece<S::Room>>,
    queued: Option<Piece<S::Room>>,
}

impl<S: Source> Flow<S> {
    fn new(source: S) -> Self {
        let rooms = (0..2).map(|_| source.room()).collect();
        Self { source, rooms, now: None, queued: None }
    }

    /// Microsecondi ancora da decodificare nei pezzi arrivati.
    fn left_us(&self) -> u64 {
        let ticks: u64 = [&self.now, &self.queued].into_iter().flatten().map(|p| p.samples[p.next..].iter().map(|s| s.duration as u64).sum::<u64>()).sum();
        ticks * 1_000_000 / self.source.track().timescale.max(1) as u64
    }

    /// Vuole il pezzo dopo: c'è posto e quello che ha sta per finire.
    fn hungry(&self) -> bool {
        self.queued.is_none() && self.source.more() && self.left_us() < S::BEFORE_US
    }

    fn arrived(&mut self, got: S::Got, how: Trip) {
        let p = self.source.arrived(got, how).map(|(room, samples)| Piece { room, samples, next: 0 });
        if p.is_some() {
            if self.now.is_none() { self.now = p } else { self.queued = p }
        }
    }

    /// Il prossimo campione, dentro i byte di [`Flow::bytes`]; i pezzi finiti ridanno il loro posto.
    fn next(&mut self) -> Option<Sample> {
        loop {
            let p = self.now.as_mut()?;
            if let Some(s) = p.samples.get(p.next) {
                p.next += 1;
                return Some(*s);
            }
            let done = core::mem::replace(&mut self.now, self.queued.take());
            self.rooms.extend(done.map(|p| p.room));
        }
    }

    fn bytes(&self) -> &[u8] {
        self.now.as_ref().map_or(&[], |p| &p.room)
    }

    /// Non ha più niente da dare.
    fn empty(&self) -> bool {
        self.now.as_ref().is_none_or(|p| p.next >= p.samples.len()) && self.queued.is_none()
    }

    /// Butta i pezzi arrivati, per ricominciare da un altro punto.
    fn forget(&mut self) {
        let old = [self.now.take(), self.queued.take()];
        self.rooms.extend(old.into_iter().flatten().map(|p| p.room));
    }
}

/// Il suono in corso.
struct Sound<S: Source> {
    flow: Flow<S>,
    audio: Audio,
    /// È finito prima del video: il tempo lo dà la scheda.
    over: bool,
}

/// I comandi da mettere sopra il video: il disegno, che trova sotto di sé il quadro, e un bit per ogni fascia che tocca.
#[derive(Clone, Copy)]
pub struct Cover<'a> {
    pub picture: &'a dyn Picture,
    pub bands: u128,
}

/// Le fasce che toccano le righe da `from` a `to` (esclusa), per [`Cover::bands`].
pub const fn bands(from: usize, to: usize) -> u128 {
    let (a, b) = (from / BAND, to.div_ceil(BAND));
    if b >= 128 { u128::MAX << a } else { ((1 << b) - 1) & (u128::MAX << a) }
}

/// Il video in corso.
pub struct Player<S: Source> {
    flow: Flow<S>,
    pub video: Video,
    sound: Option<Sound<S>>,
    fetching: Option<Task<S::Got>>,
    /// Il pezzo che si chiede è del suono; quando si è chiesto, e quante volte si è guardato se era arrivato.
    for_sound: bool,
    fetch_began: u64,
    polls: u32,
    pub starved_us: u64,
    starved_since: Option<u64>,
    /// Da quando va (tempo della scheda), e il tempo del video a quel momento: senza suono l'orologio conta da lì, e se è
    /// fermo è quello il suo tempo.
    start: Option<u64>,
    shift: u64,
    paused: bool,
    ended: bool,
    began: u64,
    hand: Hand,
}

/// Il fondo nero, prima che il PPA ci metta sopra il quadro.
struct Black;

impl Picture for Black {
    fn paint(&self, rows: &mut [u16], _: usize, _: usize) {
        rows.fill(0);
    }
}

/// Il quadro che c'è già nel framebuffer, il nero intorno, e i comandi.
struct Dressed<'a> {
    cover: Option<Cover<'a>>,
    /// Il rettangolo del quadro: colonne e righe.
    frame: [usize; 4],
}

impl Picture for Dressed<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y0: usize) {
        let [x, y, w, h] = self.frame;
        for (r, row) in rows.chunks_exact_mut(width).enumerate() {
            if (y..y + h).contains(&(y0 + r)) {
                row[..x].fill(0);
                row[x + w..].fill(0);
            } else {
                row.fill(0);
            }
        }
        if let Some(c) = &self.cover
            && c.bands >> (y0 / BAND) & 1 == 1
        {
            c.picture.paint(rows, width, y0);
        }
    }
}

/// Chi mette i comandi sopra ai quadri, e li manda a schermo.
#[derive(Clone, Copy)]
pub struct Hand {
    /// Le fasce di ogni framebuffer dove c'è altro oltre al quadro, da ripulire: i comandi di prima, o tutto all'inizio.
    stains: [u128; FRAMES],
    /// I quadri su cui si sono disegnati, e quanto ci si è messo.
    pub dressed: u32,
    pub dressed_us: u64,
}

impl Default for Hand {
    fn default() -> Self {
        Self { stains: [u128::MAX; FRAMES], dressed: 0, dressed_us: 0 }
    }
}

impl Hand {
    /// Il quadro che il PPA ha ingrandito, nel rettangolo `frame` dello schermo (`x`, `y`, larghezza, altezza): gli mette sopra i
    /// comandi e lo manda.
    pub fn dress(&mut self, screen: &mut Screen, cover: Option<Cover>, frame: [usize; 4]) {
        let t = now();
        let back = screen.back_index();
        let new = cover.map_or(0, |c| c.bands);
        let todo = new | self.stains[back];
        if todo != 0 {
            screen.over(&Dressed { cover, frame }, (0..screen.bands()).filter(|b| todo >> b & 1 == 1));
            self.dressed += 1;
        }
        self.dressed_us += now() - t;
        self.stains[back] = new;
        screen.show();
        self.clean(screen);
    }

    /// Lo stesso, col quadro del lettore.
    fn dress_stage(&mut self, screen: &mut Screen, cover: Option<Cover>) {
        let Some(frame) = stage::with(|s| s.frame()) else { return };
        self.dress(screen, cover, frame);
        stage::with(|s| s.presented());
    }

    /// Il primo giro di ogni framebuffer: via l'interfaccia che c'era, prima che il PPA ci metta un quadro.
    pub fn clean(&mut self, screen: &mut Screen) {
        let stains = &mut self.stains[screen.back_index()];
        if *stains == u128::MAX {
            screen.draw(&Black, 0..screen.bands());
            *stains = 0;
        }
    }
}

impl<S: Source> Player<S> {
    /// `video` è pronto per la traccia di `source`. Il suono che non si sa leggere non c'è.
    pub fn new(source: S, sound: Option<S>, video: Video) -> Self {
        let sound = sound.and_then(|s| {
            let t = now();
            let audio = Audio::new(s.track());
            log!("player: suono pronto in {} ms", (now() - t) / 1000);
            if audio.is_none() {
                log!("player: il suono non è AAC-LC che si sappia leggere: si guarda senza");
            }
            Some(Sound { audio: audio?, flow: Flow::new(s), over: false })
        });
        Self {
            flow: Flow::new(source),
            video,
            sound,
            fetching: None,
            for_sound: false,
            fetch_began: 0,
            polls: 0,
            starved_us: 0,
            starved_since: None,
            start: None,
            shift: 0,
            paused: false,
            ended: false,
            began: now(),
            hand: Hand::default(),
        }
    }

    /// Fa partire la richiesta del pezzo dopo, della traccia che ne ha più bisogno.
    fn fetch(&mut self, t: u64) {
        if self.fetching.is_some() {
            return;
        }
        let video = self.flow.hungry().then(|| self.flow.left_us());
        let sound = self.sound.as_ref().and_then(|s| s.flow.hungry().then(|| s.flow.left_us()));
        self.for_sound = match (video, sound) {
            (Some(v), Some(s)) => s < v,
            (Some(_), None) => false,
            (None, Some(_)) => true,
            (None, None) => return,
        };
        let flow = if self.for_sound { &mut self.sound.as_mut().unwrap().flow } else { &mut self.flow };
        let room = flow.rooms.pop();
        self.fetching = Some(flow.source.fetch(room));
        self.fetch_began = t;
    }

    /// Il pezzo arrivato (o no).
    fn arrived(&mut self, t: u64) {
        self.polls += self.fetching.is_some() as u32;
        let Some(got) = rusty_sdk::files::poll(&mut self.fetching) else { return };
        let flow = match (self.for_sound, &mut self.sound) {
            (false, _) => &mut self.flow,
            (true, Some(s)) => &mut s.flow,
            (true, None) => return,
        };
        let how = Trip { took_us: t - self.fetch_began, left_us: flow.left_us(), polls: core::mem::take(&mut self.polls) };
        flow.arrived(got, how);
    }

    /// Prende i pezzi, decodifica e dice quando va mostrato il prossimo quadro (tempo della scheda). `None` a video finito.
    pub fn work(&mut self) -> Option<u64> {
        let t = now();
        self.arrived(t);
        self.fetch(t);
        // Prima il suono, che costa poco ed è l'orologio: se il nastro si vuota si ferma tutto. Pronto un po' prima, e sul
        // nastro da quando parte il video.
        if let Some(s) = self.sound.as_mut() {
            while s.audio.ahead_us() < SOUND_AHEAD_US && now() - t < 30_000 {
                let Some(x) = s.flow.next() else { break };
                s.audio.sample(s.flow.bytes(), &x);
            }
            s.audio.feed();
        }
        // Si decodifica finché ci sono abbastanza quadri pronti, ma senza tenere ferma l'app più di 40 ms. Coi comandi sopra i
        // quadri li manda a schermo l'app: un'immagine alla volta, e poi tocca a lei.
        let most = self.video.room();
        let enough = if self.start.is_some() { most } else { START_AHEAD.min(most) };
        let patience = if self.video.waiting() { 0 } else { 40_000 };
        self.video.collect();
        while self.video.ahead() < enough && self.video.in_flight() < most && now() - t <= patience {
            let Some(s) = self.flow.next() else { break };
            self.video.sample(self.flow.bytes(), &s);
            if self.video.waiting() {
                break;
            }
        }
        let video_fetching = self.fetching.is_some() && !self.for_sound;
        if self.flow.empty() && !video_fetching && !self.flow.source.more() && !self.ended {
            self.ended = true;
            self.video.end();
        }
        let sound_fetching = self.fetching.is_some() && self.for_sound;
        if let Some(s) = self.sound.as_mut().filter(|s| !s.over) {
            s.audio.feed();
            if s.flow.empty() && !sound_fetching && !s.flow.source.more() && s.audio.ahead_us() == 0 {
                log!("player: suono {}: {}", if s.flow.source.blocked() { "rifiutato" } else { "finito" }, Self::sound_line(&s.audio));
                let clock = self.clock();
                self.sound.as_mut().unwrap().over = true;
                self.shift = clock;
                self.start = self.start.map(|_| now());
            }
        }
        // Senza campioni da decodificare, si aspettano i pezzi.
        let hungry = self.flow.empty() && !self.ended;
        match (hungry, self.starved_since) {
            (true, None) => self.starved_since = Some(t),
            (false, Some(s)) => {
                self.starved_us += t - s;
                self.starved_since = None;
            }
            _ => {}
        }
        // Il tempo che resta prima del prossimo quadro lo si passa ad aiutare il secondo core.
        while now() - t < 30_000 && !self.video.waiting() && self.video.help() {}
        let due = self.video.due();
        let silent = self.sound.as_ref().is_none_or(|s| s.over);
        if due.is_none() && self.ended && silent {
            return None;
        }
        if self.start.is_none() {
            let sound_ready = self.sound.as_ref().is_none_or(|s| s.audio.ahead_us() >= SOUND_START_US || (s.flow.empty() && !s.flow.source.more()));
            // Fermi dopo un salto basta il quadro d'arrivo.
            let enough = if self.paused { due.is_some() } else { self.video.ahead() >= START_AHEAD.min(self.video.room()) && sound_ready };
            if enough || (self.ended && due.is_some()) {
                log!("player: primo quadro dopo {} ms, {}", (now() - self.began) / 1000, if self.sound.is_some() { "col suono" } else { "senza suono" });
                self.start = Some(now());
                if !self.paused
                    && let Some(s) = self.sound.as_mut()
                {
                    s.audio.play();
                    s.audio.feed();
                }
            } else {
                return Some(t + 5_000);
            }
        }
        if self.paused {
            // Finché ci sono pezzi in viaggio si torna a vedere; poi non c'è fretta.
            return Some(now() + if self.fetching.is_some() || self.video.ahead() < self.video.room() { 10_000 } else { 100_000 });
        }
        let clock = self.clock();
        Some(due.map_or(t + 5_000, |d| now() + d.saturating_sub(clock)))
    }

    /// Porta a schermo il quadro che è ora di mostrare. `cover`: i comandi, se si vedono; `fresh`: sono cambiati da soli. Dice
    /// fino a quando non c'è altro da fare qui (tempo della scheda), o `None` se ha fatto qualcosa.
    ///
    /// Senza comandi i quadri vanno a schermo anche nel mezzo di una decodifica ([`crate::stage`]); coi comandi, che si
    /// disegnano sul quadro dopo che il PPA ha finito e prima di mandarlo, anche, se si lavora con [`Player::work_under`].
    pub fn present(&mut self, screen: &mut Screen, cover: Option<Cover>, fresh: bool) -> Option<u64> {
        if self.start.is_none() && !self.video.showing() {
            return Some(u64::MAX);
        }
        let by_hand = self.by_hand(cover);
        if !self.video.waiting() {
            self.hand.clean(screen);
        }
        let mut did = false;
        if self.start.is_some() {
            did = self.video.show(self.clock(), self.paused, screen.size());
        }
        if fresh && by_hand && (self.paused || self.start.is_none()) {
            self.video.again();
        }
        if self.video.waiting() {
            let wake = self.video.wake().unwrap_or(0);
            if now() < wake {
                return Some(wake);
            }
            self.hand.dress_stage(screen, cover);
            return None;
        }
        if did { None } else { Some(self.video.wake().unwrap_or(u64::MAX)) }
    }

    /// I quadri li manda chi ci disegna sopra, invece di partire da soli.
    fn by_hand(&mut self, cover: Option<Cover>) -> bool {
        let by_hand = cover.is_some() || self.hand.stains != [0; FRAMES];
        self.video.by_hand(by_hand);
        by_hand
    }

    /// [`Player::work`] coi comandi in vista: i quadri che è ora di mostrare escono, coi comandi sopra, anche mentre si decodifica.
    pub fn work_under(&mut self, screen: &mut Screen, cover: Option<Cover>) -> Option<u64> {
        if !self.by_hand(cover) || self.video.waiting() || !self.started() {
            return self.work();
        }
        let mut hand = self.hand;
        let due = stage::dressing(&mut || hand.dress_stage(screen, cover), || self.work());
        self.hand = hand;
        due
    }

    /// Da dove arriva il video.
    pub fn source(&self) -> &S {
        &self.flow.source
    }

    /// Il primo quadro è pronto: da qui lo schermo è del video.
    pub fn started(&self) -> bool {
        self.start.is_some() || self.video.showing()
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Si ferma dov'è.
    pub fn pause(&mut self) {
        if !self.paused {
            self.shift = self.clock();
            self.paused = true;
            if let Some(s) = self.sound.as_mut() {
                s.audio.pause();
            }
        }
    }

    pub fn resume(&mut self) {
        if core::mem::take(&mut self.paused) && self.start.is_some() {
            self.start = Some(now());
            if let Some(s) = self.sound.as_mut().filter(|s| !s.over) {
                s.audio.play();
                s.audio.feed();
            }
        }
    }

    /// Le tracce ricominciano da un altro punto: `video` e `sound` ci portano le loro sorgenti. `at` è l'istante del primo
    /// quadro che arriverà; `sound` dice quello del suo primo blocco. Il quadro a schermo resta finché non c'è quello.
    pub fn jump(&mut self, at: u64, video: impl FnOnce(&mut S), sound: impl FnOnce(&mut S) -> i64) {
        self.fetching = None;
        self.video.restart();
        self.flow.forget();
        video(&mut self.flow.source);
        if let Some(s) = self.sound.as_mut() {
            s.flow.forget();
            let from = sound(&mut s.flow.source);
            s.audio.restart(from, at);
            s.over = false;
        }
        (self.start, self.shift, self.ended, self.starved_since, self.began) = (None, at, false, None, now());
    }

    /// Il tempo del video in microsecondi: quello del suono che si sente, o della scheda.
    pub fn clock(&self) -> u64 {
        match (&self.sound, self.start) {
            (_, None) => self.shift,
            _ if self.paused => self.shift,
            (Some(s), Some(_)) if !s.over => s.audio.clock(),
            (_, Some(start)) => self.shift + (now() - start),
        }
    }

    /// Chi dà il video non lascia andare oltre.
    pub fn blocked(&self) -> bool {
        self.flow.source.blocked()
    }

    fn sound_line(a: &Audio) -> String {
        let n = a.frames.max(1) as u64;
        alloc::format!(
            "{} blocchi, decodifica {} µs l'uno (il più breve {}), a 48 kHz {} µs (il più breve {}{}), {} rotti, nastro vuoto {} volte",
            a.frames,
            a.decode_us / n,
            a.decode_least,
            a.resample_us / n,
            a.resample_least,
            if a.vector() { ", vettoriale" } else { "" },
            a.broken,
            a.dry
        )
    }

    /// Una riga per il registro: quadri mostrati e saltati, tempo.
    pub fn report(&self) -> String {
        let (v, s) = (&self.video, &self.video.stats);
        let (drawn, skipped) = v.counts();
        alloc::format!(
            "{} quadri mostrati, {} saltati e {} non decodificati in {} s, {} ms senza dati{}; video a {:.2} quadri al secondo; decodifica qui {} ms, {} immagini al secondo core, {} riprese qui in {} ms",
            drawn,
            skipped,
            v.dropped,
            self.clock() / 1_000_000,
            self.starved_us / 1000,
            if self.blocked() { ", fermato da chi lo dà" } else { "" },
            v.fps(),
            s.here_us / 1000,
            s.sent,
            s.helped,
            s.helped_us / 1000
        )
    }

    /// Una riga per il registro: come si sono divisi il lavoro i due core, e quando si sono persi i quadri.
    pub fn load_report(&self) -> String {
        let (s, side) = (&self.video.stats, video::side_us());
        let lost = &s.lost[..(self.clock() as usize / 2_000_000 + 1).min(s.lost.len())];
        alloc::format!("secondo core al lavoro {} ms, atteso {} ms; {} in fretta; comandi su {} quadri in {} ms; persi ogni 2 s {lost:?}", side / 1000, s.wait_us / 1000, video::light(), self.hand.dressed, self.hand.dressed_us / 1000)
    }

    /// Una riga per il registro sul suono (il registro taglia le righe lunghe).
    pub fn sound_report(&self) -> String {
        self.sound.as_ref().map_or(String::from("nessuno"), |s| Self::sound_line(&s.audio))
    }
}
