//! Testi.

use super::{Eval, Got};
use crate::{
    format,
    func::Func,
    place::{At, column},
    value::{Fault, Value},
};
use alloc::{format, rc::Rc, string::String, vec::Vec};

/// Il modello `*`, `?` e `~` davanti a un testo, senza badare alle maiuscole.
pub struct Wild(Vec<(char, bool)>);

impl Wild {
    pub fn new(text: &str) -> Self {
        let mut out = Vec::new();
        let mut it = text.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '~' if it.peek().is_some_and(|n| matches!(n, '*' | '?' | '~')) => out.push((it.next().unwrap_or(c), false)),
                '*' | '?' => out.push((c, true)),
                c => out.extend(c.to_lowercase().map(|c| (c, false))),
            }
        }
        Self(out)
    }

    /// Non ha jolly: basta un confronto.
    pub fn plain(&self) -> bool {
        self.0.iter().all(|c| !c.1)
    }

    /// Il testo intero gli somiglia.
    pub fn fits(&self, text: &str) -> bool {
        let t: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
        self.run(&t).is_some_and(|n| n == t.len()) || self.ends(&t)
    }

    fn ends(&self, t: &[char]) -> bool {
        // Con l'asterisco si torna indietro all'ultimo: basta per tutti i casi.
        let (p, mut i, mut j, mut back) = (&self.0, 0, 0, None);
        while i < t.len() {
            match p.get(j) {
                Some(('*', true)) => {
                    back = Some((i, j));
                    j += 1;
                }
                Some((c, w)) if *w || *c == t[i] => {
                    i += 1;
                    j += 1;
                }
                _ => match back {
                    Some((bi, bj)) => {
                        back = Some((bi + 1, bj));
                        (i, j) = (bi + 1, bj + 1);
                    }
                    None => return false,
                },
            }
        }
        p[j..].iter().all(|c| *c == ('*', true))
    }

    /// Quanto di un testo prende, dal suo inizio, il meno possibile.
    fn run(&self, t: &[char]) -> Option<usize> {
        fn go(p: &[(char, bool)], t: &[char], deep: usize) -> Option<usize> {
            match p.first() {
                None => Some(0),
                Some(('*', true)) if deep > 8 => None,
                Some(('*', true)) => (0..=t.len()).find_map(|n| go(&p[1..], &t[n..], deep + 1).map(|m| n + m)),
                Some(_) => {
                    let n = p.iter().take_while(|c| **c != ('*', true)).count();
                    (t.len() >= n && p[..n].iter().zip(t).all(|(p, c)| p.1 || p.0 == *c)).then(|| go(&p[n..], &t[n..], deep).map(|m| n + m)).flatten()
                }
            }
        }
        go(&self.0, t, 0)
    }

    /// Il primo posto da cui comincia.
    pub fn find(&self, t: &[char], from: usize) -> Option<usize> {
        (from..=t.len()).find(|i| self.run(&t[*i..]).is_some())
    }
}

