//! Curve in spezzate, e linee che diventano forme da riempire.

use crate::cells::Cells;
use alloc::vec::Vec;

/// Quanto una spezzata può scostarsi dalla curva, in pixel.
const CLOSE: f32 = 0.15;

pub type P = [f32; 2];

/// Un pezzo di contorno.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum El {
    Move(P),
    Line(P),
    Quad(P, P),
    Cubic(P, P, P),
    Close,
}

/// Come finisce una linea.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cap {
    Butt,
    Square,
    Round,
}

/// Come gira una linea.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Join {
    Bevel,
    Miter,
    Round,
}

fn root(v: f32) -> f32 {
    rusty_math::sqrtf(v)
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn by(a: P, k: f32) -> P {
    [a[0] * k, a[1] * k]
}

fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P, b: P) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

/// Una trasformazione: `[a, b, c, d, e, f]` porta (x, y) in (ax + cy + e, bx + dy + f).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move([f32; 6]);

impl Move {
    pub const STILL: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub const fn from_parts(p: [f32; 6]) -> Self {
        Self(p)
    }

    pub fn parts(self) -> [f32; 6] {
        self.0
    }

    pub fn at(self, [x, y]: P) -> P {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    /// Prima `self`, poi `o`.
    pub fn then(self, o: Self) -> Self {
        let ([a, b, c, d, e, f], [m, n, p, q, ..]) = (self.0, o.0);
        let [x, y] = o.at([e, f]);
        Self([a * m + b * p, a * n + b * q, c * m + d * p, c * n + d * q, x, y])
    }

    /// Quanto ingrandisce, nella direzione in cui ingrandisce di più.
    pub fn scale(self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        root((a * a + b * b).max(c * c + d * d))
    }

    /// Quanto diventano lunghi i lati di un quadrato di lato 1.
    pub fn sides(self) -> (f32, f32) {
        let [a, b, c, d, ..] = self.0;
        (root(a * a + b * b), root(c * c + d * d))
    }

    pub fn back(self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if !(det.abs() > 1e-12 && det.is_finite()) {
            return None;
        }
        let k = 1.0 / det;
        Some(Self([d * k, -b * k, -c * k, a * k, (c * f - d * e) * k, (b * e - a * f) * k]))
    }
}

/// I limiti di un contorno, guardando anche i punti di controllo.
pub fn bounds(path: impl IntoIterator<Item = El>, t: Move) -> Option<[f32; 4]> {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut see = |p: P| {
        let [x, y] = t.at(p);
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    };
    for e in path {
        match e {
            El::Move(a) | El::Line(a) => see(a),
            El::Quad(a, b) => (see(a), see(b)).0,
            El::Cubic(a, b, c) => (see(a), see(b), see(c)).0,
            El::Close => {}
        }
    }
    (b[0] <= b[2]).then_some(b)
}

enum Step {
    Start(P),
    /// `true`: in mezzo a una curva, dove l'angolo è solo della spezzata.
    Line(P, bool),
    Close,
}

/// Percorre un contorno trasformato da `t`. `close` è quanto ci si può scostare, dopo `t`.
fn walk(path: impl IntoIterator<Item = El>, t: Move, close: f32, mut step: impl FnMut(Step)) {
    let (mut at, mut first) = ([0.0; 2], [0.0; 2]);
    let pieces = |bend: f32| (root(bend / close) as u32 + 1).min(100);
    for e in path {
        match e {
            El::Move(a) => {
                at = t.at(a);
                first = at;
                step(Step::Start(at));
            }
            El::Line(a) => {
                at = t.at(a);
                step(Step::Line(at, false));
            }
            El::Quad(a, b) => {
                let (a, b) = (t.at(a), t.at(b));
                let bend = add(sub(at, by(a, 2.0)), b);
                // Lo scarto di una parabola divisa in n è un quarto della piega, diviso n².
                let n = pieces(0.25 * root(dot(bend, bend)));
                for i in 1..n {
                    let k = i as f32 / n as f32;
                    let j = 1.0 - k;
                    step(Step::Line(add(add(by(at, j * j), by(a, 2.0 * j * k)), by(b, k * k)), true));
                }
                step(Step::Line(b, false));
                at = b;
            }
            El::Cubic(a, b, c) => {
                let (a, b, c) = (t.at(a), t.at(b), t.at(c));
                let (p, q) = (add(sub(at, by(a, 2.0)), b), add(sub(a, by(b, 2.0)), c));
                // Al più 6/8 della piega maggiore, diviso n².
                let n = pieces(0.75 * root(dot(p, p).max(dot(q, q))));
                for i in 1..n {
                    let k = i as f32 / n as f32;
                    let j = 1.0 - k;
                    let left = add(by(at, j * j * j), by(a, 3.0 * j * j * k));
                    let right = add(by(b, 3.0 * j * k * k), by(c, k * k * k));
                    step(Step::Line(add(left, right), true));
                }
                step(Step::Line(c, false));
                at = c;
            }
            El::Close => {
                at = first;
                step(Step::Close);
            }
        }
    }
}

/// Mette un contorno in `to`, da riempire.
pub fn fill(to: &mut Cells, path: impl IntoIterator<Item = El>, t: Move) {
    walk(path, t, CLOSE, |s| match s {
        Step::Start(p) => to.start(p),
        Step::Line(p, _) => to.line(p),
        Step::Close => to.close(),
    });
}

/// Una penna.
pub struct Pen<'a> {
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    pub miter: f32,
    pub dash: &'a [f32],
    pub phase: f32,
}

