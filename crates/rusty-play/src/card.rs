//! I film della microSD: i file MP4 normali (`rusty_mp4::file`).
//!
//! [`open`] legge l'indice e controlla se la scheda può farcela; [`Film::play`] lo guarda, [`Film::poster`] ne fa
//! un'immagine. I pezzi si leggono direttamente nella memoria da cui si decodifica.

use crate::{
    Player, Video,
    player::{Source, Trip},
    video::Refusal,
};
use alloc::{boxed::Box, rc::Rc, vec::Vec};
use rusty_mp4::{
    Codec, Sample, Track,
    file::{self, Cursor, Movie, Reel},
};
use rusty_sdk::files::{self, Buffer, Error, File, Task};

/// Un pezzo del video e uno del suono al massimo: quelli del suono, sparsi fra i quadri, sono brevi.
const VIDEO_MOST: usize = Buffer::MOST;
const SOUND_MOST: usize = 64 * 1024;
/// Un pezzo non copre più di tanto tempo.
const PIECE_US: u64 = 2_000_000;
/// L'indice più grande che si legge: ci stanno diverse ore.
const INDEX_MOST: u64 = 6 << 20;
/// Un film intero sta sotto questa misura in macroblocchi: 854 × 480, o 720 × 576. Il chip non ha un decodificatore H.264, e
/// decodificare costa in proporzione ai macroblocchi: a 640 × 360 (920) i due core stanno al passo dei 25 al secondo.
const BLOCKS_MOST: usize = 1620;
/// La memoria per i pezzi, da lasciare libera ai quadri.
const ROOMS: usize = 2 * (VIDEO_MOST + SOUND_MOST);

/// Perché un film non si può guardare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// Il file non si legge.
    File(Error),
    /// Non è un MP4, o è rovinato, o è a frammenti.
    Shape,
    /// Dentro non c'è un video.
    NoVideo,
    /// È compresso in un modo che non si sa leggere: il nome della descrizione (`hvc1`, `vp09`...), o `avc1` per un H.264 con
    /// strumenti che mancano.
    Codec([u8; 4]),
    /// Troppi punti per la scheda.
    Large(u16, u16),
    /// Troppo lungo, o con troppi quadri di riferimento: non sta in memoria.
    Memory,
}

/// Un film aperto.
#[derive(Clone)]
pub struct Film {
    file: Rc<File>,
    video: Reel,
    sound: Option<Reel>,
    pub width: u16,
    pub height: u16,
    pub duration_us: u64,
}

/// Una traccia letta dalla microSD.
pub struct Strip {
    file: Rc<File>,
    reel: Reel,
    cursor: Cursor,
    most: usize,
    /// I campioni del pezzo chiesto.
    asked: Vec<Sample>,
    /// La scheda non risponde più: si finisce qui.
    gone: bool,
}

/// Legge `len` byte da `at`, o fino alla fine.
async fn read(file: &File, at: u64, len: usize) -> Result<Vec<u8>, Error> {
    let len = len.min(file.size.saturating_sub(at) as usize);
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| Error::Full)?;
    let mut room = Buffer::new(len.clamp(512, 64 * 1024));
    while out.len() < len {
        let (back, n) = file.read(at + out.len() as u64, room).await?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&back[..n.min(len - out.len())]);
        room = back;
    }
    Ok(out)
}

/// La scatola `moov`, saltando di testa in testa: può stare in fondo al file.
async fn index(file: &File) -> Result<Vec<u8>, Why> {
    let mut at = 0;
    // Un MP4 ha poche scatole in cima; un file che non lo è si ferma quasi subito.
    for _ in 0..64 {
        let head = read(file, at, file::HEADER).await.map_err(Why::File)?;
        let h = file::header(&head).ok_or(Why::Shape)?;
        let len = h.len.unwrap_or(file.size.saturating_sub(at));
        if &h.kind == b"moov" {
            if len > INDEX_MOST {
                return Err(Why::Memory);
            }
            return read(file, at + h.head, (len - h.head) as usize).await.map_err(|e| if e == Error::Full { Why::Memory } else { Why::File(e) });
        }
        at = at.checked_add(len).filter(|&a| a < file.size).ok_or(Why::Shape)?;
    }
    Err(Why::Shape)
}

/// Apre un film e controlla se si può guardare.
pub async fn open(path: &str) -> Result<Film, Why> {
    let file = files::open(path).await.map_err(Why::File)?;
    let movie = Movie::new(index(&file).await?).map_err(|_| Why::Shape)?;
    if movie.fragmented {
        return Err(Why::Shape);
    }
    let video = movie.video.ok_or(Why::NoVideo)?;
    let (width, height) = match &video.track.codec {
        Codec::Avc { width, height, .. } => (*width, *height),
        Codec::Other(name) => return Err(Why::Codec(*name)),
        Codec::Aac { .. } => return Err(Why::Shape),
    };
    if (width as usize).div_ceil(16) * (height as usize).div_ceil(16) > BLOCKS_MOST {
        return Err(Why::Large(width, height));
    }
    if video.count == 0 {
        return Err(Why::NoVideo);
    }
    if Video::least(&video.track).is_none() {
        return Err(Why::Codec(*b"avc1"));
    }
    let duration_us = video.duration_us.max(movie.sound.as_ref().map_or(0, |s| s.duration_us));
    Ok(Film { file: Rc::new(file), video, sound: movie.sound.filter(|s| s.count > 0), width, height, duration_us })
}