impl Eval<'_> {
    /// Un argomento che conta lettere.
    fn count(&self, v: &[Value], i: usize, def: f64) -> Result<usize, Fault> {
        let n = self.arg(v, i, def)?;
        if n < 0.0 { Err(Fault::Value) } else { Ok(n.min(1e9) as usize) }
    }

    #[inline(never)]
    pub(super) fn words(&self, f: Func, v: &[Value]) -> Result<Value, Fault> {
        use Func::*;
        if matches!(f, Char | Address | Fixed | T) {
            return self.made(f, v);
        }
        let s: Rc<str> = v.first().map_or(Ok("".into()), |v| self.text(v))?;
        let some = |from: usize, n: usize| -> Value { s.chars().skip(from).take(n).collect::<String>().into() };
        Ok(match f {
            Left => some(0, self.count(v, 1, 1.0)?),
            Right => {
                let n = self.count(v, 1, 1.0)?;
                some(s.chars().count().saturating_sub(n), n)
            }
            Mid => {
                let from = self.count(v, 1, 1.0)?.checked_sub(1).ok_or(Fault::Value)?;
                some(from, self.count(v, 2, 0.0)?)
            }
            Len => (s.encode_utf16().count() as f64).into(),
            Upper => s.to_uppercase().into(),
            Lower => s.to_lowercase().into(),
            Proper => {
                let (mut out, mut inside) = (String::new(), false);
                for c in s.chars() {
                    if inside { out.extend(c.to_lowercase()) } else { out.extend(c.to_uppercase()) }
                    inside = c.is_alphabetic();
                }
                out.into()
            }
            Trim => s.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").into(),
            Clean => s.chars().filter(|c| *c >= ' ').collect::<String>().into(),
            Concatenate => {
                let mut out = String::new();
                for v in v {
                    out.push_str(&self.text(v)?);
                }
                out.into()
            }
            Find | Search => {
                let inside = self.text(&v[1])?;
                let from = self.count(v, 2, 1.0)?.checked_sub(1).ok_or(Fault::Value)?;
                let found = if f == Find {
                    let start = inside.char_indices().nth(from).map(|c| c.0).or((from == inside.chars().count()).then_some(inside.len())).ok_or(Fault::Value)?;
                    inside[start..].find(&*s).map(|i| inside[..start + i].chars().count())
                } else {
                    let t: Vec<char> = inside.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
                    Wild::new(&s).find(&t, from)
                };
                (found.ok_or(Fault::Value)? as f64 + 1.0).into()
            }
            Replace => {
                let from = self.count(v, 1, 1.0)?.checked_sub(1).ok_or(Fault::Value)?;
                let n = self.count(v, 2, 0.0)?;
                let mut out: String = s.chars().take(from).collect();
                out.push_str(&self.text(&v[3])?);
                out.extend(s.chars().skip(from.saturating_add(n)));
                out.into()
            }
            Substitute => {
                let (old, new) = (self.text(&v[1])?, self.text(&v[2])?);
                if old.is_empty() {
                    return Ok(Value::Text(s));
                }
                match v.get(3) {
                    None => s.replace(&*old, &new).into(),
                    Some(_) => {
                        let which = self.count(v, 3, 1.0)?.checked_sub(1).ok_or(Fault::Value)?;
                        match s.match_indices(&*old).nth(which) {
                            Some((i, _)) => format!("{}{new}{}", &s[..i], &s[i + old.len()..]).into(),
                            None => Value::Text(s),
                        }
                    }
                }
            }
            Rept => {
                let n = self.count(v, 1, 0.0)?;
                if n.saturating_mul(s.len()) > 32_767 {
                    return Err(Fault::Value);
                }
                s.repeat(n).into()
            }
            Text => {
                let code = self.text(&v[1])?;
                let value = match &v[0] {
                    Value::Text(_) => self.num(&v[0]).map_or_else(|_| v[0].clone(), Value::from),
                    Value::Empty => 0.0.into(),
                    v => v.clone(),
                };
                let out = format::show(&value, &local(&code, self.tongue()), self.tongue()).0;
                if out.starts_with("###") {
                    return Err(Fault::Value);
                }
                out.into()
            }
            ToNumber if matches!(v[0], Value::Bool(_)) => return Err(Fault::Value),
            ToNumber => return self.num(&v[0]).map(Value::from),
            Exact => (s == self.text(&v[1])?).into(),
            Code => {
                let c = s.chars().next().ok_or(Fault::Value)?;
                (WINDOWS.iter().position(|w| *w == c).map_or(c as u32, |i| i as u32 + 128) as f64).into()
            }
            // Il testo di un collegamento è ciò che si legge.
            _ => v.get(1).cloned().unwrap_or(Value::Text(s)),
        })
    }

    fn made(&self, f: Func, v: &[Value]) -> Result<Value, Fault> {
        Ok(match f {
            Func::T => match &v[0] {
                Value::Text(s) => Value::Text(s.clone()),
                _ => "".into(),
            },
            Func::Char => {
                let n = self.num(&v[0])?;
                if !(1.0..256.0).contains(&n) {
                    return Err(Fault::Value);
                }
                let n = n as usize;
                let c = if (128..160).contains(&n) { WINDOWS[n - 128] } else { n as u8 as char };
                String::from(c).into()
            }
            Func::Fixed => {
                let (n, places, bare) = (self.num(&v[0])?, self.arg(v, 1, 2.0)?, v.get(2).map_or(Ok(false), |v| self.truth(v))?);
                let n = super::math::round(n, places);
                let mut code = String::from(if bare { "0" } else { "#,##0" });
                if places >= 1.0 {
                    code.push('.');
                    (0..places.min(30.0) as usize).for_each(|_| code.push('0'));
                }
                format::show(&n.into(), &code, self.tongue()).0.into()
            }
            _ => {
                let (row, col, kind) = (self.num(&v[0])?, self.num(&v[1])?, self.arg(v, 2, 1.0)? as i32);
                if !(1.0..1_048_577.0).contains(&row) || !(1.0..16_385.0).contains(&col) || !(1..=4).contains(&kind) {
                    return Err(Fault::Value);
                }
                let at = At::new(row as u32 - 1, col as u16 - 1);
                let mut out = String::new();
                if let Some(s) = v.get(4) {
                    crate::formula::sheet_name(&self.text(s)?, &mut out);
                }
                out.push_str(&format!("{}{}{}{}", if kind == 1 || kind == 3 { "$" } else { "" }, column(at.col), if kind < 3 { "$" } else { "" }, at.row + 1));
                out.into()
            }
        })
    }

    pub(super) fn joined(&self, f: Func, a: &[Got]) -> Result<Value, Fault> {
        let (between, skip, a) = if f == Func::TextJoin { (self.text(&self.value(a[0].clone()))?, self.truth(&self.value(a[1].clone()))?, &a[2..]) } else { ("".into(), true, a) };
        let (mut out, mut first) = (String::new(), true);
        for g in a {
            let mut add = |v: &Value| {
                let s = self.text(v)?;
                if s.is_empty() && skip {
                    return Ok(());
                }
                if !first {
                    out.push_str(&between);
                }
                first = false;
                out.push_str(&s);
                if out.len() > 32_767 { Err(Fault::Value) } else { Ok(()) }
            };
            // Qui contano anche le celle vuote, se non si saltano.
            match g {
                Got::Area(..) if !skip => self.grid(g).cells.iter().try_for_each(&mut add)?,
                g => self.every(g, &mut add)?,
            }
        }
        Ok(out.into())
    }
}

/// Un formato scritto da chi usa la lingua `t`, come sta nei file: `#.##0,00` e `gg/mm/aaaa`.
pub fn local(code: &str, t: crate::Tongue) -> String {
    if t != crate::Tongue::It {
        return code.into();
    }
    let (mut quoted, mut out) = (false, String::new());
    let general = code.eq_ignore_ascii_case("standard");
    if general {
        return "General".into();
    }
    for c in code.chars() {
        if c == '"' {
            quoted = !quoted;
        }
        out.push(match c {
            _ if quoted => c,
            '.' => ',',
            ',' => '.',
            'g' | 'G' => 'd',
            'a' | 'A' if !code.contains("AM/PM") => 'y',
            c => c,
        });
    }
    out
}

/// I caratteri di Windows da 128 a 159.
const WINDOWS: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];
