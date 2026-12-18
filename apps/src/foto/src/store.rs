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
    pub fn path(&self, folder: &str) -> String {
        alloc::format!("{folder}/{}", self.name)
    }

    /// Il nome senza l'estensione: per quelli fatti qui, la data e l'ora.
    pub fn title(&self) -> &str {
        self.name.rsplit_once('.').map_or(&self.name, |(stem, _)| stem)
    }
}

fn ends_with(name: &str, ext: &str) -> bool {
    name.len() > ext.len() && name.is_char_boundary(name.len() - ext.len()) && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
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

/// Il primo quadro di un video, come una foto.
pub async fn poster(path: String, w: u32, h: u32) -> Option<Image> {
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
