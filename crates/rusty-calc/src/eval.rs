//! Il conto di una formula.

mod dates;
mod look;
mod math;
mod stats;
mod words;

use crate::{
    book::Book,
    formula::{Node, Op, end},
    func::{Func, Kind},
    place::{Area, At, Ref},
    value::{Fault, Tongue, Value, read, wide},
};
use alloc::{rc::Rc, string::String, vec, vec::Vec};

/// Una matrice di valori.
#[derive(Debug, PartialEq)]
pub struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub cells: Vec<Value>,
}

/// Quante caselle può avere una matrice a metà conto.
const MOST: usize = 200_000;

impl Grid {
    pub fn new(rows: usize, cols: usize, cells: Vec<Value>) -> Self {
        Self { rows, cols, cells }
    }
    /// Una casella; chi ha una sola riga o una sola colonna la ripete.
    pub fn at(&self, r: usize, c: usize) -> Value {
        let (r, c) = (if self.rows == 1 { 0 } else { r }, if self.cols == 1 { 0 } else { c });
        if r < self.rows && c < self.cols { self.cells[r * self.cols + c].clone() } else { Fault::Missing.into() }
    }
}

/// Ciò che un pezzo di formula dà.
#[derive(Clone, Debug)]
pub enum Got {
    One(Value),
    Grid(Rc<Grid>),
    Area(u16, Area),
}

impl<T: Into<Value>> From<T> for Got {
    fn from(v: T) -> Self {
        Self::One(v.into())
    }
}

pub type Num = Result<f64, Fault>;

/// Il risultato di una funzione che può andare storta.
pub fn done(r: Num) -> Value {
    match r {
        Ok(n) => n.into(),
        Err(f) => f.into(),
    }
}

/// Da dove si guarda il libro.
#[derive(Clone, Copy)]
pub struct Eval<'a> {
    pub book: &'a Book,
    pub sheet: u16,
    pub at: At,
    /// Si lavora per matrici.
    pub grid: bool,
    /// Quanti nomi uno dentro l'altro.
    deep: u8,
}

/// I due numeri sono lo stesso, a meno dell'ultima cifra che il calcolatore sbaglia sempre.
pub fn alike(a: f64, b: f64) -> bool {
    a == b || libm::fabs(a - b) <= libm::fabs(a) * 8.9e-16
}

fn kind(v: &Value) -> u8 {
    match v {
        Value::Empty | Value::Number(_) => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) => 3,
    }
}

/// Maiuscole e minuscole sono uguali.
pub fn same_text(a: &str, b: &str) -> core::cmp::Ordering {
    if a.is_ascii() && b.is_ascii() {
        return a.bytes().map(|c| c.to_ascii_lowercase()).cmp(b.bytes().map(|c| c.to_ascii_lowercase()));
    }
    a.chars().flat_map(char::to_lowercase).cmp(b.chars().flat_map(char::to_lowercase))
}

/// L'ordine fra due valori qualsiasi: prima i numeri, poi i testi, poi vero e falso.
pub fn order(a: &Value, b: &Value) -> core::cmp::Ordering {
    use core::cmp::Ordering::*;
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            if alike(*a, *b) {
                Equal
            } else {
                a.partial_cmp(b).unwrap_or(Equal)
            }
        }
        (Value::Text(a), Value::Text(b)) => same_text(a, b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        // Una cella vuota vale ciò che le si confronta.
        (Value::Empty, Value::Text(b)) => if b.is_empty() { Equal } else { Less },
        (Value::Empty, Value::Bool(b)) => false.cmp(b),
        (Value::Empty, Value::Number(b)) => 0.0.partial_cmp(b).unwrap_or(Equal),
        (Value::Empty, Value::Empty) => Equal,
        (_, Value::Empty) => order(b, a).reverse(),
        _ => kind(a).cmp(&kind(b)),
    }
}

/// Di un riquadro, la cella sulla stessa riga o sulla stessa colonna di chi guarda.
pub fn cross(a: &Area, at: At) -> Option<At> {
    if a.single() {
        Some(a.from)
    } else if a.cols() == 1 && (a.from.row..=a.to.row).contains(&at.row) {
        Some(At::new(at.row, a.from.col))
    } else if a.rows() == 1 && (a.from.col..=a.to.col).contains(&at.col) {
        Some(At::new(a.from.row, at.col))
    } else {
        None
    }
}

