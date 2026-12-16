//! Memoria che si consuma e basta: ciò che ci si mette resta lì finché vive chi l'ha data.

use core::mem::take;

pub struct Arena<'a> {
    free: &'a mut [u8],
}

impl<'a> Arena<'a> {
    pub fn new(free: &'a mut [u8]) -> Self {
        Self { free }
    }

    /// I prossimi `n` byte, se ci sono.
    pub fn bytes(&mut self, n: usize) -> Option<&'a mut [u8]> {
        if n > self.free.len() {
            return None;
        }
        let (mine, rest) = take(&mut self.free).split_at_mut(n);
        self.free = rest;
        Some(mine)
    }

    /// `n` volte `item`. Qui, e non in pila: il task che legge la scheda ne ha poca.
    pub fn list<T: Copy>(&mut self, n: usize, item: T) -> Option<&'a mut [T]> {
        let skip = self.free.as_ptr().align_offset(align_of::<T>());
        self.bytes(skip)?;
        let to = self.bytes(n * size_of::<T>())?.as_mut_ptr().cast::<T>();
        // SAFETY: `to` è allineato e ci stanno `n` elementi, di nessun altro per tutta `'a`, e `T` è `Copy`: non c'è niente da
        // distruggere.
        unsafe {
            (0..n).for_each(|i| to.add(i).write(item));
            Some(core::slice::from_raw_parts_mut(to, n))
        }
    }

    /// I pezzi uno dietro l'altro.
    pub fn text(&mut self, parts: &[&str]) -> Option<&'a str> {
        let to = self.bytes(parts.iter().map(|p| p.len()).sum())?;
        let mut at = 0;
        for p in parts {
            to[at..at + p.len()].copy_from_slice(p.as_bytes());
            at += p.len();
        }
        core::str::from_utf8(to).ok()
    }

    /// Un nome, lettera per lettera.
    pub fn chars(&mut self, chars: impl Iterator<Item = char> + Clone) -> Option<&'a str> {
        let to = self.bytes(chars.clone().map(char::len_utf8).sum())?;
        let mut at = 0;
        for c in chars {
            at += c.encode_utf8(&mut to[at..]).len();
        }
        core::str::from_utf8(to).ok()
    }
}
