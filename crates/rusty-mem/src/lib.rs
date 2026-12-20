//! Regioni: pezzi di memoria contigui, ognuno con un padrone.
//!
//! Un'app non restituisce la memoria un pezzo alla volta, con il rischio di dimenticarne uno: quando finisce, il
//! sistema si riprende **tutto ciò che è suo** con [`Regions::release`]. Qui si tengono solo i conti, su numeri: chi li
//! usa decide che cosa sono.

#![no_std]

/// Di chi è una regione. Il sistema è [`SYSTEM`], le app prendono gli altri numeri.
pub type Owner = u16;
pub const SYSTEM: Owner = 0;

/// Un pezzo di memoria: da `start`, `len` byte.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    pub start: usize,
    pub len: usize,
}

impl Span {
    pub const fn end(&self) -> usize {
        self.start + self.len
    }

    /// Vero se `len` byte da `at` stanno tutti qui dentro. Regge anche numeri messi apposta per traboccare.
    pub const fn holds(&self, at: usize, len: usize) -> bool {
        at >= self.start && len <= self.len && at - self.start <= self.len - len
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Nessun buco abbastanza grande: il più grande è di tanti byte.
    Full { largest: usize },
    /// Finiti i posti nella lista delle regioni.
    TooMany,
}

/// Una memoria sola divisa in regioni, al massimo `N` insieme. `GRAIN`, potenza di due, è la misura minima: inizio e
/// lunghezza ne sono multipli.
pub struct Regions<const N: usize, const GRAIN: usize> {
    whole: Span,
    /// In ordine di indirizzo.
    taken: [(Owner, Span); N],
    count: usize,
}

const fn up(n: usize, grain: usize) -> Option<usize> {
    match n.checked_add(grain - 1) {
        Some(n) => Some(n & !(grain - 1)),
        None => None,
    }
}

impl<const N: usize, const GRAIN: usize> Regions<N, GRAIN> {
    /// Da `start`, `len` byte. Ciò che avanza ai bordi per arrivare a `GRAIN` si perde.
    pub const fn new(start: usize, len: usize) -> Self {
        assert!(GRAIN.is_power_of_two());
        let from = up(start, GRAIN).expect("memoria in fondo agli indirizzi");
        let to = (start + len) & !(GRAIN - 1);
        assert!(to >= from);
        Self { whole: Span { start: from, len: to - from }, taken: [(0, Span { start: 0, len: 0 }); N], count: 0 }
    }

    /// I buchi: prima di ogni regione, e dopo l'ultima.
    fn gap(&self, i: usize) -> Span {
        let start = if i == 0 { self.whole.start } else { self.taken[i - 1].1.end() };
        let end = if i == self.count { self.whole.end() } else { self.taken[i].1.start };
        Span { start, len: end - start }
    }

    /// Dà a `owner` almeno `bytes` byte, con l'inizio multiplo di `align` (potenza di due), nel buco più piccolo che basta:
    /// quelli grandi restano interi per chi ne ha bisogno.
    pub fn take(&mut self, owner: Owner, bytes: usize, align: usize) -> Result<Span, Error> {
        debug_assert!(align.is_power_of_two());
        let full = Error::Full { largest: self.largest() };
        let len = up(bytes.max(1), GRAIN).ok_or(full)?;
        if self.count == N {
            return Err(Error::TooMany);
        }
        let best = (0..=self.count).filter_map(|i| {
            let gap = self.gap(i);
            let start = up(gap.start, align.max(GRAIN))?;
            gap.holds(start, len).then_some((gap.len, i, start))
        });
        let (_, i, start) = best.min().ok_or(full)?;
        self.taken.copy_within(i..self.count, i + 1);
        self.taken[i] = (owner, Span { start, len });
        self.count += 1;
        Ok(Span { start, len })
    }

