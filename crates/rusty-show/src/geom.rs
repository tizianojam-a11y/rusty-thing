//! Le forme: quelle con un nome (`roundRect`, `rightArrow`) e quelle disegnate a mano, che nel file sono formule.
//!
//! Tutto è in punti, con l'angolo in alto a sinistra in (0, 0). Le forme con un nome sono descritte in ECMA-376, parte 1,
//! 20.1.10.56; di quelle rare si disegna il rettangolo che le contiene.

use crate::node::Node;
use alloc::{borrow::ToOwned, collections::BTreeMap, string::String, vec::Vec};
use rusty_pen::{El, P};

/// Quanto è più chiaro o più scuro il colore di un pezzo della forma, da -2 a 2.
pub type Shade = i8;

/// Un pezzo di forma.
#[derive(Clone, Debug, Default)]
pub struct Outline {
    pub els: Vec<El>,
    /// `None`: è solo una linea.
    pub fill: Option<Shade>,
    /// Ha il bordo.
    pub edge: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Form {
    pub outlines: Vec<Outline>,
    /// Dove sta il testo: sinistra, alto, destra, basso.
    pub text: [f32; 4],
}

/// Chi traccia i contorni.
struct Draw {
    els: Vec<El>,
    at: P,
    first: P,
}

/// Un giro, da 0 a 360 gradi.
fn round(deg: f32) -> f32 {
    deg - rusty_math::floorf(deg / 360.0) * 360.0
}

const TURN: f32 = core::f32::consts::TAU;

impl Draw {
    fn new() -> Self {
        Self { els: Vec::new(), at: [0.0; 2], first: [0.0; 2] }
    }

    fn m(&mut self, x: f32, y: f32) -> &mut Self {
        (self.at, self.first) = ([x, y], [x, y]);
        self.els.push(El::Move([x, y]));
        self
    }

    fn l(&mut self, x: f32, y: f32) -> &mut Self {
        self.at = [x, y];
        self.els.push(El::Line([x, y]));
        self
    }

    fn c(&mut self, a: P, b: P, p: P) -> &mut Self {
        self.at = p;
        self.els.push(El::Cubic(a, b, p));
        self
    }

    fn q(&mut self, a: P, p: P) -> &mut Self {
        self.at = p;
        self.els.push(El::Quad(a, p));
        self
    }

    fn z(&mut self) -> &mut Self {
        self.at = self.first;
        self.els.push(El::Close);
        self
    }

    /// Un arco di un'ellisse di raggi `w` e `h`, da dove si è: l'angolo da cui si comincia e quanto si gira, in gradi.
    fn arc(&mut self, w: f32, h: f32, from: f32, by: f32) -> &mut Self {
        let (w, h) = (w.max(0.0), h.max(0.0));
        // L'angolo è quello che si vede, non quello della formula dell'ellisse.
        let real = |a: f32| {
            let a = a.to_radians();
            if w == h || w == 0.0 || h == 0.0 {
                return a;
            }
            let t = libm::atan2f(w * rusty_math::sinf(a), h * rusty_math::cosf(a));
            t + rusty_math::roundf((a - t) / TURN) * TURN
        };
        let by = by.clamp(-360.0, 360.0);
        let (a, b) = if by.abs() >= 360.0 { (real(from), real(from) + by.to_radians()) } else { (real(from), real(from + by)) };
        let c = [self.at[0] - w * rusty_math::cosf(a), self.at[1] - h * rusty_math::sinf(a)];
        let n = (rusty_math::ceilf((b - a).abs() / (TURN / 4.0 + 0.001)) as u32).max(1);
        let step = (b - a) / n as f32;
        let k = 4.0 / 3.0 * libm::tanf(step / 4.0);
        for i in 0..n {
            let (s, e) = (a + step * i as f32, a + step * (i + 1) as f32);
            let (sc, ss, ec, es) = (rusty_math::cosf(s), rusty_math::sinf(s), rusty_math::cosf(e), rusty_math::sinf(e));
            let p = |x: f32, y: f32| [c[0] + w * x, c[1] + h * y];
            self.c(p(sc - k * ss, ss + k * sc), p(ec + k * es, es - k * ec), p(ec, es));
        }
        self
    }

    fn lines(&mut self, points: &[P]) -> &mut Self {
        self.m(points[0][0], points[0][1]);
        for p in &points[1..] {
            self.l(p[0], p[1]);
        }
        self.z()
    }

    fn rect(&mut self, l: f32, t: f32, r: f32, b: f32) -> &mut Self {
        self.lines(&[[l, t], [r, t], [r, b], [l, b]])
    }

    fn oval(&mut self, l: f32, t: f32, r: f32, b: f32) -> &mut Self {
        let (w, h) = ((r - l) / 2.0, (b - t) / 2.0);
        self.m(l, t + h).arc(w, h, 180.0, 360.0).z()
    }

    /// Un rettangolo con ogni angolo a modo suo: tondo se positivo, tagliato se negativo.
    fn corners(&mut self, w: f32, h: f32, [a, b, c, d]: [f32; 4]) -> &mut Self {
        let round = |s: &mut Self, r: f32, from: f32, x: f32, y: f32| {
            if r > 0.0 {
                s.arc(r, r, from, 90.0);
            } else if r < 0.0 {
                s.l(x, y);
            }
        };
        self.m(0.0, a.abs());
        round(self, a, 180.0, a.abs(), 0.0);
        self.l(w - b.abs(), 0.0);
        round(self, b, 270.0, w, b.abs());
        self.l(w, h - c.abs());
        round(self, c, 0.0, w - c.abs(), h);
        self.l(d.abs(), h);
        round(self, d, 90.0, 0.0, h - d.abs());
        self.z()
    }