/// Fra gli argomenti di una funzione che prende riquadri interi, quelli che vogliono un valore solo.
pub fn single(f: Func, i: usize) -> bool {
    use Func::*;
    match f {
        VLookup | HLookup | Lookup | Match | XLookup | Rank | RankEq => i == 0,
        Large | Small | Percentile | PercentileInc | Quartile | QuartileInc | CountIf | SumIf | AverageIf => i == 1,
        Index => i > 0,
        CountIfs => i % 2 == 1,
        SumIfs | AverageIfs | MinIfs | MaxIfs => i > 0 && i % 2 == 0,
        _ => false,
    }
}

impl<'a> Eval<'a> {
    pub fn new(book: &'a Book, sheet: u16, at: At, grid: bool) -> Self {
        Self { book, sheet, at, grid, deep: 0 }
    }

    pub fn tongue(&self) -> Tongue {
        self.book.tongue
    }

    /// Il valore di una formula intera.
    pub fn result(&self, nodes: &[Node]) -> Value {
        match self.value(self.eval(nodes, 0)) {
            Value::Empty => 0.0.into(),
            v => v,
        }
    }

    /// Un valore solo: di un riquadro, la cella sulla stessa riga o sulla stessa colonna.
    pub fn value(&self, g: Got) -> Value {
        match g {
            Got::One(v) => v,
            Got::Grid(g) => g.cells.first().cloned().unwrap_or(Fault::Value.into()),
            Got::Area(s, a) => {
                let at = if self.grid { Some(a.from) } else { cross(&a, self.at) };
                at.map_or(Fault::Value.into(), |at| self.book.value(s, at).clone())
            }
        }
    }

    /// Tutte le caselle di ciò che si è avuto.
    pub fn grid(&self, g: &Got) -> Rc<Grid> {
        match g {
            Got::One(v) => Rc::new(Grid::new(1, 1, vec![v.clone()])),
            Got::Grid(g) => g.clone(),
            Got::Area(s, a) => {
                let a = self.book.clip(*a);
                let (rows, cols) = (a.rows(), a.cols());
                if rows * cols > MOST {
                    return Rc::new(Grid::new(1, 1, vec![Fault::Num.into()]));
                }
                let mut cells = vec![Value::Empty; rows * cols];
                for (at, c) in self.book.sheets[*s as usize].each(a) {
                    cells[(at.row - a.from.row) as usize * cols + (at.col - a.from.col) as usize] = c.value.clone();
                }
                Rc::new(Grid::new(rows, cols, cells))
            }
        }
    }

    pub fn size(&self, g: &Got) -> (usize, usize) {
        match g {
            Got::One(_) => (1, 1),
            Got::Grid(g) => (g.rows, g.cols),
            Got::Area(_, a) => (a.rows(), a.cols()),
        }
    }

    pub fn num(&self, v: &Value) -> Num {
        match v {
            Value::Number(n) => Ok(*n),
            Value::Empty => Ok(0.0),
            Value::Bool(b) => Ok(*b as u8 as f64),
            Value::Error(f) => Err(*f),
            Value::Text(s) => match read(s, self.tongue(), self.book.now).value {
                Value::Number(n) => Ok(n),
                _ => Err(Fault::Value),
            },
        }
    }

    pub fn text(&self, v: &Value) -> Result<Rc<str>, Fault> {
        Ok(match v {
            Value::Text(s) => s.clone(),
            Value::Empty => "".into(),
            Value::Number(n) => wide(*n, self.tongue()).into(),
            Value::Bool(b) => self.tongue().truth(*b).into(),
            Value::Error(f) => return Err(*f),
        })
    }

    pub fn truth(&self, v: &Value) -> Result<bool, Fault> {
        match v {
            Value::Text(s) => [true, false].into_iter().find(|b| self.tongue().truth(*b).eq_ignore_ascii_case(s) || Tongue::File.truth(*b).eq_ignore_ascii_case(s)).ok_or(Fault::Value),
            v => self.num(v).map(|n| n != 0.0),
        }
    }

