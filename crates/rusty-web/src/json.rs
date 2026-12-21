//! Un lettore JSON (RFC 8259) che non copia niente: un valore è un pezzo del testo, e si guarda dentro solo dove serve.
//! Per le risposte di YouTube (70-80 KB per pagina di ricerca) basta un passaggio per trovare le voci, più uno per voce.
//! [`quote`] scrive una stringa da mandare.

use alloc::{borrow::Cow, string::String};

/// Un valore JSON, com'è scritto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Json<'a>(pub &'a str);

fn space(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    i
}

/// Una stringa JSON con le virgolette, da mettere in una richiesta.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => out.push_str(&alloc::format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Dove finisce la stringa che comincia (con `"`) in `i`: subito dopo le virgolette di chiusura.
fn string_end(s: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    while i < s.len() {
        match s[i] {
            b'"' => return Some(i + 1),
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    None
}

/// Dove finisce il valore che comincia in `i`. Senza ricorsione: la profondità si conta.
fn value_end(s: &[u8], i: usize) -> Option<usize> {
    let mut i = space(s, i);
    match *s.get(i)? {
        b'"' => string_end(s, i),
        b'{' | b'[' => {
            let mut deep = 0usize;
            while i < s.len() {
                match s[i] {
                    b'"' => {
                        i = string_end(s, i)?;
                        continue;
                    }
                    b'{' | b'[' => deep += 1,
                    b'}' | b']' => {
                        deep -= 1;
                        if deep == 0 {
                            return Some(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            None
        }
        _ => {
            let n = s[i..].iter().position(|b| matches!(b, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r'));
            Some(n.map_or(s.len(), |n| i + n)).filter(|&e| e > i)
        }
    }
}

impl<'a> Json<'a> {
    /// Il primo valore del testo.
    pub fn parse(text: &'a str) -> Option<Self> {
        let s = text.as_bytes();
        let from = space(s, 0);
        Some(Json(&text[from..value_end(s, from)?]))
    }

    /// I campi di un oggetto: nome (ancora con le sigle `\`) e valore.
    pub fn members(self) -> impl Iterator<Item = (&'a str, Json<'a>)> {
        let (t, s) = (self.0, self.0.as_bytes());
        let mut i = if s.first() == Some(&b'{') { 1 } else { s.len() };
        core::iter::from_fn(move || {
            i = space(s, i);
            if s.get(i) == Some(&b',') {
                i = space(s, i + 1);
            }
            if s.get(i) != Some(&b'"') {
                return None;
            }
            let key_end = string_end(s, i)?;
            let key = &t[i + 1..key_end - 1];
            let colon = space(s, key_end);
            if s.get(colon) != Some(&b':') {
                return None;
            }
            let from = space(s, colon + 1);
            let to = value_end(s, from)?;
            i = to;
            Some((key, Json(&t[from..to])))
        })
    }

    /// Gli elementi di un elenco.
    pub fn items(self) -> impl Iterator<Item = Json<'a>> {
        let (t, s) = (self.0, self.0.as_bytes());
        let mut i = if s.first() == Some(&b'[') { 1 } else { s.len() };
        core::iter::from_fn(move || {
            i = space(s, i);
            if s.get(i) == Some(&b',') {
                i = space(s, i + 1);
            }
            if matches!(s.get(i), None | Some(b']')) {
                return None;
            }
            let to = value_end(s, i)?;
            let v = Json(&t[i..to]);
            i = to;
            Some(v)
        })
    }

    pub fn get(self, key: &str) -> Option<Json<'a>> {
        self.members().find(|m| m.0 == key).map(|m| m.1)
    }

    /// Un cammino di campi; un numero entra in un elenco.
    pub fn at(self, path: &[&str]) -> Option<Json<'a>> {
        path.iter().try_fold(self, |v, step| match step.parse::<usize>() {
            Ok(n) => v.items().nth(n),
            Err(_) => v.get(step),
        })
    }

    /// Una stringa, con le sigle sciolte (`\n`, `\"`, `\u00e8`, coppie surrogate).
    pub fn str(self) -> Option<Cow<'a, str>> {
        let inner = self.0.strip_prefix('"')?.strip_suffix('"')?;
        if !inner.contains('\\') {
            return Some(Cow::Borrowed(inner));
        }
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            let hex4 = |chars: &mut core::str::Chars| -> Option<u32> {
                (0..4).try_fold(0, |n, _| Some(n * 16 + chars.next()?.to_digit(16)?))
            };
            match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' | 'f' => {}
                'u' => {
                    let hi = hex4(&mut chars)?;
                    let code = if (0xD800..0xDC00).contains(&hi) {
                        let mut look = chars.clone();
                        match (look.next(), look.next(), hex4(&mut look)) {
                            (Some('\\'), Some('u'), Some(lo)) if (0xDC00..0xE000).contains(&lo) => {
                                chars = look;
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            }
                            _ => 0xFFFD,
                        }
                    } else {
                        hi
                    };
                    out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                }
                c => out.push(c),
            }
        }
        Some(Cow::Owned(out))
    }

    pub fn number(self) -> Option<f64> {
        self.0.parse().ok()
    }
}

/// Ogni valore che sta sotto uno dei nomi in `keys`, ovunque nel testo, in ordine. Un passaggio solo: un nome è una
/// stringa seguita da `:`; il valore trovato si salta per intero (le voci non stanno una dentro l'altra).
pub fn each<'a>(text: &'a str, keys: &[&str], mut f: impl FnMut(&str, Json<'a>)) {
    let s = text.as_bytes();
    let mut i = 0;
    while i < s.len() {
        if s[i] != b'"' {
            i += 1;
            continue;
        }
        let Some(end) = string_end(s, i) else { return };
        let key = &text[i + 1..end - 1];
        let colon = space(s, end);
        if s.get(colon) == Some(&b':')
            && let Some(k) = keys.iter().find(|k| **k == key)
        {
            let from = space(s, colon + 1);
            if let Some(to) = value_end(s, from) {
                f(k, Json(&text[from..to]));
                i = to;
                continue;
            }
        }
        i = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn leggere() {
        let j = Json::parse(r#" {"a": [1, {"b": "x\"y"}, true], "c\"d": null, "e": "\u00e8\ud83d\ude00\n", "f": -1.5e2} "#).unwrap();
        assert_eq!(j.at(&["a", "1", "b"]).unwrap().str().unwrap(), "x\"y");
        assert_eq!(j.at(&["a", "2"]), Some(Json("true")));
        assert_eq!(j.get("e").unwrap().str().unwrap(), "è😀\n");
        assert_eq!(j.get("f").unwrap().number(), Some(-150.0));
        assert_eq!(j.members().map(|m| m.0).collect::<Vec<_>>(), ["a", "c\\\"d", "e", "f"]);
        assert_eq!(j.get("a").unwrap().items().count(), 3);
        assert_eq!(j.get("zz"), None);
        assert_eq!(Json::parse("[]").unwrap().items().count(), 0);
        assert_eq!(Json::parse("{}").unwrap().members().count(), 0);
        assert_eq!(Json::parse(r#""\ud83d x""#).unwrap().str().unwrap(), "\u{FFFD} x");
    }

    #[test]
    fn trovare_ovunque() {
        let text = r#"{"x":{"v":{"id":"1","v":"no"}},"l":[{"v":{"id":"2"}},"v",{"w":"v"}],"v" : 3}"#;
        let mut seen = Vec::new();
        each(text, &["v"], |_, j| seen.push(j.0));
        assert_eq!(seen, [r#"{"id":"1","v":"no"}"#, r#"{"id":"2"}"#, "3"]);
    }

    #[test]
    fn scrivere() {
        let s = "è \"così\" \\ e\na capo";
        assert_eq!(quote(s), r#""è \"così\" \\ e\u000aa capo""#);
        assert_eq!(Json(&quote(s)).str().unwrap(), s);
    }

    #[test]
    fn rotti() {
        assert_eq!(Json::parse(r#"{"a": "#), None);
        assert_eq!(Json::parse(r#"{"a": [1, 2"#), None);
        let mut n = 0;
        each(r#"{"v": {"a": "#, &["v"], |_, _| n += 1);
        assert_eq!(n, 0);
    }
}
