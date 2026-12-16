//! Celle e riquadri, e i loro nomi: `B7`, `$A$1:C10`.

use alloc::{format, string::String};

pub const ROWS: u32 = 1 << 20;
pub const COLS: u16 = 1 << 14;

/// Una cella di un foglio, contando da zero.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct At {
    pub row: u32,
    pub col: u16,
}

impl At {
    pub const fn new(row: u32, col: u16) -> Self {
        Self { row, col }
    }
}

/// Un riquadro di celle, estremi compresi.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Area {
    pub from: At,
    pub to: At,
}

impl Area {
    /// Quello che ha questi due angoli, in qualunque ordine.
    pub fn new(a: At, b: At) -> Self {
        Self { from: At::new(a.row.min(b.row), a.col.min(b.col)), to: At::new(a.row.max(b.row), a.col.max(b.col)) }
    }
    pub fn one(a: At) -> Self {
        Self { from: a, to: a }
    }
    pub fn rows(&self) -> usize {
        (self.to.row - self.from.row) as usize + 1
    }
    pub fn cols(&self) -> usize {
        (self.to.col - self.from.col) as usize + 1
    }
    pub fn single(&self) -> bool {
        self.from == self.to
    }
    pub fn has(&self, a: At) -> bool {
        (self.from.row..=self.to.row).contains(&a.row) && (self.from.col..=self.to.col).contains(&a.col)
    }
    pub fn meets(&self, o: &Self) -> bool {
        self.from.row <= o.to.row && o.from.row <= self.to.row && self.from.col <= o.to.col && o.from.col <= self.to.col
    }
    /// Il più piccolo che li contiene tutti e due.
    pub fn with(&self, o: &Self) -> Self {
        Self { from: At::new(self.from.row.min(o.from.row), self.from.col.min(o.from.col)), to: At::new(self.to.row.max(o.to.row), self.to.col.max(o.to.col)) }
    }
    pub fn name(&self) -> String {
        if self.single() { name(self.from) } else { format!("{}:{}", name(self.from), name(self.to)) }
    }
    /// `B7`, `A1:C10`, anche con i dollari.
    pub fn parse(text: &str) -> Option<Self> {
        let r = Ref::parse(text)?;
        Some(Self { from: r.from, to: r.to })
    }
}

/// `A`, `Z`, `AA`...
pub fn column(col: u16) -> String {
    let (mut n, mut out) = (col as u32 + 1, String::new());
    while n > 0 {
        out.insert(0, (b'A' + ((n - 1) % 26) as u8) as char);
        n = (n - 1) / 26;
    }
    out
}

pub fn name(a: At) -> String {
    format!("{}{}", column(a.col), a.row + 1)
}

/// Fin dove arriva un'operazione sulle righe o sulle colonne: `count` nuove prima di `at`, o `-count` tolte da `at`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shift {
    pub rows: bool,
    pub at: u32,
    pub count: i32,
}

impl Shift {
    /// Dove finisce una riga o una colonna. `None` se è stata tolta.
    pub fn line(&self, n: u32) -> Option<u32> {
        if n < self.at {
            Some(n)
        } else if self.count >= 0 {
            Some(n + self.count as u32)
        } else {
            let gone = self.count.unsigned_abs();
            (n >= self.at + gone).then(|| n - gone)
        }
    }

    pub fn cell(&self, a: At) -> Option<At> {
        Some(if self.rows { At::new(self.line(a.row).filter(|r| *r < ROWS)?, a.col) } else { At::new(a.row, self.line(a.col as u32).filter(|c| *c < COLS as u32)? as u16) })
    }

