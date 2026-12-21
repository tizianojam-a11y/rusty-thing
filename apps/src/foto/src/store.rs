//! I file sulla microSD: le foto in `Foto/`, i video in `Video/`, dal più nuovo. Si leggono interi (una foto della camera
//! sta sotto il mezzo megabyte) e li scioglie il chip.

use crate::avi;
use alloc::{string::String, vec::Vec};
use rusty_sdk::{
    files::{self, Buffer, Error},
    jpeg::{self, Picture as Image, Want},
};

pub const PHOTOS: &str = "1/Foto";
pub const VIDEOS: &str = "1/Video";

/// Uno scatto o una ripresa.
#[derive(Clone, Debug)]
pub struct Shot {
    pub name: String,
    pub size: u64,
}

impl Shot {
    /// Dove sta. Quelli aperti da un'altra app hanno per nome tutto il percorso: possono stare ovunque.
    pub fn path(&self, folder: &str) -> String {
        if self.name.contains('/') { self.name.clone() } else { alloc::format!("{folder}/{}", self.name) }
    }

    /// Il nome senza l'estensione: per quelli fatti qui, la data e l'ora.
    pub fn title(&self) -> &str {
        let name = self.name.rsplit_once('/').map_or(&*self.name, |(_, n)| n);
        name.rsplit_once('.').map_or(name, |(stem, _)| stem)
    }

    /// Un film: lo guarda il lettore del sistema. Gli altri video sono quelli girati qui.
    pub fn film(&self) -> bool {
        film(&self.name)
    }
}

fn ends_with(name: &str, ext: &str) -> bool {
    name.len() > ext.len() && name.is_char_boundary(name.len() - ext.len()) && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
}

/// I file che guarda il lettore del sistema.
pub const FILMS: [&str; 3] = [".mp4", ".m4v", ".mov"];

fn film(name: &str) -> bool {
    FILMS.iter().any(|x| ends_with(name, x))
}

/// Il file `path`, che un'altra app ha chiesto di aprire, e i suoi vicini di cartella: tutti, e il posto di quello chiesto.
pub async fn around(path: &str, exts: &[&str]) -> (Vec<Shot>, usize) {
    let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
    let mut all = shots(folder, exts).await;
    all.iter_mut().for_each(|s| s.name = s.path(folder));
    match all.iter().position(|s| s.name == path) {
        Some(i) => (all, i),
        // Non si trova: si prova lo stesso ad aprire lui.
        None => (alloc::vec![Shot { name: path.into(), size: 0 }], 0),
    }
}

/// Le foto o i video di una cartella, dal più nuovo: i nomi sono date, e l'ordine dei nomi è quello del tempo.
pub async fn shots(folder: &str, exts: &[&str]) -> Vec<Shot> {
    let mut all: Vec<Shot> = files::list(folder)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|e| !e.folder && !e.hidden && exts.iter().any(|x| ends_with(&e.name, x)))
        .map(|e| Shot { name: e.name, size: e.size })
        .collect();
    all.sort_by(|a, b| b.name.cmp(&a.name));
    all
}

/// `len` byte da `at`, o fino alla fine.
pub async fn read(file: &files::File, at: u64, len: usize) -> Result<Vec<u8>, Error> {
    let len = len.min(file.size.saturating_sub(at) as usize);
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| Error::Full)?;
    let mut room = Buffer::new(len.clamp(512, Buffer::MOST));
    while out.len() < len {
        let (back, n) = file.read(at + out.len() as u64, room).await?;
        if n == 0 {
            break;
        }
        let take = n.min(len - out.len());
        out.extend_from_slice(&back[..take]);
        room = back;
    }
    Ok(out)
}

/// Quanto si vuole grande un'immagine sciolta: ci sta dentro, con le proporzioni giuste.
pub fn want(w: u32, h: u32) -> Want {
    Want { width: w, height: h, under: [0, 0, 0], as_is: false }
}

/// Una foto intera, sciolta alla misura chiesta.
pub async fn photo(path: String, w: u32, h: u32) -> Option<Image> {
    let file = files::open(&path).await.ok()?;
    let data = read(&file, 0, file.size as usize).await.ok()?;
    jpeg::decode(&data, want(w, h))
}

/// Il primo quadro di un video, come una foto; di un film, un quadro poco dopo l'inizio.
pub async fn poster(path: String, w: u32, h: u32) -> Option<Image> {
    if film(&path) {
        let film = rusty_play::card::open(&path).await.ok()?;
        let (width, height, pixels) = film.poster(w as usize, h as usize).await?;
        return Some(Image { width, height, pixels, full: (film.width as u32, film.height as u32) });
    }
    let file = files::open(&path).await.ok()?;
    let head = read(&file, 0, 64 * 1024).await.ok()?;
    let m = avi::movie(&head, file.size)?;
    // Il primo quadro sta subito dopo la parola `movi`.
    let at = m.movi as usize + 4;
    let (id, len) = (head.get(at..at + 4)?, u32::from_le_bytes(head.get(at + 4..at + 8)?.try_into().ok()?) as usize);
    if &id[2..4] != b"dc" && &id[2..4] != b"db" {
        return None;
    }
    let data = if at + 8 + len <= head.len() { head[at + 8..at + 8 + len].to_vec() } else { read(&file, at as u64 + 8, len).await.ok()? };
    jpeg::decode(&data, want(w, h))
}

/// Toglie un file.
pub async fn remove(path: String) -> Result<(), Error> {
    files::remove(&path).await
}
