//! Rettangoli e fasce da ridisegnare.

use rusty_hal::SCREEN_H;

/// Righe per fascia, come nella composizione sulla scheda (`fw/demo/src/duo.rs`).
pub const BAND: usize = 8;
/// Fasce in uno schermo.
pub const BANDS: usize = SCREEN_H.div_ceil(BAND);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub const fn right(&self) -> i32 {
        self.x + self.w
    }
    pub const fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    /// Lo stesso rettangolo, più stretto di `d` su ogni lato (più largo se `d` è negativo).
    pub const fn inset(&self, d: i32) -> Self {
        Self::new(self.x + d, self.y + d, self.w - 2 * d, self.h - 2 * d)
    }
}

/// Un insieme di fasce dello schermo.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Bands(u128);

impl Bands {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self((1 << BANDS) - 1);

    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }
    pub fn len(&self) -> usize {
        self.0.count_ones() as usize
    }
    pub fn contains(&self, band: usize) -> bool {
        band < BANDS && self.0 >> band & 1 != 0
    }
    /// Aggiunge le fasce toccate da un rettangolo.
    pub fn mark(&mut self, r: Rect) {
        let top = r.y.max(0) as usize / BAND;
        let end = (r.bottom().max(0) as usize).div_ceil(BAND).min(BANDS);
        if r.w > 0 && top < end {
            self.0 |= (1 << end) - (1 << top);
        }
    }
    pub fn add(&mut self, other: Self) {
        self.0 |= other.0;
    }
    /// Restituisce le fasce raccolte e ricomincia da zero.
    pub fn take(&mut self) -> Self {
        core::mem::take(self)
    }
    /// Le fasce dell'insieme, dall'alto in basso.
    pub fn iter(self) -> impl Iterator<Item = usize> {
        let mut left = self.0;
        core::iter::from_fn(move || {
            (left != 0).then(|| {
                let b = left.trailing_zeros() as usize;
                left &= left - 1;
                b
            })
        })
    }
}

/// Quanto è rimasto indietro ognuno degli `N` buffer video.
///
/// Un buffer torna in composizione dopo che gli altri sono andati a schermo: gli mancano anche le
/// fasce cambiate in quei quadri, non solo quelle dell'ultimo.
pub struct Buffers<const N: usize> {
    stale: [Bands; N],
}

impl<const N: usize> Buffers<N> {
    /// All'inizio nessun buffer contiene nulla di buono.
    pub const fn new() -> Self {
        Self { stale: [Bands::ALL; N] }
    }

    /// Registra le fasce cambiate e dice quali ricomporre nel buffer `back`, che da quel momento
    /// risulta aggiornato: chi chiama deve comporle tutte, poi mostrare il buffer.
    ///
    /// Vuoto vuol dire che a schermo c'è già il quadro giusto: niente da comporre né da mostrare.
    pub fn plan(&mut self, changed: Bands, back: usize) -> Bands {
        if changed.is_empty() {
            return Bands::NONE;
        }
        for b in &mut self.stale {
            b.add(changed);
        }
        self.stale[back].take()
    }

    /// Ciò che manca al buffer `back`, per chi lo mostra comunque: sopra c'è un'immagine nuova che
    /// l'interfaccia non conosce.
    pub fn catch_up(&mut self, back: usize) -> Bands {
        self.stale[back].take()
    }
}

impl<const N: usize> Default for Buffers<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn marks_every_band_a_rect_touches() {
        let list = |r: Rect| {
            let mut b = Bands::NONE;
            b.mark(r);
            b.iter().collect::<Vec<_>>()
        };
        assert_eq!(list(Rect::new(0, 7, 1, 2)), [0, 1]);
        assert_eq!(list(Rect::new(0, 8, 1, 8)), [1]);
        assert_eq!(list(Rect::new(0, -5, 1, 5)), []);
        assert_eq!(list(Rect::new(0, 599, 1, 900)), [74]);
        assert_eq!(list(Rect::new(0, 900, 1, 9)), []);
        assert_eq!(list(Rect::new(0, 8, 0, 8)), []);
        let mut all = Bands::NONE;
        all.mark(Rect::new(0, 0, 1, 600));
        assert_eq!((all, all.len()), (Bands::ALL, BANDS));
        assert!(all.contains(74) && !all.contains(75));
    }

    #[test]
    fn each_buffer_catches_up_with_the_frames_it_missed() {
        let one = |b: i32| {
            let mut s = Bands::NONE;
            s.mark(Rect::new(0, b * 8, 1, 8));
            s
        };
        let mut t = Buffers::<3>::new();
        // Primo giro: tutti da comporre per intero, anche se cambia una fascia sola.
        assert!((0..3).all(|i| t.plan(one(i), i as usize) == Bands::ALL));
        // Il buffer 0 ha perso le fasce 1 e 2, più la 5 di adesso.
        assert_eq!(t.plan(one(5), 0).iter().collect::<Vec<_>>(), [1, 2, 5]);
        // Niente di nuovo: niente da fare, ma i ritardi degli altri restano segnati.
        assert_eq!(t.plan(Bands::NONE, 1), Bands::NONE);
        assert_eq!(t.plan(one(6), 1).iter().collect::<Vec<_>>(), [2, 5, 6]);
        // Mostrato comunque: gli si dà ciò che gli manca, una volta.
        assert_eq!(t.catch_up(2).iter().collect::<Vec<_>>(), [5, 6]);
        assert_eq!(t.catch_up(2), Bands::NONE);
    }
}