    /// Un riquadro si stringe o si allarga; `None` se ne è sparito ogni pezzo.
    pub fn area(&self, a: Area) -> Option<Area> {
        let (from, to, most) = if self.rows { (a.from.row, a.to.row, ROWS - 1) } else { (a.from.col as u32, a.to.col as u32, COLS as u32 - 1) };
        // Intere righe o colonne restano intere.
        let whole = from == 0 && to == most;
        let new = if whole {
            (from, to)
        } else {
            let first = self.line(from).unwrap_or(self.at);
            let last = match self.line(to) {
                Some(n) => n.min(most),
                None => self.at.checked_sub(1)?,
            };
            if first > last {
                return None;
            }
            (first, last)
        };
        Some(if self.rows { Area { from: At::new(new.0, a.from.col), to: At::new(new.1, a.to.col) } } else { Area { from: At::new(a.from.row, new.0 as u16), to: At::new(a.to.row, new.1 as u16) } })
    }
}

/// Un riferimento in una formula.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ref {
    /// Il foglio, o [`Ref::HERE`] se non lo dice.
    pub sheet: u16,
    pub from: At,
    pub to: At,
    /// I dollari: riga e colonna del primo angolo (1, 2), riga e colonna del secondo (4, 8).
    pub fixed: u8,
    /// È scritto come una cella sola.
    pub one: bool,
}

/// Un angolo: riga e colonna, quando ci sono, e i loro dollari.
type Corner = (Option<(u32, bool)>, Option<(u16, bool)>);

fn corner(text: &str) -> Option<Corner> {
    let b = text.as_bytes();
    let mut i = 0;
    let dollar = |i: &mut usize| {
        let is = b.get(*i) == Some(&b'$');
        *i += is as usize;
        is
    };
    let fixed = dollar(&mut i);
    let start = i;
    let mut col = 0u32;
    while let Some(c) = b.get(i).filter(|c| c.is_ascii_alphabetic()) {
        col = col * 26 + (c.to_ascii_uppercase() - b'A') as u32 + 1;
        i += 1;
        if i - start > 3 {
            return None;
        }
    }
    let column = if i > start { Some((u16::try_from(col - 1).ok().filter(|c| *c < COLS)?, fixed)) } else { None };
    let fixed = if column.is_some() { dollar(&mut i) } else { fixed };
    let digits = &text[i..];
    let row = match digits {
        "" if !fixed => None,
        d if d.len() <= 7 && d.bytes().all(|c| c.is_ascii_digit()) => Some((d.parse::<u32>().ok()?.checked_sub(1).filter(|r| *r < ROWS)?, fixed)),
        _ => return None,
    };
    (row.is_some() || column.is_some()).then_some((row, column))
}

impl Ref {
    pub const HERE: u16 = u16::MAX;

    pub fn area(&self) -> Area {
        Area { from: self.from, to: self.to }
    }

    /// `B7`, `$A$1:C10`, `A:C`, `2:5`.
    pub fn parse(text: &str) -> Option<Self> {
        let (a, b) = match text.split_once(':') {
            Some((a, b)) => (corner(a)?, Some(corner(b)?)),
            None => (corner(text)?, None),
        };
        let one = b.is_none();
        let b = b.unwrap_or(a);
        if a.0.is_some() != b.0.is_some() || a.1.is_some() != b.1.is_some() || one && (a.0.is_none() || a.1.is_none()) {
            return None;
        }
        let (mut r0, mut r1) = (a.0.unwrap_or((0, false)), b.0.unwrap_or((ROWS - 1, false)));
        let (mut c0, mut c1) = (a.1.unwrap_or((0, false)), b.1.unwrap_or((COLS - 1, false)));
        if r0.0 > r1.0 {
            core::mem::swap(&mut r0, &mut r1);
        }
        if c0.0 > c1.0 {
            core::mem::swap(&mut c0, &mut c1);
        }
        let fixed = r0.1 as u8 | (c0.1 as u8) << 1 | (r1.1 as u8) << 2 | (c1.1 as u8) << 3;
        Some(Self { sheet: Self::HERE, from: At::new(r0.0, c0.0), to: At::new(r1.0, c1.0), fixed, one })
    }

