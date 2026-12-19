//! Il fuoco comune: quale controllo è scelto col gamepad, e dove si va con le frecce e la levetta. Ogni schermata dice
//! dove stanno i suoi controlli, nell'ordine che vuole; da qui si va al più vicino nella direzione chiesta, come a occhio.
//! Lo usano il sistema e le app (`rusty-desk`), così il gamepad si comporta allo stesso modo ovunque.

use crate::geom::Rect;
use crate::spark::Spark;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    pub const ALL: [Self; 4] = [Self::Up, Self::Down, Self::Left, Self::Right];

    /// Da un passo verticale o orizzontale di [`crate::steer::Step`]: `-1` su o a sinistra, `1` giù o a destra.
    pub const fn vertical(by: i8) -> Self {
        if by < 0 { Self::Up } else { Self::Down }
    }

    pub const fn horizontal(by: i8) -> Self {
        if by < 0 { Self::Left } else { Self::Right }
    }
}

/// Dove sta `r` lungo la direzione: il bordo da cui si parte, quello a cui si arriva, e il tratto sull'altro asse.
/// Tutto è ruotato in modo che la direzione sia "avanti", verso i numeri più grandi.
fn along(r: Rect, dir: Dir) -> (i32, i32, i32, i32) {
    match dir {
        Dir::Down => (r.y, r.bottom(), r.x, r.right()),
        Dir::Up => (-r.bottom(), -r.y, r.x, r.right()),
        Dir::Right => (r.x, r.right(), r.y, r.bottom()),
        Dir::Left => (-r.right(), -r.x, r.y, r.bottom()),
    }
}

/// Il controllo più vicino a `rects[from]` nella direzione `dir`, se ce n'è uno. I rettangoli vuoti non si scelgono.
///
/// Conta un controllo che sta davanti: il suo centro è oltre quello di partenza, e il suo bordo lontano oltre il bordo
/// lontano di partenza. Fra questi vince chi è più vicino lungo la direzione, contando il doppio la distanza di fianco:
/// così si preferisce chi sta proprio davanti, anche se un po' più lontano, a chi sta di sbieco.
pub fn nearest(rects: &[Rect], from: usize, dir: Dir) -> Option<usize> {
    let (f0, f1, fa, fb) = along(*rects.get(from)?, dir);
    let mut best: Option<(i64, usize)> = None;
    for (i, &r) in rects.iter().enumerate() {
        if i == from || r.w <= 0 || r.h <= 0 {
            continue;
        }
        let (c0, c1, ca, cb) = along(r, dir);
        if c0 + c1 <= f0 + f1 || c1 <= f1 {
            continue;
        }
        let ahead = (c0 - f1).max(0) as i64;
        let aside = (ca - fb).max(fa - cb).max(0) as i64;
        // A parità, il centro più vicino di fianco: in una colonna si resta nella colonna.
        let center = ((ca + cb) - (fa + fb)).unsigned_abs() as i64;
        let score = (ahead + 2 * aside) * 4096 + center;
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, i));
        }
    }
    best.map(|(_, i)| i)
}

/// Il controllo scelto di una schermata, col suo segno.
#[derive(Clone, Copy, Default, Debug)]
pub struct Focus {
    at: Option<usize>,
    pub spark: Spark,
}

impl Focus {
    pub const fn new() -> Self {
        Self { at: None, spark: Spark::new() }
    }

    pub fn at(&self) -> Option<usize> {
        self.at
    }

    /// Sceglie `i` (o niente). Chi chiama dà anche i rettangoli, per spostare il segno.
    pub fn set(&mut self, i: Option<usize>, rects: &[Rect], now: u64) {
        let i = i.filter(|&i| i < rects.len());
        self.at = i;
        self.spark.to(i.map(|i| rects[i]), now);
    }

    /// Un passo in una direzione. Se non c'era niente di scelto si sceglie il primo controllo. `true` se la scelta è cambiata.
    pub fn step(&mut self, rects: &[Rect], dir: Dir, now: u64) -> bool {
        let next = match self.at {
            None => rects.iter().position(|r| r.w > 0 && r.h > 0),
            Some(i) => nearest(rects, i, dir),
        };
        let moved = next.is_some() && next != self.at;
        if moved {
            self.set(next, rects, now);
        }
        moved
    }

