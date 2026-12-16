//! Ciò che una cella può valere, e come lo si scrive e lo si legge nelle due lingue.

use crate::date::{length, moment, serial};
use alloc::{format, rc::Rc, string::String, vec::Vec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    Null,
    Div,
    Value,
    Ref,
    Name,
    Num,
    Missing,
    /// Una formula che ha bisogno del proprio risultato.
    Cycle,
}

impl Fault {
    pub const ALL: [Self; 8] = [Self::Null, Self::Div, Self::Value, Self::Ref, Self::Name, Self::Num, Self::Missing, Self::Cycle];

    pub fn name(self, t: Tongue) -> &'static str {
        match (self, t) {
            (Self::Null, Tongue::It) => "#NULLO!",
            (Self::Null, _) => "#NULL!",
            (Self::Div, _) => "#DIV/0!",
            (Self::Value, Tongue::It) => "#VALORE!",
            (Self::Value, _) => "#VALUE!",
            (Self::Ref, Tongue::It) => "#RIF!",
            (Self::Ref, _) => "#REF!",
            (Self::Name, Tongue::It) => "#NOME?",
            (Self::Name, _) => "#NAME?",
            (Self::Num, _) => "#NUM!",
            (Self::Missing, Tongue::It) => "#N/D",
            (Self::Missing, _) => "#N/A",
            // Nei file non esiste: lì è un riferimento sbagliato.
            (Self::Cycle, Tongue::File) => "#REF!",
            (Self::Cycle, Tongue::It) => "#CICLO!",
            (Self::Cycle, _) => "#CYCLE!",
        }
    }

    pub fn parse(text: &str, t: Tongue) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name(t).eq_ignore_ascii_case(text) || f.name(Tongue::File).eq_ignore_ascii_case(text))
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Value {
    #[default]
    Empty,
    Number(f64),
    Text(Rc<str>),
    Bool(bool),
    Error(Fault),
}

impl From<f64> for Value {
    /// Infinito e «non è un numero» non esistono in un foglio.
    fn from(n: f64) -> Self {
        if n.is_finite() { Self::Number(n) } else { Self::Error(Fault::Num) }
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Self::Text(s.into())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Self::Text(s.into())
    }
}
impl From<Fault> for Value {
    fn from(f: Fault) -> Self {
        Self::Error(f)
    }
}

/// Come si scrivono numeri e formule.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tongue {
    /// Nei file: inglese, col punto.
    File,
    It,
    En,
}

impl Tongue {
    pub fn point(self) -> char {
        if self == Self::It { ',' } else { '.' }
    }
    pub fn thousands(self) -> char {
        if self == Self::It { '.' } else { ',' }
    }
    /// Fra un argomento e l'altro di una funzione.
    pub fn list(self) -> char {
        if self == Self::It { ';' } else { ',' }
    }
    pub fn truth(self, b: bool) -> &'static str {
        match (self, b) {
            (Self::It, true) => "VERO",
            (Self::It, false) => "FALSO",
            (_, true) => "TRUE",
            (_, false) => "FALSE",
        }
    }
}

/// Le cifre significative di un numero, al più 15, e la potenza della prima: 1250 è `([1, 2, 5], 3)`.
fn digits(v: f64) -> (Vec<u8>, i32) {
    let s = format!("{:.14e}", libm::fabs(v));
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let mut d: Vec<u8> = m.bytes().filter(u8::is_ascii_digit).map(|c| c - b'0').collect();
    while d.len() > 1 && d.last() == Some(&0) {
        d.pop();
    }
    (d, e.parse().unwrap_or(0))
}

/// `|v|` con `places` cifre dopo il punto, arrotondando come si fa a mano: 2,675 diventa 2,68.
pub fn fixed(v: f64, places: i32) -> String {
    let (mut d, mut e) = digits(v);
    // Quante cifre si tengono.
    let keep = e + 1 + places;
    if keep < 0 {
        (d, e) = (Vec::from([0]), 0);
    } else if (keep as usize) < d.len() {
        let up = d[keep as usize] >= 5;
        d.truncate(keep as usize);
        if up {
            let mut i = d.len();
            loop {
                if i == 0 {
                    d.insert(0, 1);
                    e += 1;
                    break;
                }
                i -= 1;
                if d[i] < 9 {
                    d[i] += 1;
                    break;
                }
                d[i] = 0;
            }
        }
        if d.is_empty() {
            (d, e) = (Vec::from([0]), 0);
        }
    }
    let digit = |power: i32| usize::try_from(e - power).ok().and_then(|i| d.get(i)).map_or('0', |c| (b'0' + c) as char);
    let mut out: String = (0..=e.max(0)).rev().map(digit).collect();
    if places > 0 {
        out.push('.');
        out.extend((1..=places).map(|p| digit(-p)));
    }
    out
}