/// Mette in `to` ciò che la penna traccia lungo il contorno: si riempie dove il "dentro" non è zero.
pub fn stroke(to: &mut Cells, path: impl IntoIterator<Item = El>, t: Move, pen: &Pen) {
    let scale = t.scale();
    if !(scale > 0.0 && scale.is_finite()) {
        return;
    }
    let mut ink = Ink { to, t, pen, half: pen.width * 0.5, px: pen.width * 0.5 * scale };
    let mut line = Line::default();
    walk(path, Move::STILL, CLOSE / scale, |s| match s {
        Step::Start(p) => {
            ink.draw(&mut line, false);
            line.points.push((p, false));
        }
        Step::Line(p, smooth) => {
            if line.points.is_empty() {
                line.points.push((line.first, false));
            }
            if line.points.last().is_some_and(|(q, _)| *q != p) {
                line.points.push((p, smooth));
            } else {
                line.still = true;
            }
        }
        Step::Close => ink.draw(&mut line, true),
    });
    ink.draw(&mut line, false);
}

/// Una spezzata. Ogni punto dice se lì c'è un angolo solo perché una curva è fatta a pezzi.
#[derive(Default)]
struct Line {
    points: Vec<(P, bool)>,
    /// Da dove riparte chi non si sposta, dopo aver chiuso.
    first: P,
    /// C'è un tratto lungo zero: con le punte tonde è un pallino.
    still: bool,
}

struct Ink<'a, 'p> {
    to: &'a mut Cells,
    t: Move,
    pen: &'a Pen<'p>,
    half: f32,
    /// Mezza larghezza in pixel.
    px: f32,
}

impl Ink<'_, '_> {
    fn draw(&mut self, line: &mut Line, close: bool) {
        let Some((first, _)) = line.points.first().copied() else { return };
        line.first = first;
        if line.points.len() == 1 {
            if line.still || close {
                self.dot(first);
            }
        } else {
            let closed = close && {
                if line.points.last().is_some_and(|(p, _)| *p == first) {
                    line.points.pop();
                }
                line.points.len() > 1
            };
            let total: f32 = self.pen.dash.iter().sum();
            if self.pen.dash.iter().all(|d| *d >= 0.0) && total * self.t.scale() > 0.2 {
                self.dashes(&line.points, closed, total);
            } else {
                self.solid(&line.points, closed);
            }
        }
        line.points.clear();
        line.still = false;
    }

