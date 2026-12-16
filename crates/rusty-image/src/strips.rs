//! Le righe già sciolte dal chip, in RGB565 o in grigio, verso l'immagine piccola.
//!
//! Un quadratino di 2 × 2 o 3 × 3 punti si somma tutto insieme, con i tre colori in un numero solo: è il grosso del lavoro,
//! e costa una somma a punto. Il resto, che non è mai un numero intero, lo fa [`Shrink`].

use crate::{Picture, Want, plan::Ready, shrink, shrink::{Dot, Shrink}};
use alloc::{vec, vec::Vec};
use rusty_abi::jpeg::GRAY;

/// I tre colori di un punto lontani tra loro, così se ne sommano 32 senza che si tocchino: verde, rosso, blu.
#[inline(always)]
fn spread(p: u16) -> u32 {
    (p as u32 | (p as u32) << 16) & 0x07E0_F81F
}

/// Come [`spread`] di due punti vicini, già sommati: il verde dell'uno sta dove l'altro ha rosso e blu.
#[inline(always)]
fn both(pair: u32) -> u32 {
    (pair & 0x07E0_F81F) + (pair.rotate_left(16) & 0x07E0_F81F)
}

/// Un punto a 8 bit per colore: i bit alti si ripetono in fondo, così il bianco resta bianco.
#[inline(always)]
fn widen(p: u16) -> Dot {
    let p = p as u32;
    let (rb, g) = ((p & 0xF800) << 5 | p & 31, p >> 5 & 63);
    [rb << 3 | rb >> 2 & 0x0007_0007, g << 2 | g >> 4]
}

pub struct Strips {
    turn: u8,
    size: (u32, u32),
    /// Punti di una riga come arriva, anche quelli oltre il bordo.
    line: usize,
    gray: bool,
    /// Il lato del quadratino, e quante righe ha già quello in corso.
    side: usize,
    have: usize,
    sums: Vec<u32>,
    left: u32,
    /// Non c'è da rimpicciolire: si copia.
    same: Option<Vec<u16>>,
    small: Shrink,
}

impl Strips {
    /// L'immagine è grande `size` e arriva in righe di `line` punti. `turn`: come va girata, da 1 a 8.
    pub fn new(size: (u32, u32), line: usize, gray: bool, turn: u8, want: &Want) -> Self {
        let turn = if want.as_is { 1 } else { turn };
        let to = shrink::fit(size, shrink::room(want, turn));
        // Dopo due o tre righe la somma è già in memoria, e 4 × 4 punti ci stanno larghi.
        let side = (size.0 / to.0.max(1)).min(size.1 / to.1.max(1)).clamp(1, 4);
        let middle = (size.0.div_ceil(side), size.1.div_ceil(side));
        let to = (to.0.min(middle.0), to.1.min(middle.1));
        let same = (to == size && !gray).then(|| Vec::with_capacity((size.0 * size.1) as usize));
        Self {
            turn,
            size,
            line,
            gray,
            side: side as usize,
            have: 0,
            sums: vec![0; middle.0 as usize],
            left: size.1,
            same,
            small: Shrink::new(middle, to),
        }
    }

    /// Per le righe che il chip ricava da questo file.
    pub fn of(ready: &Ready, want: &Want) -> Self {
        let p = &ready.plan;
        let want = Want { width: want.width.max(1), height: want.height.max(1), ..*want };
        Self::new((p.width as u32, p.height as u32), p.whole().0 as usize, p.sampling == GRAY, ready.turn, &want)
    }

    /// Le prossime righe intere. Quelle oltre il bordo non contano.
    pub fn push(&mut self, rows: &[u8]) {
        let wide = self.size.0 as usize;
        for row in rows.chunks_exact(self.line * if self.gray { 1 } else { 2 }) {
            if self.left == 0 {
                return;
            }
            self.left -= 1;
            if self.gray {
                self.gather(row[..wide].chunks(self.side).map(|c| c.iter().map(|v| *v as u32).sum()));
            } else {
                let row = &row.as_chunks::<2>().0[..wide];
                if let Some(same) = &mut self.same {
                    same.extend(row.iter().map(|p| u16::from_le_bytes(*p)));
                    continue;
                }
                match self.side {
                    1 => {
                        self.small.push_dots(row.iter().map(|p| widen(u16::from_le_bytes(*p))));
                        continue;
                    }
                    2 => self.boxes::<1, 1>(row, |[a]| [both(a)]),
                    // Due quadratini in tre coppie: quella in mezzo si divide.
                    3 => self.boxes::<3, 2>(row, |[a, b, c]| [both(a) + spread(b as u16), spread((b >> 16) as u16) + both(c)]),
                    _ => self.boxes::<2, 1>(row, |[a, b]| [both(a) + both(b)]),
                }
            }
            self.have += 1;
            if self.have == self.side || self.left == 0 {
                self.emit();
            }
        }
    }

    #[inline(always)]
    fn gather(&mut self, sums: impl Iterator<Item = u32>) {
        self.sums.iter_mut().zip(sums).for_each(|(to, v)| *to += v);
    }

    /// Somma i quadratini di una riga: `sum` ne fa `N` da `PAIRS` coppie di punti. Quelli in fondo, se non bastano, uno a uno.
    #[inline(always)]
    fn boxes<const PAIRS: usize, const N: usize>(&mut self, row: &[[u8; 2]], sum: impl Fn([u32; PAIRS]) -> [u32; N]) {
        let pairs = row.as_flattened().as_chunks::<4>().0.as_chunks::<PAIRS>().0;
        let (whole, rest) = self.sums.as_chunks_mut::<N>();
        for (to, from) in whole.iter_mut().zip(pairs) {
            let v = sum(from.map(u32::from_le_bytes));
            (0..N).for_each(|i| to[i] += v[i]);
        }
        let done = whole.len().min(pairs.len()) * N;
        let left = whole.as_flattened_mut().iter_mut().chain(rest).skip(done);
        for (to, from) in left.zip(row[done * self.side..].chunks(self.side)) {
            *to += from.iter().map(|p| spread(u16::from_le_bytes(*p))).sum::<u32>();
        }
    }

    /// Una riga di quadratini finita: la media, di nuovo a 8 bit per colore.
    fn emit(&mut self) {
        let (wide, n) = (self.sums.len(), self.side as u32);
        // L'ultimo quadratino può essere più stretto degli altri.
        let last = self.size.0 - (wide as u32 - 1) * n;
        let scale = |most: u32, across: u32| (255 << 16) / (most * across * self.have as u32);
        let scales = |across| [scale(31, across), scale(63, across), scale(255, across)];
        let (usual, edge, gray) = (scales(n), scales(last), self.gray);
        let up = |v: u32, s: u32| ((v * s + (1 << 15)) >> 16).min(255);
        let dots = self.sums.iter_mut().enumerate().map(|(x, sum)| {
            let s = if x + 1 == wide { &edge } else { &usual };
            let v = core::mem::take(sum);
            if gray {
                let v = up(v, s[2]);
                [v << 16 | v, v]
            } else {
                [up(v >> 11 & 0x3FF, s[0]) << 16 | up(v & 0x7FF, s[0]), up(v >> 21, s[1])]
            }
        });
        self.have = 0;
        self.small.push_dots(dots);
    }

    /// Ciò che non è arrivato è nero.
    pub fn finish(mut self) -> Picture {
        if let Some(same) = self.same {
            self.small.put(same);
        }
        self.small.finish(self.turn, self.size)
    }
}
