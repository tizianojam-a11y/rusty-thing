//! Che cosa c'è in un file: un'immagine rimpicciolita, le prime righe di un testo, o niente che si possa mostrare.

use crate::names::{printable, wrap};
use alloc::{boxed::Box, rc::Rc, string::String, vec::Vec};
use core::mem::take;
use rusty_image::{Decoder, Picture, Step, Want};
use rusty_sdk::{
    files::{self, Buffer, Error, File, Task, poll},
    jpeg::{Photo, Ready, Refusal, Strips},
    now,
};
use rusty_ui::font::SMALL;

pub enum Preview {
    Picture(Picture),
    Text(Vec<String>),
    /// Niente da mostrare.
    Plain,
}

/// Lo spazio di un'anteprima: il lato del quadrato, e le righe di testo che ci stanno.
#[derive(Clone, Copy)]
pub struct Room {
    pub side: u32,
    pub width: i32,
    pub lines: usize,
    pub under: [u8; 3],
}

/// Quanto si legge per volta.
const PIECE: usize = 64 * 1024;
/// Sotto questa scorta si legge ancora.
const LOW: usize = 32 * 1024;
/// Un passo che vuole più di così è di un file rovinato.
const MOST: usize = 1 << 20;
/// Una foto più grande di così non si tiene tutta in memoria: la scioglie il programma, a pezzi.
const WHOLE: u64 = 6 << 20;
/// Dopo questo tempo si lascia fare il giro all'app, che deve sentire le dita.
const TURN_US: u64 = 6_000;

pub async fn look(path: String, room: Room) -> Preview {
    let Ok(file) = files::open(&path).await else { return Preview::Plain };
    let Ok((first, n)) = file.read(0, Buffer::new(8192)).await else { return Preview::Plain };
    let head = &first[..n];
    let want = Want { width: room.side, height: room.side, under: room.under, as_is: false };
    if let Some(decoder) = Decoder::new(head, want) {
        return picture(file, head.to_vec(), decoder, want).await.map_or(Preview::Plain, Preview::Picture);
    }
    match text(head, n as u64 == file.size) {
        Some(t) => Preview::Text(wrap(&printable(&t), &SMALL, room.width, room.lines)),
        None => Preview::Plain,
    }
}

/// Un pezzo di file e quanto è lungo.
type Piece = Result<(Buffer, usize), Error>;

/// Legge un pezzo più avanti di chi scioglie: la scheda lavora mentre il processore conta.
struct Ahead {
    file: Rc<File>,
    /// Dove comincia il prossimo pezzo.
    next: u64,
    task: Option<Task<Piece>>,
    ready: Option<Piece>,
}

impl Ahead {
    fn start(&mut self, room: Buffer) {
        if self.next < self.file.size {
            let (file, at) = (self.file.clone(), self.next);
            self.task = Some(Box::pin(async move { file.read(at, room).await }));
            self.nudge();
        }
    }

    /// Fa partire la lettura se non era partita, e ritira la risposta: finché sta lì non passa nessun altro.
    fn nudge(&mut self) {
        if self.ready.is_none() {
            self.ready = poll(&mut self.task);
        }
    }

    async fn piece(&mut self) -> Option<(Buffer, usize)> {
        match self.ready.take() {
            Some(piece) => piece.ok(),
            None => self.task.take()?.await.ok(),
        }
    }

    /// Mette in fondo a `have` il prossimo pezzo, e comincia a leggere quello dopo.
    async fn add(&mut self, have: &mut Vec<u8>) -> Option<()> {
        let (room, n) = self.piece().await.filter(|(_, n)| *n > 0)?;
        have.extend_from_slice(&room[..n]);
        self.next += n as u64;
        self.start(room);
        Some(())
    }

    /// Ricomincia da un altro punto.
    async fn jump(&mut self, to: u64) {
        let room = self.piece().await.map_or_else(|| Buffer::new(PIECE), |(room, _)| room);
        self.next = to;
        self.start(room);
    }
}