    /// Un poligono, girato sempre dallo stesso verso: così le parti sovrapposte si sommano e non si cancellano.
    fn shape(&mut self, points: &[P]) {
        let twice: f32 = (1..points.len().max(1) - 1).map(|i| cross(sub(points[i], points[0]), sub(points[i + 1], points[0]))).sum();
        let n = points.len();
        for i in 0..n {
            let p = self.t.at(points[if twice <= 0.0 { i } else { n - 1 - i }]);
            if i == 0 { self.to.start(p) } else { self.to.line(p) }
        }
        self.to.close();
    }

    fn dot(&mut self, p: P) {
        let h = self.half;
        match self.pen.cap {
            Cap::Butt => {}
            Cap::Square => self.shape(&[add(p, [-h, -h]), add(p, [h, -h]), add(p, [h, h]), add(p, [-h, h])]),
            Cap::Round => {
                self.round(p, [h, 0.0], [0.0, h], [-h, 0.0]);
                self.round(p, [-h, 0.0], [0.0, -h], [h, 0.0]);
            }
        }
    }

    /// Mezzo cerchio, o meno: da `a` a `c` passando per `b`, tutti rispetto al centro `p`.
    fn round(&mut self, p: P, a: P, b: P, c: P) {
        // Ogni divisione a metà quarta lo scarto, che per un quarto di cerchio è 0,3 raggi.
        let (mut depth, mut off) = (0, 0.3 * self.px);
        while off > CLOSE && depth < 6 {
            (depth, off) = (depth + 1, off * 0.25);
        }
        let mut fan = Vec::with_capacity((2 << depth) + 2);
        fan.push(p);
        fan.push(add(p, a));
        self.arc(p, a, b, depth, &mut fan);
        self.arc(p, b, c, depth, &mut fan);
        self.shape(&fan);
    }

    fn arc(&self, p: P, a: P, b: P, depth: u32, fan: &mut Vec<P>) {
        let mid = add(a, b);
        let long = root(dot(mid, mid));
        if depth > 0 && long > 0.0 {
            let mid = by(mid, self.half / long);
            self.arc(p, a, mid, depth - 1, fan);
            self.arc(p, mid, b, depth - 1, fan);
        } else {
            fan.push(add(p, b));
        }
    }

    fn solid(&mut self, points: &[(P, bool)], closed: bool) {
        let n = points.len();
        let sides = if closed { n } else { n - 1 };
        let mut before: Option<P> = None;
        let mut first = None;
        for i in 0..sides {
            let (mut a, mut b) = (points[i].0, points[(i + 1) % n].0);
            let way = sub(b, a);
            let long = root(dot(way, way));
            if !(long > 0.0 && long.is_finite()) {
                continue;
            }
            let dir = by(way, 1.0 / long);
            let side = by([-dir[1], dir[0]], self.half);
            if !closed {
                // Le punte: quelle quadre allungano, quelle tonde aggiungono mezzo cerchio.
                for (here, end, out) in [(i == 0, &mut a, by(dir, -self.half)), (i + 1 == sides, &mut b, by(dir, self.half))] {
                    match self.pen.cap {
                        Cap::Square if here => *end = add(*end, out),
                        Cap::Round if here => self.round(*end, side, out, by(side, -1.0)),
                        _ => {}
                    }
                }
            }
            self.shape(&[add(a, side), add(b, side), sub(b, side), sub(a, side)]);
            if let Some(was) = before {
                self.corner(points[i].0, was, dir, points[i].1);
            }
            first.get_or_insert(dir);
            before = Some(dir);
        }
        if let (true, Some(was), Some(first)) = (closed, before, first) {
            self.corner(points[0].0, was, first, points[0].1);
        }
    }

