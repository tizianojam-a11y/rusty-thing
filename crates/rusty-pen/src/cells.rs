//! Da contorni a pixel: quanta parte di ogni pixel sta dentro la forma.
//!
//! È il metodo ad aree esatte di FreeType e AGG. Ogni lato lascia, nei pixel che attraversa, quanto copre e di quanto
//! cambia il "dentro" per tutti quelli alla sua destra; riga per riga si fa la somma. Costa quanto il contorno è lungo, non
//! quanto la forma è grande: un rettangolo pieno sono quattro lati e una riga di zeri in mezzo.

use alloc::vec::Vec;

/// Un rettangolo di pixel: `x1` e `y1` sono fuori.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Area {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Area {
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// I pixel toccati da un rettangolo.
    pub fn around(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        // Le conversioni di Rust si fermano agli estremi: coordinate assurde non traboccano.
        let far = |v: i32| v.clamp(-(1 << 24), 1 << 24);
        Self::new(far(rusty_math::floorf(x0) as i32), far(rusty_math::floorf(y0) as i32), far(rusty_math::ceilf(x1) as i32), far(rusty_math::ceilf(y1) as i32))
    }

    pub fn meet(self, o: Self) -> Self {
        let (x0, y0) = (self.x0.max(o.x0), self.y0.max(o.y0));
        Self { x0, y0, x1: self.x1.min(o.x1).max(x0), y1: self.y1.min(o.y1).max(y0) }
    }

    pub fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    pub fn holds(self, o: Self) -> bool {
        o.is_empty() || self.meet(o) == o
    }

    pub fn width(self) -> usize {
        (self.x1 - self.x0).max(0) as usize
    }

    pub fn height(self) -> usize {
        (self.y1 - self.y0).max(0) as usize
    }
}

#[derive(Clone, Copy)]
struct Cell {
    y: i32,
    x: i32,
    /// Di quanto cambia il "dentro" da qui in poi, e quanto vale in questo pixel.
    cover: f32,
    here: f32,
}

/// Un contorno che si sta misurando.
#[derive(Default)]
pub struct Cells {
    list: Vec<Cell>,
    area: Area,
    /// Dove si è, e dove è cominciato il contorno: rispetto ad `area`.
    at: [f32; 2],
    first: [f32; 2],
}

impl Cells {
    /// Comincia una forma nuova, di cui interessa solo ciò che cade in `area`.
    pub fn begin(&mut self, area: Area) {
        self.list.clear();
        self.area = area;
        (self.at, self.first) = ([0.0; 2], [0.0; 2]);
    }

    pub fn area(&self) -> Area {
        self.area
    }

    fn local(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        // Niente infiniti né NaN: più in là di così non si vede comunque.
        let fit = |v: f32| if v.is_finite() { v.clamp(-1e6, 1e6) } else { 0.0 };
        [fit(x - self.area.x0 as f32), fit(y - self.area.y0 as f32)]
    }

    pub fn start(&mut self, p: [f32; 2]) {
        self.close();
        let p = self.local(p);
        (self.at, self.first) = (p, p);
    }

    pub fn line(&mut self, p: [f32; 2]) {
        let p = self.local(p);
        self.edge(self.at, p);
        self.at = p;
    }

    /// Chi riempie chiude sempre.
    pub fn close(&mut self) {
        self.edge(self.at, self.first);
        self.at = self.first;
    }