    fn done(&mut self) -> Vec<El> {
        (self.at, self.first) = ([0.0; 2], [0.0; 2]);
        core::mem::take(&mut self.els)
    }
}

/// Una forma con un nome, grande `w` per `h`. `given` sono i suoi ritocchi, in centomillesimi (`adj1`, `adj2`...).
pub fn preset(name: &str, w: f32, h: f32, given: &[(String, f32)]) -> Form {
    let (w, h) = (w.max(0.0), h.max(0.0));
    let ss = w.min(h);
    let (hc, vc) = (w / 2.0, h / 2.0);
    // Il ritocco numero `i`, da 1, fra due limiti.
    let raw = |i: usize, usual: f32| given.iter().find(|g| g.0.strip_prefix("adj").is_some_and(|n| n.parse().unwrap_or(1) == i)).map_or(usual, |g| g.1);
    let adj = |i: usize, usual: f32, most: f32| raw(i, usual).clamp(0.0, most.max(0.0)) / 100_000.0;
    // Quanto può andare avanti la punta di una freccia.
    let far = |side: f32| if ss > 0.0 { 100_000.0 * side / ss } else { 0.0 };
    let mut d = Draw::new();
    let mut text = [0.0, 0.0, w, h];
    // Pezzi in più: dopo il contorno principale.
    let mut more: Vec<Outline> = Vec::new();
    let line = |els| Outline { els, fill: None, edge: true };
    match name {
        "roundRect" | "flowChartAlternateProcess" => {
            let r = ss * adj(1, 16_667.0, 50_000.0);
            d.corners(w, h, [r; 4]);
            let i = r * 0.292_89;
            text = [i, i, w - i, h - i];
        }
        "round1Rect" => _ = d.corners(w, h, [0.0, ss * adj(1, 16_667.0, 50_000.0), 0.0, 0.0]),
        "round2SameRect" | "round2DiagRect" => {
            let (a, b) = (ss * adj(1, 16_667.0, 50_000.0), ss * adj(2, 0.0, 50_000.0));
            d.corners(w, h, if name == "round2SameRect" { [a, a, b, b] } else { [a, b, a, b] });
            let i = a.max(b) * 0.292_89;
            text = [i, i, w - i, h - i];
        }
        "snip1Rect" => _ = d.corners(w, h, [0.0, -ss * adj(1, 16_667.0, 50_000.0), 0.0, 0.0]),
        "snip2SameRect" | "snip2DiagRect" => {
            let (a, b) = (-ss * adj(1, if name == "snip2SameRect" { 16_667.0 } else { 0.0 }, 50_000.0), -ss * adj(2, if name == "snip2SameRect" { 0.0 } else { 16_667.0 }, 50_000.0));
            d.corners(w, h, if name == "snip2SameRect" { [a, a, b, b] } else { [a, b, a, b] });
        }
        "snipRoundRect" => _ = d.corners(w, h, [ss * adj(1, 16_667.0, 50_000.0), -ss * adj(2, 16_667.0, 50_000.0), 0.0, 0.0]),
        "octagon" => _ = d.corners(w, h, [-ss * adj(1, 29_289.0, 50_000.0); 4]),
        "plaque" => {
            let r = ss * adj(1, 16_667.0, 50_000.0);
            d.m(0.0, r).arc(r, r, 90.0, -90.0).l(w - r, 0.0).arc(r, r, 180.0, -90.0).l(w, h - r).arc(r, r, 270.0, -90.0).l(r, h).arc(r, r, 0.0, -90.0).z();
        }
        "ellipse" | "flowChartConnector" => {
            d.oval(0.0, 0.0, w, h);
            let (x, y) = (hc * 0.292_89, vc * 0.292_89);
            text = [x, y, w - x, h - y];
        }
        "donut" => {
            let r = ss * adj(1, 25_000.0, 50_000.0);
            d.oval(0.0, 0.0, w, h).m(r, vc).arc(hc - r, vc - r, 180.0, -360.0).z();
            text = [hc * 0.292_89, vc * 0.292_89, w - hc * 0.292_89, h - vc * 0.292_89];
        }
        "noSmoking" => {
            // Un anello e una sbarra.
            let r = ss * adj(1, 18_750.0, 50_000.0);
            d.oval(0.0, 0.0, w, h);
            let (a, b) = (hc - r, vc - r);
            let half = libm::asinf((r / 2.0 / (a.min(b)).max(1.0)).min(1.0)).to_degrees();
            let way = libm::atan2f(h, w).to_degrees();
            for side in [way + half, way + 180.0 + half] {
                let turn = side.to_radians();
                let t = libm::atan2f(a * rusty_math::sinf(turn), b * rusty_math::cosf(turn));
                d.m(hc + a * rusty_math::cosf(t), vc + b * rusty_math::sinf(t)).arc(a, b, side, 180.0 - 2.0 * half).z();
            }
            // Le due mezzelune sono buchi: si girano al contrario.
            let all = d.done();
            let (ring, holes) = all.split_at(all.iter().position(|e| *e == El::Close).map_or(all.len(), |i| i + 1));
            d.els = [ring.to_vec(), back(holes)].concat();
        }
        "triangle" | "flowChartExtract" => {
            let x = w * adj(1, 50_000.0, 100_000.0);
            d.lines(&[[0.0, h], [x, 0.0], [w, h]]);
            text = [x / 2.0, vc, x / 2.0 + hc, h];
        }
        "flowChartMerge" => {
            d.lines(&[[0.0, 0.0], [w, 0.0], [hc, h]]);
            text = [w / 4.0, 0.0, w * 0.75, vc];
        }
        "rtTriangle" => {
            d.lines(&[[0.0, h], [0.0, 0.0], [w, h]]);
            text = [w / 12.0, h * 7.0 / 12.0, w * 7.0 / 12.0, h * 11.0 / 12.0];
        }
        "diamond" | "flowChartDecision" => {
            d.lines(&[[0.0, vc], [hc, 0.0], [w, vc], [hc, h]]);
            text = [w / 4.0, h / 4.0, w * 0.75, h * 0.75];
        }
        "parallelogram" | "flowChartInputOutput" => {
            let x = if name == "parallelogram" { ss * adj(1, 25_000.0, far(w)) } else { w / 5.0 };
            d.lines(&[[0.0, h], [x, 0.0], [w, 0.0], [w - x, h]]);
            let i = x / 2.0;
            text = [i, i.min(h / 4.0), w - i, h - i.min(h / 4.0)];
        }
        "trapezoid" | "flowChartManualOperation" => {
            let x = if name == "trapezoid" { ss * adj(1, 25_000.0, far(w) / 2.0) } else { w / 5.0 };
            if name == "trapezoid" {
                d.lines(&[[0.0, h], [x, 0.0], [w - x, 0.0], [w, h]]);
                text = [x * 0.66, h / 6.0, w - x * 0.66, h];
            } else {
                d.lines(&[[0.0, 0.0], [w, 0.0], [w - x, h], [x, h]]);
                text = [x, 0.0, w - x, h];
            }
        }
        "pentagon" => {
            let p = star(5, hc, vc * 1.105_57, 1.051_46 * hc, 1.105_57 * vc, 1.0);
            d.lines(&p);
            text = [w * 0.19, h * 0.2, w * 0.81, h];
        }
        "hexagon" | "flowChartPreparation" => {
            let x = if name == "hexagon" { ss * adj(1, 25_000.0, far(w) / 2.0) } else { w / 5.0 };
            d.lines(&[[0.0, vc], [x, 0.0], [w - x, 0.0], [w, vc], [w - x, h], [x, h]]);
            text = [x * 0.7, h / 8.0, w - x * 0.7, h * 0.875];
        }
        "heptagon" => _ = d.lines(&star(7, hc, vc * 1.052, hc * 1.025_72, vc * 1.052_1, 1.0)),
        "decagon" => _ = d.lines(&star_from(10, hc, vc, hc, vc * 1.051_46, 1.0, 180.0)),
        "dodecagon" => _ = d.lines(&star_from(12, hc, vc, hc * 1.035_28, vc * 1.035_28, 1.0, 15.0)),
        "star4" => _ = d.lines(&star(4, hc, vc, hc, vc, adj(1, 12_500.0, 50_000.0) * 2.0)),
        "star5" => {
            d.lines(&star(5, hc, vc * 1.105_57, hc * 1.051_46, vc * 1.105_57, adj(1, 19_098.0, 50_000.0) * 2.0));
            text = [w * 0.31, h * 0.38, w * 0.69, h * 0.77];
        }
        "star6" => _ = d.lines(&star(6, hc, vc, hc * 1.154_7, vc, adj(1, 28_868.0, 50_000.0) * 2.0)),
        "star7" => _ = d.lines(&star(7, hc, vc * 1.052, hc * 1.025_72, vc * 1.052_1, adj(1, 34_601.0, 50_000.0) * 2.0)),
        "star8" | "star10" | "star12" | "star16" | "star24" | "star32" => {
            let n: usize = name[4..].parse().unwrap_or(8);
            d.lines(&star(n, hc, vc, hc, vc, adj(1, if n == 10 { 42_533.0 } else { 37_500.0 }, 50_000.0) * 2.0));
            text = [w * 0.18, h * 0.18, w * 0.82, h * 0.82];
        }
        "irregularSeal1" | "irregularSeal2" => {
            let n = if name == "irregularSeal1" { 11 } else { 13 };
            let mut p = star(n, hc, vc, hc, vc, 0.62);
            // Non tutte le punte arrivano in fondo.
            for (i, p) in p.iter_mut().enumerate().filter(|(i, _)| i % 4 == 2) {
                let k = if i % 3 == 0 { 0.8 } else { 0.9 };
                *p = [hc + (p[0] - hc) * k, vc + (p[1] - vc) * k];
            }
            d.lines(&p);
            text = [w * 0.25, h * 0.28, w * 0.75, h * 0.74];
        }
        "plus" | "mathPlus" => {
            if name == "plus" {
                let x = ss * adj(1, 25_000.0, 50_000.0);
                d.lines(&cross(0.0, 0.0, w, h, w - 2.0 * x, h - 2.0 * x));
                text = [0.0, x, w, h - x];
            } else {
                let t = ss * adj(1, 23_520.0, 73_490.0);
                d.lines(&cross(w * 0.132_55, h * 0.132_55, w * 0.867_45, h * 0.867_45, t, t));
            }
        }
        "mathMinus" => {
            let t = h * adj(1, 23_520.0, 100_000.0) / 2.0;
            d.rect(w * 0.132_55, vc - t, w * 0.867_45, vc + t);
        }
        "mathMultiply" => {
            let t = ss * adj(1, 23_520.0, 51_965.0) / 2.0;
            let way = libm::atan2f(h, w);
            let (s, c) = (rusty_math::sinf(way), rusty_math::cosf(way));
            let long = rusty_math::sqrtf(w * w + h * h) * 0.255;
            let p = |x: f32, y: f32| [hc + x * c - y * s, vc + x * s + y * c];
            let q = |x: f32, y: f32| [hc + x * c + y * s, vc - x * s + y * c];
            d.lines(&[p(-long, -t), p(long, -t), p(long, t), p(-long, t)]);
            d.lines(&[q(-long, -t), q(long, -t), q(long, t), q(-long, t)]);
        }
        "mathDivide" => {
            let t = h * adj(1, 23_520.0, 73_490.0) / 2.0;
            d.rect(w * 0.132_55, vc - t, w * 0.867_45, vc + t);
            for y in [h * 0.2, h * 0.8] {
                d.oval(hc - t, y - t, hc + t, y + t);
            }
        }
        "mathEqual" | "mathNotEqual" => {
            let (t, gap) = (h * adj(1, 23_520.0, 36_745.0), h * adj(if name == "mathEqual" { 2 } else { 3 }, 11_760.0, 100_000.0) / 2.0);
            d.rect(w * 0.132_55, vc - gap - t, w * 0.867_45, vc - gap).rect(w * 0.132_55, vc + gap, w * 0.867_45, vc + gap + t);
            if name == "mathNotEqual" {
                d.lines(&[[hc + h * 0.05, h * 0.1], [hc + h * 0.05 + t, h * 0.1], [hc - h * 0.05, h * 0.9], [hc - h * 0.05 - t, h * 0.9]]);
            }
        }
        "rightArrow" | "leftArrow" | "notchedRightArrow" | "stripedRightArrow" => {
            let (t, x) = (h * adj(1, 50_000.0, 100_000.0) / 2.0, ss * adj(2, 50_000.0, far(w)));
            let (a, b, tip) = (vc - t, vc + t, w - x);
            let notch = if name == "notchedRightArrow" { x * t / vc.max(0.1) } else { 0.0 };
            let start = if name == "stripedRightArrow" { ss * 0.156_25 } else { 0.0 };
            let mut p = alloc::vec![[start, a], [tip, a], [tip, 0.0], [w, vc], [tip, h], [tip, b], [start, b]];
            if notch > 0.0 {
                p.push([notch, vc]);
            }
            if name == "leftArrow" {
                p.iter_mut().for_each(|p| p[0] = w - p[0]);
            }
            d.lines(&p);
            if start > 0.0 {
                d.rect(0.0, a, ss / 32.0, b).rect(ss / 16.0, a, ss / 8.0, b);
            }
            let reach = x * t / vc.max(0.1);
            text = if name == "leftArrow" { [x - reach, a, w, b] } else { [notch, a, tip + reach, b] };
        }
        "downArrow" | "upArrow" => {
            let (t, y) = (w * adj(1, 50_000.0, 100_000.0) / 2.0, ss * adj(2, 50_000.0, far(h)));
            let mut p = [[hc - t, 0.0], [hc - t, h - y], [0.0, h - y], [hc, h], [w, h - y], [hc + t, h - y], [hc + t, 0.0]];
            let reach = y * t / hc.max(0.1);
            text = [hc - t, 0.0, hc + t, h - y + reach];
            if name == "upArrow" {
                p.iter_mut().for_each(|p| p[1] = h - p[1]);
                text = [hc - t, y - reach, hc + t, h];
            }
            d.lines(&p);
        }
        "leftRightArrow" => {
            let (t, x) = (h * adj(1, 50_000.0, 100_000.0) / 2.0, ss * adj(2, 50_000.0, far(w) / 2.0));
            let (a, b) = (vc - t, vc + t);
            d.lines(&[[0.0, vc], [x, 0.0], [x, a], [w - x, a], [w - x, 0.0], [w, vc], [w - x, h], [w - x, b], [x, b], [x, h]]);
            let reach = x * t / vc.max(0.1);
            text = [x - reach, a, w - x + reach, b];
        }
        "upDownArrow" => {
            let (t, y) = (w * adj(1, 50_000.0, 100_000.0) / 2.0, ss * adj(2, 50_000.0, far(h) / 2.0));
            let (a, b) = (hc - t, hc + t);
            d.lines(&[[hc, 0.0], [w, y], [b, y], [b, h - y], [w, h - y], [hc, h], [0.0, h - y], [a, h - y], [a, y], [0.0, y]]);
            text = [a, y * 0.5, b, h - y * 0.5];
        }
        "quadArrow" => {
            let (t, head, x) = (ss * adj(1, 22_500.0, 100_000.0) / 2.0, ss * adj(2, 22_500.0, 50_000.0), ss * adj(3, 22_500.0, 50_000.0));
            let (t, r, b) = (t.min(head), w - x, h - x);
            d.lines(&[
                [0.0, vc], [x, vc - head], [x, vc - t], [hc - t, vc - t], [hc - t, x], [hc - head, x], [hc, 0.0], [hc + head, x], [hc + t, x], [hc + t, vc - t], [r, vc - t], [r, vc - head],
                [w, vc], [r, vc + head], [r, vc + t], [hc + t, vc + t], [hc + t, b], [hc + head, b], [hc, h], [hc - head, b], [hc - t, b], [hc - t, vc + t], [x, vc + t], [x, vc + head],
            ]);
        }
        "bentArrow" | "bentUpArrow" => {
            let (t, head, x) = (ss * adj(1, 25_000.0, 100_000.0), ss * adj(2, 25_000.0, 50_000.0), ss * adj(3, 25_000.0, 50_000.0));
            let t = t.min(head * 2.0);
            if name == "bentArrow" {
                let y = head - t / 2.0;
                let r = (ss * adj(4, 43_750.0, 100_000.0)).min(w - x).min(h - y);
                let s = (r - t).max(0.0);
                d.m(0.0, h).l(0.0, y + r).arc(r, r, 180.0, 90.0).l(w - x, y).l(w - x, 0.0).l(w, head).l(w - x, head * 2.0).l(w - x, y + t).l(t + s, y + t).arc(s, s, 270.0, -90.0).l(t, h).z();
            } else {
                let c = w - head;
                d.lines(&[[0.0, h - t], [c - t / 2.0, h - t], [c - t / 2.0, x], [w - head * 2.0, x], [c, 0.0], [w, x], [c + t / 2.0, x], [c + t / 2.0, h], [0.0, h]]);
            }
        }
        "uturnArrow" => {
            let (t, head, x) = (ss * adj(1, 25_000.0, 100_000.0), ss * adj(2, 25_000.0, 50_000.0), ss * adj(3, 25_000.0, 50_000.0));
            let end = h * adj(5, 75_000.0, 100_000.0);
            let right = w - head + t / 2.0;
            let r = (ss * adj(4, 43_750.0, 100_000.0)).min(right / 2.0);
            let s = (r - t).max(0.0);
            d.m(0.0, h).l(0.0, r).arc(r, r, 180.0, 90.0).l(right - r, 0.0).arc(r, r, 270.0, 90.0).l(right, end - x).l(w, end - x).l(w - head, end).l(w - 2.0 * head, end - x).l(right - t, end - x);
            d.l(right - t, t + s).arc(s, s, 0.0, -90.0).l(t + s, t).arc(s, s, 270.0, -90.0).l(t, h).z();
        }
        "curvedRightArrow" | "curvedLeftArrow" | "curvedUpArrow" | "curvedDownArrow" => {
            // Un arco spesso con la punta, da un lato all'altro.
            let across = matches!(name, "curvedUpArrow" | "curvedDownArrow");
            let (w, h) = if across { (h, w) } else { (w, h) };
            let (t, head, x) = (w.min(h) * adj(1, 25_000.0, 100_000.0), w.min(h) * adj(2, 50_000.0, 100_000.0), w.min(h) * adj(3, 25_000.0, 100_000.0));
            let (a, b) = ((h - t - (head - t) / 2.0) / 2.0, t);
            d.m(w, 0.0).c([0.0, 0.0], [0.0, 2.0 * a], [w - x, 2.0 * a]).l(w - x, 2.0 * a - (head - t) / 2.0).l(w, 2.0 * a + t / 2.0).l(w - x, h).l(w - x, 2.0 * a + b).c([-w * 0.1, 2.0 * a + b], [0.0, b], [w, b]).z();
            let turn = |p: P| match name {
                "curvedRightArrow" => p,
                "curvedLeftArrow" => [w - p[0], p[1]],
                "curvedDownArrow" => [p[1], p[0]],
                _ => [p[1], w - p[0]],
            };
            d.els.iter_mut().for_each(|e| *e = map(*e, turn));
        }
        "circularArrow" | "swooshArrow" => {
            if name == "swooshArrow" {
                let (y, x) = (h * adj(1, 25_000.0, 75_000.0), ss * adj(2, 16_667.0, far(w) * 0.7));
                d.m(0.0, h).c([w * 0.1, h * 0.55], [w * 0.4, y * 0.75 + h * 0.05], [w - x, y * 0.5 + h * 0.02]).l(w - x * 1.1, 0.0).l(w, y * 0.6).l(w - x * 0.8, y * 1.5);
                d.l(w - x * 0.9, y * 1.05).c([w * 0.5, y * 1.3 + h * 0.05], [w * 0.15, h * 0.65], [0.0, h]).z();
            } else {
                let t = ss * adj(1, 12_500.0, 25_000.0);
                let (from, to) = (raw(4, 10_800_000.0) / 60_000.0, raw(3, 20_457_681.0) / 60_000.0);
                let by = round(to - from);
                let (a, b) = (hc - t, vc - t);
                let at = |r: f32, s: f32, deg: f32| [hc + r * rusty_math::cosf(deg.to_radians()), vc + s * rusty_math::sinf(deg.to_radians())];
                let s = at(a + t / 2.0, b + t / 2.0, from);
                d.m(s[0], s[1]).arc(a + t / 2.0, b + t / 2.0, from, by);
                let (o, tip, i) = (at(a + t, b + t, from + by), at(a, b, from + by + 18.0), at(a - t, b - t, from + by));
                let e = at(a - t / 2.0, b - t / 2.0, from + by);
                d.l(o[0], o[1]).l(tip[0], tip[1]).l(i[0], i[1]).l(e[0], e[1]).arc(a - t / 2.0, b - t / 2.0, from + by, -by).z();
            }
        }
        "chevron" | "homePlate" | "flowChartOffpageConnector" => {
            let x = ss * adj(1, 50_000.0, far(w));
            if name == "chevron" {
                d.lines(&[[0.0, 0.0], [w - x, 0.0], [w, vc], [w - x, h], [0.0, h], [x, vc]]);
                text = if w > 2.0 * x { [x, 0.0, w - x, h] } else { text };
            } else if name == "homePlate" {
                d.lines(&[[0.0, 0.0], [w - x, 0.0], [w, vc], [w - x, h], [0.0, h]]);
                text = [0.0, 0.0, w - x / 2.0, h];
            } else {
                d.lines(&[[0.0, 0.0], [w, 0.0], [w, h * 0.8], [hc, h], [0.0, h * 0.8]]);
                text = [0.0, 0.0, w, h * 0.8];
            }
        }
        "rightArrowCallout" | "leftArrowCallout" | "upArrowCallout" | "downArrowCallout" => {
            let across = matches!(name, "upArrowCallout" | "downArrowCallout");
            let (w, h) = if across { (h, w) } else { (w, h) };
            let (t, head, x) = (ss * adj(1, 25_000.0, 100_000.0) / 2.0, ss * adj(2, 25_000.0, 50_000.0), ss * adj(3, 25_000.0, 100_000.0));
            let (b, c) = (w * adj(4, 64_977.0, 100_000.0), h / 2.0);
            let mut p = [[0.0, 0.0], [b, 0.0], [b, c - t], [w - x, c - t], [w - x, c - head], [w, c], [w - x, c + head], [w - x, c + t], [b, c + t], [b, h], [0.0, h]];
            let turn = |p: P| match name {
                "rightArrowCallout" => p,
                "leftArrowCallout" => [w - p[0], p[1]],
                "downArrowCallout" => [p[1], p[0]],
                _ => [p[1], w - p[0]],
            };
            p.iter_mut().for_each(|p| *p = turn(*p));
            d.lines(&p);
            let (p, q) = (turn([0.0, 0.0]), turn([b, h]));
            text = [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])];
        }
        "line" | "straightConnector1" => {
            d.m(0.0, 0.0).l(w, h);
            return Form { outlines: alloc::vec![line(d.done())], text };
        }
        "bentConnector2" | "bentConnector3" | "bentConnector4" | "bentConnector5" | "curvedConnector2" | "curvedConnector3" | "curvedConnector4" | "curvedConnector5" => {
            let x = w * raw(1, 50_000.0) / 100_000.0;
            let y = h * raw(2, 50_000.0) / 100_000.0;
            match name {
                "bentConnector2" => _ = d.m(0.0, 0.0).l(w, 0.0).l(w, h),
                "bentConnector3" => _ = d.m(0.0, 0.0).l(x, 0.0).l(x, h).l(w, h),
                "bentConnector4" => _ = d.m(0.0, 0.0).l(x, 0.0).l(x, y).l(w, y).l(w, h),
                "bentConnector5" => {
                    let z = w * raw(3, 50_000.0) / 100_000.0;
                    d.m(0.0, 0.0).l(x, 0.0).l(x, y).l(z, y).l(z, h).l(w, h);
                }
                "curvedConnector2" => _ = d.m(0.0, 0.0).c([hc, 0.0], [w, vc], [w, h]),
                _ => _ = d.m(0.0, 0.0).c([x / 2.0, 0.0], [x, h / 4.0], [x, vc]).c([x, h * 0.75], [(x + w) / 2.0, h], [w, h]),
            }
            return Form { outlines: alloc::vec![line(d.done())], text };
        }
        "arc" | "pie" | "chord" => {
            let usual = match name {
                "arc" => (16_200_000.0, 0.0),
                "pie" => (0.0, 16_200_000.0),
                _ => (2_700_000.0, 16_200_000.0),
            };
            let (from, to) = (raw(1, usual.0) / 60_000.0, raw(2, usual.1) / 60_000.0);
            let by = round(to - from);
            let by = if by == 0.0 { 360.0 } else { by };
            let t = libm::atan2f(hc * rusty_math::sinf(from.to_radians()), vc * rusty_math::cosf(from.to_radians()));
            d.m(hc + hc * rusty_math::cosf(t), vc + vc * rusty_math::sinf(t)).arc(hc, vc, from, by);
            if name == "arc" {
                let edge = d.done();
                let mut inside = edge.clone();
                inside.extend([El::Line([hc, vc]), El::Close]);
                return Form { outlines: alloc::vec![Outline { els: inside, fill: Some(0), edge: false }, line(edge)], text };
            }
            if name == "pie" {
                d.l(hc, vc);
            }
            d.z();
            text = [w * 0.146, h * 0.146, w * 0.854, h * 0.854];
        }
        "blockArc" => {
            let (from, to) = (raw(1, 10_800_000.0) / 60_000.0, raw(2, 0.0) / 60_000.0);
            let by = round(to - from);
            let t = ss * adj(3, 25_000.0, 50_000.0);
            let at = |a: f32, b: f32, deg: f32| {
                let deg = deg.to_radians();
                let t = libm::atan2f(a * rusty_math::sinf(deg), b * rusty_math::cosf(deg));
                [hc + a * rusty_math::cosf(t), vc + b * rusty_math::sinf(t)]
            };
            let (a, b) = (at(hc, vc, from), at(hc - t, vc - t, from + by));
            d.m(a[0], a[1]).arc(hc, vc, from, by).l(b[0], b[1]).arc(hc - t, vc - t, from + by, -by).z();
        }
        "frame" => {
            let t = ss * adj(1, 12_500.0, 50_000.0);
            d.rect(0.0, 0.0, w, h).lines(&[[t, t], [t, h - t], [w - t, h - t], [w - t, t]]);
            text = [t, t, w - t, h - t];
        }
        "bevel" => {
            let t = ss * adj(1, 12_500.0, 50_000.0);
            d.rect(t, t, w - t, h - t);
            text = [t, t, w - t, h - t];
            let sides: [(&[P], Shade); 4] = [
                (&[[0.0, 0.0], [w, 0.0], [w - t, t], [t, t]], 1),
                (&[[0.0, 0.0], [t, t], [t, h - t], [0.0, h]], 2),
                (&[[w, 0.0], [w, h], [w - t, h - t], [w - t, t]], -2),
                (&[[0.0, h], [t, h - t], [w - t, h - t], [w, h]], -1),
            ];
            for (p, shade) in sides {
                more.push(Outline { els: Draw::new().lines(p).done(), fill: Some(shade), edge: true });
            }
        }
        "halfFrame" => {
            let (x, y) = (ss * adj(2, 33_333.0, far(w)), ss * adj(1, 33_333.0, far(h)));
            let k = h / w.max(0.1);
            d.lines(&[[0.0, 0.0], [w, 0.0], [w - y / k.max(0.001), y], [x, y], [x, h - x * k], [0.0, h]]);
        }
        "corner" => {
            let (y, x) = (ss * adj(1, 50_000.0, far(h)), ss * adj(2, 50_000.0, far(w)));
            d.lines(&[[0.0, 0.0], [x, 0.0], [x, h - y], [w, h - y], [w, h], [0.0, h]]);
            text = [0.0, h - y, w, h];
        }
        "diagStripe" => {
            let a = adj(1, 50_000.0, 100_000.0);
            d.lines(&[[0.0, h * a], [w * a, 0.0], [w, 0.0], [0.0, h]]);
        }
        "cube" => {
            let t = ss * adj(1, 25_000.0, 100_000.0);
            d.rect(0.0, t, w - t, h);
            text = [0.0, t, w - t, h];
            more.push(Outline { els: Draw::new().lines(&[[0.0, t], [t, 0.0], [w, 0.0], [w - t, t]]).done(), fill: Some(1), edge: true });
            more.push(Outline { els: Draw::new().lines(&[[w - t, t], [w, 0.0], [w, h - t], [w - t, h]]).done(), fill: Some(-1), edge: true });
        }
        "can" | "flowChartMagneticDisk" => {
            let y = if name == "can" { ss * adj(1, 25_000.0, far(h) / 2.0) / 2.0 } else { h / 6.0 };
            d.m(0.0, y).arc(hc, y, 180.0, -180.0).l(w, h - y).arc(hc, y, 0.0, 180.0).z();
            more.push(Outline { els: Draw::new().oval(0.0, 0.0, w, 2.0 * y).done(), fill: Some(1), edge: true });
            text = [0.0, 2.0 * y, w, h - y];
        }
        "foldedCorner" => {
            let t = ss * adj(1, 16_667.0, 50_000.0);
            d.lines(&[[0.0, 0.0], [w, 0.0], [w, h - t], [w - t, h], [0.0, h]]);
            more.push(Outline { els: Draw::new().lines(&[[w - t, h], [w - t * 0.8, h - t * 0.8], [w, h - t]]).done(), fill: Some(-1), edge: true });
            text = [0.0, 0.0, w, h - t];
        }
        "heart" => {
            d.m(hc, h / 4.0).c([w * 0.708_33, -h / 3.0], [w * 1.421, h / 4.0], [hc, h]).c([-w * 0.421, h / 4.0], [w * 0.291_67, -h / 3.0], [hc, h / 4.0]).z();
            text = [w / 6.0, h / 4.0, w * 5.0 / 6.0, h * 2.0 / 3.0];
        }
        "moon" => {
            let x = w * adj(1, 50_000.0, 87_500.0);
            d.m(w, h).arc(w, vc, 90.0, 180.0).c([x + (w - x) * 0.3, h * 0.12], [x, h * 0.28], [x, vc]).c([x, h * 0.72], [x + (w - x) * 0.3, h * 0.88], [w, h]).z();
            text = [w * 0.25, h * 0.2, x, h * 0.8];
        }
        "teardrop" => {
            let a = raw(1, 100_000.0).clamp(0.0, 200_000.0) / 100_000.0;
            d.m(0.0, vc).arc(hc, vc, 180.0, 90.0).q([hc + hc * a / 2.0, 0.0], [hc + hc * a, vc - vc * a]).q([w, vc - vc * a / 2.0], [w, vc]).arc(hc, vc, 0.0, 180.0).z();
        }
        "sun" => {
            let a = adj(1, 25_000.0, 46_875.0);
            let (rx, ry) = (hc - w * a, vc - h * a);
            d.oval(hc - rx, vc - ry, hc + rx, vc + ry);
            for i in 0..8 {
                let way = i as f32 * TURN / 8.0;
                let at = |r: f32, t: f32| [hc + hc * r * rusty_math::cosf(t), vc + vc * r * rusty_math::sinf(t)];
                let near = 1.0 - 2.0 * a * 0.75;
                d.lines(&[at(near, way - 0.2), at(1.0, way), at(near, way + 0.2)]);
            }
            text = [hc - rx * 0.7, vc - ry * 0.7, hc + rx * 0.7, vc + ry * 0.7];
        }
        "cloud" | "cloudCallout" => {
            // Gobbe lungo un'ellisse un po' più piccola.
            let n = 11;
            let at = |i: usize| {
                let t = i as f32 * TURN / n as f32;
                [hc + hc * 0.84 * rusty_math::cosf(t), vc + vc * 0.78 * rusty_math::sinf(t)]
            };
            let s = at(0);
            d.m(s[0], s[1]);
            for i in 0..n {
                let (a, b) = (at(i), at(i + 1));
                let t = (i as f32 + 0.5) * TURN / n as f32;
                let (x, y) = (hc * 0.36 * rusty_math::cosf(t), vc * 0.4 * rusty_math::sinf(t));
                d.c([a[0] + x, a[1] + y], [b[0] + x, b[1] + y], b);
            }
            d.z();
            if name == "cloudCallout" {
                let p = [hc + w * raw(1, -20_833.0) / 100_000.0, vc + h * raw(2, 62_500.0) / 100_000.0];
                for (k, r) in [(1.0, 0.028), (0.8, 0.05), (0.62, 0.08)] {
                    let (x, y, r) = (hc + (p[0] - hc) * k, vc + (p[1] - vc) * k, ss * r);
                    d.oval(x - r, y - r, x + r, y + r);
                }
            }
            text = [w * 0.14, h * 0.15, w * 0.8, h * 0.82];
        }
        "lightningBolt" => {
            let p = [[8472.0, 0.0], [12860.0, 6080.0], [11050.0, 6797.0], [16577.0, 12007.0], [14767.0, 12877.0], [21600.0, 21600.0], [10012.0, 14915.0], [12222.0, 13987.0], [5022.0, 9705.0], [7602.0, 8382.0], [0.0, 3890.0]];
            d.lines(&p.map(|[x, y]: P| [x * w / 21_600.0, y * h / 21_600.0]));
        }
        "smileyFace" => {
            d.oval(0.0, 0.0, w, h);
            for x in [w * 0.32, w * 0.68] {
                more.push(Outline { els: Draw::new().oval(x - w * 0.05, h * 0.35 - h * 0.05, x + w * 0.05, h * 0.35 + h * 0.05).done(), fill: Some(-1), edge: true });
            }
            let y = h * raw(1, 4653.0).clamp(-4653.0, 4653.0) / 100_000.0;
            more.push(line(Draw::new().m(w * 0.23, h * 0.765 - y).q([hc, h * 0.765 + 3.0 * y], [w * 0.77, h * 0.765 - y]).done()));
        }
        "wedgeRectCallout" | "wedgeRoundRectCallout" | "wedgeEllipseCallout" => {
            let (x, y) = (w * raw(1, -20_833.0) / 100_000.0, h * raw(2, 62_500.0) / 100_000.0);
            let tip = [hc + x, vc + y];
            if name == "wedgeEllipseCallout" {
                let way = libm::atan2f(y * hc, x * vc).to_degrees();
                let t = (way + 11.0).to_radians();
                let seen = |t: f32| libm::atan2f(vc * rusty_math::sinf(t), hc * rusty_math::cosf(t)).to_degrees();
                let (from, end) = (seen(t), seen((way - 11.0).to_radians()));
                d.m(hc + hc * rusty_math::cosf(t), vc + vc * rusty_math::sinf(t)).arc(hc, vc, from, round(end - from)).l(tip[0], tip[1]).z();
                text = [w * 0.146, h * 0.146, w * 0.854, h * 0.854];
            } else {
                let r = if name == "wedgeRectCallout" { 0.0 } else { ss * adj(3, 16_667.0, 50_000.0) };
                // La punta esce dal lato verso cui guarda di più.
                let side = if (x * h).abs() > (y * w).abs() { if x > 0.0 { 1 } else { 3 } } else if y > 0.0 { 2 } else { 0 };
                let (a, b) = if (if side % 2 == 0 { x } else { y }) > 0.0 { (7.0 / 12.0, 10.0 / 12.0) } else { (2.0 / 12.0, 5.0 / 12.0) };
                d.m(r, 0.0);
                let steps = [([w - r, 0.0], 270.0), ([w, h - r], 0.0), ([r, h], 90.0), ([0.0, r], 180.0)];
                for (i, (to, way)) in steps.into_iter().enumerate() {
                    if i == side {
                        let (p, q) = match side {
                            0 => ([w * a, 0.0], [w * b, 0.0]),
                            1 => ([w, h * a], [w, h * b]),
                            2 => ([w * b, h], [w * a, h]),
                            _ => ([0.0, h * b], [0.0, h * a]),
                        };
                        d.l(p[0], p[1]).l(tip[0], tip[1]).l(q[0], q[1]);
                    }
                    d.l(to[0], to[1]);
                    if r > 0.0 {
                        d.arc(r, r, way, 90.0);
                    }
                }
                d.z();
            }
        }
        "leftBracket" | "rightBracket" | "leftBrace" | "rightBrace" | "bracketPair" | "bracePair" => {
            let mut open = |w: f32, flip: bool| {
                if name.contains("rack") {
                    let r = (ss * adj(1, if name == "bracketPair" { 16_667.0 } else { 8_333.0 }, 50_000.0)).min(h / 2.0);
                    let x = if name == "bracketPair" { r } else { w };
                    d.m(x, 0.0).arc(x, r, 270.0, -90.0).l(0.0, h - r).arc(x, r, 180.0, -90.0);
                } else {
                    let pair = name == "bracePair";
                    let r = ss * adj(1, 8_333.0, 25_000.0);
                    let (x, y) = (if pair { r } else { w / 2.0 }, if pair { vc } else { h * adj(2, 50_000.0, 100_000.0) });
                    d.m(2.0 * x, 0.0).arc(x, r, 270.0, -90.0).l(x, y - r).arc(x, r, 0.0, 90.0).arc(x, r, 270.0, 90.0).l(x, h - r).arc(x, r, 180.0, -90.0);
                }
                let mut els = d.done();
                if flip {
                    els.iter_mut().for_each(|e| *e = map(*e, |p| [w - p[0], p[1]]));
                }
                els
            };
            let mut edge = open(w, name.starts_with("right"));
            if name.ends_with("Pair") {
                edge.extend(open(w, true));
            }
            let inside = if name.ends_with("Pair") { Draw::new().rect(0.0, 0.0, w, h).done() } else { edge.clone() };
            return Form { outlines: alloc::vec![Outline { els: inside, fill: Some(0), edge: false }, line(edge)], text };
        }
        "wave" | "doubleWave" | "flowChartPunchedTape" => {
            let a = h * adj(1, if name == "wave" { 12_500.0 } else if name == "doubleWave" { 6_250.0 } else { 10_000.0 }, 20_000.0);
            let n = if name == "doubleWave" { 2 } else { 1 };
            let long = w / n as f32;
            d.m(0.0, a);
            for i in 0..n {
                let x = i as f32 * long;
                d.c([x + long / 3.0, a - a * 10.0 / 3.0], [x + long * 2.0 / 3.0, a + a * 10.0 / 3.0], [x + long, a]);
            }
            d.l(w, h - a);
            for i in (0..n).rev() {
                let x = i as f32 * long;
                d.c([x + long * 2.0 / 3.0, h - a + a * 10.0 / 3.0], [x + long / 3.0, h - a - a * 10.0 / 3.0], [x, h - a]);
            }
            d.z();
            text = [0.0, 2.0 * a, w, h - 2.0 * a];
        }
        "ribbon" | "ribbon2" | "ellipseRibbon" | "ellipseRibbon2" => {
            // Un nastro: il davanti e le due code.
            let (y, x) = (h * adj(1, 16_667.0, 33_333.0), w * adj(2, 50_000.0, 75_000.0) / 2.0);
            let up = name.ends_with('2');
            let turn = |p: P| if up { [p[0], h - p[1]] } else { p };
            let (l, r, f) = (hc - x, hc + x, w / 32.0 * 4.0);
            for (a, b, c) in [(0.0, l + f, w / 8.0), (w, r - f, w * 0.875)] {
                let p = [[a, y], [b, y], [b, h], [a, h], [c, (h + y) / 2.0]].map(turn);
                more.push(Outline { els: Draw::new().lines(&p).done(), fill: Some(-1), edge: true });
            }
            let front = [[l, 0.0], [r, 0.0], [r, h - y], [l, h - y]].map(turn);
            more.push(Outline { els: Draw::new().lines(&front).done(), fill: Some(0), edge: true });
            return Form { outlines: more, text: if up { [l, y, r, h] } else { [l, 0.0, r, h - y] } };
        }
        "flowChartProcess" | "rect" | "flowChartPredefinedProcess" | "flowChartInternalStorage" | "actionButtonBlank" | "flowChartSummingJunction" | "flowChartOr" => {
            let round = matches!(name, "flowChartSummingJunction" | "flowChartOr");
            if round { d.oval(0.0, 0.0, w, h) } else { d.rect(0.0, 0.0, w, h) };
            let mut l = Draw::new();
            match name {
                "flowChartPredefinedProcess" => _ = l.m(w / 8.0, 0.0).l(w / 8.0, h).m(w * 0.875, 0.0).l(w * 0.875, h),
                "flowChartInternalStorage" => _ = l.m(w / 8.0, 0.0).l(w / 8.0, h).m(0.0, h / 8.0).l(w, h / 8.0),
                "flowChartOr" => _ = l.m(hc, 0.0).l(hc, h).m(0.0, vc).l(w, vc),
                "flowChartSummingJunction" => _ = l.m(w * 0.146, h * 0.146).l(w * 0.854, h * 0.854).m(w * 0.854, h * 0.146).l(w * 0.146, h * 0.854),
                _ => {}
            }
            if !l.els.is_empty() {
                more.push(line(l.done()));
            }
        }
        "flowChartTerminator" => {
            let (x, y) = (w * 0.160_93, vc);
            d.m(x, 0.0).l(w - x, 0.0).arc(x, y, 270.0, 180.0).l(x, h).arc(x, y, 90.0, 180.0).z();
            text = [w * 0.047, h * 0.146, w * 0.953, h * 0.854];
        }
        "flowChartDocument" => {
            let y = h * 0.802_2;
            d.m(0.0, 0.0).l(w, 0.0).l(w, y).c([hc, y], [hc, h * 1.11], [0.0, h * 0.934]).z();
            text = [0.0, 0.0, w, y];
        }
        "flowChartDelay" => _ = d.m(0.0, 0.0).l(hc, 0.0).arc(hc, vc, 270.0, 180.0).l(0.0, h).z(),
        "flowChartManualInput" => {
            d.lines(&[[0.0, h / 5.0], [w, 0.0], [w, h], [0.0, h]]);
            text = [0.0, h / 5.0, w, h];
        }
        "flowChartPunchedCard" => _ = d.lines(&[[0.0, h / 5.0], [w / 5.0, 0.0], [w, 0.0], [w, h], [0.0, h]]),
        "flowChartCollate" => _ = d.lines(&[[0.0, 0.0], [w, 0.0], [hc, vc], [w, h], [0.0, h], [hc, vc]]),
        "flowChartSort" => {
            d.lines(&[[0.0, vc], [hc, 0.0], [w, vc], [hc, h]]);
            more.push(line(Draw::new().m(0.0, vc).l(w, vc).done()));
        }
        "flowChartOnlineStorage" => _ = d.m(w / 6.0, 0.0).l(w, 0.0).arc(w / 6.0, vc, 270.0, -180.0).l(w / 6.0, h).arc(w / 6.0, vc, 90.0, 180.0).z(),
        "flowChartDisplay" => _ = d.m(0.0, vc).l(w / 6.0, 0.0).l(w * 5.0 / 6.0, 0.0).arc(w / 6.0, vc, 270.0, 180.0).l(w / 6.0, h).z(),
        _ => _ = d.rect(0.0, 0.0, w, h),
    }
    let mut outlines = alloc::vec![Outline { els: d.done(), fill: Some(0), edge: true }];
    outlines.append(&mut more);
    Form { outlines, text }
}

