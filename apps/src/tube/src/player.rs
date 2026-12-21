//! Il lettore a tutto schermo: scarica i pezzi del video e del suono, uno alla volta, mentre guarda; li dà a
//! `rusty_play::Video` e `rusty_play::Audio`, e mostra i quadri al loro tempo col PPA. Un tocco lo chiude.
//!
//! Il tempo lo dà il suono: i quadri vanno a schermo quando il suono che si sente arriva al loro tempo. Senza suono (il
//! flusso manca, o si è fermato), lo dà l'orologio della scheda, dal primo quadro.

use alloc::{string::String, vec::Vec};
use rusty_mp4::{Index, Sample, Track};
use rusty_play::{Audio, Video};
use rusty_sdk::{files::Task, log, now};
use rusty_tube::watch::Stream;
use rusty_web::{Error, Options, net::Net};

/// Quadri pronti prima di partire. Poi se ne tengono pronti quanti la memoria riservata ne permette
/// ([`rusty_play::Video::room`]).
const START_AHEAD: usize = 4;
/// Il posto più grande che si prende per un pezzo: oltre, il pezzo se ne fa uno da sé.
const ROOM_MOST: usize = 1 << 20;
/// Il pezzo dopo si comincia a scaricare quando quello in corso ha meno di tanto da decodificare.
const FETCH_BEFORE_US: u64 = 3_600_000;
/// Il suono pronto che si tiene (in attesa e sul nastro, che ne tiene al più un secondo), e quello per partire.
const SOUND_AHEAD_US: u64 = 700_000;
const SOUND_START_US: u64 = 200_000;

/// La memoria dell'app in uso e in tutto, in KB, per il registro.
pub fn memory() -> alloc::string::String {
    #[cfg(target_os = "none")]
    {
        let (used, total) = rusty_sdk::memory();
        alloc::format!("{} KB su {} KB", used / 1024, total / 1024)
    }
    #[cfg(not(target_os = "none"))]
    alloc::string::String::new()
}

/// Scarica i byte da `from` a `to` compresi del flusso.
async fn bytes(s: Stream, from: u64, to: u64) -> Result<Vec<u8>, Error> {
    piece(s, from, to, Vec::new()).await.map_err(|e| e.0)
}

/// Come [`bytes`]; l'errore dice anche il codice della risposta (0 se non c'è stata).
/// Il corpo va in `room`, se basta.
async fn piece(s: Stream, from: u64, to: u64, room: Vec<u8>) -> Result<Vec<u8>, (Error, u16)> {
    let room = rusty_web::Room(core::cell::Cell::new(room));
    let o = Options { accept: "*/*", most: (to - from + 1) as usize + 4096, patience: 30_000_000, room: Some(&room), ..Options::default() };
    let r = rusty_web::get(&mut Net::web(), &s.piece(from, to), &o).await.map_err(|e| (e, 0))?;
    if r.status() != 200 && r.status() != 206 {
        return Err((Error::Strange, r.status()));
    }
    Ok(r.body)
}

/// La testa di un flusso e l'indice dei pezzi.
async fn head(s: &Stream) -> Result<(Track, Index), Error> {
    let (Some(init), Some(index)) = (s.init, s.index) else { return Err(Error::Strange) };
    let head = bytes(s.clone(), init.0, init.1).await?;
    let track = rusty_mp4::track(&head).map_err(|_| Error::Strange)?;
    let sidx = bytes(s.clone(), index.0, index.1).await?;
    let index = rusty_mp4::index(&sidx, index.0).map_err(|_| Error::Strange)?;
    Ok((track, index))
}

/// Pronti a guardare: la testa e l'indice del video, e del suono se c'è.
pub struct Ready {
    pub track: Track,
    pub index: Index,
    pub sound: Option<(Stream, Track, Index)>,
}

/// Il posto per i pezzi di un flusso: il più lungo, fino a [`ROOM_MOST`].
fn longest(index: &Index) -> usize {
    index.pieces.iter().map(|p| p.len as usize).max().unwrap_or(0).min(ROOM_MOST)
}

impl Ready {
    /// La memoria per i pezzi del video e del suono: due per flusso ([`Flow::new`]).
    pub fn rooms(&self) -> usize {
        2 * (longest(&self.index) + self.sound.as_ref().map_or(0, |s| longest(&s.2)))
    }
}

