//! I video di YouTube per il lettore del sistema (`rusty_play::Player`): i pezzi del video e del suono scaricati dalla rete,
//! uno alla volta, mentre si guarda.

use alloc::{string::String, vec::Vec};
use rusty_mp4::{Index, Sample, Track};
use rusty_play::{
    Player, Video,
    player::{Source, Trip},
};
use rusty_sdk::{files::Task, log, now};
use rusty_tube::watch::Stream;
use rusty_web::{Error, Options, net::Net};

/// Il posto più grande che si prende per un pezzo: oltre, il pezzo se ne fa uno da sé.
const ROOM_MOST: usize = 1 << 20;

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
    /// La memoria per i pezzi del video e del suono: due per flusso ([`Source::room`]).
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

/// Un flusso di YouTube, un pezzo dell'indice alla volta.
pub struct Pieces {
    stream: Stream,
    track: Track,
    index: Index,
    want: usize,
    /// Come si chiama nel registro.
    name: &'static str,
    /// Il server ha rifiutato un pezzo (403): si va fin lì.
    blocked: bool,
}

impl Pieces {
    fn new(stream: Stream, track: Track, index: Index, name: &'static str) -> Self {
        Self { stream, track, index, want: 0, name, blocked: false }
    }
}

impl Source for Pieces {
    type Room = Vec<u8>;
    type Got = Result<Vec<u8>, (Error, u16)>;
    const BEFORE_US: u64 = 3_600_000;

    fn track(&self) -> &Track {
        &self.track
    }

    fn room(&self) -> Vec<u8> {
        Vec::with_capacity(longest(&self.index))
    }

    fn more(&self) -> bool {
        !self.blocked && self.want < self.index.pieces.len()
    }

    fn fetch(&mut self, room: Option<Vec<u8>>) -> Task<Self::Got> {
        let p = &self.index.pieces[self.want];
        self.want += 1;
        alloc::boxed::Box::pin(piece(self.stream.clone(), p.at, p.at + p.len as u64 - 1, room.unwrap_or_default()))
    }

    fn arrived(&mut self, got: Self::Got, how: Trip) -> Option<(Vec<u8>, Vec<Sample>)> {
        let (name, n) = (self.name, self.want - 1);
        match got {
            Ok(b) => {
                log!("player: {name} {n} di {} KB in {} ms, ne restavano {} ms, {} giri; memoria {}", b.len() / 1024, how.took_us / 1000, how.left_us / 1000, how.polls, memory());
                rusty_mp4::samples(&b, &self.track).ok().map(|s| (b, s))
            }
            Err((_, 403)) => {
                log!("player: {name} {n} rifiutato (403): YouTube non lascia andare oltre");
                self.blocked = true;
                None
            }
            Err(e) => {
                log!("player: {name} {n} non arrivato: {:?} ({}), si riprova", e.0, e.1);
                self.want -= 1;
                None
            }
        }
    }

    fn blocked(&self) -> bool {
        self.blocked
    }
}

/// Il video in corso.
pub type Play = Player<Pieces>;

/// Comincia a guardare: `video` è pronto per la traccia di `ready`.
pub fn play(stream: Stream, ready: Ready, video: Video) -> Play {
    let sound = ready.sound.map(|(s, track, index)| Pieces::new(s, track, index, "suono"));
    Player::new(Pieces::new(stream, ready.track, ready.index, "pezzo"), sound, video)
}
