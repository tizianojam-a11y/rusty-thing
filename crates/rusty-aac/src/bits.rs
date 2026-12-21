//! Lettura dei bit, dal più alto di ogni byte.

use crate::{Error, math::word};
use alloc::vec::Vec;

/// Zeri in fondo ai dati: chi legge oltre la fine trova questi.
const PAD: usize = 8;

/// Una copia dei dati da leggere, con [`PAD`] zeri in fondo. Con gli zeri la lettura non ha casi particolari, e nei giri
/// dei simboli non c'è nessuna chiamata: le variabili stanno nei registri che non si devono salvare.
#[derive(Default)]
pub struct Input(Vec<u8>);

impl Input {
    pub fn load(&mut self, data: &[u8]) -> Bits<'_> {
        self.0.clear();
        self.0.extend_from_slice(data);
        self.0.resize(data.len() + PAD, 0);
        Bits { data: &self.0, last: data.len() + PAD - 4, at: 0 }
    }
}

#[derive(Clone, Copy)]
pub struct Bits<'a> {
    /// Coi [`PAD`] zeri in fondo.
    data: &'a [u8],
    /// L'ultimo posto da cui si leggono quattro byte: lì sono tutti zero.
    last: usize,
    /// Il prossimo bit da leggere, contato dall'inizio.
    at: usize,
}

impl Bits<'_> {
    /// I prossimi bit, dal più alto: almeno 25 sono buoni. Oltre la fine valgono zero.
    #[inline(always)]
    pub fn window(&self) -> u32 {
        // SAFETY: `last + 4` è la lunghezza di `data` ([`Input::load`]).
        let w = unsafe { word(self.data, (self.at >> 3).min(self.last)) };
        w << (self.at & 7)
    }

    /// Avanza senza guardare la fine: chi lo usa chiama [`Bits::check`] quando ha finito.
    #[inline(always)]
    pub fn advance(&mut self, n: usize) {
        self.at += n;
    }

    /// Non si è letto oltre la fine.
    #[inline]
    pub fn check(&self) -> Result<(), Error> {
        if self.at > (self.data.len() - PAD) * 8 { Err(Error::Short) } else { Ok(()) }
    }

    /// I prossimi `n` bit (al più 25) senza consumarli.
    #[inline]
    pub fn peek(&self, n: u32) -> u32 {
        debug_assert!(n <= 25);
        if n == 0 { 0 } else { self.window() >> (32 - n) }
    }

    #[inline]
    pub fn skip(&mut self, n: u32) -> Result<(), Error> {
        self.advance(n as usize);
        self.check()
    }

    /// `n` bit, al più 25.
    #[inline]
    pub fn read(&mut self, n: u32) -> Result<u32, Error> {
        let v = self.peek(n);
        self.skip(n)?;
        Ok(v)
    }

    #[inline]
    pub fn bit(&mut self) -> Result<bool, Error> {
        Ok(self.read(1)? == 1)
    }

    /// Al prossimo byte intero.
    pub fn align(&mut self) {
        self.at = self.at.next_multiple_of(8);
    }

    pub fn left(&self) -> usize {
        ((self.data.len() - PAD) * 8).saturating_sub(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legge_a_cavallo_dei_byte() {
        let mut input = Input::default();
        let mut b = input.load(&[0b1010_1100, 0b0101_0011, 0xFF]);
        assert_eq!(b.read(3).unwrap(), 0b101);
        assert_eq!(b.read(7).unwrap(), 0b01100_01);
        assert_eq!(b.peek(4), 0b0100);
        assert_eq!(b.read(14).unwrap(), 0b010011_11111111);
        assert_eq!(b.left(), 0);
        assert!(b.read(1).is_err());
        // Anche molto oltre la fine: zeri.
        b.advance(1000);
        assert_eq!(b.window(), 0);
    }
}