    /// Applica a ogni casella, se c'è una matrice di mezzo.
    fn lift(&self, args: &[Got], one: &dyn Fn(&[Value]) -> Value) -> Got {
        let many = |g: &Got| matches!(g, Got::Grid(_)) || self.grid && matches!(g, Got::Area(_, a) if !a.single());
        if !args.iter().any(many) {
            // Quasi tutte ne hanno al più tre: niente memoria da chiedere.
            return match args {
                [] => one(&[]),
                [a] => one(&[self.value(a.clone())]),
                [a, b] => one(&[self.value(a.clone()), self.value(b.clone())]),
                _ => one(&args.iter().map(|a| self.value(a.clone())).collect::<Vec<_>>()),
            }
            .into();
        }
        let grids: Vec<Rc<Grid>> = args.iter().map(|g| if many(g) { self.grid(g) } else { self.grid(&Got::One(self.value(g.clone()))) }).collect();
        let (rows, cols) = grids.iter().fold((1, 1), |(r, c), g| (r.max(g.rows), c.max(g.cols)));
        if rows * cols > MOST {
            return Fault::Num.into();
        }
        let mut cells = Vec::with_capacity(rows * cols);
        let mut here: Vec<Value> = Vec::with_capacity(grids.len());
        for r in 0..rows {
            for c in 0..cols {
                here.clear();
                here.extend(grids.iter().map(|g| g.at(r, c)));
                cells.push(one(&here));
            }
        }
        Got::Grid(Rc::new(Grid::new(rows, cols, cells)))
    }

    pub fn eval(&self, nodes: &[Node], at: usize) -> Got {
        let Some(node) = nodes.get(at) else { return Fault::Value.into() };
        match node {
            Node::Num(n) => (*n).into(),
            Node::Text(s) => Got::One(Value::Text(s.clone())),
            Node::Bool(b) => (*b).into(),
            Node::Err(f) => (*f).into(),
            Node::Nothing => Got::One(Value::Empty),
            Node::Ref(r) => {
                let sheet = if r.sheet == Ref::HERE { self.sheet } else { r.sheet };
                if r.sheet != Ref::HERE && self.book.gone(sheet) { Fault::Ref.into() } else { Got::Area(sheet, r.area()) }
            }
            Node::Name(n) => self.named(n),
            Node::Table(p) => self.book.part(p, self.sheet, self.at).map_or_else(|| Fault::Ref.into(), |(s, a)| Got::Area(s, a)),
            Node::Paren => self.eval(nodes, at + 1),
            Node::Plus => self.eval(nodes, at + 1),
            Node::Minus => {
                let a = self.eval(nodes, at + 1);
                self.lift(&[a], &|v| done(self.num(&v[0]).map(|n| -n)))
            }
            Node::Percent => {
                let a = self.eval(nodes, at + 1);
                self.lift(&[a], &|v| done(self.num(&v[0]).map(|n| n / 100.0)))
            }
            Node::Two(Op::Span) => match (self.eval(nodes, at + 1), self.eval(nodes, end(nodes, at + 1))) {
                (Got::Area(s, a), Got::Area(t, b)) if s == t => Got::Area(s, a.with(&b)),
                _ => Fault::Value.into(),
            },
            Node::Two(op) => {
                let a = self.eval(nodes, at + 1);
                let b = self.eval(nodes, end(nodes, at + 1));
                self.lift(&[a, b], &|v| self.two(*op, &v[0], &v[1]))
            }
            Node::Call(f, n) => self.call(*f, *n as usize, nodes, at + 1),
            Node::Stranger(..) => Fault::Name.into(),
            Node::Array(r, c) => {
                let cells = (0..*r as usize * *c as usize).map(|i| self.value(self.eval(nodes, at + 1 + i))).collect();
                Got::Grid(Rc::new(Grid::new(*r as usize, *c as usize, cells)))
            }
        }
    }

    fn named(&self, name: &str) -> Got {
        let Some(n) = self.book.defined(name, self.sheet) else { return Fault::Name.into() };
        match &n.nodes {
            Some(nodes) if self.deep < 8 => Eval { deep: self.deep + 1, ..*self }.eval(nodes, 0),
            _ => Fault::Name.into(),
        }
    }

