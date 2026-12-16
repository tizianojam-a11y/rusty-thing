//! Cercare fra le celle.

use super::{Eval, Got, Grid, Num, order, words::Wild};
use crate::{
    func::Func,
    place::{Area, At, COLS, ROWS, Ref},
    value::{Fault, Value},
};
use alloc::{rc::Rc, vec::Vec};
use core::cmp::Ordering;

/// Di che specie è un valore: i numeri si cercano fra i numeri.
fn same_kind(a: &Value, b: &Value) -> bool {
    matches!((a, b), (Value::Number(_), Value::Number(_)) | (Value::Text(_), Value::Text(_)) | (Value::Bool(_), Value::Bool(_)))
}

/// Una fila di caselle in cui cercare: una colonna o una riga.
enum Line<'a> {
    Cells(&'a Eval<'a>, u16, Area),
    Grid(Rc<Grid>, usize, bool),
}

impl Line<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Cells(_, _, a) => a.rows().max(a.cols()),
            Self::Grid(g, _, down) => if *down { g.rows } else { g.cols },
        }
    }
    fn get(&self, i: usize) -> Value {
        match self {
            Self::Cells(e, s, a) => e.book.value(*s, if a.cols() == 1 { At::new(a.from.row + i as u32, a.from.col) } else { At::new(a.from.row, a.from.col + i as u16) }).clone(),
            Self::Grid(g, n, down) => if *down { g.at(i, *n) } else { g.at(*n, i) },
        }
    }

    /// Il primo uguale. I testi possono avere jolly.
    fn exact(&self, what: &Value, wild: bool, back: bool) -> Option<usize> {
        let pattern = if let (Value::Text(t), true) = (what, wild) { Some(Wild::new(t)).filter(|w| !w.plain()) } else { None };
        let hit = |v: &Value| match (&pattern, v) {
            (Some(w), Value::Text(s)) => w.fits(s),
            (Some(_), _) => false,
            _ => same_kind(what, v) && order(v, what) == Ordering::Equal,
        };
        match self {
            // Nelle celle si guardano solo quelle che ci sono.
            Self::Cells(e, s, a) if !back => e.book.sheets[*s as usize].each(*a).find(|(_, c)| hit(&c.value)).map(|(at, _)| (at.row - a.from.row) as usize + (at.col - a.from.col) as usize),
            _ if back => (0..self.len()).rev().find(|i| hit(&self.get(*i))),
            _ => (0..self.len()).find(|i| hit(&self.get(*i))),
        }
    }

    /// In una fila ordinata, l'ultimo che non supera (o che non è superato da) ciò che si cerca.
    fn near(&self, what: &Value, up: bool) -> Option<usize> {
        let (mut lo, mut hi) = (0, self.len());
        let mut best = None;
        while lo < hi {
            let mid = (lo + hi) / 2;
            // Chi è di un'altra specie non conta: si guarda il primo vicino che è della stessa.
            let Some((i, v)) = (mid..hi).map(|i| (i, self.get(i))).find(|(_, v)| same_kind(v, what)) else {
                hi = mid;
                continue;
            };
            let o = order(&v, what);
            if o == Ordering::Equal || (o == Ordering::Less) == up {
                best = Some(i);
                lo = i + 1;
            } else {
                hi = mid;
            }
        }
        best
    }
}

