//! Il lettore a tutto schermo: scarica i pezzi del flusso video uno dopo l'altro mentre guarda, li dà a
//! `rusty_play::Video`, e mostra i quadri al loro tempo col PPA. Un tocco lo chiude.
//!
//! Il suono (AAC) non c'è ancora: il tempo lo dà l'orologio della scheda, dal primo quadro.

use alloc::{string::String, vec::Vec};
use rusty_mp4::{Index, Sample, Track};
use rusty_play::Video;
use rusty_sdk::{files::Task, log, now};
use rusty_tube::watch::Stream;
use rusty_web::{Error, Options, net::Net};

/// Quadri pronti prima di partire. Poi se ne tengono pronti quanti la memoria riservata ne permette
/// ([`rusty_play::Video::room`]).
const START_AHEAD: usize = 2;
/// Il posto più grande che si prende per un pezzo: oltre, il pezzo se ne fa uno da sé.
const ROOM_MOST: usize = 1 << 20;
/// Il pezzo dopo si comincia a scaricare quando quello in corso ha meno di questi campioni da decodificare.
const FETCH_BEFORE: usize = 90;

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

/// La testa del flusso e l'indice dei pezzi.
pub async fn prepare(s: Stream) -> Result<(Track, Index), Error> {
    let t = now();
    let (Some(init), Some(index)) = (s.init, s.index) else { return Err(Error::Strange) };
    let head = bytes(s.clone(), init.0, init.1).await?;
    let track = rusty_mp4::track(&head).map_err(|_| Error::Strange)?;
    let sidx = bytes(s.clone(), index.0, index.1).await?;
    let index = rusty_mp4::index(&sidx, index.0).map_err(|_| Error::Strange)?;
    log!("player: {}x{} a {} kbit/s, {} pezzi, testa e indice in {} ms, memoria {}", s.width, s.height, s.bitrate / 1000, index.pieces.len(), (now() - t) / 1000, memory());
    Ok((track, index))
}

/// Un pezzo scaricato e il prossimo campione da decodificare.
struct Piece {
    bytes: Vec<u8>,
    samples: Vec<Sample>,
    next: usize,
}

/// Il video in corso.
pub struct Play {
    stream: Stream,
    track: Track,
    index: Index,
    pub video: Video,
    /// Il prossimo pezzo da scaricare.
    want: usize,
    fetching: Option<Task<Result<Vec<u8>, (Error, u16)>>>,
    /// Il server ha rifiutato un pezzo (403): senza il gettone di provenienza di YouTube (PO token, fatto dal suo
    /// JavaScript) si scaricano solo i pezzi del primo minuto circa, con qualunque indirizzo (provato il 2026-12-20). Si
    /// guarda fin lì, poi il video finisce.
    pub blocked: bool,
    /// Quando è partito lo scaricamento in corso, e i microsecondi passati senza campioni da decodificare.
    fetch_began: u64,
    polls: u32,
    /// I posti per i pezzi, presi all'inizio prima dei quadri: con la rete veloce un pezzo nuovo arriva mentre si
    /// decodifica il vecchio, e prenderne uno nuovo ogni volta (fino a 500 KB) frammentava la memoria fino a finirla.
    rooms: Vec<Vec<u8>>,
    pub starved_us: u64,
    starved_since: Option<u64>,
    now_piece: Option<Piece>,
    queued: Option<Piece>,
    /// Quando si è mostrato il primo quadro (tempo della scheda).
    start: Option<u64>,
    ended: bool,
    /// Quadri neri ancora da disegnare per pulire lo schermo dall'interfaccia (due schermi e uno di scorta).
    pub black: u8,
    began: u64,
}

impl Play {
    pub fn new(stream: Stream, track: Track, index: Index, video: Video) -> Self {
        // Due pezzi: quello che si decodifica e quello che arriva.
        let most = index.pieces.iter().map(|p| p.len as usize).max().unwrap_or(0).min(ROOM_MOST);
        let rooms = (0..2).map(|_| Vec::with_capacity(most)).collect();
        Self { stream, track, index, video, blocked: false, want: 0, fetching: None, fetch_began: 0, polls: 0, rooms, starved_us: 0, starved_since: None, now_piece: None, queued: None, start: None, ended: false, black: 3, began: now() }
    }

