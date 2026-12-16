//! Ciò che si sta scrivendo in una cella: il testo, il cursore, e cosa c'è intorno al cursore.

use alloc::{string::String, vec::Vec};
use core::ops::Range;
use rusty_calc::{Area, At, Tongue, func::Func};

/// Il testo di una cella mentre lo si scrive.
#[derive(Clone, Debug)]
pub struct Typed {
    pub text: String,
    pub at: usize,
    /// L'ultima cella messa col dito: toccandone un'altra, la sostituisce.
    pub pointed: Option<Range<usize>>,
    /// Da dove viene: foglio e cella.
    pub home: (u16, At),
}

/// Un riferimento scritto in una formula.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub chars: Range<usize>,
    /// Il nome del foglio, se c'è.
    pub sheet: Option<String>,
    pub area: Area,
}

/// Da un separatore all'altro: di che pezzo si tratta.
fn wordy(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '!' | ':')
}

impl Typed {
    pub fn new(text: String, home: (u16, At)) -> Self {
        Self { at: text.len(), text, pointed: None, home }
    }

    pub fn formula(&self) -> bool {
        self.text.starts_with(['=', '+', '-']) && !self.text[1..].is_empty() || self.text == "="
    }

    pub fn put(&mut self, s: &str) {
        self.text.insert_str(self.at, s);
        self.at += s.len();
        self.pointed = None;
    }

    pub fn back(&mut self) {
        if let Some(c) = self.text[..self.at].chars().next_back() {
            self.at -= c.len_utf8();
            self.text.remove(self.at);
        }
        self.pointed = None;
    }

    /// Il cursore è dentro a un testo tra virgolette.
    fn quoted(&self) -> bool {
        self.text[..self.at].matches('"').count() % 2 == 1
    }

    /// Toccando una cella se ne scrive il nome, invece di andarci.
    pub fn points(&self, t: Tongue) -> bool {
        if !self.formula() || self.quoted() {
            return false;
        }
        let before = self.text[..self.at].trim_end().chars().next_back();
        self.pointed.is_some() || before.is_some_and(|c| "=+-*/^&(<>:;{".contains(c) || c == ',' && t == Tongue::En)
    }

    /// Mette il nome di un riquadro, al posto di quello messo prima.
    pub fn point(&mut self, sheet: Option<&str>, a: Area) {
        let mut name = String::new();
        if let Some(s) = sheet {
            rusty_calc::formula::sheet_name(s, &mut name);
        }
        name.push_str(&a.name());
        let place = self.pointed.take().unwrap_or(self.at..self.at);
        self.text.replace_range(place.clone(), &name);
        self.at = place.start + name.len();
        self.pointed = Some(place.start..self.at);
    }

    /// La parola che si sta scrivendo, se può essere l'inizio di una funzione.
    pub fn word(&self) -> Option<Range<usize>> {
        if !self.formula() || self.quoted() || self.pointed.is_some() {
            return None;
        }
        let start = self.text[..self.at].char_indices().rev().take_while(|c| c.1.is_alphanumeric() || matches!(c.1, '.' | '_')).last()?.0;
        let w = &self.text[start..self.at];
        (start > 0 && w.starts_with(char::is_alphabetic)).then_some(start..self.at)
    }

    /// Le funzioni che cominciano con ciò che si è scritto.
    pub fn guesses(&self, t: Tongue, most: usize) -> Vec<Func> {
        let Some(w) = self.word().map(|w| self.text[w].to_uppercase()) else { return Vec::new() };
        let mut all: Vec<Func> = Func::ALL.iter().copied().filter(|f| f.name(t).starts_with(&w)).collect();
        // Prima quella scritta per intero, poi le altre come stanno nell'elenco: le più usate davanti.
        all.sort_by_key(|f| f.name(t) != w);
        all.truncate(most);
        all
    }

    /// Scrive una funzione al posto della parola cominciata, con la sua parentesi.
    pub fn take(&mut self, f: Func, t: Tongue) {
        let w = self.word().unwrap_or(self.at..self.at);
        self.text.replace_range(w.clone(), "");
        self.at = w.start;
        if self.text.is_empty() {
            self.put("=");
        }
        self.put(f.name(t));
        if !self.text[self.at..].starts_with('(') {
            self.put("(");
            // Chi non vuole niente è già finito.
            if f.takes(0) && f.wants(t).is_empty() {
                self.put(")");
            }
        }
    }

    /// La funzione in cui si sta scrivendo, e quale dei suoi argomenti.
    pub fn inside(&self, t: Tongue) -> Option<(Func, usize)> {
        if !self.formula() {
            return None;
        }
        let comma = if t == Tongue::En { ',' } else { ';' };
        let mut open: Vec<(Option<Func>, usize)> = Vec::new();
        let (mut word, mut quoted) = (0..0, false);
        for (i, c) in self.text[..self.at].char_indices() {
            match c {
                '"' => quoted = !quoted,
                _ if quoted => {}
                '(' => open.push((Func::find(&self.text[word.clone()], t), 0)),
                ')' => _ = open.pop(),
                c if c == comma => {
                    if let Some(o) = open.last_mut() {
                        o.1 += 1;
                    }
                }
                _ => {}
            }
            if c.is_alphanumeric() || matches!(c, '.' | '_') {
                word = if word.end == i { word.start..i + c.len_utf8() } else { i..i + c.len_utf8() };
            }
        }
        open.into_iter().rev().find_map(|(f, n)| f.map(|f| (f, n)))
    }