    fn two(&self, op: Op, a: &Value, b: &Value) -> Value {
        use core::cmp::Ordering::*;
        // Un errore passa oltre; fra i conti, il primo che capita.
        if let (Value::Error(f), _) | (Value::Empty | Value::Number(_) | Value::Bool(_), Value::Error(f)) = (a, b) {
            return (*f).into();
        }
        if let (Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge, Value::Error(f)) = (op, b) {
            return (*f).into();
        }
        match op {
            Op::Eq => return (order(a, b) == Equal).into(),
            Op::Ne => return (order(a, b) != Equal).into(),
            Op::Lt => return (order(a, b) == Less).into(),
            Op::Le => return (order(a, b) != Greater).into(),
            Op::Gt => return (order(a, b) == Greater).into(),
            Op::Ge => return (order(a, b) != Less).into(),
            Op::Join => {
                return match (self.text(a), self.text(b)) {
                    (Ok(a), Ok(b)) => {
                        let mut s = String::with_capacity(a.len() + b.len());
                        s.push_str(&a);
                        s.push_str(&b);
                        s.into()
                    }
                    (Err(f), _) | (_, Err(f)) => f.into(),
                };
            }
            _ => {}
        }
        let (x, y) = match (self.num(a), self.num(b)) {
            (Ok(x), Ok(y)) => (x, y),
            (Err(f), _) | (_, Err(f)) => return f.into(),
        };
        done(match op {
            Op::Add => Ok(snap(x, x + y)),
            Op::Sub => Ok(snap(x, x - y)),
            Op::Mul => Ok(x * y),
            Op::Div if y == 0.0 => Err(Fault::Div),
            Op::Div => Ok(x / y),
            _ => power(x, y),
        })
    }

    #[inline(never)]
    fn call(&self, f: Func, n: usize, nodes: &[Node], first: usize) -> Got {
        match f.kind() {
            Kind::Lazy => self.lazy(f, n, nodes, first),
            kind => {
                let me = if kind == Kind::Grid { Self { grid: true, ..*self } } else { *self };
                let mut args = Vec::with_capacity(n);
                let mut at = first;
                for _ in 0..n {
                    args.push(me.eval(nodes, at));
                    at = end(nodes, at);
                }
                if kind == Kind::Each { me.lift(&args, &|v| me.each(f, v)) } else { me.whole(f, &args) }
            }
        }
    }

    /// Le funzioni che prendono un valore per argomento.
    fn each(&self, f: Func, v: &[Value]) -> Value {
        // Un errore passa oltre, salvo a chi lo cerca.
        if !matches!(f, Func::IsError | Func::IsErr | Func::IsNa | Func::IsNumber | Func::IsText | Func::IsNonText | Func::IsLogical | Func::IsBlank) {
            if let Some(Value::Error(e)) = v.iter().find(|v| matches!(v, Value::Error(_))) {
                return (*e).into();
            }
        }
        use Func::*;
        let r = match f {
            Abs | Int | Round | RoundUp | RoundDown | MRound | Trunc | Ceiling | Floor | Even | Odd | Mod | Quotient | Power | Sqrt | Exp | Ln | Log | Log10 | Pi | Sin | Cos | Tan | Asin | Acos | Atan | Atan2 | Sinh | Cosh | Tanh | Degrees | Radians
            | Sign | Fact | Combin | Permut | Rand | RandBetween => self.math(f, v).map(Value::from),
            Today | Now | Date | Time | Year | Month | Day | Hour | Minute | Second | Weekday | WeekNum | IsoWeekNum | EDate | EoMonth | DateDif | Days | Days360 | YearFrac | DateValue | TimeValue => self.dates(f, v).map(Value::from),
            Pmt | Ipmt | Ppmt | Fv | Pv | NPer | Rate | Sln => self.money(f, v).map(Value::from),
            True => Ok(true.into()),
            False => Ok(false.into()),
            Not => self.truth(&v[0]).map(|b| (!b).into()),
            IsBlank => Ok((v[0] == Value::Empty).into()),
            IsError => Ok(matches!(v[0], Value::Error(_)).into()),
            IsErr => Ok(matches!(v[0], Value::Error(e) if e != Fault::Missing).into()),
            IsNa => Ok((v[0] == Value::Error(Fault::Missing)).into()),
            IsNumber => Ok(matches!(v[0], Value::Number(_)).into()),
            IsText => Ok(matches!(v[0], Value::Text(_)).into()),
            IsNonText => Ok((!matches!(v[0], Value::Text(_))).into()),
            IsLogical => Ok(matches!(v[0], Value::Bool(_)).into()),
            IsEven | IsOdd => self.num(&v[0]).map(|n| ((libm::fmod(libm::trunc(n), 2.0) == 0.0) == (f == IsEven)).into()),
            N => Ok(if let Value::Number(_) | Value::Bool(_) = v[0] { done(self.num(&v[0])) } else { 0.0.into() }),
            Na => Err(Fault::Missing),
            _ => self.words(f, v),
        };
        r.unwrap_or_else(Value::Error)
    }