    /// Come [`Self::take`], ma in cima al buco più grande: per ciò che dura poco, così chi viene dopo trova sotto un buco
    /// solo, e quando questo se ne va lo può allungare con [`Self::grow`].
    pub fn take_top(&mut self, owner: Owner, bytes: usize, align: usize) -> Result<Span, Error> {
        debug_assert!(align.is_power_of_two());
        let full = Error::Full { largest: self.largest() };
        let len = up(bytes.max(1), GRAIN).ok_or(full)?;
        if self.count == N {
            return Err(Error::TooMany);
        }
        let i = (0..=self.count).max_by_key(|&i| self.gap(i).len).ok_or(full)?;
        let gap = self.gap(i);
        let start = gap.end().checked_sub(len).ok_or(full)? & !(align.max(GRAIN) - 1);
        if !gap.holds(start, len) {
            return Err(full);
        }
        self.taken.copy_within(i..self.count, i + 1);
        self.taken[i] = (owner, Span { start, len });
        self.count += 1;
        Ok(Span { start, len })
    }

    /// Allunga la regione di `owner` che comincia a `start` nel buco subito dopo, di al più `more` byte (arrotondati in
    /// giù a `GRAIN`). Restituisce di quanto l'ha allungata.
    pub fn grow(&mut self, owner: Owner, start: usize, more: usize) -> usize {
        let Some(i) = (0..self.count).find(|&i| self.taken[i].0 == owner && self.taken[i].1.start == start) else { return 0 };
        let add = (more & !(GRAIN - 1)).min(self.gap(i + 1).len);
        self.taken[i].1.len += add;
        add
    }

    /// Riprende tutto ciò che è di `owner`. Restituisce quanti byte.
    pub fn release(&mut self, owner: Owner) -> usize {
        let (mut kept, mut back) = (0, 0);
        for i in 0..self.count {
            let (who, span) = self.taken[i];
            if who == owner {
                back += span.len;
            } else {
                self.taken[kept] = (who, span);
                kept += 1;
            }
        }
        self.count = kept;
        back
    }

    /// Vero se `len` byte da `at` stanno in una sola regione di `owner`.
    pub fn owns(&self, owner: Owner, at: usize, len: usize) -> bool {
        self.of(owner).any(|s| s.holds(at, len))
    }

    /// Le regioni di `owner`, in ordine di indirizzo.
    pub fn of(&self, owner: Owner) -> impl Iterator<Item = Span> {
        self.taken[..self.count].iter().filter(move |(who, _)| *who == owner).map(|(_, s)| *s)
    }

    /// Byte liberi in tutto.
    pub fn free(&self) -> usize {
        (0..=self.count).map(|i| self.gap(i).len).sum()
    }