    /// Le parentesi rimaste aperte si chiudono da sole, come fa chiunque abbia fretta.
    pub fn closed(&self) -> String {
        let (mut open, mut quoted) = (0i32, false);
        for c in self.text.chars() {
            match c {
                '"' => quoted = !quoted,
                '(' if !quoted => open += 1,
                ')' if !quoted => open -= 1,
                _ => {}
            }
        }
        let mut out = self.text.clone();
        if self.formula() && !quoted {
            (0..open).for_each(|_| out.push(')'));
        }
        out
    }

    /// I riferimenti scritti finora, per colorarli.
    pub fn named(&self) -> Vec<Named> {
        let mut out = Vec::new();
        if !self.formula() {
            return out;
        }
        let s = &self.text;
        let mut at = 1;
        while let Some(c) = s[at..].chars().next() {
            let from = at;
            let mut sheet = None;
            match c {
                '"' => {
                    at = s[at + 1..].find('"').map_or(s.len(), |i| at + i + 2);
                    continue;
                }
                '\'' => {
                    // 'Conti d''anno'!B2
                    let mut end = at + 1;
                    while let Some(i) = s[end..].find('\'') {
                        end += i + 1;
                        if !s[end..].starts_with('\'') {
                            break;
                        }
                        end += 1;
                    }
                    if end <= at + 2 || !s[end..].starts_with('!') {
                        at += 1;
                        continue;
                    }
                    sheet = Some(s[at + 1..end - 1].replace("''", "'"));
                    at = end + 1;
                }
                c if !wordy(c) => {
                    at += c.len_utf8();
                    continue;
                }
                _ => {}
            }
            let end = s[at..].find(|c| !wordy(c)).map_or(s.len(), |i| at + i);
            let word = &s[at..end];
            let (own, name) = word.rsplit_once('!').map_or((None, word), |(a, b)| (Some(a), b));
            let call = s[end..].starts_with('(');
            at = end.max(from + 1);
            if let Some(area) = Area::parse(&name.replace('$', "")).filter(|_| !call && name.starts_with(|c: char| c == '$' || c.is_ascii_alphanumeric())) {
                out.push(Named { chars: from..end, sheet: sheet.or(own.map(String::from)), area });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> Typed {
        Typed::new(s.into(), (0, At::default()))
    }

    #[test]
    fn a_finger_writes_the_cells() {
        let mut t = typed("=SOMMA(");
        let area = |s: &str| Area::parse(s).unwrap();
        assert!(t.points(Tongue::It));
        t.point(None, area("B2"));
        t.point(None, area("B3:B9"));
        assert_eq!((t.text.as_str(), t.at), ("=SOMMA(B3:B9", 12));
        t.put(";");
        assert!(t.points(Tongue::It) && !typed("=A1,").points(Tongue::It) && typed("=A1,").points(Tongue::En));
        t.point(Some("Conti d'anno"), area("A1"));
        assert_eq!(t.text, "=SOMMA(B3:B9;'Conti d''anno'!A1");
        t.put(")");
        assert!(!t.points(Tongue::It) && !typed("ciao (").points(Tongue::It) && !typed("=\"(").points(Tongue::It));
        let named = t.named();
        assert_eq!((named[0].area, named[1].area, named[1].sheet.as_deref(), named.len()), (area("B3:B9"), area("A1"), Some("Conti d'anno"), 2));
        assert_eq!(&t.text[named[1].chars.clone()], "'Conti d''anno'!A1");
        assert_eq!(typed("=LOG10(A$1)+\"B2\"+'+Foglio2!C3").named().len(), 2);
    }

    #[test]
    fn functions_come_by_themselves() {
        let mut t = typed("=som");
        let all: Vec<&str> = t.guesses(Tongue::It, 3).iter().map(|f| f.name(Tongue::It)).collect();
        assert_eq!(all[..2], ["SOMMA", "SOMMA.SE"]);
        t.take(Func::find("SOMMA", Tongue::It).unwrap(), Tongue::It);
        assert_eq!((t.text.as_str(), t.at), ("=SOMMA(", 7));
        t.put("A1;SE(B1;2");
        let (f, n) = t.inside(Tongue::It).unwrap();
        assert_eq!((f.name(Tongue::It), n, t.closed().as_str()), ("SE", 1, "=SOMMA(A1;SE(B1;2))"));
        t.put(")");
        assert_eq!(t.inside(Tongue::It).map(|f| f.1), Some(1));
        let mut t = typed("");
        t.take(Func::find("OGGI", Tongue::It).unwrap(), Tongue::It);
        assert_eq!(t.text, "=OGGI()");
        assert!(typed("som").guesses(Tongue::It, 3).is_empty());
    }

    #[test]
    fn strange_texts_do_no_harm() {
        let mut seed = 5u32;
        let mut dice = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n
        };
        for _ in 0..20_000 {
            let s: String = (0..dice(14)).map(|_| ['=', '\'', '"', 'A', '1', '!', ':', '$', '(', ')', ';', 'è', '€', ' '][dice(14)]).collect();
            let mut t = typed(&s);
            t.at = (0..=s.len()).filter(|i| s.is_char_boundary(*i)).nth(dice(s.chars().count() + 1)).unwrap();
            _ = (t.named(), t.inside(Tongue::It), t.closed(), t.guesses(Tongue::It, 4), t.points(Tongue::En));
            t.back();
        }
    }
}