impl<'b> Eval<'b> {
    /// La colonna (o la riga) `n` di un riquadro.
    fn line<'a>(&'a self, g: &Got, n: usize, down: bool) -> Line<'a>
    where
        'b: 'a,
    {
        match g {
            Got::Area(s, a) => {
                let a = self.book.clip(*a);
                let line = if down { Area { from: At::new(a.from.row, a.from.col + n as u16), to: At::new(a.to.row, a.from.col + n as u16) } } else { Area { from: At::new(a.from.row + n as u32, a.from.col), to: At::new(a.from.row + n as u32, a.to.col) } };
                Line::Cells(self, *s, line)
            }
            g => Line::Grid(self.grid(g), n, down),
        }
    }

    fn one(&self, g: &Got, r: usize, c: usize) -> Got {
        match g {
            Got::Area(s, a) => Got::Area(*s, Area::one(At::new(a.from.row + r as u32, a.from.col + c as u16))),
            g => self.grid(g).at(r, c).into(),
        }
    }

    #[inline(never)]
    pub(super) fn look(&self, f: Func, a: &[Got]) -> Got {
        self.looked(f, a).unwrap_or_else(Got::from)
    }

    fn looked(&self, f: Func, a: &[Got]) -> Result<Got, Fault> {
        use Func::*;
        let value = |i: usize| self.value(a[i].clone());
        let num = |i: usize, def: f64| -> Num { a.get(i).map_or(Ok(def), |g| self.num(&self.value(g.clone()))) };
        // Ciò che si cerca: un errore si ferma qui, una cella vuota vale zero.
        let what = |i: usize| match value(i) {
            Value::Error(f) => Err(f),
            Value::Empty => Ok(Value::Number(0.0)),
            v => Ok(v),
        };
        Ok(match f {
            VLookup | HLookup => {
                let down = f == VLookup;
                let (what, n) = (what(0)?, libm::trunc(num(2, 1.0)?));
                let (rows, cols) = self.size(&a[1]);
                if n < 1.0 {
                    return Err(Fault::Value);
                }
                if n > if down { cols } else { rows } as f64 {
                    return Err(Fault::Ref);
                }
                let near = a.get(3).map_or(Ok(true), |_| self.truth(&value(3)))?;
                let line = self.line(&a[1], 0, down);
                let i = if near { line.near(&what, true) } else { line.exact(&what, true, false) }.ok_or(Fault::Missing)?;
                let n = n as usize - 1;
                if down { self.one(&a[1], i, n) } else { self.one(&a[1], n, i) }
            }
            Match => {
                let what = what(0)?;
                let kind = num(2, 1.0)?;
                let (rows, cols) = self.size(&a[1]);
                if rows > 1 && cols > 1 {
                    return Err(Fault::Missing);
                }
                let line = self.line(&a[1], 0, cols == 1);
                let i = if kind == 0.0 { line.exact(&what, true, false) } else { line.near(&what, kind > 0.0) };
                (i.ok_or(Fault::Missing)? as f64 + 1.0).into()
            }
            Lookup => {
                let what = what(0)?;
                let (rows, cols) = self.size(&a[1]);
                let down = rows >= cols;
                let i = self.line(&a[1], 0, down).near(&what, true).ok_or(Fault::Missing)?;
                let from = a.get(2).unwrap_or(&a[1]);
                let (rows, cols) = self.size(from);
                // Senza i risultati, sono l'ultima colonna (o riga) di dove si cerca.
                let (r, c) = if a.len() > 2 {
                    if cols == 1 { (i, 0) } else { (0, i) }
                } else if down {
                    (i, cols - 1)
                } else {
                    (rows - 1, i)
                };
                self.one(from, r, c)
            }
            XLookup => {
                let what = what(0)?;
                let (rows, cols) = self.size(&a[1]);
                let (down, kind, way) = (cols == 1, num(4, 0.0)?, num(5, 1.0)?);
                let line = self.line(&a[1], 0, down);
                let mut i = line.exact(&what, kind == 2.0, way == -1.0);
                if i.is_none() && libm::fabs(kind) == 1.0 {
                    // Il più vicino da una parte, anche se la fila non è in ordine.
                    let side = if kind < 0.0 { Ordering::Less } else { Ordering::Greater };
                    i = (0..line.len()).filter(|i| same_kind(&line.get(*i), &what) && order(&line.get(*i), &what) == side).min_by(|a, b| {
                        let o = order(&line.get(*a), &line.get(*b));
                        if kind < 0.0 { o.reverse() } else { o }
                    });
                }
                let Some(i) = i else {
                    return if a.len() > 3 && !matches!(a[3], Got::One(Value::Empty)) { Ok(a[3].clone()) } else { Err(Fault::Missing) };
                };
                let (r, c) = self.size(&a[2]);
                if if down { r != rows } else { c != cols } {
                    return Err(Fault::Value);
                }
                match &a[2] {
                    Got::Area(s, x) if down => Got::Area(*s, Area { from: At::new(x.from.row + i as u32, x.from.col), to: At::new(x.from.row + i as u32, x.to.col) }),
                    Got::Area(s, x) => Got::Area(*s, Area { from: At::new(x.from.row, x.from.col + i as u16), to: At::new(x.to.row, x.from.col + i as u16) }),
                    g => if down { self.one(g, i, 0) } else { self.one(g, 0, i) },
                }
            }
            Index => {
                let (rows, cols) = self.size(&a[0]);
                let (mut r, mut c) = (num(1, 0.0)?, num(2, 0.0)?);
                // Di una riga sola, il numero è la colonna.
                if a.len() == 2 && rows == 1 {
                    (r, c) = (if cols > 1 { 1.0 } else { r }, if cols > 1 { r } else { 1.0 });
                }
                if r < 0.0 || c < 0.0 {
                    return Err(Fault::Value);
                }
                if r >= rows as f64 + 1.0 || c >= cols as f64 + 1.0 {
                    return Err(Fault::Ref);
                }
                let (r, c) = (r as usize, if c == 0.0 && cols == 1 { 1 } else { c as usize });
                match &a[0] {
                    Got::Area(s, x) => {
                        let (r0, r1) = if r == 0 { (x.from.row, x.to.row) } else { (x.from.row + r as u32 - 1, x.from.row + r as u32 - 1) };
                        let (c0, c1) = if c == 0 { (x.from.col, x.to.col) } else { (x.from.col + c as u16 - 1, x.from.col + c as u16 - 1) };
                        Got::Area(*s, Area { from: At::new(r0, c0), to: At::new(r1, c1) })
                    }
                    g if r > 0 && c > 0 => self.one(g, r - 1, c - 1),
                    g => {
                        let g = self.grid(g);
                        let (rr, cc): (Vec<usize>, Vec<usize>) = (if r == 0 { (0..rows).collect() } else { [r - 1].into() }, if c == 0 { (0..cols).collect() } else { [c - 1].into() });
                        let cells = rr.iter().flat_map(|r| cc.iter().map(|c| g.at(*r, *c)).collect::<Vec<_>>()).collect();
                        Got::Grid(Rc::new(Grid::new(rr.len(), cc.len(), cells)))
                    }
                }
            }
            Row | Column => {
                let area = match a.first() {
                    None => Area::one(self.at),
                    Some(Got::Area(_, a)) => *a,
                    _ => return Err(Fault::Value),
                };
                if self.grid && !area.single() {
                    let n = if f == Row { self.book.clip(area).rows() } else { area.cols() };
                    let first = if f == Row { area.from.row as f64 } else { area.from.col as f64 };
                    let cells = (0..n).map(|i| (first + 1.0 + i as f64).into()).collect();
                    return Ok(Got::Grid(Rc::new(if f == Row { Grid::new(n, 1, cells) } else { Grid::new(1, n, cells) })));
                }
                (if f == Row { area.from.row as f64 } else { area.from.col as f64 } + 1.0).into()
            }
            Rows => (self.size(&a[0]).0 as f64).into(),
            Columns => (self.size(&a[0]).1 as f64).into(),
            IsRef => matches!(a[0], Got::Area(..)).into(),
            Transpose => {
                let g = self.grid(&a[0]);
                let cells = (0..g.cols).flat_map(|c| (0..g.rows).map(move |r| (r, c))).map(|(r, c)| g.cells[r * g.cols + c].clone()).collect();
                Got::Grid(Rc::new(Grid::new(g.cols, g.rows, cells)))
            }
            Offset => {
                let Got::Area(s, x) = &a[0] else { return Err(Fault::Value) };
                let (r, c) = (libm::trunc(num(1, 0.0)?), libm::trunc(num(2, 0.0)?));
                let size = |i: usize, def: usize| a.get(i).filter(|g| !matches!(g, Got::One(Value::Empty))).map_or(Ok(def as f64), |_| num(i, 0.0)).map(libm::trunc);
                let (h, w) = (size(3, x.rows())?, size(4, x.cols())?);
                let (r0, c0) = (x.from.row as f64 + r, x.from.col as f64 + c);
                // Un'altezza negativa va all'indietro.
                let span = |from: f64, n: f64| if n < 0.0 { (from + n + 1.0, from) } else { (from, from + n - 1.0) };
                let ((r0, r1), (c0, c1)) = (span(r0, h), span(c0, w));
                if h == 0.0 || w == 0.0 || r0 < 0.0 || c0 < 0.0 || r1 >= ROWS as f64 || c1 >= COLS as f64 {
                    return Err(Fault::Ref);
                }
                Got::Area(*s, Area { from: At::new(r0 as u32, c0 as u16), to: At::new(r1 as u32, c1 as u16) })
            }
            _ => {
                let text = self.text(&value(0))?;
                let nodes = crate::formula::parse(&text, self.tongue(), self.book).map_err(|_| Fault::Ref)?;
                match &nodes[..] {
                    [crate::formula::Node::Ref(r)] => Got::Area(if r.sheet == Ref::HERE { self.sheet } else { r.sheet }, r.area()),
                    [crate::formula::Node::Name(_) | crate::formula::Node::Table(_)] => match self.eval(&nodes, 0) {
                        Got::Area(s, a) => Got::Area(s, a),
                        _ => return Err(Fault::Ref),
                    },
                    _ => return Err(Fault::Ref),
                }
            }
        })
    }
}
