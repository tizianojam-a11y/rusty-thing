//! Immagini da mostrare in piccolo: JPEG, PNG, GIF e BMP.
//!
//! Una foto da 12 megapixel sciolta pesa 36 MB, e qui non ci sta. Si legge a pezzi ([`Decoder::step`]), ogni riga pronta va
//! subito a fare la media nell'immagine piccola ([`shrink`]), e i JPEG si sciolgono già ridotti di 2, 4 o 8 volte
//! ([`jpeg`]). In memoria resta un pezzo di file, qualche riga, e il risultato.
//!
//! Un file rovinato dà un errore o un'immagine a metà, mai un panico né un giro senza fine.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bmp;
mod gif;
mod jpeg;
pub mod plan;
mod png;
mod shrink;
mod strips;

use alloc::{boxed::Box, vec::Vec};
use shrink::Shrink;
pub use strips::Strips;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Non è un'immagine, o è rovinata.
    Broken,
    /// Un'immagine vera, di un genere che non si legge.
    Unsupported,
}

/// L'immagine piccola, in RGB565, una riga dopo l'altra.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u16>,
    /// Quanto era grande, dritta.
    pub full: (u32, u32),
}

/// Com'è andato un passo. Il numero dice quanti byte si possono buttare: può essere oltre quelli dati, e allora quelli in
/// mezzo si possono non leggere.
#[derive(PartialEq, Eq, Debug)]
pub enum Step {
    /// Si va avanti.
    Going(u64),
    /// Non bastano: il prossimo passo ne vuole di più di adesso, o la fine del file.
    More(u64),
    Done(Picture),
}

/// Oltre non è una foto, è un errore.
const MOST_SIDE: u32 = 32_000;

enum Kind {
    Jpeg(Box<jpeg::Jpeg>),
    Png(Box<png::Png>),
    Bmp(bmp::Bmp),
    Gif(gif::Gif),
}

pub struct Decoder {
    kind: Kind,
}

/// Dove deve stare l'immagine, e che colore c'è sotto dove è trasparente.
#[derive(Clone, Copy)]
pub struct Want {
    pub width: u32,
    pub height: u32,
    pub under: [u8; 3],
    /// Com'è scritta, senza girarla come dice la macchina fotografica: nei PDF è la pagina a dire come sta.
    pub as_is: bool,
}

impl Decoder {
    /// Riconosce il genere dai primi 16 byte, non dal nome. `None`: non è un'immagine che si legge.
    pub fn new(head: &[u8], want: Want) -> Option<Self> {
        let want = Want { width: want.width.max(1), height: want.height.max(1), ..want };
        let kind = match head {
            [0xFF, 0xD8, 0xFF, ..] => Kind::Jpeg(Box::new(jpeg::Jpeg::new(want))),
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Kind::Png(Box::new(png::Png::new(want))),
            [b'G', b'I', b'F', b'8', ..] => Kind::Gif(gif::Gif::new(want)),
            [b'B', b'M', ..] if head.len() >= 16 && head[14] >= 40 && head[15] == 0 => Kind::Bmp(bmp::Bmp::new(want)),
            _ => return None,
        };
        Some(Self { kind })
    }

    /// Un pezzo di lavoro, pochi millesimi. `data` è il file da dove si era arrivati; `last`: finisce con lui.
    pub fn step(&mut self, data: &[u8], last: bool) -> Result<Step, Error> {
        match &mut self.kind {
            Kind::Jpeg(j) => j.step(data, last),
            Kind::Png(p) => p.step(data, last),
            Kind::Bmp(b) => b.step(data, last),
            Kind::Gif(g) => g.step(data, last),
        }
    }
}

/// Lati possibili.
fn sound(w: u32, h: u32) -> Result<(), Error> {
    if w == 0 || h == 0 || w > MOST_SIDE || h > MOST_SIDE { Err(Error::Broken) } else { Ok(()) }
}

/// Non bastano i byte: se il file è finito è rovinato.
fn more(last: bool) -> Result<Step, Error> {
    if last { Err(Error::Broken) } else { Ok(Step::More(0)) }
}

/// Tutto insieme, per chi ha il file in memoria.
pub fn decode(mut data: &[u8], want: Want) -> Result<Picture, Error> {
    let mut d = Decoder::new(data, want).ok_or(Error::Broken)?;
    loop {
        match d.step(data, true)? {
            Step::Going(n) | Step::More(n) => data = data.get(n as usize..).unwrap_or_default(),
            Step::Done(p) => return Ok(p),
        }
    }
}
