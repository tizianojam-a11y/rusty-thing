//! Codici di Huffman a tabelle: i primi [`FIRST`] bit dicono il simbolo, o in quale tabella seconda continuare.

use crate::{Error, bits::Bits, tables::*};
use alloc::{boxed::Box, vec::Vec};

/// Con 7, 8 o 9 la velocità sulla scheda è la stessa (misurato il 21/12): si tiene la tabella piccola.
const FIRST: u32 = 7;
/// Nella voce: rimanda a una tabella seconda.
const MORE: u32 = 1 << 31;

/// Una voce: nei 5 bit bassi la lunghezza del codice; nei bit 5-7 quali delle prime tre cifre non sono zero (per i libri
/// coi segni dopo il codice); dal bit 8 il simbolo (9 bit); nel bit 17 se c'è una fuga ([`ESCAPE`]); dal bit 25 quanti
/// bit si consumano, segni compresi. Oppure [`MORE`] | inizio << 5 | bit in più.
///
/// Ogni libro è completo: qualunque fila di bit comincia con un codice, quindi non ci sono voci vuote (lo controlla
/// [`Book::build`]).
///
/// La prima tabella è di lunghezza nota: l'indice viene da [`FIRST`] bit e non serve controllarlo.
pub struct Book {
    first: Box<[u32; 1 << FIRST]>,
    more: Vec<u32>,
    /// Le cifre di ogni simbolo, già `segno · |cifra|^(4/3)`: una riga di quattro o di due.
    fours: Vec<[f32; 4]>,
    twos: Vec<[f32; 2]>,
}

/// Nella voce di un simbolo del libro 11: almeno una cifra è 16, cioè una fuga.
pub const ESCAPE: u32 = 1 << 17;

/// Il simbolo di una voce.
#[inline(always)]
pub fn symbol(e: u32) -> usize {
    (e >> 8 & 511) as usize
}
/// I bit che consuma, coi segni.
#[inline(always)]
pub fn size(e: u32) -> usize {
    (e >> 25) as usize
}

/// `v^(4/3)`. Con la radice cubica: `pow` a doppia precisione, che la scheda fa a mano, costava un secondo intero di tabelle
/// all'inizio di ogni video.
pub(crate) fn pow43(v: u32) -> f32 {
    let x = v as f32;
    x * libm::cbrtf(x)
}

impl Book {
    /// Il libro dei fattori di scala: solo simboli.
    fn plain(codes: &[u32], lens: &[u8]) -> Self {
        let entries = lens.iter().enumerate().map(|(s, &l)| (s as u32) << 8 | (l as u32) << 25).collect();
        Self::build(codes, lens, entries)
    }

    /// Un libro dello spettro: `n` cifre per simbolo, in base `base`; a ognuna si toglie `less` (i libri col segno dentro
    /// il codice), oppure (`less` = 0) dopo il codice c'è un segno per ogni cifra che non è zero.
    fn spectrum(codes: &[u32], lens: &[u8], n: u32, base: u32, less: i32) -> Self {
        let digits = |s: usize| -> Vec<i32> { (0..n).rev().map(|i| (s as u32 / base.pow(i) % base) as i32 - less).collect() };
        let entries = lens
            .iter()
            .enumerate()
            .map(|(s, &l)| {
                let q = digits(s);
                let signs = if less == 0 { q.iter().filter(|v| **v != 0).count() as u32 } else { 0 };
                let mut e = (s as u32) << 8 | (l as u32 + signs) << 25;
                q.iter().take(3).enumerate().filter(|(_, v)| **v != 0).for_each(|(i, _)| e |= 1 << (5 + i));
                if base == 17 && q.contains(&16) { e | ESCAPE } else { e }
            })
            .collect();
        let value = |v: i32| pow43(v.unsigned_abs()) * v.signum() as f32;
        let rows = (0..codes.len()).map(|s| digits(s).into_iter().map(value).collect::<Vec<_>>());
        let mut book = Self::build(codes, lens, entries);
        if n == 4 {
            book.fours = rows.map(|v| [v[0], v[1], v[2], v[3]]).collect();
        } else {
            book.twos = rows.map(|v| [v[0], v[1]]).collect();
        }
        book
    }