    /// Il buco più grande: quanto si può chiedere in una volta, senza allineamenti particolari.
    pub fn largest(&self) -> usize {
        (0..=self.count).map(|i| self.gap(i).len).max().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// Casuale ma sempre uguale.
    struct Dice(u32);
    impl Dice {
        fn roll(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as usize % n
        }
    }

    const MB: usize = 1 << 20;

    #[test]
    fn a_file_on_top_gives_its_room_back_to_the_app() {
        let (file, app) = (2, 3);
        let mut m = Regions::<8, 128>::new(0, 10 * MB);
        let f = m.take_top(file, 2 * MB - 5, 128).unwrap();
        assert_eq!(f.end(), 10 * MB, "il file sta in cima");
        assert!(m.take(app, 9 * MB, 4096).is_err());
        let a = m.take(app, 8 * MB, 4096).unwrap();
        assert_eq!(a.start, 0);
        assert_eq!(m.grow(app, a.start, MB), 0, "col file sopra non si allunga");
        m.release(file);
        assert_eq!(m.grow(app, a.start, MB + 100), MB, "arrotondato al grano");
        assert_eq!(m.grow(app, a.start, 5 * MB), MB, "non oltre la fine");
        assert_eq!(m.grow(app, 128, MB), 0, "solo dall'inizio di una regione");
        assert_eq!(m.of(app).next().unwrap().len, 10 * MB);
        assert_eq!(m.free(), 0);
        assert_eq!(m.release(app), 10 * MB);
    }

    #[test]
    fn a_day_of_opening_and_closing_loses_nothing() {
        let mut m = Regions::<32, 128>::new(0x4850_0004, 24 * MB);
        m.take(SYSTEM, 64 * 1024, 128).unwrap();
        m.take(SYSTEM, MB, 4096).unwrap();
        let (free, largest) = (m.free(), m.largest());
        let mut dice = Dice(0xC0FFEE);
        // Un'app ogni secondo per ventiquattr'ore, ognuna con pezzi di misura diversa.
        for day in 0..86_400u32 {
            let app = 1 + (day % 7) as Owner;
            let mut had = 0;
            for _ in 0..1 + dice.roll(8) {
                let want = 1 + dice.roll(2 * MB);
                had += m.take(app, want, 1 << dice.roll(16)).unwrap().len;
            }
            assert_eq!(m.release(app), had);
            assert_eq!((m.free(), m.largest()), (free, largest), "giro {day}");
        }
    }

    #[test]
    fn regions_never_overlap_and_the_count_is_right() {
        let mut dice = Dice(7);
        let mut m = Regions::<16, 128>::new(1000, 200_000);
        let mut all: Vec<(Owner, Span)> = Vec::new();
        let mut refused = 0;
        for _ in 0..50_000 {
            if dice.roll(3) > 0 {
                let (who, want, align) = (dice.roll(5) as Owner, 1 + dice.roll(40_000), 1 << dice.roll(13));
                match m.take(who, want, align) {
                    Ok(s) => {
                        assert!(s.len >= want && s.len < want + 128 && s.start % align == 0 && s.start % 128 == 0);
                        assert!(s.start >= 1000 && s.end() <= 201_000);
                        assert!(all.iter().all(|(_, o)| s.end() <= o.start || o.end() <= s.start), "{s:?} pesta un'altra");
                        all.push((who, s));
                    }
                    Err(Error::TooMany) => assert_eq!(all.len(), 16),
                    // Un rifiuto vuol dire che davvero non ci stava, contando quanto mangia l'allineamento.
                    Err(Error::Full { largest }) => {
                        refused += 1;
                        assert!(largest < want.next_multiple_of(128) + align.max(128));
                    }
                }
            } else {
                let who = dice.roll(5) as Owner;
                let mine: usize = all.iter().filter(|(w, _)| *w == who).map(|(_, s)| s.len).sum();
                assert_eq!(m.release(who), mine);
                all.retain(|(w, _)| *w != who);
            }
            let used: usize = all.iter().map(|(_, s)| s.len).sum();
            assert_eq!(m.free(), m.whole.len - used);
        }
        assert!(refused > 100);
    }

    #[test]
    fn a_pointer_belongs_to_whoever_owns_all_of_it() {
        let mut m = Regions::<4, 128>::new(0x1000, 0x1000);
        let a = m.take(1, 256, 128).unwrap();
        let b = m.take(1, 256, 128).unwrap();
        m.take(2, 128, 128).unwrap();
        assert!(m.owns(1, a.start, 256) && m.owns(1, a.start + 255, 1) && m.owns(1, b.end(), 0));
        // A cavallo di due regioni vicine, anche se dello stesso padrone, no: i permessi possono essere diversi.
        assert!(!m.owns(1, a.start, 257));
        assert!(!m.owns(2, a.start, 4) && !m.owns(1, b.end(), 1));
        // Lunghezze fatte apposta per traboccare.
        assert!(!m.owns(1, a.start + 4, usize::MAX) && !m.owns(1, usize::MAX, 2) && !m.owns(1, 0, usize::MAX));
    }

    #[test]
    fn impossible_requests_are_refused_and_change_nothing() {
        let mut m = Regions::<2, 128>::new(0, 4096);
        assert_eq!(m.take(1, usize::MAX, 128), Err(Error::Full { largest: 4096 }));
        assert_eq!(m.take(1, 4097, 128), Err(Error::Full { largest: 4096 }));
        assert_eq!(m.take(1, 4096, 128).unwrap(), Span { start: 0, len: 4096 });
        assert_eq!(m.take(1, 1, 128), Err(Error::Full { largest: 0 }));
        assert_eq!((m.release(9), m.release(1), m.free()), (0, 4096, 4096));
    }
}