/// I punti di una stella con la prima punta in alto: `deep` è quanto stanno vicini al centro quelli in mezzo. Con 1 è un
/// poligono, e quelli in mezzo non ci sono.
fn star(n: usize, hc: f32, vc: f32, rx: f32, ry: f32, deep: f32) -> Vec<P> {
    star_from(n, hc, vc, rx, ry, deep, -90.0)
}

fn star_from(n: usize, hc: f32, vc: f32, rx: f32, ry: f32, deep: f32, from: f32) -> Vec<P> {
    let at = |k: f32, r: f32| {
        let t = from.to_radians() + k * TURN / n as f32;
        [hc + rx * r * rusty_math::cosf(t), vc + ry * r * rusty_math::sinf(t)]
    };
    let mut all = Vec::with_capacity(2 * n);
    for i in 0..n {
        all.push(at(i as f32, 1.0));
        if deep < 1.0 {
            all.push(at(i as f32 + 0.5, deep));
        }
    }
    all
}

/// Una croce: `across` e `down` sono quanto è larga la sbarra in piedi e quanto è alta quella stesa.
fn cross(l: f32, t: f32, r: f32, b: f32, across: f32, down: f32) -> [P; 12] {
    let (x0, x1) = ((l + r - across) / 2.0, (l + r + across) / 2.0);
    let (y0, y1) = ((t + b - down) / 2.0, (t + b + down) / 2.0);
    [[l, y0], [x0, y0], [x0, t], [x1, t], [x1, y0], [r, y0], [r, y1], [x1, y1], [x1, b], [x0, b], [x0, y1], [l, y1]]
}

