//! Gli archivi zip, e l'XML che i documenti d'ufficio ci tengono dentro ([`xml`]).
//!
//! Un documento si tiene in memoria compresso, e se ne apre una parte per volta. Salvando, le parti che non si sono toccate
//! si ricopiano come sono, senza scioglierle: ciò che non conosciamo non si perde, e si fa prima.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod parts;
pub mod xml;

use alloc::{string::String, vec::Vec};
use core::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// Non è un archivio.
    Not,
    /// È rovinato.
    Broken,
    /// Un documento di Office con la password.
    Locked,
    /// Un documento di Office di prima del 2007.
    Old,
    /// Una parte compressa in un modo che non conosciamo.
    Unknown,
    /// Troppo grande per starci.
    Big,
}

struct Entry {
    name: String,
    method: u16,
    flags: u16,
    crc: u32,
    size: usize,
    /// Dove sono i suoi byte.
    packed: Range<usize>,
}

pub struct Archive {
    data: Vec<u8>,
    entries: Vec<Entry>,
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

const TAIL: &[u8] = b"PK\x05\x06";
const ROW: &[u8] = b"PK\x01\x02";
const HEAD: &[u8] = b"PK\x03\x04";
/// Come cominciano i documenti di Office prima del 2007, e quelli chiusi con una password.
const OLE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0];

impl Archive {
    pub fn open(data: Vec<u8>) -> Result<Self, Trouble> {
        if data.starts_with(OLE) {
            let mark: Vec<u8> = "EncryptedPackage".bytes().flat_map(|b| [b, 0]).collect();
            return Err(if data.windows(mark.len()).any(|w| w == mark) { Trouble::Locked } else { Trouble::Old });
        }
        // L'indice sta in fondo, e dopo può esserci un commento.
        let from = data.len().saturating_sub(22 + 0xFFFF);
        let Some(tail) = data[from..].windows(4).rposition(|w| w == TAIL).map(|i| from + i) else {
            return Err(if data.starts_with(b"PK") { Trouble::Broken } else { Trouble::Not });
        };
        let entries = Self::index(&data, tail).ok_or(Trouble::Broken)?;
        Ok(Self { data, entries })
    }

    fn index(data: &[u8], tail: usize) -> Option<Vec<Entry>> {
        let (count, mut at) = (u16_at(data, tail + 10)?, u32_at(data, tail + 16)?);
        let mut entries = Vec::new();
        for _ in 0..count {
            if data.get(at..at + 4)? != ROW {
                return None;
            }
            let name = data.get(at + 46..at + 46 + u16_at(data, at + 28)?)?;
            let (packed, head) = (u32_at(data, at + 20)?, u32_at(data, at + 42)?);
            if data.get(head..head + 4)? != HEAD {
                return None;
            }
            let from = head + 30 + u16_at(data, head + 26)? + u16_at(data, head + 28)?;
            data.get(from..from.checked_add(packed)?)?;
            let entry = Entry {
                name: String::from_utf8_lossy(name).replace('\\', "/"),
                method: u16_at(data, at + 10)? as u16,
                flags: u16_at(data, at + 8)? as u16,
                crc: u32_at(data, at + 16)? as u32,
                size: u32_at(data, at + 24)?,
                packed: from..from + packed,
            };
            entries.push(entry);
            at += 46 + name.len() + u16_at(data, at + 30)? + u16_at(data, at + 32)?;
        }
        Some(entries)
    }

    /// Quanti byte è, tutto.
    pub fn weight(&self) -> usize {
        self.data.len()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// Le maiuscole non contano, e una barra all'inizio nemmeno: nei documenti succede.
    fn find(&self, name: &str) -> Option<&Entry> {
        let name = name.trim_start_matches('/');
        self.entries.iter().find(|e| e.name.trim_start_matches('/').eq_ignore_ascii_case(name))
    }

    pub fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// Una parte sciolta, se sta in `most` byte. `None` se non c'è.
    pub fn read(&self, name: &str, most: usize) -> Option<Result<Vec<u8>, Trouble>> {
        self.find(name).map(|e| self.melt(e, most))
    }

    /// Una parte di testo. I documenti sono in UTF-8, e qualcuno comincia con il suo segno.
    pub fn text(&self, name: &str, most: usize) -> Option<Result<String, Trouble>> {
        self.read(name, most).map(|r| {
            let bytes = r?;
            let mut text = match bytes.as_slice() {
                [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&rest.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()),
                [0xFE, 0xFF, rest @ ..] => String::from_utf16_lossy(&rest.as_chunks().0.iter().map(|c| u16::from_be_bytes(*c)).collect::<Vec<_>>()),
                _ => String::from_utf8(bytes).map_err(|_| Trouble::Broken)?,
            };
            if text.starts_with('\u{FEFF}') {
                text.remove(0);
            }
            Ok(text)
        })
    }

    fn melt(&self, e: &Entry, most: usize) -> Result<Vec<u8>, Trouble> {
        let packed = &self.data[e.packed.clone()];
        if e.flags & 1 != 0 {
            return Err(Trouble::Locked);
        }
        if e.size > most {
            return Err(Trouble::Big);
        }
        let out = match e.method {
            0 => packed.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(packed, e.size).map_err(|_| Trouble::Broken)?,
            _ => return Err(Trouble::Unknown),
        };
        if out.len() != e.size || crc(&out) != e.crc {
            return Err(Trouble::Broken);
        }
        Ok(out)
    }
}

/// Un archivio nuovo.
#[derive(Default)]
pub struct Packer {
    out: Vec<u8>,
    index: Vec<u8>,
    count: u16,
}

/// Il primo gennaio 1980: gli zip non sanno dire «non so», e nei documenti la data non la guarda nessuno.
const DAY: u16 = 1 << 5 | 1;

impl Packer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aggiunge una parte, compressa se conviene.
    pub fn add(&mut self, name: &str, data: &[u8]) {
        let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
        match packed.len() < data.len() {
            true => self.put(name, 8, crc(data), data.len(), &packed),
            false => self.put(name, 0, crc(data), data.len(), data),
        }
    }

