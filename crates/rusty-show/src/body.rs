//! Il testo di una forma: paragrafi fatti di pezzi, ognuno col suo aspetto, tenuto com'è scritto nel file. Scrivendo si
//! cambia solo ciò che si tocca.
//!
//! I caratteri si contano dall'inizio. La fine di un paragrafo ne vale uno, un a capo [`BREAK`], e ciò che non è testo (il
//! numero della pagina, una formula) [`PIN`].

use crate::{
    node::{Node, nodes, place},
    patch::{attribute, child},
};
use alloc::{borrow::ToOwned, format, string::String, vec::Vec};
use core::ops::Range;
use rusty_zip::xml::{Reader, What, plain, push_text};

pub const BREAK: char = '\u{B}';
pub const PIN: char = '\u{FFFC}';

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Text,
    Break,
    /// Un pezzo che si copia com'è, e il testo che mostra.
    Pin(String, String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Run {
    pub kind: Kind,
    pub text: String,
    /// `<a:rPr .../>`, o niente.
    pub props: String,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Para {
    /// `<a:pPr .../>`, o niente.
    pub props: String,
    pub runs: Vec<Run>,
    /// `<a:endParaRPr .../>`, o niente: l'aspetto di ciò che si scriverebbe in fondo.
    pub end: String,
}

impl Para {
    pub fn len(&self) -> usize {
        self.runs.iter().map(|r| r.text.chars().count()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|r| r.text.is_empty())
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Body {
    /// Dall'inizio al primo paragrafo, e dopo l'ultimo.
    head: String,
    tail: String,
    pub paras: Vec<Para>,
}

/// Come cambiano le lettere.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change<'a> {
    Bold(bool),
    Italic(bool),
    Under(bool),
    /// In centesimi di punto.
    Size(u32),
    /// Un `<a:solidFill>`.
    Ink(&'a str),
}

/// Come cambiano i paragrafi.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape<'a> {
    /// `l`, `ctr`, `r` o `just`.
    Align(&'a str),
    Level(u8),
    /// Niente pallino, un pallino, o un numero.
    Plain,
    Dot,
    Number,
}

const RUN_FILLS: &[&str] = &["noFill", "solidFill", "gradFill", "blipFill", "pattFill", "grpFill"];
const BULLETS: &[&str] = &["buNone", "buAutoNum", "buChar", "buBlip"];

impl Body {
    /// Da un `<p:txBody>` o `<a:txBody>`.
    pub fn read(raw: &str) -> Option<Self> {
        let n = Node::first(raw)?;
        let mut paras = Vec::new();
        let (mut from, mut to) = (None, 0);
        for k in n.kids() {
            if k.name() == "p" {
                let r = place(raw, k.raw);
                from.get_or_insert(r.start);
                to = r.end;
                paras.push(Self::para(&k));
            }
        }
        let (head, tail) = match from {
            Some(f) => (raw[..f].to_owned(), raw[to..].to_owned()),
            None => (format!("{}{}", n.head().trim_end_matches("/>").trim_end_matches('>').to_owned() + ">", n.inner), format!("</{}>", n.tag.name)),
        };
        if paras.is_empty() {
            paras.push(Para::default());
        }
        Some(Self { head, tail, paras })
    }

    fn para(n: &Node) -> Para {
        let mut p = Para::default();
        for k in n.kids() {
            let props = || k.kid("rPr").map_or(String::new(), |r| r.raw.to_owned());
            match k.name() {
                "pPr" => p.props = k.raw.to_owned(),
                "endParaRPr" => p.end = k.raw.to_owned(),
                "r" => {
                    let mut text = String::new();
                    if let Some(t) = k.kid("t") {
                        for piece in Reader::new(t.inner) {
                            match piece.what {
                                What::Text(t) => text.push_str(&plain(t)),
                                What::Raw(t) => text.push_str(t),
                                _ => {}
                            }
                        }
                    }
                    text.retain(|c| !matches!(c, '\n' | '\r' | PIN));
                    // Qualcuno scrive così gli a capo.
                    let text = text.replace("_x000B_", "\u{B}").replace(BREAK, " ");
                    p.runs.push(Run { kind: Kind::Text, text, props: props() });
                }
                "br" => p.runs.push(Run { kind: Kind::Break, text: BREAK.into(), props: props() }),
                "fld" => {
                    let shown = k.kid("t").map_or(String::new(), |t| plain(t.inner).into_owned());
                    p.runs.push(Run { kind: Kind::Pin(k.raw.to_owned(), shown), text: PIN.into(), props: props() });
                }
                _ => p.runs.push(Run { kind: Kind::Pin(k.raw.to_owned(), String::new()), text: PIN.into(), props: String::new() }),
            }
        }
        p
    }

    pub fn write(&self) -> String {
        let mut out = self.head.clone();
        for p in &self.paras {
            out.push_str("<a:p>");
            out.push_str(&p.props);
            for r in &p.runs {
                match &r.kind {
                    Kind::Text if r.text.is_empty() => {}
                    Kind::Text => {
                        out.push_str("<a:r>");
                        out.push_str(&r.props);
                        out.push_str("<a:t>");
                        push_text(&mut out, &r.text);
                        out.push_str("</a:t></a:r>");
                    }
                    Kind::Break if r.props.is_empty() => out.push_str("<a:br/>"),
                    Kind::Break => {
                        out.push_str("<a:br>");
                        out.push_str(&r.props);
                        out.push_str("</a:br>");
                    }
                    Kind::Pin(raw, _) => out.push_str(raw),
                }
            }
            out.push_str(&p.end);
            out.push_str("</a:p>");
        }
        out.push_str(&self.tail);
        out
    }

    /// Ciò che viene prima dei paragrafi: `<a:bodyPr>` e `<a:lstStyle>`.
    pub fn settings(&self) -> impl Iterator<Item = Node<'_>> + Clone {
        // Dopo il nome dell'elemento, che qui non è chiuso.
        let from = self.head.find('>').map_or(0, |i| i + 1);
        nodes(&self.head[from..])
    }

    pub fn len(&self) -> usize {
        self.paras.iter().map(|p| p.len() + 1).sum::<usize>() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.paras.len() == 1 && self.paras[0].is_empty()
    }

    pub fn text(&self) -> String {
        let all: Vec<String> = self.paras.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        all.join("\n")
    }

    /// La parola in cui sta un carattere.
    pub fn word(&self, at: usize) -> Range<usize> {
        let (p, x) = self.find(at);
        let start = at - x;
        let line: Vec<char> = self.paras[p].runs.iter().flat_map(|r| r.text.chars()).collect();
        let inner = |c: &char| c.is_alphanumeric() || matches!(c, '\'' | '’');
        let from = line[..x].iter().rev().take_while(|c| inner(c)).count();
        let to = line[x..].iter().take_while(|c| inner(c)).count();
        start + x - from..start + x + to
    }

    /// Il paragrafo di un carattere, e il suo posto là dentro.
    pub fn find(&self, mut at: usize) -> (usize, usize) {
        for (i, p) in self.paras.iter().enumerate() {
            let n = p.len();
            if at <= n || i + 1 == self.paras.len() {
                return (i, at.min(n));
            }
            at -= n + 1;
        }
        (0, 0)
    }

    /// Divide i pezzi di un paragrafo perché ne cominci uno al carattere `at`, e dice quale.
    fn cut(p: &mut Para, mut at: usize) -> usize {
        for i in 0..p.runs.len() {
            if at == 0 {
                return i;
            }
            let r = &mut p.runs[i];
            let n = r.text.chars().count();
            if at < n {
                let byte = r.text.char_indices().nth(at).map_or(r.text.len(), |c| c.0);
                let rest = r.text.split_off(byte);
                let new = Run { kind: Kind::Text, text: rest, props: r.props.clone() };
                p.runs.insert(i + 1, new);
                return i + 1;
            }
            at -= n;
        }
        p.runs.len()
    }

    /// Unisce i pezzi vicini uguali, e toglie quelli vuoti.
    fn tidy(p: &mut Para) {
        if p.end.is_empty() && p.is_empty() {
            // L'aspetto di un paragrafo svuotato resta per ciò che si scriverà.
            if let Some(r) = p.runs.last().filter(|r| !r.props.is_empty()) {
                p.end = rename(&r.props, "endParaRPr");
            }
        }
        p.runs.retain(|r| !r.text.is_empty());
        let mut i = 1;
        while i < p.runs.len() {
            if p.runs[i].kind == Kind::Text && p.runs[i - 1].kind == Kind::Text && p.runs[i].props == p.runs[i - 1].props {
                let next = p.runs.remove(i);
                p.runs[i - 1].text.push_str(&next.text);
            } else {
                i += 1;
            }
        }
    }

    /// Toglie un pezzo di testo.
    pub fn erase(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let ((a, x), (b, y)) = (self.find(range.start), self.find(range.end));
        let end = Self::cut(&mut self.paras[b], y);
        let mut rest: Vec<Run> = self.paras[b].runs.split_off(end);
        let last = self.paras[b].end.clone();
        let first = &mut self.paras[a];
        let from = Self::cut(first, x);
        // L'aspetto di ciò che sparisce serve se non resta altro.
        let style = first.runs.get(from).map(|r| r.props.clone());
        first.runs.truncate(from);
        if first.runs.is_empty() && rest.is_empty() {
            if let Some(s) = style.filter(|s| !s.is_empty()) {
                first.end = rename(&s, "endParaRPr");
            }
        } else if a != b {
            first.end = last;
        }
        first.runs.append(&mut rest);
        self.paras.drain(a + 1..=b);
        Self::tidy(&mut self.paras[a]);
    }

    /// Scrive in `at`, con l'aspetto di ciò che viene prima. Gli a capo fanno un paragrafo nuovo. Dice dove si è arrivati.
    pub fn insert(&mut self, at: usize, text: &str) -> usize {
        let (mut i, mut x) = self.find(at);
        let mut end = at;
        for (n, line) in text.split('\n').enumerate() {
            if n > 0 {
                let p = &mut self.paras[i];
                let from = Self::cut(p, x);
                let runs = p.runs.split_off(from);
                let new = Para { props: p.props.clone(), end: p.end.clone(), runs };
                if p.end.is_empty() {
                    p.end = p.runs.last().map_or(String::new(), |r| if r.props.is_empty() { String::new() } else { rename(&r.props, "endParaRPr") });
                }
                let end_of = p.runs.last().map(|r| r.props.clone()).filter(|r| !r.is_empty());
                self.paras.insert(i + 1, new);
                (i, x, end) = (i + 1, 0, end + 1);
                if let (true, Some(s)) = (self.paras[i].runs.is_empty(), end_of) {
                    self.paras[i].end = rename(&s, "endParaRPr");
                }
            }
            let line: String = line.chars().filter(|c| *c >= ' ' && *c != PIN).collect();
            if line.is_empty() {
                continue;
            }
            let p = &mut self.paras[i];
            let k = Self::cut(p, x);
            let count = line.chars().count();
            // Si continua il pezzo di prima; all'inizio, quello dopo.
            let near = if k > 0 { p.runs.get(k - 1) } else { p.runs.first() };
            let props = near.map_or_else(|| rename(&p.end, "rPr"), |r| r.props.clone());
            p.runs.insert(k, Run { kind: Kind::Text, text: line, props });
            Self::tidy(p);
            (x, end) = (x + count, end + count);
        }
        end
    }

    /// Cambia l'aspetto delle lettere di un pezzo. Se è vuoto, quello di ciò che si scriverà in fondo al paragrafo.
    pub fn restyle(&mut self, range: Range<usize>, change: Change) {
        let ((a, x), (b, y)) = (self.find(range.start), self.find(range.end));
        for i in a..=b {
            let p = &mut self.paras[i];
            let end = if i == b { Self::cut(p, y) } else { p.runs.len() };
            let before = p.runs.len();
            let from = if i == a { Self::cut(p, x) } else { 0 };
            let end = end + p.runs.len() - before;
            for r in &mut p.runs[from..end.max(from)] {
                r.props = changed(&r.props, "a:rPr", change);
                if let Kind::Pin(raw, _) = &mut r.kind {
                    if raw.contains(":rPr") {
                        *raw = child(raw, &["rPr"], &r.props, &[]);
                    }
                }
            }
            if end == p.runs.len() {
                p.end = changed(&p.end, "a:endParaRPr", change);
            }
            Self::tidy(p);
        }
    }

    /// Cambia i paragrafi toccati da un pezzo.
    pub fn reshape(&mut self, range: Range<usize>, shape: Shape) {
        let (a, b) = (self.find(range.start).0, self.find(range.end).0);
        for p in &mut self.paras[a..=b] {
            let raw = if p.props.is_empty() { "<a:pPr/>" } else { &p.props };
            const BEFORE: &[&str] = &["lnSpc", "spcBef", "spcAft", "buClrTx", "buClr", "buSzTx", "buSzPct", "buSzPts", "buFontTx", "buFont"];
            p.props = match shape {
                Shape::Align(how) => attribute(raw, "algn", Some(how)),
                Shape::Level(n) => attribute(raw, "lvl", (n > 0).then(|| format!("{n}")).as_deref()),
                Shape::Plain => {
                    let raw = attribute(&attribute(raw, "indent", Some("0")), "marL", Some("0"));
                    child(&raw, BULLETS, "<a:buNone/>", BEFORE)
                }
                Shape::Dot | Shape::Number => {
                    // Il rientro, se non c'è, lo si lascia decidere al modello; nelle caselle di testo non ce n'è uno.
                    let n = Node::first(raw);
                    let none = n.is_none_or(|n| n.number("indent").unwrap_or(0) == 0);
                    let deep = n.and_then(|n| n.number("lvl")).unwrap_or(0);
                    let raw = if none { attribute(&attribute(raw, "marL", Some(&format!("{}", 342_900 + deep * 457_200))), "indent", Some("-342900")) } else { raw.to_owned() };
                    let raw = child(&raw, &["buFont", "buFontTx"], "<a:buFont typeface=\"Arial\"/>", &BEFORE[..8]);
                    child(&raw, BULLETS, if shape == Shape::Dot { "<a:buChar char=\"•\"/>" } else { "<a:buAutoNum type=\"arabicPeriod\"/>" }, BEFORE)
                }
            };
        }
    }
}

/// Le stesse proprietà, con un altro nome.
fn rename(props: &str, name: &str) -> String {
    let Some(n) = Node::first(props) else { return String::new() };
    let rest = &props[1 + n.tag.name.len()..];
    let rest = rest.strip_suffix(&format!("</{}>", n.tag.name)).map_or_else(|| rest.to_owned(), |r| format!("{r}</a:{name}>"));
    format!("<a:{name}{rest}")
}

fn changed(props: &str, name: &str, change: Change) -> String {
    let empty = format!("<{name}/>");
    let raw = if props.is_empty() { &empty } else { props };
    let on = |b| if b { "1" } else { "0" };
    match change {
        Change::Bold(b) => attribute(raw, "b", Some(on(b))),
        Change::Italic(b) => attribute(raw, "i", Some(on(b))),
        Change::Under(b) => attribute(raw, "u", Some(if b { "sng" } else { "none" })),
        Change::Size(v) => attribute(raw, "sz", Some(&format!("{}", v.clamp(100, 400_000)))),
        Change::Ink(fill) => child(raw, RUN_FILLS, fill, &["ln"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr lvl=\"1\"/><a:r><a:rPr lang=\"it\"/><a:t>Uno &amp; </a:t></a:r><a:r><a:rPr b=\"1\"/><a:t>due</a:t></a:r><a:br/><a:r><a:t>tre</a:t></a:r></a:p><a:p><a:fld id=\"x\" type=\"slidenum\"><a:rPr/><a:t>7</a:t></a:fld><a:endParaRPr lang=\"en\"/></a:p></p:txBody>";

    #[test]
    fn what_is_read_is_written_back() {
        let b = Body::read(TWO).unwrap();
        assert_eq!((b.text().as_str(), b.len()), ("Uno & due\u{B}tre\n\u{FFFC}", 15));
        assert_eq!(b.write(), TWO);
        assert_eq!(b.settings().map(|n| n.name().to_owned()).collect::<Vec<_>>(), ["bodyPr", "lstStyle"]);
        assert_eq!((b.find(0), b.find(13), b.find(14), b.find(99)), ((0, 0), (0, 13), (1, 0), (1, 1)));
    }

    #[test]
    fn writing_keeps_the_looks() {
        let mut b = Body::read(TWO).unwrap();
        assert_eq!(b.insert(9, "ci\nX"), 13);
        assert_eq!(b.text(), "Uno & dueci\nX\u{B}tre\n\u{FFFC}");
        assert!(b.write().contains("<a:rPr b=\"1\"/><a:t>dueci</a:t>") && b.paras[1].props == "<a:pPr lvl=\"1\"/>");
        b.erase(9..13);
        assert_eq!(b.write(), TWO);
        // Svuotato, ciò che si scrive ha l'aspetto di prima.
        let mut b = Body::read("<p:txBody><a:bodyPr/><a:p><a:r><a:rPr sz=\"4000\"/><a:t>Ciao</a:t></a:r></a:p></p:txBody>").unwrap();
        b.erase(0..4);
        assert!(b.is_empty());
        b.insert(0, "Ehi");
        assert!(b.write().contains("<a:r><a:rPr sz=\"4000\"/><a:t>Ehi</a:t></a:r>"), "{}", b.write());
    }

    #[test]
    fn looks_change_only_where_asked() {
        let mut b = Body::read(TWO).unwrap();
        b.restyle(4..7, Change::Italic(true));
        assert!(b.write().contains("<a:t>Uno </a:t></a:r><a:r><a:rPr lang=\"it\" i=\"1\"/><a:t>&amp; </a:t></a:r><a:r><a:rPr b=\"1\" i=\"1\"/><a:t>d</a:t></a:r><a:r><a:rPr b=\"1\"/><a:t>ue</a:t>"), "{}", b.write());
        b.restyle(14..15, Change::Ink("<a:solidFill/>"));
        assert!(b.write().contains("type=\"slidenum\"><a:rPr><a:solidFill/></a:rPr><a:t>7"), "{}", b.write());
        b.reshape(0..0, Shape::Align("ctr"));
        b.reshape(0..0, Shape::Number);
        assert!(b.paras[0].props.starts_with("<a:pPr lvl=\"1\" algn=\"ctr\" marL=\"800100\"") && b.paras[0].props.ends_with("<a:buAutoNum type=\"arabicPeriod\"/></a:pPr>"));
        b.reshape(0..0, Shape::Plain);
        assert!(b.paras[0].props.contains("buNone") && !b.paras[0].props.contains("AutoNum"));
    }

    #[test]
    fn random_edits_agree_with_a_string() {
        let mut seed = 99u32;
        let mut dice = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n.max(1)
        };
        let mut b = Body::read(TWO).unwrap();
        let mut s: Vec<char> = b.text().chars().collect();
        for _ in 0..3000 {
            assert_eq!(b.len(), s.len());
            let at = dice(s.len() + 1);
            match dice(4) {
                0 => {
                    let to = (at + dice(6)).min(s.len());
                    b.erase(at..to);
                    s.drain(at..to);
                }
                1 => b.restyle(at..(at + dice(5)).min(s.len()), [Change::Bold(true), Change::Italic(false), Change::Size(1200)][dice(3)]),
                _ => {
                    let t = ["a", "è<", "\n", "x\ny"][dice(4)];
                    assert_eq!(b.insert(at, t), at + t.chars().count());
                    s.splice(at..at, t.chars());
                }
            }
            assert_eq!(b.text(), s.iter().collect::<String>());
        }
        let again = Body::read(&b.write()).unwrap();
        assert_eq!(again.text(), b.text());
    }
}