fn map(e: El, f: impl Fn(P) -> P) -> El {
    match e {
        El::Move(a) => El::Move(f(a)),
        El::Line(a) => El::Line(f(a)),
        El::Quad(a, b) => El::Quad(f(a), f(b)),
        El::Cubic(a, b, c) => El::Cubic(f(a), f(b), f(c)),
        El::Close => El::Close,
    }
}

/// Gli stessi contorni chiusi, percorsi al contrario: dove si sovrappongono ad altri fanno un buco.
fn back(els: &[El]) -> Vec<El> {
    let mut out = Vec::with_capacity(els.len());
    for part in els.split_inclusive(|e| *e == El::Close) {
        let end = |e: &El| match *e {
            El::Move(a) | El::Line(a) | El::Quad(_, a) | El::Cubic(_, _, a) => a,
            El::Close => [0.0; 2],
        };
        let body: Vec<El> = part.iter().copied().filter(|e| *e != El::Close).collect();
        let Some(last) = body.last() else { continue };
        out.push(El::Move(end(last)));
        for i in (1..body.len()).rev() {
            let to = end(&body[i - 1]);
            out.push(match body[i] {
                El::Quad(a, _) => El::Quad(a, to),
                El::Cubic(a, b, _) => El::Cubic(b, a, to),
                _ => El::Line(to),
            });
        }
        out.push(El::Close);
    }
    out
}

