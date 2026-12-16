//! GIF: la prima immagine. Le altre, se si muove, non si guardano.

use crate::{Error, Shrink, Step, Want, more, shrink, sound};
use alloc::{boxed::Box, vec, vec::Vec};

/// Punti che si tengono, un byte l'uno: le righe possono arrivare in disordine.
const MOST: usize = 4 << 20;
/// Codici possibili: 12 bit.
const CODES: usize = 4096;

pub struct Gif {
    want: Want,
    size: (u32, u32),
    /// Quella di tutti, e poi quella dell'immagine se ne ha una sua.
    palette: Vec<[u8; 3]>,
    clear: Option<u8>,
    body: Option<Box<Body>>,
}

struct Body {
    /// Sinistra, alto, larghezza, altezza.
    at: [usize; 4],
    mixed: bool,
    dots: Vec<u8>,
    done: usize,
    /// Quanti bit ha un colore, e un codice adesso.
    first: u32,
    wide: u32,
    bits: u32,
    have: u32,
    next: usize,
    last: Option<usize>,
    before: [u16; CODES],
    tail: [u8; CODES],
    end: bool,
}

fn n(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize)
}

/// La tavolozza che comincia in `at`, se `flags` dice che c'è.
fn palette(data: &[u8], at: usize, flags: u8) -> Option<Vec<[u8; 3]>> {
    let count = if flags & 0x80 != 0 { 2usize << (flags & 7) } else { return None };
    Some(data.get(at..)?.as_chunks::<3>().0.iter().take(count).copied().collect())
}

impl Gif {
    pub fn new(want: Want) -> Self {
        Self { want, size: (0, 0), palette: Vec::new(), clear: None, body: None }
    }

    pub fn step(&mut self, data: &[u8], last: bool) -> Result<Step, Error> {
        // Un'intestazione con la sua tavolozza ci sta sempre.
        if data.len() < 1024 && !last {
            return Ok(Step::More(0));
        }
        if self.size.0 == 0 {
            self.size = (n(data, 6) as u32, n(data, 8) as u32);
            sound(self.size.0, self.size.1)?;
            let flags = *data.get(10).ok_or(Error::Broken)?;
            self.palette = palette(data, 13, flags).unwrap_or_default();
            return Ok(Step::Going(13 + self.palette.len() as u64 * 3));
        }
        let Some(b) = &mut self.body else {
            return match data {
                // Un'aggiunta: interessa solo quale colore è trasparente.
                [0x21, kind, rest @ ..] => {
                    if let (0xF9, [4, flags, _, _, clear, ..]) = (*kind, rest) {
                        self.clear = (flags & 1 != 0).then_some(*clear);
                    }
                    let mut at = 2;
                    while let Some(&size) = data.get(at) {
                        at += 1 + size as usize;
                        if size == 0 {
                            return Ok(Step::Going(at as u64));
                        }
                    }
                    // Un commento lungo: ci vuole più file.
                    if last { Err(Error::Broken) } else { Ok(Step::More(0)) }
                }
                [0x2C, ..] if data.len() > 11 => {
                    let flags = data[9];
                    let own = palette(data, 10, flags);
                    let from = 10 + own.as_ref().map_or(0, |p| p.len() * 3);
                    self.palette = own.unwrap_or(core::mem::take(&mut self.palette));
                    let at = [n(data, 1), n(data, 3), n(data, 5), n(data, 7)];
                    let first = *data.get(from).ok_or(Error::Broken)? as u32;
                    let count = at[2] * at[3];
                    if count == 0 || !(1..=11).contains(&first) {
                        return Err(Error::Broken);
                    }
                    if count > MOST {
                        return Err(Error::Unsupported);
                    }
                    let dots = vec![self.clear.unwrap_or(0); count];
                    self.body = Some(Box::new(Body { at, mixed: flags & 0x40 != 0, dots, done: 0, first, wide: first + 1, bits: 0, have: 0, next: (1 << first) + 2, last: None, before: [0; CODES], tail: [0; CODES], end: false }));
                    Ok(Step::Going(from as u64 + 1))
                }
                _ => Err(Error::Broken),
            };
        };
        // Qualche pezzo per volta, da 255 byte al più.
        let mut at = 0;
        for _ in 0..24 {
            let Some(&size) = data.get(at) else { break };
            let Some(piece) = data.get(at + 1..at + 1 + size as usize) else {
                // Finisce a metà: si tiene ciò che c'è.
                b.end |= last;
                break;
            };
            at += 1 + size as usize;
            if size == 0 {
                b.end = true;
            }
            b.feed(piece);
            if b.end {
                break;
            }
        }
        if b.end || last && at >= data.len() {
            if b.done == 0 {
                return Err(Error::Broken);
            }
            let picture = b.paint(self.size, &self.palette, self.clear, &self.want);
            return Ok(Step::Done(picture));
        }
        if at == 0 { more(last) } else { Ok(Step::Going(at as u64)) }
    }
}

