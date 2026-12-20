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

/// Quadri pronti prima di partire, e quelli da tenere pronti mentre si guarda. Ognuno pesa circa 1 MB (l'immagine, la
/// sua copia per il PPA e i vettori del moto): con quelli di riferimento e quelli al secondo core devono stare nei 12 MB
/// dell'app (`apps/youtube.suite/tube.app/app.toml`).
const START_AHEAD: usize = 2;
const KEEP_AHEAD: usize = 2;
/// Quadri decodificati e non ancora mostrati al massimo, ovunque siano (vedi [`rusty_play::Video::in_flight`]).
const MOST: usize = 2;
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
    let o = Options { accept: "*/*", most: (to - from + 1) as usize + 4096, patience: 30_000_000, ..Options::default() };
    let r = rusty_web::get(&mut Net::web(), &s.piece(from, to), &o).await?;
    if r.status() != 200 && r.status() != 206 {
        return Err(Error::Strange);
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
    fetching: Option<Task<Result<Vec<u8>, Error>>>,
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
        Self { stream, track, index, video, want: 0, fetching: None, now_piece: None, queued: None, start: None, ended: false, black: 3, began: now() }
    }

    fn take_piece(&self, bytes: Vec<u8>) -> Option<Piece> {
        let samples = rusty_mp4::samples(&bytes, &self.track).ok()?;
        Some(Piece { bytes, samples, next: 0 })
    }

    /// Scarica, decodifica e dice quando va mostrato il prossimo quadro (tempo della scheda). `None` a video finito.
    pub fn work(&mut self) -> Option<u64> {
        let t = now();
        // Il pezzo arrivato va dopo quello in corso.
        if let Some(r) = rusty_sdk::files::poll(&mut self.fetching) {
            match r {
                Ok(b) => {
                    log!("player: pezzo {} di {} KB (posto per {} KB), memoria {}", self.want - 1, b.len() / 1024, b.capacity() / 1024, memory());
                    let p = self.take_piece(b);
                    if self.now_piece.is_none() { self.now_piece = p } else { self.queued = p }
                }
                Err(e) => {
                    log!("player: pezzo {} non arrivato: {e:?}, si riprova", self.want - 1);
                    self.want -= 1;
                }
            }
        }
        let left = self.now_piece.as_ref().map_or(0, |p| p.samples.len() - p.next);
        if self.fetching.is_none() && self.queued.is_none() && left < FETCH_BEFORE && self.want < self.index.pieces.len() {
            let p = &self.index.pieces[self.want];
            self.fetching = Some(alloc::boxed::Box::pin(bytes(self.stream.clone(), p.at, p.at + p.len as u64 - 1)));
            self.want += 1;
        }
        // Si decodifica finché ci sono abbastanza quadri pronti, ma senza tenere ferma l'app più di 40 ms.
        let enough = if self.start.is_some() { KEEP_AHEAD } else { START_AHEAD };
        self.video.collect();
        while self.video.ahead() < enough && self.video.in_flight() < MOST && now() - t < 40_000 {
            let Some(p) = self.now_piece.as_mut() else { break };
            if p.next < p.samples.len() {
                let s = p.samples[p.next].clone();
                p.next += 1;
                self.video.sample(&p.bytes, &s);
            } else {
                self.now_piece = self.queued.take();
                if self.now_piece.is_none() && self.fetching.is_none() && self.want >= self.index.pieces.len() && !self.ended {
                    self.ended = true;
                    self.video.end();
                }
                if self.now_piece.is_none() {
                    break;
                }
            }
        }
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
        alloc::format!("{} quadri mostrati, {} saltati in {} s", self.video.drawn, self.video.skipped, self.clock() / 1_000_000)
    }
}