    fn take_piece(&self, bytes: Vec<u8>) -> Option<Piece> {
        let samples = rusty_mp4::samples(&bytes, &self.track).ok()?;
        Some(Piece { bytes, samples, next: 0 })
    }

    /// Scarica, decodifica e dice quando va mostrato il prossimo quadro (tempo della scheda). `None` a video finito.
    pub fn work(&mut self) -> Option<u64> {
        let t = now();
        // Il pezzo arrivato va dopo quello in corso.
        self.polls += self.fetching.is_some() as u32;
        if let Some(r) = rusty_sdk::files::poll(&mut self.fetching) {
            match r {
                Ok(b) => {
                    let left = self.now_piece.as_ref().map_or(0, |p| p.samples.len() - p.next);
                    log!("player: pezzo {} di {} KB in {} ms, ne restavano {left} campioni, {} giri; memoria {}", self.want - 1, b.len() / 1024, (t - self.fetch_began) / 1000, core::mem::take(&mut self.polls), memory());
                    let p = self.take_piece(b);
                    if self.now_piece.is_none() { self.now_piece = p } else { self.queued = p }
                }
                Err((_, 403)) => {
                    log!("player: pezzo {} rifiutato (403): YouTube non lascia andare oltre", self.want - 1);
                    self.blocked = true;
                }
                Err(e) => {
                    log!("player: pezzo {} non arrivato: {:?} ({}), si riprova", self.want - 1, e.0, e.1);
                    self.want -= 1;
                }
            }
        }
        let left = self.now_piece.as_ref().map_or(0, |p| p.samples.len() - p.next);
        if self.fetching.is_none() && !self.blocked && self.queued.is_none() && left < FETCH_BEFORE && self.want < self.index.pieces.len() {
            let p = &self.index.pieces[self.want];
            let room = self.rooms.pop().unwrap_or_default();
            self.fetching = Some(alloc::boxed::Box::pin(piece(self.stream.clone(), p.at, p.at + p.len as u64 - 1, room)));
            self.fetch_began = t;
            self.want += 1;
        }
        // Si decodifica finché ci sono abbastanza quadri pronti, ma senza tenere ferma l'app più di 40 ms.
        let most = self.video.room();
        let enough = if self.start.is_some() { most } else { START_AHEAD };
        self.video.collect();
        while self.video.ahead() < enough && self.video.in_flight() < most && now() - t < 40_000 {
            let Some(p) = self.now_piece.as_mut() else { break };
            if p.next < p.samples.len() {
                let s = p.samples[p.next].clone();
                p.next += 1;
                self.video.sample(&p.bytes, &s);
            } else {
                let done = core::mem::replace(&mut self.now_piece, self.queued.take());
                self.rooms.extend(done.map(|p| p.bytes));
                if self.now_piece.is_none() && self.fetching.is_none() && (self.want >= self.index.pieces.len() || self.blocked) && !self.ended {
                    self.ended = true;
                    self.video.end();
                }
                if self.now_piece.is_none() {
                    break;
                }
            }
        }
        // Senza campioni da decodificare, si aspetta la rete.
        let hungry = self.now_piece.is_none() && !self.ended;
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
        let start = match self.start {
            Some(s) => s,
            None if self.video.ahead() >= START_AHEAD || (self.ended && due.is_some()) => {
                log!("player: primo quadro dopo {} ms", (t - self.began) / 1000);
                *self.start.insert(t)
            }
            None => return Some(t + 5_000),
        };
        Some(due.map_or(t + 5_000, |d| start + d))
    }

    /// Il tempo del video in microsecondi, dal primo quadro.
    pub fn clock(&self) -> u64 {
        self.start.map_or(0, |s| now() - s)
    }

    /// Una riga per il registro: quadri mostrati e saltati, tempo.
    pub fn report(&self) -> String {
        let (v, s) = (&self.video, &self.video.stats);
        alloc::format!(
            "{} quadri mostrati, {} saltati e {} non decodificati in {} s, {} ms senza dati{}; video a {:.2} quadri al secondo; decodifica qui {} ms, {} immagini al secondo core, {} riprese qui in {} ms",
            v.drawn, v.skipped, v.dropped, self.clock() / 1_000_000, self.starved_us / 1000, if self.blocked { ", fermato da YouTube" } else { "" }, v.fps(), s.here_us / 1000, s.sent, s.helped, s.helped_us / 1000
        )
    }
}