/// Una foto che il chip sa sciogliere: la si legge tutta, e ci pensa lui. `have` resta l'inizio del file, e se qui non
/// viene niente si continua da lì.
async fn photo(ahead: &mut Ahead, have: &mut Vec<u8>, want: &Want) -> Option<Picture> {
    let size = ahead.file.size;
    if size > WHOLE || have.first_chunk() != Some(&[0xFF, 0xD8]) {
        return None;
    }
    let ready = loop {
        match Ready::new(have) {
            Ok(ready) => break ready,
            Err(Refusal::Short) if have.len() < MOST && ahead.next < size => ahead.add(have).await?,
            Err(_) => return None,
        }
    };
    have.try_reserve_exact(size as usize + PIECE - have.len()).ok()?;
    while ahead.next < size {
        ahead.add(have).await?;
    }
    let mut photo = Photo::open(have, &ready).ok()?;
    let mut strips = Strips::of(&ready, want);
    let mut since = now();
    while let Some(rows) = photo.next().ok()? {
        strips.push(rows);
        if now() - since > TURN_US {
            files::breathe().await;
            since = now();
        }
    }
    Some(strips.finish())
}

async fn picture(file: File, mut have: Vec<u8>, mut decoder: Decoder, want: Want) -> Option<Picture> {
    let size = file.size;
    let mut ahead = Ahead { file: Rc::new(file), next: have.len() as u64, task: None, ready: None };
    ahead.start(Buffer::new(PIECE));
    if let Some(p) = photo(&mut ahead, &mut have, &want).await {
        return Some(p);
    }
    // `have` comincia `at` byte prima di ciò che serve, e finisce dove nel file comincia `ahead.next`.
    let (mut at, mut need, mut since) = (0, LOW, now());
    loop {
        while have.len() - at < need && ahead.next < size {
            have.drain(..take(&mut at));
            ahead.add(&mut have).await?;
        }
        let left = have.len() - at;
        let used = match decoder.step(&have[at..], ahead.next >= size).ok()? {
            Step::Done(p) => return Some(p),
            Step::Going(used) => (need = LOW, used).1,
            Step::More(used) => (need = left + 1, used).1,
        };
        if need > MOST {
            return None;
        }
        if used <= left as u64 {
            at += used as usize;
        } else {
            // Un salto: si riparte da lì, dall'inizio di un settore.
            let to = (ahead.next + used - left as u64).min(size);
            have.clear();
            at = 0;
            ahead.jump(to & !511).await;
            if to & 511 != 0 {
                ahead.add(&mut have).await?;
                at = ((to & 511) as usize).min(have.len());
            }
        }
        if now() - since > TURN_US {
            ahead.nudge();
            files::breathe().await;
            since = now();
        }
    }
}

/// Il testo, se è testo: UTF-8, UTF-16 con la sua marca, o una lettera per byte come una volta. `whole`: non c'è altro.
fn text(b: &[u8], whole: bool) -> Option<String> {
    if b.is_empty() {
        return None;
    }
    if let [0xFF, 0xFE, rest @ ..] | [0xFE, 0xFF, rest @ ..] = b {
        let pair = if b[0] == 0xFF { u16::from_le_bytes } else { u16::from_be_bytes };
        let units = rest.as_chunks::<2>().0.iter().map(|&p| pair(p));
        return Some(char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect());
    }
    if b.iter().any(|&c| c < 32 && !matches!(c, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B)) {
        return None;
    }
    match str::from_utf8(b) {
        Ok(s) => Some(s.into()),
        // L'ultima lettera può essere tagliata a metà.
        Err(e) if !whole && e.error_len().is_none() => str::from_utf8(&b[..e.valid_up_to()]).ok().map(Into::into),
        // Accenti di una volta, se sono pochi: altrimenti non è testo.
        Err(_) if b.iter().filter(|c| **c >= 0x80).count() * 4 < b.len() => Some(b.iter().map(|&c| c as char).collect()),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_told_from_everything_else() {
        assert_eq!(text("perché no\n".as_bytes(), true).as_deref(), Some("perché no\n"));
        assert_eq!(text(b"perch\xC3", false).as_deref(), Some("perch"), "lettera tagliata");
        assert_eq!(text(b"perch\xE9 no", true).as_deref(), Some("perché no"), "Latin-1");
        assert_eq!(text(b"\xFF\xFEc\0i\0", true).as_deref(), Some("ci"));
        for bad in [&b""[..], b"MZ\x90\0\x03", b"\xF0\xC3\xA5\xD2\xE1\xE2\xE3", &[0; 99]] {
            assert_eq!(text(bad, true), None, "{bad:?}");
        }
    }
}