    fn build(codes: &[u32], lens: &[u8], entries: Vec<u32>) -> Self {
        let (mut first, mut more) = (Box::new([0u32; 1 << FIRST]), Vec::new());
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
                first[head] = MORE | (more.len() as u32) << 5 | e;
                more.resize(more.len() + (1 << e), 0);
            }
        }
        for (sym, (&c, &l)) in codes.iter().zip(lens).enumerate() {
            let l = l as u32;
            let entry = entries[sym] | l;
            if l <= FIRST {
                let from = (c << (FIRST - l)) as usize;
                first[from..from + (1 << (FIRST - l))].fill(entry);
            } else {
                let link = first[(c >> (l - FIRST)) as usize];
                let (at, e) = (((link & !MORE) >> 5) as usize, link & 31);
                let tail = c & ((1 << (l - FIRST)) - 1);
                let from = at + (tail << (e - (l - FIRST))) as usize;
                more[from..from + (1 << (e - (l - FIRST)))].fill(entry);
            }
        }
        assert!(first.iter().chain(&more).all(|e| *e != 0), "libro incompleto");
        Self { first, more, fours: Vec::new(), twos: Vec::new() }
    }

    /// La voce del codice in testa a `w` ([`Bits::window`]).
    #[inline(always)]
    pub fn find(&self, w: u32) -> u32 {
        let e = self.first[(w >> (32 - FIRST)) as usize];
        if e & MORE == 0 {
            return e;
        }
        // I codici lunghi: `e & 31` bit in più, almeno uno.
        core::hint::cold_path();
        let at = ((e & !MORE) >> 5) + (w << FIRST >> (32 - (e & 31)));
        self.more[at as usize]
    }

    /// I quattro valori del simbolo di `e`, una voce di questo libro (1-4).
    #[inline(always)]
    pub fn four(&self, e: u32) -> &[f32; 4] {
        debug_assert!(symbol(e) < self.fours.len());
        // SAFETY: `find` dà solo voci di questo libro, e [`Book::spectrum`] mette una riga per ogni simbolo.
        unsafe { self.fours.get_unchecked(symbol(e)) }
    }

    /// I due valori del simbolo di `e`, una voce di questo libro (5-11).
    #[inline(always)]
    pub fn two(&self, e: u32) -> &[f32; 2] {
        debug_assert!(symbol(e) < self.twos.len());
        // SAFETY: come `four`.
        unsafe { self.twos.get_unchecked(symbol(e)) }
    }

    /// Il prossimo simbolo del libro dei fattori di scala.
    #[inline]
    pub fn scale(&self, b: &mut Bits) -> Result<i32, Error> {
        let e = self.find(b.window());
        b.skip(e & 31)?;
        Ok(symbol(e) as i32)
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
                Book::spectrum(&BOOK1_CODES, &BOOK1_LENS, 4, 3, 1),
                Book::spectrum(&BOOK2_CODES, &BOOK2_LENS, 4, 3, 1),
                Book::spectrum(&BOOK3_CODES, &BOOK3_LENS, 4, 3, 0),
                Book::spectrum(&BOOK4_CODES, &BOOK4_LENS, 4, 3, 0),
                Book::spectrum(&BOOK5_CODES, &BOOK5_LENS, 2, 9, 4),
                Book::spectrum(&BOOK6_CODES, &BOOK6_LENS, 2, 9, 4),
                Book::spectrum(&BOOK7_CODES, &BOOK7_LENS, 2, 8, 0),
                Book::spectrum(&BOOK8_CODES, &BOOK8_LENS, 2, 8, 0),
                Book::spectrum(&BOOK9_CODES, &BOOK9_LENS, 2, 13, 0),
                Book::spectrum(&BOOK10_CODES, &BOOK10_LENS, 2, 13, 0),
                Book::spectrum(&BOOK11_CODES, &BOOK11_LENS, 2, 17, 0),
            ],
            scale: Book::plain(&SCF_CODES, &SCF_LENS),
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
            let book = Book::plain(codes, lens);
            for (sym, (&c, &l)) in codes.iter().zip(lens).enumerate() {
                // Il codice in testa a 4 byte, seguito da uni: il lettore non deve guardarli.
                let w = (c << (32 - l)) | (u32::MAX >> l);
                let bytes = w.to_be_bytes();
                let mut input = crate::bits::Input::default();
                let mut b = input.load(&bytes);
                assert_eq!(book.scale(&mut b).unwrap(), sym as i32);
                assert_eq!(b.left(), 32 - l as usize);
            }
        }
    }
}