    /// Ricopia una parte com'è.
    pub fn copy(&mut self, from: &Archive, name: &str) {
        if let Some(e) = from.find(name) {
            self.put(&e.name, e.method, e.crc, e.size, &from.data[e.packed.clone()]);
        }
    }

    fn put(&mut self, name: &str, method: u16, crc: u32, size: usize, packed: &[u8]) {
        let at = self.out.len() as u32;
        let mut row = Vec::with_capacity(46 + name.len());
        // 0x800: il nome è in UTF-8.
        for v in [20, 0x800, method, 0, DAY] {
            row.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc, packed.len() as u32, size as u32, name.len() as u32] {
            row.extend_from_slice(&v.to_le_bytes());
        }
        self.out.extend_from_slice(HEAD);
        self.out.extend_from_slice(&row);
        self.out.extend_from_slice(name.as_bytes());
        self.out.extend_from_slice(packed);
        self.index.extend_from_slice(ROW);
        self.index.extend_from_slice(&20u16.to_le_bytes());
        self.index.extend_from_slice(&row);
        // Commento, disco, attributi: niente.
        self.index.extend_from_slice(&[0; 10]);
        self.index.extend_from_slice(&at.to_le_bytes());
        self.index.extend_from_slice(name.as_bytes());
        self.count += 1;
    }

    pub fn finish(mut self) -> Vec<u8> {
        let at = self.out.len() as u32;
        self.out.extend_from_slice(&self.index);
        self.out.extend_from_slice(TAIL);
        for v in [0, 0, self.count, self.count] {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
        self.out.extend_from_slice(&(self.index.len() as u32).to_le_bytes());
        self.out.extend_from_slice(&at.to_le_bytes());
        self.out.extend_from_slice(&[0, 0]);
        self.out
    }
}

/// Il controllo degli zip, quattro bit alla volta: la tabella sta in una riga di cache.
fn crc(data: &[u8]) -> u32 {
    const TABLE: [u32; 16] = {
        let (mut t, mut i) = ([0; 16], 0);
        while i < 16 {
            let (mut c, mut k) = (i as u32, 0);
            while k < 4 {
                c = if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !data.iter().fold(!0u32, |c, b| {
        let c = c ^ *b as u32;
        let c = c >> 4 ^ TABLE[(c & 15) as usize];
        c >> 4 ^ TABLE[(c & 15) as usize]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn sample() -> Vec<u8> {
        let mut p = Packer::new();
        p.add("uno.xml", "<a>è</a>".repeat(500).as_bytes());
        p.add("cartella/due.bin", &[1, 2, 3]);
        p.add("vuoto", &[]);
        p.finish()
    }

    #[test]
    fn what_goes_in_comes_out() {
        assert_eq!(crc(b"123456789"), 0xCBF4_3926);
        let a = Archive::open(sample()).unwrap();
        assert!(a.names().eq(["uno.xml", "cartella/due.bin", "vuoto"]));
        assert_eq!(a.text("/UNO.xml", 9999).unwrap().unwrap(), "<a>è</a>".repeat(500));
        assert_eq!(a.read("cartella/due.bin", 99).unwrap().unwrap(), [1, 2, 3]);
        assert_eq!(a.read("uno.xml", 99).unwrap(), Err(Trouble::Big));
        assert!(a.read("tre", 99).is_none());
        // Copiata senza scioglierla, resta uguale.
        let mut p = Packer::new();
        a.names().for_each(|n| p.copy(&a, n));
        assert!(p.finish() == sample());
    }

    #[test]
    fn what_is_not_an_archive_says_so() {
        let why = |d: &[u8]| Archive::open(d.to_vec()).err();
        assert_eq!((why(b""), why(b"ciao a tutti"), why(b"PK\x03\x04 e poi niente")), (Some(Trouble::Not), Some(Trouble::Not), Some(Trouble::Broken)));
        let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0, 0];
        assert_eq!(why(&ole), Some(Trouble::Old));
        "EncryptedPackage".bytes().for_each(|b| ole.extend([b, 0]));
        assert_eq!(why(&ole), Some(Trouble::Locked));
    }

    #[test]
    fn a_ruined_archive_never_panics() {
        let good = sample();
        let mut seed = 7u32;
        let mut dice = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n
        };
        for _ in 0..20_000 {
            let mut bad = good.clone();
            for _ in 0..=dice(4) {
                let at = dice(bad.len());
                bad[at] = dice(256) as u8;
            }
            bad.truncate(bad.len() - dice(3) * dice(60));
            if let Ok(a) = Archive::open(bad) {
                for n in ["uno.xml", "cartella/due.bin", "vuoto"] {
                    let _ = a.read(n, 1 << 20);
                }
            }
        }
    }
}