/// Le teste e gli indici del video e del suono. Senza suono si guarda lo stesso.
pub async fn prepare(video: Stream, sound: Option<Stream>) -> Result<Ready, Error> {
    let t = now();
    let (track, index) = head(&video).await?;
    let sound = match sound {
        Some(s) => match head(&s).await {
            Ok((track, index)) => Some((s, track, index)),
            Err(e) => {
                log!("player: il suono non si prepara ({e:?}): si guarda senza");
                None
            }
        },
        None => None,
    };
    log!(
        "player: {}x{} a {} kbit/s, {} pezzi; suono {}; teste e indici in {} ms, memoria {}",
        video.width,
        video.height,
        video.bitrate / 1000,
        index.pieces.len(),
        sound.as_ref().map_or(String::from("no"), |(s, _, i)| alloc::format!("a {} kbit/s in {} pezzi", s.bitrate / 1000, i.pieces.len())),
        (now() - t) / 1000,
        memory()
    );
    Ok(Ready { track, index, sound })
}

/// Un pezzo scaricato e il prossimo campione da decodificare.
struct Piece {
    bytes: Vec<u8>,
    samples: Vec<Sample>,
    next: usize,
}

/// Un flusso a pezzi: quello che si decodifica, quello già arrivato dopo, e il prossimo da scaricare.
struct Flow {
    stream: Stream,
    track: Track,
    index: Index,
    want: usize,
    /// I posti per i pezzi, presi all'inizio prima dei quadri: con la rete veloce un pezzo nuovo arriva mentre si
    /// decodifica il vecchio, e prenderne uno nuovo ogni volta (fino a 500 KB) frammentava la memoria fino a finirla.
    rooms: Vec<Vec<u8>>,
    now: Option<Piece>,
    queued: Option<Piece>,
    /// Il server ha rifiutato un pezzo (403): si va fin lì.
    blocked: bool,
}

impl Flow {
    fn new(stream: Stream, track: Track, index: Index) -> Self {
        // Due pezzi: quello che si decodifica e quello che arriva.
        let most = longest(&index);
        let rooms = (0..2).map(|_| Vec::with_capacity(most)).collect();
        Self { stream, track, index, want: 0, rooms, now: None, queued: None, blocked: false }
    }

    /// Ci sono pezzi da scaricare.
    fn more(&self) -> bool {
        !self.blocked && self.want < self.index.pieces.len()
    }

    /// Microsecondi ancora da decodificare nei pezzi arrivati.
    fn left_us(&self) -> u64 {
        let ticks: u64 = [&self.now, &self.queued].into_iter().flatten().map(|p| p.samples[p.next..].iter().map(|s| s.duration as u64).sum::<u64>()).sum();
        ticks * 1_000_000 / self.track.timescale.max(1) as u64
    }

    /// Vuole il pezzo dopo: c'è posto e quello che ha sta per finire.
    fn hungry(&self) -> bool {
        self.queued.is_none() && self.more() && self.left_us() < FETCH_BEFORE_US
    }

    fn fetch(&mut self) -> Task<Result<Vec<u8>, (Error, u16)>> {
        let p = &self.index.pieces[self.want];
        let room = self.rooms.pop().unwrap_or_default();
        self.want += 1;
        alloc::boxed::Box::pin(piece(self.stream.clone(), p.at, p.at + p.len as u64 - 1, room))
    }

    fn arrived(&mut self, bytes: Vec<u8>) {
        let p = rusty_mp4::samples(&bytes, &self.track).ok().map(|samples| Piece { bytes, samples, next: 0 });
        if self.now.is_none() { self.now = p } else { self.queued = p }
    }

    /// Il prossimo campione, dentro i byte di [`Flow::bytes`]; i pezzi finiti ridanno il loro posto.
    fn next(&mut self) -> Option<Sample> {
        loop {
            let p = self.now.as_mut()?;
            if p.next < p.samples.len() {
                p.next += 1;
                return Some(p.samples[p.next - 1].clone());
            }
            let done = core::mem::replace(&mut self.now, self.queued.take());
            self.rooms.extend(done.map(|p| p.bytes));
        }
    }

