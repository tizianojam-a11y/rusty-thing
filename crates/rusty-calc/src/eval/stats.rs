//! Somme, medie e conteggi.

use super::{Eval, Got, Grid, Num, math::root, order, words::Wild};
use crate::{
    formula::Node,
    func::Func,
    place::{Area, At},
    value::{Fault, Value, read},
};
use alloc::{rc::Rc, vec::Vec};
use core::cmp::Ordering;

/// Ciò che si cerca con `">=5"`, `"mele*"` o un valore.
pub struct Test {
    op: Ordering,
    /// Va bene anche l'uguale; o, con [`Test::not`], tutto tranne quello.
    also: bool,
    not: bool,
    value: Value,
    wild: Option<Wild>,
}

impl Test {
    pub fn new(e: &Eval, v: &Value) -> Self {
        let Value::Text(s) = v else {
            let value = if *v == Value::Empty { 0.0.into() } else { v.clone() };
            return Self { op: Ordering::Equal, also: true, not: false, value, wild: None };
        };
        let (op, also, not, rest) = [("<>", Ordering::Equal, false, true), ("<=", Ordering::Less, true, false), (">=", Ordering::Greater, true, false), ("=", Ordering::Equal, true, false), ("<", Ordering::Less, false, false), (">", Ordering::Greater, false, false)]
            .into_iter()
            .find_map(|(sign, op, also, not)| s.strip_prefix(sign).map(|r| (op, also, not, r)))
            .unwrap_or((Ordering::Equal, true, false, s));
        // `=` e basta cerca le celle vuote; un testo vuoto, anche quelle che mostrano niente.
        if rest.is_empty() {
            let value = if s.is_empty() { "".into() } else { Value::Empty };
            return Self { op, also, not, value, wild: None };
        }
        let value = read(rest, e.tongue(), e.book.now).value;
        let wild = if matches!(value, Value::Text(_)) && op == Ordering::Equal { Some(Wild::new(rest)) } else { None };
        Self { op, also, not, value, wild }
    }

    pub fn fits(&self, v: &Value) -> bool {
        let hit = match (&self.value, v) {
            (Value::Empty, v) => *v == Value::Empty,
            (Value::Text(t), v) if t.is_empty() => matches!(v, Value::Empty) || matches!(v, Value::Text(s) if s.is_empty()),
            (Value::Text(_), Value::Text(s)) => match &self.wild {
                Some(w) => w.fits(s),
                None => return self.side(order(v, &self.value)),
            },
            (Value::Number(n), Value::Text(s)) if self.op == Ordering::Equal => !self.not && s.trim().parse::<f64>().is_ok_and(|m| m == *n),
            (Value::Number(_), Value::Number(_)) | (Value::Bool(_), Value::Bool(_)) => return self.side(order(v, &self.value)),
            (Value::Error(a), Value::Error(b)) => a == b,
            _ => false,
        };
        if self.op != Ordering::Equal { false } else { hit != self.not }
    }

    fn side(&self, o: Ordering) -> bool {
        if self.not { o != Ordering::Equal } else { o == self.op || self.also && o == Ordering::Equal }
    }

    /// Le celle che non ci sono vanno bene anche loro.
    fn void(&self) -> bool {
        self.fits(&Value::Empty)
    }
}

/// Somma, quanti, minimo e massimo.
#[derive(Clone, Copy)]
struct Tally {
    sum: f64,
    n: f64,
    low: f64,
    high: f64,
}

impl Tally {
    const ZERO: Self = Self { sum: 0.0, n: 0.0, low: f64::INFINITY, high: f64::NEG_INFINITY };
    fn add(&mut self, n: f64) {
        self.sum += n;
        self.n += 1.0;
        self.low = self.low.min(n);
        self.high = self.high.max(n);
    }
    fn mean(&self) -> Num {
        if self.n == 0.0 { Err(Fault::Div) } else { Ok(self.sum / self.n) }
    }
}