    /// Le funzioni che calcolano solo ciò che serve.
    fn lazy(&self, f: Func, n: usize, nodes: &[Node], first: usize) -> Got {
        let place = |k: usize| (0..k).fold(first, |at, _| end(nodes, at));
        let arg = |k: usize| self.eval(nodes, place(k));
        match f {
            Func::If => {
                let test = arg(0);
                if matches!(test, Got::Grid(_)) || self.grid && self.size(&test) != (1, 1) {
                    let both = [test, if n > 1 { arg(1) } else { true.into() }, if n > 2 { arg(2) } else { false.into() }];
                    return self.lift(&both, &|v| match self.truth(&v[0]) {
                        Ok(true) => v[1].clone(),
                        Ok(false) => v[2].clone(),
                        Err(f) => f.into(),
                    });
                }
                match self.truth(&self.value(test)) {
                    Ok(true) if n > 1 => arg(1),
                    Ok(false) if n > 2 => arg(2),
                    Ok(b) => b.into(),
                    Err(f) => f.into(),
                }
            }
            Func::IfError | Func::IfNa => {
                let bad = |v: &Value| matches!(v, Value::Error(e) if f == Func::IfError || *e == Fault::Missing);
                let first = arg(0);
                if matches!(first, Got::Grid(_)) || self.grid && self.size(&first) != (1, 1) {
                    return self.lift(&[first, arg(1)], &|v| v[bad(&v[0]) as usize].clone());
                }
                let v = self.value(first);
                if bad(&v) { arg(1) } else { Got::One(v) }
            }
            Func::Ifs => {
                for k in (0..n - n % 2).step_by(2) {
                    match self.truth(&self.value(arg(k))) {
                        Ok(true) => return arg(k + 1),
                        Ok(false) => {}
                        Err(f) => return f.into(),
                    }
                }
                Fault::Missing.into()
            }
            Func::Switch => {
                let v = self.value(arg(0));
                if let Value::Error(f) = v {
                    return f.into();
                }
                let mut k = 1;
                while k + 1 < n {
                    if order(&v, &self.value(arg(k))) == core::cmp::Ordering::Equal {
                        return arg(k + 1);
                    }
                    k += 2;
                }
                if k < n { arg(k) } else { Fault::Missing.into() }
            }
            _ => match self.num(&self.value(arg(0))) {
                Ok(i) if (1.0..n as f64).contains(&i) => arg(i as usize),
                Ok(_) => Fault::Value.into(),
                Err(f) => f.into(),
            },
        }
    }

