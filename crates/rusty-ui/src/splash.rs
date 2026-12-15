//! La schermata di apertura: il polpo che morde il panino col chip.
//!
//! L'animazione è un file prodotto da `tools/splashgen.py`: una griglia di quadretti con pochi
//! colori, e per ogni fotogramma solo ciò che cambia dal precedente. Il formato è descritto lì.

use crate::{BAND, Bands, Painter, Rect};
use rusty_hal::{SCREEN_H, SCREEN_W};

static MOVIE: &[u8] = include_bytes!("../assets/splash.bin");

/// Quadretti, e pixel per lato di ognuno.
const W: usize = 340;
const H: usize = 200;
const SIDE: i32 = 3;
const LEFT: i32 = (SCREEN_W as i32 - W as i32 * SIDE) / 2;

const FRAME_US: u64 = 1_000_000 / 30;
/// L'ultimo fotogramma, che è il logo intero, resta un momento.
const HOLD_US: u64 = 600_000;
const END_US: u64 = (FRAMES as u64 - 1) * FRAME_US + HOLD_US;

const fn half(at: usize) -> usize {
    MOVIE[at] as usize | (MOVIE[at + 1] as usize) << 8
}

const FRAMES: usize = half(4);
const COLORS: usize = half(6);
const SIZES: usize = 8 + 2 * COLORS;
const DATA: usize = SIZES + 4 * FRAMES;
const _: () = assert!(half(0) == W && half(2) == H && COLORS <= 256 && FRAMES > 0);

pub struct Splash {
    cells: [u8; W * H],
    colors: [u16; 256],
    /// Fotogrammi già applicati, e dove comincia il prossimo.
    frame: usize,
    at: usize,
    /// Istante del primo fotogramma, dalla prima chiamata a [`Splash::advance`].
    start: Option<u64>,
    dirty: Bands,
}

impl Splash {
    pub const fn new() -> Self {
        let mut colors = [0; 256];
        let mut i = 0;
        while i < COLORS {
            colors[i] = half(8 + 2 * i) as u16;
            i += 1;
        }
        Self { cells: [0; W * H], colors, frame: 0, at: DATA, start: None, dirty: Bands::ALL }
    }

    /// Porta l'animazione all'istante `now`, in microsecondi. `false` quando è finita.
    ///
    /// Se si arriva in ritardo i fotogrammi saltati si applicano tutti insieme: la durata non cambia.
    pub fn advance(&mut self, now: u64) -> bool {
        let time = now.saturating_sub(*self.start.get_or_insert(now));
        let wanted = (time / FRAME_US) as usize + 1;
        while self.frame < wanted.min(FRAMES) {
            self.apply();
        }
        time < END_US
    }

    /// Quando serve il prossimo fotogramma o, dopo l'ultimo, quando finisce.
    pub fn next(&self) -> u64 {
        self.start.unwrap_or(0) + if self.frame < FRAMES { self.frame as u64 * FRAME_US } else { END_US }
    }

    fn apply(&mut self) {
        let size = SIZES + 4 * self.frame;
        let end = self.at + (half(size) | half(size + 2) << 16);
        let (mut data, mut cell) = (&MOVIE[self.at..end], 0);
        (self.frame, self.at) = (self.frame + 1, end);
        while let [op, rest @ ..] = data {
            let n = match op {
                0..0x80 => *op as usize + 1,
                _ => (*op & 63) as usize + 1,
            };
            let used = match op {
                0..0x80 => 0,
                0x80..0xC0 => {
                    self.cells[cell..cell + n].fill(rest[0]);
                    1
                }
                _ => {
                    self.cells[cell..cell + n].copy_from_slice(&rest[..n]);
                    n
                }
            };
            if used > 0 {
                let (first, last) = ((cell / W) as i32, ((cell + n - 1) / W) as i32);
                self.dirty.mark(Rect::new(0, first * SIDE, 1, (last - first + 1) * SIDE));
            }
            cell += n;
            data = &rest[used..];
        }
    }

    /// Le fasce cambiate dall'ultima chiamata, da passare a [`crate::Buffers::plan`].
    pub fn take_dirty(&mut self) -> Bands {
        self.dirty.take()
    }

    pub fn paint(&self, p: &mut Painter) {
        p.black(Rect::new(0, 0, LEFT, SCREEN_H as i32));
        p.black(Rect::new(LEFT + W as i32 * SIDE, 0, LEFT, SCREEN_H as i32));
        p.cells(LEFT, 0, SIDE, W, &self.cells, &self.colors);
    }
}

impl Default for Splash {
    fn default() -> Self {
        Self::new()
    }
}

const _: () = assert!(H as i32 * SIDE == SCREEN_H as i32 && BAND * crate::BANDS == SCREEN_H);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Buffers, theme::DARK};
    use std::{boxed::Box, vec, vec::Vec};

    fn whole(s: &Splash) -> Vec<u16> {
        let mut px = vec![0xBEEF; SCREEN_W * SCREEN_H];
        s.paint(&mut Painter::new(&mut px, SCREEN_W, 0, &DARK));
        px
    }

    #[test]
    fn bands_follow_the_movie_to_its_end() {
        let mut s = Box::new(Splash::new());
        let (mut fbs, mut buffers) = (vec![vec![0xBEEF; SCREEN_W * SCREEN_H]; 3], Buffers::<3>::new());
        let (mut now, mut back, mut front, mut shown) = (5_000_000, 0, 0, 0);
        while s.advance(now) {
            let bands = buffers.plan(s.take_dirty(), back);
            for b in bands.iter() {
                let row = b * BAND * SCREEN_W;
                s.paint(&mut Painter::new(&mut fbs[back][row..][..BAND * SCREEN_W], SCREEN_W, (b * BAND) as i32, &DARK));
            }
            if !bands.is_empty() {
                (front, back, shown) = (back, (back + 1) % 3, shown + 1);
            }
            assert!(whole(&s) == fbs[front], "fotogramma {}", s.frame);
            now += 16_934;
        }
        assert_eq!((s.frame, s.at, s.next()), (FRAMES, MOVIE.len(), 5_000_000 + END_US));
        assert!(shown > FRAMES / 2 && now - 5_000_000 < 4_000_000);
    }

    #[test]
    fn a_late_screen_catches_up() {
        let (mut slow, mut quick) = (Box::new(Splash::new()), Box::new(Splash::new()));
        slow.advance(0);
        for i in 0..40 {
            quick.advance(i * FRAME_US);
        }
        slow.advance(39 * FRAME_US);
        assert!(slow.frame == 40 && slow.cells[..] == quick.cells[..]);
        assert!(!slow.advance(u64::MAX / 2) && slow.frame == FRAMES);
    }
}
