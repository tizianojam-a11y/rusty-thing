//! Il file del sistema sulla microSD: `rusty-thing/sistema.bin`. Lo scrive `tools/sdimage.py`, lo legge `fw/boot`.
//!
//! Comincia con un blocco di 512 byte, in parole da 32 bit: [`MAGIC`], versione, da dove parte il programma, quanti
//! pezzi, la somma di tutto il resto del blocco, e per ogni pezzo indirizzo, lunghezza, somma e posizione nel file.
//! I dati stanno ognuno a un multiplo di 512: la microSD li legge dritti in memoria.
//!
//! Il file viene da una scheda che si può togliere e rovinare: un indirizzo si usa solo dopo [`Image::parse`].

#![no_std]

use core::ops::Range;

pub const BLOCK: usize = 512;
pub const MAGIC: [u8; 8] = *b"RUSTYSYS";
pub const VERSION: u32 = 1;
pub const MOST: usize = 8;

/// La RAM interna che spetta al sistema. Sopra ci sono chi avvia e la ROM.
pub const RAM: Range<u32> = 0x4FF4_0000..0x4FFA_0000;
pub const PSRAM: Range<u32> = 0x4800_0000..0x4A00_0000;
/// La scrivania di chi avvia: qui aspettano i pezzi che vanno dove sta girando lui. Uno del sistema sta tutto sotto o tutto
/// sopra.
pub const DESK: Range<u32> = 0x4880_0000..0x4940_0000;

/// Un pezzo di programma.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub to: u32,
    pub len: u32,
    pub sum: u32,
    /// Da dove comincia nel file.
    pub at: u32,
}

impl Piece {
    const NONE: Self = Self { to: 0, len: 0, sum: 0, at: 0 };

    pub const fn end(&self) -> u32 {
        self.to + self.len
    }

    /// Quanto occupa nel file: a blocchi interi.
    pub const fn room(&self) -> u32 {
        self.len.next_multiple_of(BLOCK as u32)
    }

    pub fn inside(&self) -> bool {
        RAM.contains(&self.to)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Non è un file del sistema.
    Magic,
    /// L'ha scritto un programma più nuovo, o più vecchio.
    Version(u32),
    /// Il primo blocco è rovinato.
    Sum,
    /// Un pezzo andrebbe dove non può stare.
    Piece(u32),
}

/// Il file, letto e controllato: tutti gli indirizzi si possono usare.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub entry: u32,
    list: [Piece; MOST],
    count: usize,
}

impl Image {
    pub fn parse(head: &[u8; BLOCK]) -> Result<Self, Bad> {
        if head[..8] != MAGIC {
            return Err(Bad::Magic);
        }
        let word = |i: usize| u32::from_le_bytes(head.as_chunks::<4>().0[i]);
        if word(2) != VERSION {
            return Err(Bad::Version(word(2)));
        }
        let mut sum = Sum::default();
        sum.add(&head[..20]);
        sum.add(&head[24..]);
        if sum.get() != word(5) {
            return Err(Bad::Sum);
        }
        let (entry, count) = (word(3), word(4) as usize);
        if count == 0 || count > MOST {
            return Err(Bad::Sum);
        }
        let mut image = Self { entry, list: [Piece::NONE; MOST], count };
        let mut file = BLOCK as u32;
        for i in 0..count {
            let w = |k| word(6 + 4 * i + k);
            let p = Piece { to: w(0), len: w(1), sum: w(2), at: w(3) };
            let fits = |r: &Range<u32>| r.contains(&p.to) && p.len > 0 && p.len <= r.end - p.to && p.room() <= r.end - p.to;
            let before = i == 0 || image.list[i - 1].end() <= p.to;
            let place = fits(&RAM) || fits(&(PSRAM.start..DESK.start)) || fits(&(DESK.end..PSRAM.end));
            if (p.to | p.len) % 4 != 0 || !place || !before || p.at != file {
                return Err(Bad::Piece(p.to));
            }
            file += p.room();
            image.list[i] = p;
        }
        if !image.pieces().iter().any(|p| p.inside() && (p.to..p.end()).contains(&entry)) {
            return Err(Bad::Piece(entry));
        }
        Ok(image)
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.list[..self.count]
    }

    /// Quanto è lungo il file.
    pub fn size(&self) -> u32 {
        self.pieces().last().map_or(0, |p| p.at + p.room())
    }
}

/// La somma di controllo, la stessa di `vendor/esp-hal/src/psram/usb_boot.rs`: trova i dati rovinati, non chi li cambia
/// apposta. Si dà a pezzi lunghi un multiplo di 4.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sum(u32);

impl Sum {
    pub fn add(&mut self, bytes: &[u8]) {
        for w in bytes.as_chunks::<4>().0 {
            self.0 = self.0.rotate_left(1) ^ u32::from_le_bytes(*w);
        }
    }

    pub fn get(self) -> u32 {
        self.0
    }
}