/// Toglie gli zeri in fondo alla parte dopo il punto.
fn trim(s: &mut String) {
    if s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
}

/// Un numero come viene, con al più `most` cifre.
pub fn plain(v: f64, t: Tongue, most: usize) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let (_, e) = digits(v);
    let out = if (-5..most as i32).contains(&e) {
        let mut s = fixed(v, (most as i32 - 1 - e).clamp(0, 20));
        trim(&mut s);
        s
    } else {
        power(v, if most >= 15 { 14 } else { 5 })
    };
    let out = if t == Tongue::It { out.replace('.', ",") } else { out };
    format!("{sign}{out}")
}

/// `|v|` con la potenza di dieci: `1.5E-09`.
fn power(v: f64, places: usize) -> String {
    // L'esponente può cambiare arrotondando: 9,99 diventa 10.
    let s = format!("{:.*e}", places, libm::fabs(v));
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let mut m = String::from(m);
    trim(&mut m);
    let e: i32 = e.parse().unwrap_or(0);
    format!("{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
}

/// Un numero dentro un testo: per intero finché sta in venti caratteri.
pub fn wide(v: f64, t: Tongue) -> String {
    let (_, e) = digits(v);
    let mut s = if (-19..20).contains(&e) { fixed(v, (14 - e).max(0)) } else { power(v, 14) };
    trim(&mut s);
    if s.len() > 20 && !s.contains('E') {
        s = power(v, 14);
    }
    let s = if t == Tongue::It { s.replace('.', ",") } else { s };
    if v < 0.0 { format!("-{s}") } else { s }
}

/// Un numero scritto da una persona, con la virgola o col punto secondo la lingua. I punti delle migliaia solo se a posto.
pub fn number(text: &str, t: Tongue) -> Option<f64> {
    let text = text.trim();
    let (sign, body) = match text.as_bytes().first()? {
        b'-' => (-1.0, &text[1..]),
        b'+' => (1.0, &text[1..]),
        _ => (1.0, text),
    };
    if !body.starts_with(|c: char| c.is_ascii_digit() || c == t.point()) {
        return None;
    }
    let (whole, rest) = match body.find([t.point(), 'e', 'E']) {
        Some(i) => body.split_at(i),
        None => (body, ""),
    };
    let many = whole.contains(t.thousands());
    if many && t == Tongue::File {
        return None;
    }
    let mut clean = String::new();
    for (i, g) in whole.split(t.thousands()).enumerate() {
        if !g.bytes().all(|c| c.is_ascii_digit()) || many && (if i == 0 { !(1..=3).contains(&g.len()) } else { g.len() != 3 }) {
            return None;
        }
        clean.push_str(g);
    }
    for (i, c) in rest.char_indices() {
        match c {
            c if i == 0 && c == t.point() => clean.push('.'),
            '0'..='9' => clean.push(c),
            'e' | 'E' if !clean.contains('e') => clean.push('e'),
            '+' | '-' if clean.ends_with('e') => clean.push(c),
            _ => return None,
        }
    }
    clean.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n * sign)
}

/// Ciò che si è scritto in una cella, e il formato che ci si aspetta di rivedere.
#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub value: Value,
    pub code: Option<&'static str>,
}

/// Le date corte di ogni lingua.
pub fn short_date(t: Tongue) -> &'static str {
    if t == Tongue::En { "m/d/yyyy" } else { "dd/mm/yyyy" }
}