impl Eval<'_> {
    /// I numeri degli argomenti: quelli scritti nella formula anche se sono testi, quelli delle celle solo se sono numeri.
    pub fn numbers(&self, a: &[Got], f: &mut dyn FnMut(f64)) -> Result<(), Fault> {
        for g in a {
            match g {
                Got::One(Value::Empty) => f(0.0),
                Got::One(v) => f(self.num(v)?),
                g => self.every(g, &mut |v| {
                    match v {
                        Value::Number(n) => f(*n),
                        Value::Error(e) => return Err(*e),
                        _ => {}
                    }
                    Ok(())
                })?,
            }
        }
        Ok(())
    }

    fn list(&self, a: &[Got]) -> Result<Vec<f64>, Fault> {
        let mut out = Vec::new();
        self.numbers(a, &mut |n| out.push(n))?;
        Ok(out)
    }

    /// La varianza, dei numeri o del loro campione.
    fn spread(&self, v: &[f64], sample: bool) -> Num {
        let n = v.len() as f64;
        if n < 1.0 + sample as u8 as f64 {
            return Err(Fault::Div);
        }
        let mean = v.iter().sum::<f64>() / n;
        Ok(v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (n - sample as u8 as f64))
    }

    #[inline(never)]
    pub(super) fn stats(&self, f: Func, a: &[Got]) -> Num {
        use Func::*;
        Ok(match f {
            Sum | Average | Min | Max | Product | SumSq => {
                let mut t = Tally::ZERO;
                let mut product = 1.0;
                self.numbers(a, &mut |n| {
                    t.add(if f == SumSq { n * n } else { n });
                    if f == Product {
                        product *= n;
                    }
                })?;
                match f {
                    Sum | SumSq => t.sum,
                    Average => t.mean()?,
                    _ if t.n == 0.0 => 0.0,
                    Min => t.low,
                    Max => t.high,
                    _ => product,
                }
            }
            Count | CountA => {
                let mut n = 0.0;
                for g in a {
                    match g {
                        Got::One(v) => n += (f == CountA || matches!(v, Value::Empty | Value::Number(_) | Value::Bool(_)) || matches!(v, Value::Text(_)) && self.num(v).is_ok()) as u8 as f64,
                        g => self.every(g, &mut |v| {
                            n += if f == CountA { *v != Value::Empty } else { matches!(v, Value::Number(_)) } as u8 as f64;
                            Ok(())
                        })?,
                    }
                }
                n
            }
            CountBlank => {
                let (rows, cols) = self.size(&a[0]);
                let mut full = 0.0;
                self.every(&a[0], &mut |v| {
                    full += !(matches!(v, Value::Empty) || matches!(v, Value::Text(s) if s.is_empty())) as u8 as f64;
                    Ok(())
                })?;
                rows as f64 * cols as f64 - full
            }
            AverageA => {
                let mut t = Tally::ZERO;
                for g in a {
                    match g {
                        Got::One(v) => t.add(self.num(v)?),
                        g => self.every(g, &mut |v| {
                            match v {
                                Value::Empty => {}
                                Value::Text(_) => t.add(0.0),
                                v => t.add(self.num(v)?),
                            }
                            Ok(())
                        })?,
                    }
                }
                t.mean()?
            }
            SumProduct => return self.products(a),
            Subtotal => return self.subtotal(a),
            Gcd | Lcm => {
                let mut out: f64 = if f == Gcd { 0.0 } else { 1.0 };
                for n in self.list(a)? {
                    let n = libm::trunc(n);
                    if !(0.0..9e15).contains(&n) {
                        return Err(Fault::Num);
                    }
                    let (mut x, mut y) = (out, n);
                    while y > 0.0 {
                        (x, y) = (y, libm::fmod(x, y));
                    }
                    out = if f == Gcd {
                        x
                    } else if n == 0.0 {
                        return Ok(0.0);
                    } else {
                        out / x * n
                    };
                }
                out
            }
            Var | VarDotS => self.spread(&self.list(a)?, true)?,
            VarP | VarDotP => self.spread(&self.list(a)?, false)?,
            StDev | StDevDotS => libm::sqrt(self.spread(&self.list(a)?, true)?),
            StDevP | StDevDotP => libm::sqrt(self.spread(&self.list(a)?, false)?),
            GeoMean => {
                let v = self.list(a)?;
                if v.is_empty() || v.iter().any(|n| *n <= 0.0) {
                    return Err(Fault::Num);
                }
                libm::exp(v.iter().map(|n| libm::log(*n)).sum::<f64>() / v.len() as f64)
            }
            Median => percentile(self.list(a)?, 0.5)?,
            Mode | ModeSngl => {
                // Il più frequente; a parità, quello che viene prima.
                let v = self.list(a)?;
                let mut sorted: Vec<(f64, usize)> = v.into_iter().enumerate().map(|(i, n)| (n, i)).collect();
                sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let best = sorted.chunk_by(|a, b| a.0 == b.0).max_by(|a, b| a.len().cmp(&b.len()).then(b[0].1.cmp(&a[0].1)));
                best.filter(|b| b.len() > 1).ok_or(Fault::Missing)?[0].0
            }
            Large | Small => {
                let mut v = self.list(&a[..1])?;
                let k = self.num(&self.value(a[1].clone()))?;
                let k = if f == Large { libm::ceil(k) } else { libm::floor(k) };
                if k < 1.0 || k > v.len() as f64 {
                    return Err(Fault::Num);
                }
                v.sort_by(f64::total_cmp);
                let k = k as usize;
                if f == Small { v[k - 1] } else { v[v.len() - k] }
            }
            Rank | RankEq => {
                let x = self.num(&self.value(a[0].clone()))?;
                let up = a.get(2).map_or(Ok(0.0), |g| self.num(&self.value(g.clone())))? != 0.0;
                let v = self.list(&a[1..2])?;
                if !v.contains(&x) {
                    return Err(Fault::Missing);
                }
                v.iter().filter(|n| if up { **n < x } else { **n > x }).count() as f64 + 1.0
            }
            Percentile | PercentileInc | Quartile | QuartileInc => {
                let k = self.num(&self.value(a[1].clone()))?;
                let k = if matches!(f, Quartile | QuartileInc) { libm::trunc(k) / 4.0 } else { k };
                percentile(self.list(&a[..1])?, k)?
            }
            Correl | Slope | Intercept | Forecast => {
                let pair = if f == Forecast { &a[1..] } else { a };
                let (y, x) = (self.grid(&pair[0]), self.grid(&pair[1]));
                if y.cells.len() != x.cells.len() {
                    return Err(Fault::Missing);
                }
                let both: Vec<(f64, f64)> = x.cells.iter().zip(&y.cells).filter_map(|p| if let (Value::Number(x), Value::Number(y)) = p { Some((*x, *y)) } else { None }).collect();
                let n = both.len() as f64;
                let (mx, my) = (both.iter().map(|p| p.0).sum::<f64>() / n, both.iter().map(|p| p.1).sum::<f64>() / n);
                let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
                for (x, y) in &both {
                    xx += (x - mx) * (x - mx);
                    yy += (y - my) * (y - my);
                    xy += (x - mx) * (y - my);
                }
                if both.is_empty() || xx == 0.0 || f == Correl && yy == 0.0 {
                    return Err(Fault::Div);
                }
                match f {
                    Correl => xy / libm::sqrt(xx * yy),
                    Slope => xy / xx,
                    Intercept => my - xy / xx * mx,
                    _ => my + xy / xx * (self.num(&self.value(a[0].clone()))? - mx),
                }
            }
            Npv => {
                let r = self.num(&self.value(a[0].clone()))?;
                if r == -1.0 {
                    return Err(Fault::Div);
                }
                let (mut sum, mut q) = (0.0, 1.0);
                self.numbers(&a[1..], &mut |n| {
                    q *= 1.0 + r;
                    sum += n / q;
                })?;
                sum
            }
            Irr => {
                let v = self.list(&a[..1])?;
                let guess = a.get(1).map_or(Ok(0.1), |g| self.num(&self.value(g.clone())))?;
                if !v.iter().any(|n| *n > 0.0) || !v.iter().any(|n| *n < 0.0) {
                    return Err(Fault::Num);
                }
                root(guess, &|r| v.iter().rev().fold(0.0, |s, n| s / (1.0 + r) + n))?
            }
            _ => return Err(Fault::Name),
        })
    }

    fn products(&self, a: &[Got]) -> Num {
        let size = self.size(&a[0]);
        if a.iter().any(|g| self.size(g) != size) {
            return Err(Fault::Value);
        }
        let grids: Vec<Rc<Grid>> = a.iter().map(|g| self.grid(g)).collect();
        let mut sum = 0.0;
        for i in 0..grids.iter().map(|g| g.cells.len()).min().unwrap_or(0) {
            let mut p = 1.0;
            for g in &grids {
                match &g.cells[i] {
                    Value::Number(n) => p *= n,
                    Value::Error(f) => return Err(*f),
                    // Ciò che non è un numero vale zero, anche vero e falso.
                    _ => p = 0.0,
                }
            }
            sum += p;
        }
        Ok(sum)
    }

    /// Come una somma, ma salta gli altri subtotali e le righe nascoste.
    fn subtotal(&self, a: &[Got]) -> Num {
        let kind = self.num(&self.value(a[0].clone()))? as u32;
        let (kind, all) = if kind > 100 { (kind - 100, false) } else { (kind, true) };
        let (mut v, mut full) = (Vec::new(), 0.0);
        for g in &a[1..] {
            let Got::Area(s, area) = g else { return Err(Fault::Value) };
            let sheet = &self.book.sheets[*s as usize];
            for r in sheet.between(area.from.row, area.to.row) {
                if r.look.hidden && !all {
                    continue;
                }
                for c in r.cells.iter().filter(|c| (area.from.col..=area.to.col).contains(&c.col)) {
                    if c.formula.as_ref().is_some_and(|f| f.nodes.iter().any(|n| matches!(n, Node::Call(Func::Subtotal, _)))) {
                        continue;
                    }
                    full += (c.value != Value::Empty) as u8 as f64;
                    match c.value {
                        Value::Number(n) => v.push(n),
                        Value::Error(f) if kind != 2 && kind != 3 => return Err(f),
                        _ => {}
                    }
                }
            }
        }
        let mut t = Tally::ZERO;
        v.iter().for_each(|n| t.add(*n));
        match kind {
            1 => t.mean(),
            2 => Ok(t.n),
            3 => Ok(full),
            4 => Ok(if t.n == 0.0 { 0.0 } else { t.high }),
            5 => Ok(if t.n == 0.0 { 0.0 } else { t.low }),
            6 => Ok(if t.n == 0.0 { 0.0 } else { v.iter().product() }),
            7 => self.spread(&v, true).map(libm::sqrt),
            8 => self.spread(&v, false).map(libm::sqrt),
            9 => Ok(t.sum),
            10 => self.spread(&v, true),
            11 => self.spread(&v, false),
            _ => Err(Fault::Value),
        }
    }

    /// Somme, medie e conteggi di ciò che risponde a uno o più criteri.
    #[inline(never)]
    pub(super) fn ifs(&self, f: Func, a: &[Got]) -> Num {
        use Func::*;
        // Le coppie di celle e criterio, e le celle da sommare se sono altre.
        let many = matches!(f, SumIfs | AverageIfs | MinIfs | MaxIfs | CountIfs);
        let (sums, pairs) = match f {
            CountIf | CountIfs => (None, a),
            SumIf | AverageIf => (a.get(2), &a[..2]),
            _ => (Some(&a[0]), &a[1..]),
        };
        if pairs.len() % 2 != 0 {
            return Err(Fault::Value);
        }
        let area = |g: &Got| if let Got::Area(s, a) = g { Ok((*s, *a)) } else { Err(Fault::Value) };
        let mut tests: Vec<((u16, Area), Test)> = Vec::new();
        for p in pairs.chunks(2) {
            let here = area(&p[0])?;
            if tests.first().is_some_and(|t| (t.0.1.rows(), t.0.1.cols()) != (here.1.rows(), here.1.cols())) {
                return Err(Fault::Value);
            }
            tests.push((here, Test::new(self, &self.value(p[1].clone()))));
        }
        let (first, test) = &tests[0];
        let sums = sums.map(area).transpose()?.unwrap_or(*first);
        if many && sums != *first && (sums.1.rows(), sums.1.cols()) != (first.1.rows(), first.1.cols()) {
            return Err(Fault::Value);
        }
        let count = matches!(f, CountIf | CountIfs);
        let mut t = Tally::ZERO;
        // La cella allo stesso posto in un altro riquadro.
        let twin = |(s, a): (u16, Area), at: At| self.book.value(s, At::new(a.from.row + at.row - first.1.from.row, a.from.col + at.col - first.1.from.col));
        let mut hit = |at: At, v: &Value| -> Result<(), Fault> {
            if !test.fits(v) || !tests[1..].iter().all(|(a, t)| t.fits(twin(*a, at))) {
                return Ok(());
            }
            if count {
                t.n += 1.0;
                return Ok(());
            }
            match twin(sums, at) {
                Value::Number(n) => t.add(*n),
                Value::Error(f) => return Err(*f),
                _ => {}
            }
            Ok(())
        };
        if test.void() {
            // Contano anche le celle che non ci sono: si passano tutte, fin dove c'è qualcosa.
            let a = self.book.clip(first.1);
            for row in a.from.row..=a.to.row {
                for col in a.from.col..=a.to.col {
                    let at = At::new(row, col);
                    hit(at, self.book.value(first.0, at))?;
                }
            }
            if count && tests[1..].iter().all(|t| t.1.void()) {
                t.n += first.1.rows() as f64 * first.1.cols() as f64 - a.rows() as f64 * a.cols() as f64;
            }
        } else {
            for (at, c) in self.book.sheets[first.0 as usize].each(first.1) {
                hit(at, &c.value)?;
            }
        }
        match f {
            CountIf | CountIfs => Ok(t.n),
            SumIf | SumIfs => Ok(t.sum),
            AverageIf | AverageIfs => t.mean(),
            _ if t.n == 0.0 => Ok(0.0),
            MinIfs => Ok(t.low),
            _ => Ok(t.high),
        }
    }
}

fn percentile(mut v: Vec<f64>, k: f64) -> Num {
    if v.is_empty() || !(0.0..=1.0).contains(&k) {
        return Err(Fault::Num);
    }
    v.sort_by(f64::total_cmp);
    let place = k * (v.len() - 1) as f64;
    let i = libm::floor(place) as usize;
    let rest = place - i as f64;
    Ok(if rest == 0.0 || i + 1 >= v.len() { v[i] } else { v[i] + rest * (v[i + 1] - v[i]) })
}
