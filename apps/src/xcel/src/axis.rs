//! Le righe, o le colonne, una dopo l'altra: dove comincia ognuna, e quale sta in un punto.
//!
//! Sono più di un milione e quasi tutte uguali: si tengono solo quelle diverse.

use alloc::vec::Vec;

/// Da una all'altra, tutte grandi uguali.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Odd {
    from: u32,
    to: u32,
    size: i32,
    start: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Axis {
    usual: i32,
    count: u32,
    odd: Vec<Odd>,
}

impl Axis {
    /// `odd`: da, a, e quanto è grande ognuna, in ordine.
    pub fn new(usual: i32, count: u32, odd: impl IntoIterator<Item = (u32, u32, i32)>) -> Self {
        let mut all = Self { usual: usual.max(1), count, odd: Vec::new() };
        for (from, to, size) in odd {
            let start = all.at(from);
            match all.odd.last_mut() {
                Some(l) if l.to + 1 == from && l.size == size => l.to = to,
                Some(l) if l.to >= from => {}
                _ if size == all.usual => {}
                _ => all.odd.push(Odd { from, to, size, start }),
            }
        }
        all
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    fn before(&self, i: u32) -> Option<&Odd> {
        self.odd[..self.odd.partition_point(|o| o.from <= i)].last()
    }

    /// Dove comincia. Quella dopo l'ultima comincia dove finisce tutto.
    pub fn at(&self, i: u32) -> i32 {
        let n = |n: u32| n as i32;
        match self.before(i) {
            None => n(i) * self.usual,
            Some(o) if i <= o.to => o.start + n(i - o.from) * o.size,
            Some(o) => o.start + n(o.to + 1 - o.from) * o.size + n(i - o.to - 1) * self.usual,
        }
    }

    pub fn size(&self, i: u32) -> i32 {
        self.before(i).filter(|o| i <= o.to).map_or(self.usual, |o| o.size)
    }

    /// Quella che sta in un punto.
    pub fn find(&self, at: i32) -> u32 {
        let k = self.odd.partition_point(|o| o.start <= at);
        let i = match self.odd[..k].last() {
            None => at.max(0) / self.usual,
            Some(o) => {
                let end = o.start + (o.to + 1 - o.from) as i32 * o.size;
                if at < end { o.from as i32 + (at - o.start) / o.size } else { o.to as i32 + 1 + (at - end) / self.usual }
            }
        };
        (i as u32).min(self.count - 1)
    }

    /// La prossima che si vede, da `i` in un verso. Se non ce n'è, `i`.
    pub fn seen(&self, i: u32, forward: bool) -> u32 {
        let mut k = i;
        while self.size(k) == 0 {
            match if forward { (k + 1 < self.count).then_some(k + 1) } else { k.checked_sub(1) } {
                Some(n) => k = n,
                None => return i,
            }
        }
        k
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_lines_agree() {
        let a = Axis::new(20, 1000, [(0, 0, 50), (3, 5, 0), (6, 6, 7), (7, 7, 20), (10, 19, 33), (20, 20, 33)]);
        let sizes: Vec<i32> = (0..1000)
            .map(|i| match i {
                0 => 50,
                3..=5 => 0,
                6 => 7,
                10..=20 => 33,
                _ => 20,
            })
            .collect();
        let mut at = 0;
        for (i, s) in sizes.iter().enumerate() {
            assert_eq!((a.at(i as u32), a.size(i as u32)), (at, *s), "{i}");
            for p in at..at + s {
                assert_eq!(a.find(p), i as u32);
            }
            at += s;
        }
        assert_eq!((a.at(1000), a.find(at + 500), a.find(-5)), (at, 999, 0));
        assert_eq!((a.seen(4, true), a.seen(4, false), a.seen(8, true)), (6, 2, 8));
    }
}
