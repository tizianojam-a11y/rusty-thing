//! Codici di Huffman a tabelle: i primi [`FIRST`] bit dicono il simbolo, o in quale tabella seconda continuare.

use crate::{Error, bits::Bits, tables::*};
use alloc::vec::Vec;

const FIRST: u32 = 9;
/// Nella voce: rimanda a una tabella seconda.
const MORE: u32 = 1 << 31;

/// Una voce: simbolo << 16 | lunghezza del codice; oppure [`MORE`] | inizio << 5 | bit in più. 0 = codice che non esiste.
pub struct Book {
    table: Vec<u32>,
}

impl Book {
    pub fn new(codes: &[u32], lens: &[u8]) -> Self {
        let mut table = alloc::vec![0u32; 1 << FIRST];
        // I codici lunghi, raggruppati per i primi FIRST bit: quanti bit in più servono al più lungo del gruppo.
        let mut extra = [0u32; 1 << FIRST];
        for (&c, &l) in codes.iter().zip(lens) {
            let l = l as u32;
            if l > FIRST {
                let head = (c >> (l - FIRST)) as usize;
                extra[head] = extra[head].max(l - FIRST);
            }
        }
        for (head, &e) in extra.iter().enumerate() {
            if e > 0 {
                table[head] = MORE | (table.len() as u32) << 5 | e;
                table.resize(table.len() + (1 << e), 0);
            }
        }
        for (sym, (&c, &l)) in codes.iter().zip(lens).enumerate() {
            let l = l as u32;
            let entry = (sym as u32) << 16 | l;
            if l <= FIRST {
                let from = (c << (FIRST - l)) as usize;
                table[from..from + (1 << (FIRST - l))].fill(entry);
            } else {
                let link = table[(c >> (l - FIRST)) as usize];
                let (at, e) = (((link & !MORE) >> 5) as usize, link & 31);
                let tail = c & ((1 << (l - FIRST)) - 1);
                let from = at + (tail << (e - (l - FIRST))) as usize;
                table[from..from + (1 << (e - (l - FIRST)))].fill(entry);
            }
        }
        Self { table }
    }

    /// Il prossimo simbolo.
    #[inline]
    pub fn read(&self, b: &mut Bits) -> Result<u32, Error> {
        let mut e = self.table[b.peek(FIRST) as usize];
        if e & MORE != 0 {
            let (at, n) = (((e & !MORE) >> 5) as usize, e & 31);
            e = self.table[at + (b.peek(FIRST + n) & ((1 << n) - 1)) as usize];
        }
        let len = e & 0xFF;
        if len == 0 {
            return Err(Error::Broken);
        }
        b.skip(len)?;
        Ok(e >> 16)
    }
}

/// I dodici libri: lo spettro (1-11) e i fattori di scala.
pub struct Books {
    pub spectrum: [Book; 11],
    pub scale: Book,
}

impl Books {
    pub fn new() -> Self {
        Self {
            spectrum: [
                Book::new(&BOOK1_CODES, &BOOK1_LENS),
                Book::new(&BOOK2_CODES, &BOOK2_LENS),
                Book::new(&BOOK3_CODES, &BOOK3_LENS),
                Book::new(&BOOK4_CODES, &BOOK4_LENS),
                Book::new(&BOOK5_CODES, &BOOK5_LENS),
                Book::new(&BOOK6_CODES, &BOOK6_LENS),
                Book::new(&BOOK7_CODES, &BOOK7_LENS),
                Book::new(&BOOK8_CODES, &BOOK8_LENS),
                Book::new(&BOOK9_CODES, &BOOK9_LENS),
                Book::new(&BOOK10_CODES, &BOOK10_LENS),
                Book::new(&BOOK11_CODES, &BOOK11_LENS),
            ],
            scale: Book::new(&SCF_CODES, &SCF_LENS),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ogni codice di ogni libro, scritto e riletto, dà il suo simbolo.
    #[test]
    fn ogni_codice_torna_il_suo_simbolo() {
        let all: [(&[u32], &[u8]); 12] = [
            (&BOOK1_CODES, &BOOK1_LENS),
            (&BOOK2_CODES, &BOOK2_LENS),
            (&BOOK3_CODES, &BOOK3_LENS),
            (&BOOK4_CODES, &BOOK4_LENS),
            (&BOOK5_CODES, &BOOK5_LENS),
            (&BOOK6_CODES, &BOOK6_LENS),
            (&BOOK7_CODES, &BOOK7_LENS),
            (&BOOK8_CODES, &BOOK8_LENS),
            (&BOOK9_CODES, &BOOK9_LENS),
            (&BOOK10_CODES, &BOOK10_LENS),
            (&BOOK11_CODES, &BOOK11_LENS),
            (&SCF_CODES, &SCF_LENS),
        ];
        for (codes, lens) in all {
            let book = Book::new(codes, lens);
            for (sym, (&c, &l)) in codes.iter().zip(lens).enumerate() {
                // Il codice in testa a 4 byte, seguito da uni: il lettore non deve guardarli.
                let w = (c << (32 - l)) | (u32::MAX >> l);
                let bytes = w.to_be_bytes();
                let mut b = Bits::new(&bytes);
                assert_eq!(book.read(&mut b).unwrap(), sym as u32);
                assert_eq!(b.left(), 32 - l as usize);
            }
        }
    }
}