    /// Riempie l'angolo in `p`, dove si girava da `a` a `b` (lunghi 1).
    fn corner(&mut self, p: P, a: P, b: P, smooth: bool) {
        let (turn, same) = (cross(a, b), dot(a, b));
        if turn.abs() * self.px < 0.05 && same > 0.0 {
            return;
        }
        // L'angolo aperto è dalla parte opposta a quella verso cui si gira.
        let h = if turn > 0.0 { -self.half } else { self.half };
        let (u, v) = (by([-a[1], a[0]], h), by([-b[1], b[0]], h));
        match self.pen.join {
            Join::Round if !smooth => {
                let mid = add(u, v);
                let long = root(dot(mid, mid));
                let mid = if long > self.half * 0.01 { by(mid, self.half / long) } else { by(a, self.half) };
                self.round(p, u, mid, v);
            }
            // Quanto sporge la punta, al quadrato: 2 / (1 + cos).
            Join::Miter if 2.0 <= self.pen.miter * self.pen.miter * (1.0 + same) => {
                self.shape(&[p, add(p, u), add(p, by(add(u, v), 1.0 / (1.0 + same))), add(p, v)]);
            }
            _ => self.shape(&[p, add(p, u), add(p, v)]),
        }
    }

    fn dashes(&mut self, points: &[(P, bool)], closed: bool, total: f32) {
        let dash = self.pen.dash;
        // Con un numero dispari di tratti, al secondo giro pieni e vuoti si scambiano.
        let period = if dash.len() % 2 == 1 { total * 2.0 } else { total };
        let mut left = self.pen.phase % period;
        if left < 0.0 {
            left += period;
        }
        if !left.is_finite() {
            left = 0.0;
        }
        let mut i = 0;
        // Un tratto lungo zero da cui si comincia è un pallino: non si salta.
        while left > 0.0 && left >= dash[i % dash.len()] && i < 2 * dash.len() {
            left -= dash[i % dash.len()];
            i += 1;
        }
        let mut left = dash[i % dash.len()] - left;
        let mut piece: Vec<(P, bool)> = Vec::new();
        let n = points.len();
        if i % 2 == 0 {
            piece.push(points[0]);
        }
        // Mai più di tanti: una riga lunghissima a puntini piccolissimi non si vede comunque.
        let mut most = 20_000;
        for k in 0..if closed { n } else { n - 1 } {
            let (a, (b, smooth)) = (points[k].0, points[(k + 1) % n]);
            let way = sub(b, a);
            let long = root(dot(way, way));
            let mut gone = 0.0;
            while long - gone > left && most > 0 {
                most -= 1;
                gone += left;
                let p = add(a, by(way, gone / long));
                if i % 2 == 0 {
                    piece.push((p, false));
                    self.piece(&mut piece);
                } else {
                    piece.push((p, false));
                }
                i += 1;
                left = dash[i % dash.len()];
            }
            left -= long - gone;
            if i % 2 == 0 && long > 0.0 {
                piece.push((b, smooth));
            }
        }
        self.piece(&mut piece);
    }