    fn edge(&mut self, a: [f32; 2], b: [f32; 2]) {
        if a[1] == b[1] {
            return;
        }
        let (sign, [mut x0, mut y0], [mut x1, mut y1]) = if a[1] < b[1] { (1.0, a, b) } else { (-1.0, b, a) };
        let (w, h) = (self.area.width() as f32, self.area.height() as f32);
        if y1 <= 0.0 || y0 >= h {
            return;
        }
        let slope = (x1 - x0) / (y1 - y0);
        if y0 < 0.0 {
            (x0, y0) = (x0 - y0 * slope, 0.0);
        }
        if y1 > h {
            (x1, y1) = (x1 - (y1 - h) * slope, h);
        }
        // A sinistra conta solo quanto scende, a destra niente.
        let cut = |x: f32, y0: f32, x0: f32| (y0 + (x - x0) / slope).clamp(y0, y1);
        let (mut x, mut y) = (x0, y0);
        for limit in if slope >= 0.0 { [0.0, w] } else { [w, 0.0] } {
            let crosses = if slope >= 0.0 { x < limit && x1 > limit } else { x > limit && x1 < limit };
            if crosses {
                let at = cut(limit, y0, x0);
                self.inside(sign, x, y, limit, at, w);
                (x, y) = (limit, at);
            }
        }
        self.inside(sign, x, y, x1, y1, w);
    }

    /// Un pezzo di lato che sta tutto a sinistra, tutto dentro o tutto a destra.
    fn inside(&mut self, sign: f32, x0: f32, y0: f32, x1: f32, y1: f32, w: f32) {
        if y1 <= y0 || x0.min(x1) >= w {
            return;
        }
        let (x0, x1) = if x0.max(x1) <= 0.0 { (0.0, 0.0) } else { (x0.clamp(0.0, w), x1.clamp(0.0, w)) };
        let slope = (x1 - x0) / (y1 - y0);
        let last = self.area.height() as i32 - 1;
        let (mut x, mut y) = (x0, y0);
        let mut row = (y0 as i32).min(last);
        loop {
            let end = y1.min((row + 1) as f32);
            let next = if end >= y1 { x1 } else { (x0 + (end - y0) * slope).clamp(0.0, w) };
            self.row(row, sign, x, next, end - y);
            (x, y) = (next, end);
            row += 1;
            if y >= y1 || row > last {
                break;
            }
        }
    }

    /// Un pezzo di lato dentro una riga: scende di `dy` andando da `x0` a `x1`.
    fn row(&mut self, y: i32, sign: f32, x0: f32, x1: f32, dy: f32) {
        if dy <= 0.0 {
            return;
        }
        let (l, r) = if x0 < x1 { (x0, x1) } else { (x1, x0) };
        let first = l as i32;
        if r <= (first + 1) as f32 {
            let mean = (l + r) * 0.5 - first as f32;
            return self.cell(y, first, sign * dy, sign * dy * (1.0 - mean));
        }
        let steep = dy / (r - l);
        let (mut x, mut i) = (l, first);
        while x < r {
            let end = r.min((i + 1) as f32);
            let part = (end - x) * steep * sign;
            self.cell(y, i, part, part * (1.0 - ((x + end) * 0.5 - i as f32)));
            x = end;
            i += 1;
        }
    }

    fn cell(&mut self, y: i32, x: i32, cover: f32, here: f32) {
        if let Some(c) = self.list.last_mut().filter(|c| c.y == y && c.x == x) {
            c.cover += cover;
            c.here += here;
        } else {
            self.list.push(Cell { y, x, cover, here });
        }
    }