/// I ritocchi scritti in un `<a:avLst>`.
pub fn adjustments(n: &Node) -> Vec<(String, f32)> {
    let Some(list) = n.kid("avLst") else { return Vec::new() };
    list.kids().filter_map(|g| Some((g.tag.get("name")?.into_owned(), g.tag.get("fmla")?.strip_prefix("val ")?.trim().parse().ok()?))).collect()
}

/// Una forma disegnata a mano (`<a:custGeom>`). Le formule lavorano in EMU.
pub fn custom(n: &Node, w: f32, h: f32) -> Form {
    const EMU: f32 = 12_700.0;
    let (ew, eh) = (w * EMU, h * EMU);
    let mut known: BTreeMap<String, f32> = BTreeMap::new();
    let (ss, ls) = (ew.min(eh), ew.max(eh));
    for (name, v) in [("w", ew), ("h", eh), ("l", 0.0), ("t", 0.0), ("r", ew), ("b", eh), ("hc", ew / 2.0), ("vc", eh / 2.0), ("ss", ss), ("ls", ls)] {
        known.insert(name.to_owned(), v);
    }
    for k in [2u8, 3, 4, 5, 6, 8, 10, 12, 16, 32] {
        for (name, v) in [("wd", ew), ("hd", eh), ("ssd", ss)] {
            known.insert(alloc::format!("{name}{k}"), v / f32::from(k));
        }
    }
    for (name, deg) in [("cd2", 180.0), ("cd4", 90.0), ("cd8", 45.0), ("3cd4", 270.0), ("3cd8", 135.0), ("5cd8", 225.0), ("7cd8", 315.0)] {
        known.insert(name.to_owned(), deg * 60_000.0);
    }
    let value = |known: &BTreeMap<String, f32>, s: &str| s.parse().ok().or_else(|| known.get(s).copied()).unwrap_or(0.0);
    for list in ["avLst", "gdLst"] {
        for g in n.kid(list).into_iter().flat_map(|l| l.kids()) {
            let (Some(name), Some(f)) = (g.tag.get("name"), g.tag.get("fmla")) else { continue };
            let mut words = f.split_ascii_whitespace();
            let op = words.next().unwrap_or("");
            let mut arg = || words.next().map_or(0.0, |s| value(&known, s));
            let (x, y, z) = (arg(), arg(), arg());
            let angle = |v: f32| (v / 60_000.0).to_radians();
            let v = match op {
                "val" => x,
                "*/" => if z == 0.0 { 0.0 } else { x * y / z },
                "+-" => x + y - z,
                "+/" => if z == 0.0 { 0.0 } else { (x + y) / z },
                "?:" => if x > 0.0 { y } else { z },
                "abs" => x.abs(),
                "sqrt" => rusty_math::sqrtf(x.max(0.0)),
                "max" => x.max(y),
                "min" => x.min(y),
                "mod" => rusty_math::sqrtf(x * x + y * y + z * z),
                "pin" => if y < x { x } else if y > z { z } else { y },
                "sin" => x * rusty_math::sinf(angle(y)),
                "cos" => x * rusty_math::cosf(angle(y)),
                "tan" => x * libm::tanf(angle(y)),
                "at2" => libm::atan2f(y, x).to_degrees() * 60_000.0,
                "cat2" => x * rusty_math::cosf(libm::atan2f(z, y)),
                "sat2" => x * rusty_math::sinf(libm::atan2f(z, y)),
                _ => 0.0,
            };
            known.insert(name.into_owned(), v);
        }
    }
    let mut outlines = Vec::new();
    for path in n.kid("pathLst").into_iter().flat_map(|l| l.kids()) {
        // Un disegno ha la sua misura, e si stira fino a quella della forma.
        let side = |name: &str, size: f32| path.number(name).filter(|v| *v > 0).map_or(1.0 / EMU, |v| size / v as f32);
        let (sx, sy) = (side("w", w), side("h", h));
        let mut d = Draw::new();
        for step in path.kids() {
            let number = |name: &str| step.tag.get(name).map_or(0.0, |s| value(&known, &s));
            let mut points = step.kids().map(|p| {
                let get = |name: &str| p.tag.get(name).map_or(0.0, |s| value(&known, &s));
                [get("x") * sx, get("y") * sy]
            });
            let mut p = || points.next().unwrap_or([0.0; 2]);
            match step.name() {
                "moveTo" => {
                    let p = p();
                    d.m(p[0], p[1]);
                }
                "lnTo" => {
                    let p = p();
                    d.l(p[0], p[1]);
                }
                "cubicBezTo" => _ = d.c(p(), p(), p()),
                "quadBezTo" => _ = d.q(p(), p()),
                "arcTo" => _ = d.arc(number("wR") * sx, number("hR") * sy, number("stAng") / 60_000.0, number("swAng") / 60_000.0),
                "close" => _ = d.z(),
                _ => {}
            }
        }
        let fill = match path.tag.get("fill").as_deref() {
            Some("none") => None,
            Some("lighten") => Some(2),
            Some("lightenLess") => Some(1),
            Some("darken") => Some(-2),
            Some("darkenLess") => Some(-1),
            _ => Some(0),
        };
        outlines.push(Outline { els: d.done(), fill, edge: path.flag("stroke").unwrap_or(true) });
    }
    let text = n.kid("rect").map_or([0.0, 0.0, w, h], |r| ["l", "t", "r", "b"].map(|s| r.tag.get(s).map_or(0.0, |v| value(&known, &v)) / EMU));
    Form { outlines, text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_pen::{Area, Cells, Move, pen};

    /// Quanti punti quadrati copre.
    fn size(els: &[El]) -> f32 {
        let mut c = Cells::default();
        c.begin(Area::new(-200, -200, 400, 400));
        pen::fill(&mut c, els.iter().copied(), Move::STILL);
        let mut sum = 0.0;
        c.sweep(false, |_, _, n, a| sum += n as f32 * f32::from(a) / 255.0);
        sum
    }

    #[test]
    fn shapes_are_as_big_as_they_should() {
        let near = |name: &str, want: f32| {
            let got = size(&preset(name, 100.0, 60.0, &[]).outlines[0].els);
            assert!((got - want).abs() < want * 0.01, "{name}: {got} invece di {want}");
        };
        near("rect", 6000.0);
        near("ellipse", 4712.4);
        near("triangle", 3000.0);
        near("roundRect", 6000.0 - 0.858_4 * 100.0);
        near("rightArrow", 70.0 * 30.0 + 30.0 * 60.0 / 2.0);
        near("donut", 4712.4 - 3.1416 * 35.0 * 15.0);
        near("frame", 6000.0 - 85.0 * 45.0);
        near("chevron", 4200.0);
        near("pie", 4712.4 * 0.75);
    }

    #[test]
    fn every_name_gives_something_sound() {
        for name in "round1Rect round2SameRect snip2DiagRect snipRoundRect octagon plaque noSmoking rtTriangle parallelogram trapezoid pentagon hexagon heptagon decagon dodecagon star4 star5 star6 star7 star8 star24 irregularSeal1 plus mathPlus mathMinus mathMultiply mathDivide mathEqual mathNotEqual leftArrow notchedRightArrow stripedRightArrow upArrow downArrow leftRightArrow upDownArrow quadArrow bentArrow bentUpArrow uturnArrow curvedRightArrow curvedUpArrow circularArrow swooshArrow homePlate rightArrowCallout upArrowCallout line bentConnector3 curvedConnector3 arc chord blockArc bevel halfFrame corner diagStripe cube can foldedCorner heart moon teardrop sun cloud cloudCallout lightningBolt smileyFace wedgeRectCallout wedgeRoundRectCallout wedgeEllipseCallout leftBracket rightBrace bracePair bracketPair wave doubleWave ribbon ribbon2 flowChartTerminator flowChartDocument flowChartDelay flowChartDisplay chartX".split(' ') {
            for (w, h) in [(120.0, 80.0), (30.0, 200.0), (50.0, 0.0), (0.0, 0.0)] {
                let f = preset(name, w, h, &[]);
                assert!(!f.outlines.is_empty());
                for e in f.outlines.iter().flat_map(|o| &o.els) {
                    map(*e, |p| {
                        assert!(p[0].is_finite() && p[1].is_finite() && p[0].abs() < 500.0 && p[1].abs() < 500.0, "{name}: {p:?}");
                        p
                    });
                }
            }
        }
    }

    #[test]
    fn formulas_are_worked_out() {
        let x = r#"<a:custGeom><a:avLst><a:gd name="adj" fmla="val 25000"/></a:avLst><a:gdLst><a:gd name="x" fmla="*/ w adj 100000"/><a:gd name="y" fmla="+- b 0 x"/></a:gdLst>
            <a:rect l="x" t="0" r="r" b="b"/><a:pathLst><a:path><a:moveTo><a:pt x="x" y="0"/></a:moveTo><a:lnTo><a:pt x="r" y="t"/></a:lnTo><a:lnTo><a:pt x="r" y="y"/></a:lnTo><a:lnTo><a:pt x="x" y="y"/></a:lnTo><a:close/></a:path>
            <a:path w="10" h="10" fill="none"><a:moveTo><a:pt x="0" y="5"/></a:moveTo><a:arcTo wR="5" hR="5" stAng="cd2" swAng="cd2"/></a:path></a:pathLst></a:custGeom>"#;
        let f = custom(&Node::first(x).unwrap(), 100.0, 60.0);
        assert!((size(&f.outlines[0].els) - 75.0 * 35.0).abs() < 1.0);
        assert_eq!((f.text[0], f.outlines[1].fill), (25.0, None));
        let Some(El::Cubic(_, _, end)) = f.outlines[1].els.last() else { panic!() };
        assert!((end[0] - 100.0).abs() < 0.01 && (end[1] - 30.0).abs() < 0.01, "{end:?}");
    }
}