    /// Si è tornati al dito: il segno sparisce.
    pub fn drop(&mut self, now: u64) {
        self.at = None;
        self.spark.to(None, now);
    }

    /// I controlli si sono spostati (una pagina nuova, una lista che scorre): il segno segue senza correre.
    pub fn follow(&mut self, rects: &[Rect], now: u64) {
        if let Some(i) = self.at {
            match rects.get(i) {
                Some(&r) if self.spark.chosen() != Some(r) => {
                    self.spark = Spark::new();
                    self.spark.to(Some(r), now);
                }
                Some(_) => {}
                None => self.drop(now),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Da ogni controllo si arriva a ogni altro, solo con le frecce.
    fn all_reachable(rects: &[Rect]) {
        for start in 0..rects.len() {
            let mut seen = std::vec![false; rects.len()];
            let mut todo = std::vec![start];
            seen[start] = true;
            while let Some(i) = todo.pop() {
                for d in Dir::ALL {
                    if let Some(j) = nearest(rects, i, d)
                        && !seen[j]
                    {
                        seen[j] = true;
                        todo.push(j);
                    }
                }
            }
            let missing: std::vec::Vec<_> = (0..rects.len()).filter(|&i| !seen[i]).collect();
            assert!(missing.is_empty(), "da {start} non si arriva a {missing:?}");
        }
    }

    /// Il menu delle impostazioni: due colonne di voci e la freccia indietro in alto.
    fn menu() -> std::vec::Vec<Rect> {
        let mut r: std::vec::Vec<_> = (0..14).map(|i| Rect::new(24 + 496 * (i % 2), 92 + 71 * (i / 2), 480, 64)).collect();
        r.push(Rect::new(16, 16, 64, 64));
        r
    }

    #[test]
    fn nel_menu_si_va_dove_si_guarda() {
        let m = menu();
        assert_eq!(nearest(&m, 0, Dir::Down), Some(2));
        assert_eq!(nearest(&m, 0, Dir::Right), Some(1));
        assert_eq!(nearest(&m, 3, Dir::Left), Some(2));
        assert_eq!(nearest(&m, 3, Dir::Up), Some(1));
        assert_eq!(nearest(&m, 0, Dir::Up), Some(14));
        assert_eq!(nearest(&m, 14, Dir::Down), Some(0));
        assert_eq!(nearest(&m, 12, Dir::Down), None);
        assert_eq!(nearest(&m, 1, Dir::Right), None);
        all_reachable(&m);
    }

    #[test]
    fn righe_e_griglie_sfalsate() {
        // Una riga di cinque pulsanti sotto un cursore largo, e una griglia con le righe sfalsate.
        let mut r = std::vec![Rect::new(352, 160, 560, 64)];
        r.extend((0..5).map(|i| Rect::new(360 + 120 * i, 300, 112, 64)));
        all_reachable(&r);
        assert_eq!(nearest(&r, 0, Dir::Down), Some(3), "il pulsante sotto il centro del cursore");
        let g: std::vec::Vec<_> = (0..20).map(|i| Rect::new(40 + 180 * (i % 5) + 60 * (i / 5 % 2), 40 + 120 * (i / 5), 150, 90)).collect();
        all_reachable(&g);
    }

    #[test]
    fn i_vuoti_non_si_scelgono() {
        let r = [Rect::new(0, 0, 100, 50), Rect::new(0, 60, 0, 0), Rect::new(0, 120, 100, 50)];
        assert_eq!(nearest(&r, 0, Dir::Down), Some(2));
        let mut f = Focus::new();
        assert!(f.step(&r, Dir::Down, 0));
        assert_eq!(f.at(), Some(0));
        assert!(f.step(&r, Dir::Down, 1) && f.at() == Some(2));
        assert!(!f.step(&r, Dir::Down, 2));
        f.drop(3);
        assert_eq!((f.at(), f.spark.chosen()), (None, None));
    }
}