    pub fn write(&self, out: &mut String) {
        let d = |bit: u8| if self.fixed & bit != 0 { "$" } else { "" };
        let col = |out: &mut String, c: u16, bit| {
            out.push_str(d(bit));
            out.push_str(&column(c));
        };
        let row = |out: &mut String, r: u32, bit| out.push_str(&format!("{}{}", d(bit), r + 1));
        let (rows, cols) = (self.from.col == 0 && self.to.col == COLS - 1, self.from.row == 0 && self.to.row == ROWS - 1);
        if cols && !self.one {
            col(out, self.from.col, 2);
            out.push(':');
            col(out, self.to.col, 8);
        } else if rows && !self.one {
            row(out, self.from.row, 1);
            out.push(':');
            row(out, self.to.row, 4);
        } else {
            col(out, self.from.col, 2);
            row(out, self.from.row, 1);
            if !self.one {
                out.push(':');
                col(out, self.to.col, 8);
                row(out, self.to.row, 4);
            }
        }
    }

    /// Com'è in una copia della formula spostata di tanto. `None` se cade fuori dal foglio.
    pub fn moved(&self, rows: i32, cols: i32) -> Option<Self> {
        let row = |r: u32, bit: u8| if self.fixed & bit != 0 || (self.from.row == 0 && self.to.row == ROWS - 1) { Some(r) } else { r.checked_add_signed(rows).filter(|r| *r < ROWS) };
        let col = |c: u16, bit: u8| {
            if self.fixed & bit != 0 || (self.from.col == 0 && self.to.col == COLS - 1) { Some(c) } else { (c as i32).checked_add(cols).filter(|c| (0..COLS as i32).contains(c)).map(|c| c as u16) }
        };
        Some(Self { from: At::new(row(self.from.row, 1)?, col(self.from.col, 2)?), to: At::new(row(self.to.row, 4)?, col(self.to.col, 8)?), ..*self })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_there_and_back() {
        assert_eq!((column(0), column(25), column(26), column(701), column(702), column(16383)), ("A".into(), "Z".into(), "AA".into(), "ZZ".into(), "AAA".into(), "XFD".into()));
        for t in ["A1", "$B$7", "C$3", "$A1:B$20", "XFD1048576", "A:C", "$2:5", "B2:B2"] {
            let r = Ref::parse(t).unwrap();
            let mut s = String::new();
            r.write(&mut s);
            assert_eq!(s, t);
        }
        for t in ["", "A", "7", "A0", "XFE1", "A1048577", "ABCD1", "A1B", "A1:2", "$", "$A$", "A-1"] {
            assert_eq!(Ref::parse(t), None, "{t}");
        }
        assert_eq!(Area::parse("C5:A2").unwrap().name(), "A2:C5");
    }

    #[test]
    fn references_follow_copies_and_cuts() {
        let moved = |t: &str, r, c| {
            Ref::parse(t).unwrap().moved(r, c).map(|r| {
                let mut s = String::new();
                r.write(&mut s);
                s
            })
        };
        assert_eq!(moved("A1", 2, 1).unwrap(), "B3");
        assert_eq!(moved("$A1:B$2", 2, 1).unwrap(), "$A3:C$2");
        assert_eq!(moved("A:A", 2, 1).unwrap(), "B:B");
        assert_eq!(moved("A1", -1, 0), None);
        let cut = |t: &str, rows, at, count| Shift { rows, at, count }.area(Area::parse(t).unwrap()).map(|a| a.name());
        assert_eq!(cut("A3:A9", true, 4, 2).unwrap(), "A3:A11");
        assert_eq!(cut("A3:A9", true, 0, 1).unwrap(), "A4:A10");
        assert_eq!(cut("A3:A9", true, 1, -3).unwrap(), "A2:A6");
        assert_eq!(cut("A3:A9", true, 7, -9).unwrap(), "A3:A7");
        assert_eq!(cut("A3:A9", true, 1, -20), None);
        assert_eq!(cut("B1:D1", false, 2, -1).unwrap(), "B1:C1");
        assert_eq!(cut("A3", true, 2, -1), None);
    }
}