    fn bytes(&self) -> &[u8] {
        self.now.as_ref().map_or(&[], |p| &p.bytes)
    }

    /// Non ha più niente da dare.
    fn empty(&self) -> bool {
        self.now.as_ref().is_none_or(|p| p.next >= p.samples.len()) && self.queued.is_none()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Which {
    Video,
    Sound,
}

/// Il suono in corso.
struct Sound {
    flow: Flow,
    audio: Audio,
}

/// Il video in corso.
pub struct Play {
    flow: Flow,
    pub video: Video,
    sound: Option<Sound>,
    fetching: Option<Task<Result<Vec<u8>, (Error, u16)>>>,
    /// Di chi è il pezzo che si scarica.
    fetching_which: Which,
    /// YouTube ha rifiutato un pezzo del video (403).
    pub blocked: bool,
    /// Quando è partito lo scaricamento in corso, e quante volte si è guardato se era arrivato.
    fetch_began: u64,
    polls: u32,
    pub starved_us: u64,
    starved_since: Option<u64>,
    /// Quando si è mostrato il primo quadro (tempo della scheda), e il tempo del video a quel momento: senza suono
    /// l'orologio conta da lì.
    start: Option<u64>,
    shift: u64,
    ended: bool,
    /// Quadri neri ancora da disegnare per pulire lo schermo dall'interfaccia (due schermi e uno di scorta).
    pub black: u8,
    began: u64,
}

impl Play {
    pub fn new(stream: Stream, ready: Ready, video: Video) -> Self {
        let sound = ready.sound.and_then(|(s, track, index)| {
            let t = now();
            let audio = Audio::new(&track);
            log!("player: suono pronto in {} ms", (now() - t) / 1000);
            if audio.is_none() {
                log!("player: il suono non è AAC-LC che si sappia leggere: si guarda senza");
            }
            Some(Sound { audio: audio?, flow: Flow::new(s, track, index) })
        });
        Self {
            flow: Flow::new(stream, ready.track, ready.index),
            video,
            sound,
            blocked: false,
            fetching: None,
            fetching_which: Which::Video,
            fetch_began: 0,
            polls: 0,
            starved_us: 0,
            starved_since: None,
            start: None,
            shift: 0,
            ended: false,
            black: 3,
            began: now(),
        }
    }

    /// Il suono non c'è più: l'orologio passa alla scheda, da dove era arrivato.
    fn drop_sound(&mut self, why: &str) {
        let clock = self.clock();
        if let Some(s) = self.sound.take() {
            log!("player: suono finito ({why}): {}", Self::sound_line(&s.audio));
        }
        if self.start.is_some() {
            self.start = Some(now());
            self.shift = clock;
        }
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

    /// Fa partire lo scaricamento del pezzo dopo, del flusso che ne ha più bisogno.
    fn fetch(&mut self, t: u64) {
        if self.fetching.is_some() {
            return;
        }
        let video = self.flow.hungry().then(|| self.flow.left_us());
        let sound = self.sound.as_ref().and_then(|s| s.flow.hungry().then(|| s.flow.left_us()));
        let which = match (video, sound) {
            (Some(v), Some(s)) => if s < v { Which::Sound } else { Which::Video },
            (Some(_), None) => Which::Video,
            (None, Some(_)) => Which::Sound,
            (None, None) => return,
        };
        let task = match which {
            Which::Video => self.flow.fetch(),
            Which::Sound => self.sound.as_mut().unwrap().flow.fetch(),
        };
        self.fetching = Some(task);
        self.fetching_which = which;
        self.fetch_began = t;
    }

    /// Il pezzo arrivato (o no).
    fn arrived(&mut self, t: u64) {
        self.polls += self.fetching.is_some() as u32;
        let Some(r) = rusty_sdk::files::poll(&mut self.fetching) else { return };
        let which = self.fetching_which;
        let name = if which == Which::Video { "pezzo" } else { "suono" };
        let Some(flow) = (match which {
            Which::Video => Some(&mut self.flow),
            Which::Sound => self.sound.as_mut().map(|s| &mut s.flow),
        }) else {
            return;
        };
        match r {
            Ok(b) => {
                log!("player: {name} {} di {} KB in {} ms, ne restavano {} ms, {} giri; memoria {}", flow.want - 1, b.len() / 1024, (t - self.fetch_began) / 1000, flow.left_us() / 1000, core::mem::take(&mut self.polls), memory());
                flow.arrived(b);
            }
            Err((_, 403)) => {
                log!("player: {name} {} rifiutato (403): YouTube non lascia andare oltre", flow.want - 1);
                flow.blocked = true;
                if which == Which::Video {
                    self.blocked = true;
                }
            }
            Err(e) => {
                log!("player: {name} {} non arrivato: {:?} ({}), si riprova", flow.want - 1, e.0, e.1);
                flow.want -= 1;
            }
        }
    }

    /// Scarica, decodifica e dice quando va mostrato il prossimo quadro (tempo della scheda). `None` a video finito.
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
        // Si decodifica finché ci sono abbastanza quadri pronti, ma senza tenere ferma l'app più di 40 ms.
        let most = self.video.room();
        let enough = if self.start.is_some() { most } else { START_AHEAD };
        self.video.collect();
        while self.video.ahead() < enough && self.video.in_flight() < most && now() - t < 40_000 {
            let Some(s) = self.flow.next() else { break };
            self.video.sample(self.flow.bytes(), &s);
        }
        let video_fetching = self.fetching.is_some() && self.fetching_which == Which::Video;
        if self.flow.empty() && !video_fetching && !self.flow.more() && !self.ended {
            self.ended = true;
            self.video.end();
        }
        if let Some(s) = self.sound.as_mut() {
            s.audio.feed();
            let sound_fetching = self.fetching.is_some() && self.fetching_which == Which::Sound;
            if s.flow.empty() && !sound_fetching && !s.flow.more() && s.audio.ahead_us() == 0 {
                let why = if s.flow.blocked { "rifiutato da YouTube" } else { "flusso finito" };
                self.drop_sound(why);
            }
        }
        // Senza campioni da decodificare, si aspetta la rete.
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
        while now() - t < 30_000 && self.video.help() {}
        let due = self.video.due();
        if due.is_none() && self.ended {
            return None;
        }
        if self.start.is_none() {
            let sound_ready = self.sound.as_ref().is_none_or(|s| s.audio.ahead_us() >= SOUND_START_US || (s.flow.empty() && !s.flow.more()));
            if (self.video.ahead() >= START_AHEAD && sound_ready) || (self.ended && due.is_some()) {
                log!("player: primo quadro dopo {} ms, {}", (now() - self.began) / 1000, if self.sound.is_some() { "col suono" } else { "senza suono" });
                self.start = Some(now());
                if let Some(s) = self.sound.as_mut() {
                    s.audio.play();
                    s.audio.feed();
                }
            } else {
                return Some(t + 5_000);
            }
        }
        let clock = self.clock();
        Some(due.map_or(t + 5_000, |d| now() + d.saturating_sub(clock)))
    }

    /// Il tempo del video in microsecondi, dal primo quadro: quello del suono che si sente, o della scheda.
    pub fn clock(&self) -> u64 {
        match (&self.sound, self.start) {
            (_, None) => 0,
            (Some(s), Some(_)) => s.audio.clock(),
            (None, Some(start)) => self.shift + (now() - start),
        }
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
            if self.blocked { ", fermato da YouTube" } else { "" },
            v.fps(),
            s.here_us / 1000,
            s.sent,
            s.helped,
            s.helped_us / 1000
        )
    }

    /// Una riga per il registro: come si sono divisi il lavoro i due core, e quando si sono persi i quadri.
    pub fn load_report(&self) -> String {
        let (s, side) = (&self.video.stats, rusty_play::video::side_us());
        let lost = &s.lost[..(self.clock() as usize / 2_000_000 + 1).min(s.lost.len())];
        alloc::format!("secondo core al lavoro {} ms, atteso {} ms; {} in fretta; persi ogni 2 s {lost:?}", side / 1000, s.wait_us / 1000, rusty_play::video::light())
    }

    /// Una riga per il registro sul suono (il registro taglia le righe lunghe).
    pub fn sound_report(&self) -> String {
        self.sound.as_ref().map_or(String::from("nessuno"), |s| Self::sound_line(&s.audio))
    }
}