impl Body {
    fn feed(&mut self, piece: &[u8]) {
        let clear = 1usize << self.first;
        for byte in piece {
            self.bits |= (*byte as u32) << self.have;
            self.have += 8;
            while self.have >= self.wide && !self.end {
                let code = (self.bits & ((1 << self.wide) - 1)) as usize;
                (self.bits, self.have) = (self.bits >> self.wide, self.have - self.wide);
                if code == clear {
                    (self.wide, self.next, self.last) = (self.first + 1, clear + 2, None);
                } else if code == clear + 1 {
                    self.end = true;
                } else if !self.word(code, clear) {
                    self.end = true;
                }
            }
        }
    }

    /// I punti di un codice. `false`: non ha senso, o l'immagine è piena.
    fn word(&mut self, code: usize, clear: usize) -> bool {
        // Il codice che sta per nascere è quello di prima con il suo primo colore in fondo.
        let fresh = code == self.next;
        let from = match self.last {
            Some(l) if fresh => l,
            _ if code < clear || code >= clear + 2 && code < self.next => code,
            _ => return false,
        };
        let mut long = 1 + fresh as usize;
        let mut k = from;
        while k >= clear {
            (k, long) = (self.before[k] as usize, long + 1);
        }
        let head = k as u8;
        let end = self.done + long;
        let mut at = end;
        let mut put = |c: u8| {
            at -= 1;
            if let Some(d) = self.dots.get_mut(at) {
                *d = c;
            }
        };
        if fresh {
            put(head);
        }
        k = from;
        while k >= clear {
            put(self.tail[k]);
            k = self.before[k] as usize;
        }
        put(head);
        self.done = end;
        if let Some(l) = self.last.filter(|_| self.next < CODES) {
            (self.before[self.next], self.tail[self.next]) = (l as u16, head);
            self.next += 1;
            if self.next == 1 << self.wide && self.wide < 12 {
                self.wide += 1;
            }
        }
        self.last = Some(code);
        self.done < self.dots.len()
    }

    fn paint(&self, size: (u32, u32), palette: &[[u8; 3]], clear: Option<u8>, want: &Want) -> crate::Picture {
        let mut small = Shrink::new(size, shrink::fit(size, (want.width, want.height)));
        let [left, top, w, h] = self.at;
        // Le righe possono essere a salti: una ogni otto, poi quelle in mezzo.
        let turn = |y: usize| {
            if !self.mixed {
                return y;
            }
            let (a, b, c) = (h.div_ceil(8), h.saturating_sub(4).div_ceil(8), h.saturating_sub(2).div_ceil(4));
            match y % 8 {
                0 => y / 8,
                4 => a + y / 8,
                2 | 6 => a + b + y / 4,
                _ => a + b + c + y / 2,
            }
        };
        let mut line = vec![0u8; size.0 as usize * 3];
        for y in 0..size.1 as usize {
            line.as_chunks_mut::<3>().0.fill(want.under);
            if let Some(row) = y.checked_sub(top).filter(|y| *y < h).map(|y| &self.dots[turn(y) * w..][..w]) {
                for (to, c) in line.as_chunks_mut::<3>().0.iter_mut().skip(left).zip(row) {
                    if Some(*c) != clear {
                        *to = palette.get(*c as usize).copied().unwrap_or_default();
                    }
                }
            }
            small.push(&line);
        }
        small.finish(1, size)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Want, decode};
    use alloc::{vec, vec::Vec};

    /// 4 × 2 punti, quattro colori, con i codici mai compressi: uno per punto, e un "da capo" ogni tanto.
    fn small(mixed: bool, clear: bool) -> Vec<u8> {
        let mut g = b"GIF89a\x04\0\x02\0\x81\0\0".to_vec();
        g.extend([255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]);
        if clear {
            g.extend([0x21, 0xF9, 4, 1, 0, 0, 3, 0]);
        }
        g.extend([0x2C, 0, 0, 0, 0, 4, 0, 2, 0, if mixed { 0x40 } else { 0 }, 2]);
        let codes = [4u32, 0, 1, 4, 2, 3, 4, 3, 2, 4, 1, 0, 5];
        let (mut bits, mut n) = (0u64, 0);
        codes.iter().for_each(|c| (bits, n) = (bits | (*c as u64) << n, n + 3));
        let bytes = &bits.to_le_bytes()[..5];
        g.push(5);
        g.extend(bytes);
        g.extend([0, 0x3B]);
        g
    }

    const WANT: Want = Want { width: 4, height: 2, under: [0; 3], as_is: true };

    #[test]
    fn a_small_one() {
        let p = decode(&small(false, false), WANT).unwrap();
        assert_eq!((p.width, p.height), (4, 2));
        assert_eq!(p.pixels, vec![0xF800, 0x07E0, 0x001F, 0xFFFF, 0xFFFF, 0x001F, 0x07E0, 0xF800]);
        assert_eq!(decode(&small(false, true), WANT).unwrap().pixels[3], 0);
        assert!(decode(&small(true, false), WANT).is_ok());
    }

    #[test]
    fn broken_ones_do_not_panic() {
        let g = small(true, true);
        for n in 6..g.len() {
            _ = decode(&g[..n], WANT);
            for v in [0, 7, 0x2C, 0xFF] {
                let mut g = g.clone();
                g[n] = v;
                _ = decode(&g, WANT);
            }
        }
    }
}