    /// Le funzioni che prendono riquadri interi.
    fn whole(&self, f: Func, a: &[Got]) -> Got {
        use Func::*;
        // Dove ci vuole un valore solo, una matrice fa il conto per ognuno dei suoi.
        let many = |i: usize, g: &Got| single(f, i) && self.size(g) != (1, 1) && (self.grid || matches!(g, Got::Grid(_)));
        if a.iter().enumerate().any(|(i, g)| many(i, g)) {
            let mut args: Vec<Got> = a.to_vec();
            let grids: Vec<Option<Rc<Grid>>> = a.iter().enumerate().map(|(i, g)| many(i, g).then(|| self.grid(g))).collect();
            let (rows, cols) = grids.iter().flatten().fold((1, 1), |(r, c), g| (r.max(g.rows), c.max(g.cols)));
            if rows * cols > MOST / 10 {
                return Fault::Num.into();
            }
            let mut cells = Vec::with_capacity(rows * cols);
            for k in 0..rows * cols {
                for (i, g) in grids.iter().enumerate() {
                    if let Some(g) = g {
                        args[i] = g.at(k / cols, k % cols).into();
                    }
                }
                cells.push(self.value(self.whole(f, &args)));
            }
            return Got::Grid(Rc::new(Grid::new(rows, cols, cells)));
        }
        match f {
            VLookup | HLookup | Lookup | XLookup | Index | Match | Row | Column | Rows | Columns | Offset | Indirect | Transpose | IsRef => self.look(f, a),
            NetworkDays | WorkDay => done(self.working(f, a)).into(),
            SumIf | SumIfs | CountIf | CountIfs | AverageIf | AverageIfs | MinIfs | MaxIfs => done(self.ifs(f, a)).into(),
            Concat | TextJoin => self.joined(f, a).unwrap_or_else(Value::Error).into(),
            Type => Got::from(match a[0] {
                Got::Grid(_) => 64.0,
                _ => match self.value(a[0].clone()) {
                    Value::Text(_) => 2.0,
                    Value::Bool(_) => 4.0,
                    Value::Error(_) => 16.0,
                    _ => 1.0,
                },
            }),
            And | Or | Xor => self.logic(f, a).map_or_else(Got::from, Got::from),
            _ => done(self.stats(f, a)).into(),
        }
    }

    fn logic(&self, f: Func, a: &[Got]) -> Result<bool, Fault> {
        let (mut seen, mut yes) = (0, 0);
        for g in a {
            let mut add = |v: &Value, direct: bool| -> Result<(), Fault> {
                match v {
                    Value::Error(f) => return Err(*f),
                    Value::Text(_) | Value::Empty if !direct => return Ok(()),
                    _ => {}
                }
                seen += 1;
                yes += self.truth(v)? as usize;
                Ok(())
            };
            match g {
                Got::One(v) => add(v, true)?,
                g => self.every(g, &mut |v| add(v, false))?,
            }
        }
        if seen == 0 {
            return Err(Fault::Value);
        }
        Ok(match f {
            Func::And => yes == seen,
            Func::Or => yes > 0,
            _ => yes % 2 == 1,
        })
    }

    /// Passa in rassegna le caselle che ci sono.
    pub fn every(&self, g: &Got, f: &mut dyn FnMut(&Value) -> Result<(), Fault>) -> Result<(), Fault> {
        match g {
            Got::One(v) => f(v),
            Got::Grid(g) => g.cells.iter().try_for_each(f),
            Got::Area(s, a) => self.book.sheets[*s as usize].each(*a).try_for_each(|(_, c)| f(&c.value)),
        }
    }
}

/// Una somma che doveva fare zero fa zero: 0,5 - 0,4 - 0,1.
pub fn snap(a: f64, r: f64) -> f64 {
    if libm::fabs(r) < libm::fabs(a) * 8.9e-16 { 0.0 } else { r }
}

pub fn power(x: f64, y: f64) -> Num {
    if x == 0.0 && y == 0.0 {
        return Err(Fault::Num);
    }
    if x == 0.0 && y < 0.0 {
        return Err(Fault::Div);
    }
    // Le potenze intere piccole si moltiplicano: più esatte e più svelte.
    if libm::trunc(y) == y && libm::fabs(y) <= 64.0 {
        let (mut r, mut b, mut k) = (1.0, x, libm::fabs(y) as u32);
        while k > 0 {
            if k & 1 == 1 {
                r *= b;
            }
            b *= b;
            k >>= 1;
        }
        return Ok(if y < 0.0 { 1.0 / r } else { r });
    }
    // La radice cubica di un numero negativo c'è; quella quadrata no.
    let root = 1.0 / y;
    if x < 0.0 && alike(root, libm::round(root)) && libm::fmod(libm::round(root), 2.0) != 0.0 {
        return Ok(-libm::pow(-x, y));
    }
    Ok(libm::pow(x, y))
}