fn date(text: &str, t: Tongue, today: f64) -> Option<(f64, &'static str)> {
    let sep = text.chars().find(|c| !c.is_ascii_digit()).filter(|c| matches!(c, '/' | '-'))?;
    let p: Vec<&str> = text.split(sep).collect();
    if p.len() > 3 || p.iter().any(|x| x.is_empty() || x.len() > 4 || !x.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let n = |i: usize| p.get(i).and_then(|x| x.parse::<i64>().ok());
    let (y, m, d) = if p[0].len() == 4 {
        (n(0)?, n(1)?, n(2)?)
    } else {
        let y = match p.get(2) {
            None => moment(today)?.year,
            Some(y) if y.len() <= 2 => n(2)? + if n(2)? < 30 { 2000 } else { 1900 },
            _ => n(2)?,
        };
        if t == Tongue::En { (y, n(0)?, n(1)?) } else { (y, n(1)?, n(0)?) }
    };
    // `12/26` non è un giorno, ma è un mese.
    if p.len() == 2 && m > 12 && (1..=12).contains(&d) && p[1].len() == 2 {
        return Some((serial(if m < 30 { 2000 } else { 1900 } + m, d, 1)?, "mmm-yy"));
    }
    // Un giorno che non c'è non è una data: è un testo.
    let good = (1..=12).contains(&m) && (1900..=9999).contains(&y) && (1..=length(y, m as u32) as i64).contains(&d);
    let code = if p.len() == 2 { if t == Tongue::En { "m/d" } else { "dd/mm" } } else { short_date(t) };
    Some((serial(y, m, d).filter(|_| good)?, code))
}

/// `3 marzo 2024`, `mar-24`, `16-dic`.
fn named_date(text: &str, t: Tongue, today: f64) -> Option<(f64, &'static str)> {
    let p: Vec<&str> = text.split([' ', '-', '/']).filter(|s| !s.is_empty()).collect();
    let word = p.iter().position(|w| w.starts_with(char::is_alphabetic))?;
    let names = &crate::format::MONTHS[usize::from(t == Tongue::En)];
    let w = p[word].to_lowercase();
    let month = names.iter().position(|n| n.eq_ignore_ascii_case(&w) || w.len() == 3 && n.to_lowercase().starts_with(&w))? as i64 + 1;
    let n = |i: usize| p.get(i).filter(|s| s.len() <= 4).and_then(|s| s.parse::<i64>().ok());
    let year = |y: i64| if y < 30 { 2000 + y } else if y < 100 { 1900 + y } else { y };
    let this = moment(today)?.year;
    let (y, d, code) = match (p.len(), word) {
        (3, 1) => (year(n(2)?), n(0)?, "d mmmm yyyy"),
        (3, 0) => (year(n(2)?), n(1)?, "mmmm d, yyyy"),
        (2, 1) => (this, n(0)?, "d-mmm"),
        (2, 0) if n(1)? > 31 => (year(n(1)?), 1, "mmm-yy"),
        (2, 0) if t == Tongue::En => (this, n(1)?, "d-mmm"),
        (2, 0) => (year(n(1)?), 1, "mmm-yy"),
        _ => return None,
    };
    let good = (1900..=9999).contains(&y) && (1..=length(y, month as u32) as i64).contains(&d);
    Some((serial(y, month, d).filter(|_| good)?, code))
}

fn time(text: &str) -> Option<(f64, &'static str)> {
    let p: Vec<&str> = text.split(':').collect();
    if !(2..=3).contains(&p.len()) || p.iter().enumerate().any(|(i, x)| x.is_empty() || x.len() > if i == 0 { 4 } else { 2 } || !x.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let n = |i: usize| p.get(i).map_or(Some(0.0), |x| x.parse::<f64>().ok());
    let (h, m, s) = (n(0)?, n(1)?, n(2)?);
    if m > 59.0 || s > 59.0 {
        return None;
    }
    let code = if h >= 24.0 {
        "[h]:mm:ss"
    } else if p.len() == 3 {
        "h:mm:ss"
    } else {
        "h:mm"
    };
    Some((h / 24.0 + m / 1440.0 + s / 86_400.0, code))
}

/// Una data, un'ora, o tutte e due.
pub fn instant(text: &str, t: Tongue, today: f64) -> Option<(f64, &'static str)> {
    if text.contains(char::is_alphabetic) {
        return named_date(text, t, today);
    }
    if let Some((a, b)) = text.split_once(' ') {
        let (d, _) = date(a, t, today)?;
        let (h, _) = time(b.trim())?;
        return Some((d + h, if t == Tongue::En { "m/d/yyyy h:mm" } else { "dd/mm/yyyy hh:mm" }));
    }
    date(text, t, today).or_else(|| time(text))
}

/// Capisce ciò che si è scritto in una cella (non le formule). `today` serve alle date senza anno.
pub fn read(text: &str, t: Tongue, today: f64) -> Entry {
    let it = |value: Value, code| Entry { value, code };
    // Un apice davanti: è testo e basta.
    if let Some(rest) = text.strip_prefix('\'') {
        return it(rest.into(), None);
    }
    let s = text.trim();
    if s.is_empty() {
        return it(if text.is_empty() { Value::Empty } else { text.into() }, None);
    }
    if let Some(n) = number(s, t) {
        let cents = s.contains(t.point());
        return it(n.into(), s.contains(t.thousands()).then_some(if cents { "#,##0.00" } else { "#,##0" }));
    }
    // Fra parentesi è negativo, come nei bilanci.
    if let Some(n) = s.strip_prefix('(').and_then(|s| s.strip_suffix(')')).filter(|s| s.starts_with(|c: char| c.is_ascii_digit())).and_then(|s| number(s, t)) {
        return it((-n).into(), None);
    }
    if let Some(n) = s.strip_suffix('%').and_then(|s| number(s, t)) {
        return it((n / 100.0).into(), Some(if s.contains(t.point()) { "0.00%" } else { "0%" }));
    }
    for (sign, code) in [('€', "#,##0.00 [$€-410]"), ('$', "[$$-409]#,##0.00"), ('£', "[$£-809]#,##0.00")] {
        let bare = s.strip_prefix(sign).or_else(|| s.strip_suffix(sign));
        if let Some(n) = bare.and_then(|s| number(s, t)) {
            return it(n.into(), Some(code));
        }
    }
    if let Some(b) = [true, false].into_iter().find(|b| t.truth(*b).eq_ignore_ascii_case(s)) {
        return it(b.into(), None);
    }
    if let Some((n, code)) = instant(s, t, today) {
        return it(n.into(), Some(code));
    }
    if let Some(f) = s.strip_prefix('#').and_then(|_| Fault::parse(s, t)) {
        return it(f.into(), None);
    }
    it(text.into(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_like_numbers() {
        for (v, places, want) in [(2.675, 2, "2.68"), (0.5, 0, "1"), (9.996, 2, "10.00"), (1234.5, -2, "1200"), (0.04, 1, "0.0"), (0.05, 1, "0.1"), (1e15, 1, "1000000000000000.0"), (0.0, 3, "0.000"), (96.0, -2, "100")] {
            assert_eq!(fixed(v, places), want);
        }
        for (v, want) in [(0.1 + 0.2, "0,3"), (-12.5, "-12,5"), (1e9, "1000000000"), (1.0 / 3.0, "0,3333333333"), (1e12, "1E+12"), (1.5e-9, "1,5E-09"), (9.9999999e14, "1E+15")] {
            assert_eq!(plain(v, Tongue::It, 10), want);
        }
        assert_eq!((plain(123456789012345.0, Tongue::File, 15), plain(1e-7, Tongue::File, 15)), ("123456789012345".into(), "1E-07".into()));
    }

    #[test]
    fn what_people_type_is_understood() {
        let r = |s: &str| read(s, Tongue::It, 46_372.0);
        let n = |v: f64, c: Option<&'static str>| Entry { value: v.into(), code: c };
        assert_eq!(r("12,5"), n(12.5, None));
        assert_eq!(r(" -1.234,50 "), n(-1234.5, Some("#,##0.00")));
        assert_eq!(r("15%"), n(0.15, Some("0%")));
        assert_eq!(r("€ 12"), n(12.0, Some("#,##0.00 [$€-410]")));
        assert_eq!(r("16/12/2026"), n(46_372.0, Some("dd/mm/yyyy")));
        assert_eq!(r("16/12"), n(46_372.0, Some("dd/mm")));
        assert_eq!(r("1/2/26 12:00"), n(46_054.5, Some("dd/mm/yyyy hh:mm")));
        assert_eq!(r("6:30").value, (6.5 / 24.0).into());
        assert_eq!(r("vero").value, true.into());
        assert_eq!(r("#N/D").value, Fault::Missing.into());
        for text in ["1.23,4", "12.5", "31/2/2026", "12a", "1/2/3/4", "tel 12", "-", "1.2345", "25:61", "3-"] {
            assert_eq!(r(text).value, text.into(), "{text} resta un testo");
        }
        assert_eq!(r("'007").value, "007".into());
        assert_eq!(read("12.5", Tongue::En, 0.0).value, 12.5.into());
        assert_eq!(read("12/16/2026", Tongue::En, 0.0).value, 46_372.0.into());
    }
}