    /// Dà i tratti coperti, dall'alto in basso e da sinistra a destra: riga, inizio, lunghezza, quanto (1..=255).
    pub fn sweep(&mut self, even_odd: bool, mut run: impl FnMut(i32, i32, i32, u8)) {
        self.close();
        self.list.sort_unstable_by_key(|c| (c.y, c.x));
        let shade = |v: f32| {
            let v = v.abs();
            let v = if even_odd { let v = v - 2.0 * (v * 0.5) as i32 as f32; if v > 1.0 { 2.0 - v } else { v } } else { v.min(1.0) };
            (v * 255.0 + 0.5) as u8
        };
        let (w, left, top) = (self.area.width() as i32, self.area.x0, self.area.y0);
        let mut cells = self.list.iter().copied().peekable();
        while let Some(mut c) = cells.next() {
            let y = c.y;
            let mut sum = 0.0;
            loop {
                while let Some(more) = cells.next_if(|n| n.y == y && n.x == c.x) {
                    c.cover += more.cover;
                    c.here += more.here;
                }
                let a = shade(sum + c.here);
                if a > 0 && c.x < w {
                    run(top + y, left + c.x, 1, a);
                }
                sum += c.cover;
                let next = cells.next_if(|n| n.y == y);
                let until = next.map_or(w, |n| n.x.min(w));
                let a = shade(sum);
                if a > 0 && until > c.x + 1 {
                    run(top + y, left + c.x + 1, until - c.x - 1, a);
                }
                match next {
                    Some(n) => c = n,
                    None => break,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    fn draw(area: Area, even_odd: bool, shapes: &[&[[f32; 2]]]) -> Vec<u8> {
        let mut c = Cells::default();
        c.begin(area);
        for s in shapes {
            c.start(s[0]);
            s[1..].iter().for_each(|p| c.line(*p));
        }
        let mut out = vec![0; area.width() * area.height()];
        c.sweep(even_odd, |y, x, n, a| {
            for i in 0..n {
                let at = (y - area.y0) as usize * area.width() + (x + i - area.x0) as usize;
                assert_eq!(out[at], 0, "lo stesso pixel due volte");
                out[at] = a;
            }
        });
        out
    }

    #[test]
    fn a_square_covers_what_it_covers() {
        let a = draw(Area::new(0, 0, 4, 3), false, &[&[[0.5, 0.0], [3.0, 0.0], [3.0, 2.5], [0.5, 2.5]]]);
        assert_eq!(a, [128, 255, 255, 0, 128, 255, 255, 0, 64, 128, 128, 0]);
        // Al contrario è lo stesso.
        let b = draw(Area::new(0, 0, 4, 3), false, &[&[[0.5, 2.5], [3.0, 2.5], [3.0, 0.0], [0.5, 0.0]]]);
        assert_eq!(a, b);
    }

    #[test]
    fn the_area_is_a_window_on_a_bigger_drawing() {
        // Una stella grande, guardata intera e a pezzi: i pezzi sono uguali all'intero.
        let star: Vec<[f32; 2]> = (0..5).map(|i| (i * 2) as f32 * 1.256_637).map(|t| [30.0 + 37.0 * t.sin(), 31.0 - 35.0 * t.cos()]).collect();
        for even_odd in [false, true] {
            let all = draw(Area::new(-20, -20, 80, 80), even_odd, &[&star]);
            assert!(all.iter().filter(|a| **a == 255).count() > 500);
            for (x0, y0) in [(0, 0), (13, 7), (-9, 30), (40, -11)] {
                let part = draw(Area::new(x0, y0, x0 + 17, y0 + 19), even_odd, &[&star]);
                for (i, a) in part.iter().enumerate() {
                    let (x, y) = (x0 + (i % 17) as i32, y0 + (i / 17) as i32);
                    let b = all[(y + 20) as usize * 100 + (x + 20) as usize];
                    assert!(a.abs_diff(b) <= 1, "{x},{y}: {a} e {b}");
                }
            }
        }
    }

    #[test]
    fn rules_differ_where_shapes_overlap() {
        let (a, b) = ([[0.0, 0.0], [4.0, 0.0], [4.0, 1.0], [0.0, 1.0]], [[1.0, 0.0], [3.0, 0.0], [3.0, 1.0], [1.0, 1.0]]);
        assert_eq!(draw(Area::new(0, 0, 4, 1), false, &[&a, &b]), [255; 4]);
        assert_eq!(draw(Area::new(0, 0, 4, 1), true, &[&a, &b]), [255, 0, 0, 255]);
    }

    #[test]
    fn absurd_coordinates_do_no_harm() {
        let a = draw(Area::new(0, 0, 8, 8), false, &[&[[-1e30, -1e30], [1e30, -1e30], [1e30, 1e30], [-1e30, 1e30]]]);
        assert_eq!(a, vec![255; 64]);
        draw(Area::new(0, 0, 8, 8), false, &[&[[f32::NAN, 3.0], [f32::INFINITY, 2.0], [1.0, f32::NEG_INFINITY]]]);
    }
}