impl Film {
    /// Comincia a guardarlo. `here` e `there` sono memoria interna dell'app, una per core ([`Video::new`]): se non va tornano.
    pub fn play(&self, here: &'static mut [u8], there: &'static mut [u8]) -> Result<Player<Strip>, (Why, &'static mut [u8], &'static mut [u8])> {
        let mut video = match Video::new(&self.video.track, ROOMS, here, there) {
            Ok(v) => v,
            Err((why, here, there)) => return Err((if why == Refusal::Memory { Why::Memory } else { Why::Codec(*b"avc1") }, here, there)),
        };
        video.count_from(self.video.zero);
        let strip = |reel: &Reel, most| Strip { file: self.file.clone(), reel: reel.clone(), cursor: reel.cursor(0), most, asked: Vec::new(), gone: false };
        let mut p = Player::new(strip(&self.video, VIDEO_MOST), self.sound.as_ref().map(|s| strip(s, SOUND_MOST)), video);
        // Il suono comincia un po' prima del film, coi blocchi d'avviamento dell'AAC: lo si dice all'orologio.
        p.seek(0);
        Ok(p)
    }

    /// Un'immagine del film, il quadro chiave più vicino a un decimo della durata (all'inizio spesso c'è il nero), grande al
    /// massimo `w` × `h` punti: larghezza, altezza e punti.
    pub async fn poster(&self, w: usize, h: usize) -> Option<(usize, usize, Vec<u16>)> {
        let (mut c, _) = self.video.seek(self.duration_us / 10);
        let (at, s) = self.video.next(&mut c)?;
        let data = read(&self.file, at, s.len as usize).await.ok()?;
        crate::video::still(&self.video.track, &data, w, h)
    }
}

impl Player<Strip> {
    /// Va al quadro chiave più vicino a `us`, e dice dove.
    pub fn seek(&mut self, us: u64) -> u64 {
        let (cursor, at) = self.source().reel.seek(us);
        self.jump(
            at,
            |s| s.cursor = cursor,
            |s| {
                let from;
                (s.cursor, from) = s.reel.at(at);
                from
            },
        );
        at
    }

    /// La microSD non risponde più.
    pub fn gone(&self) -> bool {
        self.source().gone
    }
}

impl Source for Strip {
    type Room = Buffer;
    type Got = Result<(Buffer, usize), Error>;
    const BEFORE_US: u64 = 1_500_000;

    fn track(&self) -> &Track {
        &self.reel.track
    }

    fn room(&self) -> Buffer {
        Buffer::new(self.most)
    }

    fn more(&self) -> bool {
        !self.gone && self.cursor.index < self.reel.count
    }

    /// Il pezzo: i prossimi campioni che nel file stanno vicini, con quel che c'è in mezzo (i quadri fra due blocchi di suono, o
    /// il contrario).
    fn fetch(&mut self, room: Option<Buffer>) -> Task<Self::Got> {
        let (mut start, mut end, mut ticks) = (0, 0, 0u64);
        let long = PIECE_US * self.reel.track.timescale as u64 / 1_000_000;
        self.asked.clear();
        while ticks < long {
            let mut after = self.cursor.clone();
            let Some((at, mut s)) = self.reel.next(&mut after) else {
                // Un indice che finisce prima del dovuto.
                self.cursor.index = self.reel.count;
                break;
            };
            if self.asked.is_empty() {
                // Da un settore intero la lettura è più veloce.
                (start, end) = (at & !511, at);
            }
            if at < start || at + s.len as u64 - start > self.most as u64 {
                // Un campione che da solo non ci sta si salta.
                if self.asked.is_empty() {
                    self.cursor = after;
                    continue;
                }
                break;
            }
            s.at = (at - start) as usize;
            end = end.max(at + s.len as u64);
            ticks += s.duration as u64;
            self.asked.push(s);
            self.cursor = after;
        }
        let (file, room, len) = (self.file.clone(), room.unwrap_or_else(|| self.room()), (end - start) as usize);
        Box::pin(async move { file.read_some(start, room, len).await })
    }

    fn arrived(&mut self, got: Self::Got, _: Trip) -> Option<(Buffer, Vec<Sample>)> {
        match got {
            Ok((room, _)) => Some((room, core::mem::take(&mut self.asked))),
            Err(e) => {
                rusty_sdk::log!("film: la microSD non risponde ({e:?})");
                self.gone = true;
                None
            }
        }
    }

    fn blocked(&self) -> bool {
        self.gone
    }
}