    fn piece(&mut self, piece: &mut Vec<(P, bool)>) {
        piece.dedup_by(|a, b| a.0 == b.0);
        match piece.len() {
            0 => {}
            1 => self.dot(piece[0].0),
            _ => self.solid(piece, false),
        }
        piece.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cells::Area;
    use kurbo::{Affine, BezPath, PathEl, Shape};

    const USUAL: Pen = Pen { width: 4.0, cap: Cap::Butt, join: Join::Miter, miter: 10.0, dash: &[], phase: 0.0 };

    fn els(path: &BezPath) -> impl Iterator<Item = El> {
        let p = |p: kurbo::Point| [p.x as f32, p.y as f32];
        path.elements().iter().map(move |e| match *e {
            PathEl::MoveTo(a) => El::Move(p(a)),
            PathEl::LineTo(a) => El::Line(p(a)),
            PathEl::QuadTo(a, b) => El::Quad(p(a), p(b)),
            PathEl::CurveTo(a, b, c) => El::Cubic(p(a), p(b), p(c)),
            PathEl::ClosePath => El::Close,
        })
    }

    /// Quanti pixel copre.
    fn ink(path: &BezPath, t: Affine, pen: &Pen) -> f32 {
        let mut c = Cells::default();
        c.begin(Area::new(-50, -50, 250, 250));
        stroke(&mut c, els(path), Move::from_parts(t.as_coeffs().map(|v| v as f32)), pen);
        let mut sum = 0.0;
        c.sweep(false, |_, _, n, a| sum += n as f32 * a as f32 / 255.0);
        sum
    }

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() <= b * 0.01 + 0.5, "{a} invece di {b}");
    }

    #[test]
    fn lines_are_as_big_as_they_should() {
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((110.0, 10.0));
        near(ink(&line, Affine::IDENTITY, &USUAL), 400.0);
        near(ink(&line, Affine::rotate(0.3), &USUAL), 400.0);
        near(ink(&line, Affine::IDENTITY, &Pen { cap: Cap::Square, ..USUAL }), 416.0);
        near(ink(&line, Affine::IDENTITY, &Pen { cap: Cap::Round, ..USUAL }), 400.0 + 12.566);
        // Schiacciata, la penna si schiaccia con lei.
        near(ink(&line, Affine::scale_non_uniform(1.0, 0.5), &USUAL), 200.0);
    }

    #[test]
    fn corners_fill_the_gap_once() {
        let mut angle = BezPath::new();
        angle.move_to((10.0, 10.0));
        angle.line_to((110.0, 10.0));
        angle.line_to((110.0, 110.0));
        for (join, more) in [(Join::Miter, 0.0), (Join::Bevel, -2.0), (Join::Round, -4.0 + 3.1416)] {
            near(ink(&angle, Affine::IDENTITY, &Pen { join, ..USUAL }), 800.0 + more);
        }
        let square = kurbo::Rect::new(10.0, 10.0, 110.0, 110.0).to_path(0.1);
        near(ink(&square, Affine::IDENTITY, &USUAL), 1600.0);
        let circle = kurbo::Circle::new((100.0, 100.0), 80.0).to_path(0.01);
        near(ink(&circle, Affine::IDENTITY, &USUAL), 2.0 * 3.1416 * 80.0 * 4.0);
    }

    #[test]
    fn dashes_leave_gaps() {
        let mut line = BezPath::new();
        line.move_to((0.0, 10.0));
        line.line_to((100.0, 10.0));
        near(ink(&line, Affine::IDENTITY, &Pen { dash: &[10.0, 10.0], ..USUAL }), 200.0);
        // Dispari: 10 pieni, 10 vuoti, 10 pieni...
        near(ink(&line, Affine::IDENTITY, &Pen { dash: &[10.0], ..USUAL }), 200.0);
        near(ink(&line, Affine::IDENTITY, &Pen { dash: &[10.0, 30.0], phase: 35.0, ..USUAL }), 120.0);
        // Puntini tondi: così piccoli sono ottagoni.
        near(ink(&line, Affine::IDENTITY, &Pen { dash: &[0.0, 10.0], cap: Cap::Round, ..USUAL }), 11.31 * 10.0);
        // Un giro chiuso si tratteggia tutto.
        let square = kurbo::Rect::new(10.0, 10.0, 110.0, 110.0).to_path(0.1);
        let pen = Pen { dash: &[50.0, 50.0], ..USUAL };
        near(ink(&square, Affine::IDENTITY, &pen), 800.0);
    }

    #[test]
    fn moves_follow_each_other() {
        let (a, b) = (Move::from_parts([2.0, 0.5, -1.0, 3.0, 5.0, 6.0]), Move::from_parts([0.0, 1.0, -1.0, 0.0, 10.0, 20.0]));
        assert_eq!(a.then(b).at([3.0, 4.0]), b.at(a.at([3.0, 4.0])));
        let back = a.then(a.back().unwrap()).at([3.0, 4.0]);
        assert!((back[0] - 3.0).abs() < 1e-4 && (back[1] - 4.0).abs() < 1e-4);
    }
}
