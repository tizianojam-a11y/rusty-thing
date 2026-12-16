#![no_std]
extern crate alloc;

use alloc::format;
use rusty_sdk::{
    Picture,
    files::{self, Buffer, Error},
};

/// Un colore solo.
pub struct Flat(pub u16);
impl Picture for Flat {
    fn paint(&self, rows: &mut [u16], _: usize, _: usize) {
        rows.fill(self.0);
    }
}

/// L'unica cartella che le prove toccano.
pub const FOLDER: &str = "1/rusty-prova";

/// Byte che sembrano a caso, e si rifanno uguali.
pub fn fill(x: &mut u32) -> [u8; 4] {
    (*x ^= *x << 13, *x ^= *x >> 17, *x ^= *x << 5);
    x.to_le_bytes()
}

pub async fn write(path: &str, size: usize) -> Result<(), Error> {
    let mut draft = files::create(path, size as u64).await?;
    let mut room = Buffer::new(size);
    for at in (0..size).step_by(Buffer::MOST) {
        let mut x = at as u32 | 1;
        room.chunks_exact_mut(4).for_each(|w| w.copy_from_slice(&fill(&mut x)));
        room = draft.write(room, size - at).await?;
    }
    draft.save(path, None).await
}

/// Toglie la cartella delle prove, se c'è.
pub async fn clean() -> Result<(), Error> {
    for folder in ["/App/ospite.app/bin", "/App/ospite.app", "/App", "/a/b", "/a", "/b", ""] {
        let folder = format!("{FOLDER}{folder}");
        match files::list(&folder).await {
            Err(Error::NotFound) => continue,
            list => {
                for e in list?.iter().filter(|e| !e.folder) {
                    files::remove(&format!("{folder}/{}", e.name)).await?;
                }
            }
        }
        files::remove(&folder).await?;
    }
    Ok(())
}
