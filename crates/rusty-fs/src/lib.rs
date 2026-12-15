//! Le schede di memoria: dove sono i volumi, che formato hanno, che cosa contengono.
//!
//! Si legge dritto nella memoria di chi chiama, e i pezzi vicini sulla scheda diventano un'unica
//! richiesta: è ciò che fa andare una scheda alla sua velocità. Vede il disco solo come blocchi da 512
//! byte ([`Disk`]), quindi si prova tutto sul PC.
//!
//! Fonti: "exFAT file system specification" e "FAT32 File System Specification" di Microsoft; per GPT la
//! specifica UEFI, capitolo 5.
//!
//! Una scheda rovinata dà [`Fault::Broken`], mai un panico né un giro senza fine: i numeri che ci sono
//! scritti non si credono prima di averli controllati.

#![no_std]
#![forbid(unsafe_code)]

mod boot;
mod dir;
mod table;
mod volume;

pub use boot::{Format, identify};
pub use dir::{Dir, Entry, Name, Time};
pub use table::{Part, Parts, parts};
pub use volume::{File, Volume};

pub const BLOCK: usize = 512;

/// Una scheda, o una sua immagine.
pub trait Disk {
    type Error: core::fmt::Debug;

    /// Quanti blocchi ha.
    fn blocks(&self) -> u64;

    /// Legge da `at` tanti blocchi quanti ne stanno in `to`, che ne contiene un numero intero.
    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), Self::Error>;
}

impl<D: Disk> Disk for &mut D {
    type Error = D::Error;

    fn blocks(&self) -> u64 {
        (**self).blocks()
    }

    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), D::Error> {
        (**self).read(at, to)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fault<E> {
    /// La scheda non risponde.
    Disk(E),
    /// Ciò che c'è scritto non sta in piedi.
    Broken,
    /// Un formato che non si legge.
    Unknown(Format),
    NotFound,
}

impl<E> From<E> for Fault<E> {
    fn from(e: E) -> Self {
        Self::Disk(e)
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u32_at(b, at) as u64 | (u32_at(b, at + 4) as u64) << 32
}
