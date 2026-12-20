//! Lettura a bit di una NAL (Rec. ITU-T H.264, 7.2 e 9.1): prima si tolgono i byte di prevenzione (`00 00 03`), poi
//! si leggono numeri fissi e codici Exp-Golomb.

use alloc::vec::Vec;

use crate::Error;

/// I byte della NAL senza i `03` messi per non far comparire un falso inizio (7.4.1).
pub fn rbsp(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

pub struct Bits<'a> {
    data: &'a [u8],
    /// Il prossimo bit da leggere.
    pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn bit(&mut self) -> Result<u32, Error> {
        let b = *self.data.get(self.pos >> 3).ok_or(Error::Short)?;
        let v = (b >> (7 - (self.pos & 7))) & 1;
        self.pos += 1;
        Ok(v as u32)
    }

    pub fn flag(&mut self) -> Result<bool, Error> {
        Ok(self.bit()? == 1)
    }

    /// `u(n)`, al più 32 bit.
    pub fn u(&mut self, n: u32) -> Result<u32, Error> {
        let mut v = 0u32;
        for _ in 0..n {
            v = v << 1 | self.bit()?;
        }
        Ok(v)
    }

    /// `ue(v)` (9.1).
    pub fn ue(&mut self) -> Result<u32, Error> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return Err(Error::Broken);
            }
        }
        Ok(((1u64 << zeros) - 1 + self.u(zeros)? as u64) as u32)
    }

    /// `se(v)` (9.1.1).
    pub fn se(&mut self) -> Result<i32, Error> {
        let k = self.ue()? as i64;
        Ok(if k & 1 == 1 { (k + 1) / 2 } else { -(k / 2) } as i32)
    }

    /// `more_rbsp_data()` (7.2): ci sono ancora bit prima del bit di chiusura.
    pub fn more(&self) -> bool {
        let Some(last) = self.data.iter().rposition(|&b| b != 0) else { return false };
        let stop = last * 8 + 7 - self.data[last].trailing_zeros() as usize;
        self.pos < stop
    }
}
