//! Lettura dei bit, dal più alto di ogni byte.

use crate::Error;

pub struct Bits<'a> {
    data: &'a [u8],
    /// Il prossimo bit da leggere, contato dall'inizio.
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// I prossimi `n` bit (al più 25) senza consumarli; oltre la fine valgono zero.
    #[inline]
    pub fn peek(&self, n: u32) -> u32 {
        debug_assert!(n <= 25);
        if n == 0 {
            return 0;
        }
        let byte = self.at >> 3;
        let mut w = 0u32;
        for i in 0..4 {
            w = w << 8 | *self.data.get(byte + i).unwrap_or(&0) as u32;
        }
        (w << (self.at & 7)) >> (32 - n)
    }

    #[inline]
    pub fn skip(&mut self, n: u32) -> Result<(), Error> {
        self.at += n as usize;
        if self.at > self.data.len() * 8 { Err(Error::Short) } else { Ok(()) }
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
        (self.data.len() * 8).saturating_sub(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legge_a_cavallo_dei_byte() {
        let mut b = Bits::new(&[0b1010_1100, 0b0101_0011, 0xFF]);
        assert_eq!(b.read(3).unwrap(), 0b101);
        assert_eq!(b.read(7).unwrap(), 0b01100_01);
        assert_eq!(b.peek(4), 0b0100);
        assert_eq!(b.read(14).unwrap(), 0b010011_11111111);
        assert_eq!(b.left(), 0);
        assert!(b.read(1).is_err());
    }
}
