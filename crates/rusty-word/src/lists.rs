//! Gli elenchi: punti, numeri, e a che numero si è arrivati.

use crate::{Doc, Origin, edit::Splice, para::Para};
use alloc::{format, string::String, vec::Vec};
use rusty_zip::xml::{Reader, What};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Count {
    #[default]
    Bullet,
    Decimal,
    /// Maiuscole o no.
    Letter(bool),
    Roman(bool),
    None,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Level {
    pub count: Count,
    /// «%1.»: il numero del primo livello e un punto.
    pub text: String,
    pub start: u32,
    pub left: i32,
    pub first: i32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct List {
    pub id: u32,
    /// Chi ha lo stesso modello continua la stessa numerazione.
    pub model: u32,
    pub levels: Vec<Level>,
    /// Ricomincia da capo.
    pub fresh: bool,
}

impl List {
    fn ordered(&self) -> bool {
        !matches!(self.levels.first().map(|l| l.count), None | Some(Count::Bullet | Count::None))
    }
}

/// Legge `numbering.xml`.
pub(crate) fn read(xml: &str) -> Vec<List> {
    let (mut models, mut lists): (Vec<(u32, Vec<Level>)>, Vec<List>) = (Vec::new(), Vec::new());
    let mut r = Reader::new(xml);
    while let Some(p) = r.next() {
        let What::Open { tag, empty: false } = p.what else { continue };
        match tag.local() {
            "abstractNum" => {
                let id = tag.number("abstractNumId").unwrap_or(0) as u32;
                models.push((id, levels(r.inside())));
            }
            "num" => {
                let mut list = List { id: tag.number("numId").unwrap_or(0) as u32, ..List::default() };
                for q in r.inside() {
                    let What::Open { tag, .. } = q.what else { continue };
                    match tag.local() {
                        "abstractNumId" => list.model = tag.number("val").unwrap_or(0) as u32,
                        "startOverride" => list.fresh = true,
                        _ => {}
                    }
                }
                lists.push(list);
            }
            _ => {}
        }
    }
    for l in &mut lists {
        l.levels = models.iter().find(|m| m.0 == l.model).map_or(Vec::new(), |m| m.1.clone());
    }
    lists
}

fn levels(r: Reader) -> Vec<Level> {
    let mut all: Vec<Level> = Vec::new();
    for p in r {
        let What::Open { tag, .. } = p.what else { continue };
        if tag.local() == "lvl" {
            if all.len() < 9 {
                all.push(Level { start: 1, ..Level::default() });
            }
            continue;
        }
        let Some(l) = all.last_mut() else { continue };
        match tag.local() {
            "start" => l.start = tag.number("val").unwrap_or(1).max(0) as u32,
            "numFmt" => {
                l.count = match tag.get("val").as_deref() {
                    Some("bullet") => Count::Bullet,
                    Some("lowerLetter") => Count::Letter(false),
                    Some("upperLetter") => Count::Letter(true),
                    Some("lowerRoman") => Count::Roman(false),
                    Some("upperRoman") => Count::Roman(true),
                    Some("none") => Count::None,
                    _ => Count::Decimal,
                }
            }
            "lvlText" => l.text = tag.get("val").unwrap_or_default().into_owned(),
            "ind" => {
                l.left = tag.number("left").or(tag.number("start")).unwrap_or(0);
                l.first = tag.number("hanging").map(|n| -n).or(tag.number("firstLine")).unwrap_or(0);
            }
            _ => {}
        }
    }
    all
}

/// I punti di Word sono lettere di caratteri speciali, che fuori da lì non vogliono dire niente.
fn bullet(text: &str) -> String {
    let one = |c| match c {
        'o' | '\u{F06F}' => '◦',
        '\u{F0A7}' | '\u{F06E}' => '▪',
        '\u{F0D8}' | '\u{F0E0}' => '→',
        '\u{F0FC}' => '✓',
        '\u{E000}'..='\u{F8FF}' => '•',
        c => c,
    };
    let text: String = text.chars().take(3).map(one).collect();
    if text.is_empty() { "•".into() } else { text }
}

fn write(count: Count, n: u32) -> String {
    match count {
        Count::Letter(upper) => {
            let n = n.max(1) - 1;
            let letter = char::from((if upper { b'A' } else { b'a' }) + (n % 26) as u8);
            core::iter::repeat_n(letter, (n / 26 + 1).min(8) as usize).collect()
        }
        Count::Roman(upper) => {
            let (mut n, mut out) = (n.min(4999), String::new());
            for (v, s) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
                while n >= v {
                    out.push_str(s);
                    n -= v;
                }
            }
            if upper { out.to_uppercase() } else { out }
        }
        _ => format!("{n}"),
    }
}

/// Nessuna voce finora a questo livello.
const NEVER: u32 = u32::MAX;

impl Doc {
    pub(crate) fn level(&self, list: u32, deep: u8) -> Option<&Level> {
        self.lists.iter().find(|l| l.id == list)?.levels.get(deep as usize)
    }

    /// Se il paragrafo è in un elenco, e se è numerato.
    pub fn ordered(&self, para: &Para) -> Option<bool> {
        let (list, deep) = self.form(para).list?;
        self.level(list, deep).map(|l| !matches!(l.count, Count::Bullet | Count::None))
    }

    /// Rifà i numeri degli elenchi, e segna chi è cambiato.
    pub(crate) fn renumber(&mut self) {
        // L'elenco dipende solo dalla forma, e le forme sono poche.
        let of: Vec<Option<(u32, u8)>> = (0..self.shapes.len()).map(|form| self.form(&Para { form: form as u16, ..Para::default() }).list).collect();
        // Di solito non ce n'è nessuno, e non c'è niente da contare.
        let none = of.iter().all(Option::is_none);
        if none && !self.labels {
            return;
        }
        self.labels = !none;
        let (mut counts, mut seen): (Vec<(u32, [u32; 9])>, Vec<u32>) = (Vec::new(), Vec::new());
        for i in 0..self.paras.len() {
            if of[self.paras[i].form as usize].is_none() && self.paras[i].label.is_empty() {
                continue;
            }
            let list = of[self.paras[i].form as usize].and_then(|(id, deep)| Some((self.lists.iter().find(|l| l.id == id)?, deep as usize)));
            let label = match list {
                Some((list, deep)) if deep < list.levels.len() => {
                    let at = counts.iter().position(|c| c.0 == list.model).unwrap_or_else(|| {
                        counts.push((list.model, [NEVER; 9]));
                        counts.len() - 1
                    });
                    let count = &mut counts[at].1;
                    if !seen.contains(&list.id) {
                        seen.push(list.id);
                        if list.fresh {
                            *count = [NEVER; 9];
                        }
                    }
                    for (n, level) in list.levels.iter().enumerate().take(deep + 1) {
                        if count[n] == NEVER {
                            count[n] = level.start;
                        } else if n == deep {
                            count[n] += 1;
                        }
                    }
                    count[deep + 1..].fill(NEVER);
                    let level = &list.levels[deep];
                    match level.count {
                        Count::Bullet => bullet(&level.text),
                        Count::None => String::new(),
                        _ => (0..=deep).fold(level.text.clone(), |t, n| t.replace(&format!("%{}", n + 1), &write(list.levels[n].count, count[n]))),
                    }
                }
                _ => String::new(),
            };
            if self.paras[i].label != label {
                self.paras[i].label = label;
                self.history.news.push(Splice { at: i, old: 1, new: 1 });
            }
        }
    }

    /// Un elenco per il paragrafo `at`: quello di chi gli sta sopra se è dello stesso tipo, o uno nuovo.
    pub(crate) fn list_for(&mut self, at: usize, ordered: bool) -> u32 {
        let above = at.checked_sub(1).and_then(|i| self.form(&self.paras[i]).list).map(|l| l.0);
        let same = |l: &&List| Some(l.id) == above && l.ordered() == ordered && !l.levels.is_empty();
        if let Some(l) = self.lists.iter().find(same) {
            return l.id;
        }
        let id = self.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1;
        let Origin::Docx(p) = &mut self.origin else { return 0 };
        // I punti sono tutti uguali: ne basta uno.
        if let Some((made, _)) = p.lists.iter().find(|l| !l.1 && !ordered) {
            return *made;
        }
        p.lists.push((id, ordered));
        // Il modello si scrive salvando, e finora ha un numero che non può avere nessun altro.
        self.lists.push(List { id, model: u32::MAX - ordered as u32, levels: ours(ordered), fresh: ordered });
        id
    }
}

/// I livelli degli elenchi nostri.
fn ours(ordered: bool) -> Vec<Level> {
    let level = |n: i32| {
        let (count, text) = match (ordered, n % 3) {
            (true, 0) => (Count::Decimal, format!("%{}.", n + 1)),
            (true, 1) => (Count::Letter(false), format!("%{})", n + 1)),
            (true, _) => (Count::Roman(false), format!("%{}.", n + 1)),
            (false, 0) => (Count::Bullet, "•".into()),
            (false, 1) => (Count::Bullet, "◦".into()),
            (false, _) => (Count::Bullet, "▪".into()),
        };
        Level { count, text, start: 1, left: 720 + 360 * n, first: -360 }
    };
    (0..9).map(level).collect()
}

/// Il modello di un elenco nostro, per `numbering.xml`.
pub(crate) fn model(id: u32, ordered: bool) -> String {
    let mut out = format!("<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"multilevel\"/>");
    for (n, l) in ours(ordered).iter().enumerate() {
        let count = match l.count {
            Count::Bullet => "bullet",
            Count::Letter(_) => "lowerLetter",
            Count::Roman(_) => "lowerRoman",
            _ => "decimal",
        };
        out += &format!(
            "<w:lvl w:ilvl=\"{n}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{count}\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/>\
             <w:pPr><w:ind w:left=\"{}\" w:hanging=\"{}\"/></w:pPr></w:lvl>",
            l.text, l.left, -l.first
        );
    }
    out + "</w:abstractNum>"
}

/// Un elenco nostro, per `numbering.xml`.
pub(crate) fn number(id: u32, model: u32, ordered: bool) -> String {
    let fresh = if ordered { "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride>" } else { "" };
    format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{model}\"/>{fresh}</w:num>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_like_people_do() {
        assert_eq!((write(Count::Roman(true), 1994), write(Count::Letter(false), 28), write(Count::Decimal, 12)), ("MCMXCIV".into(), "bb".into(), "12".into()));
        assert_eq!((bullet("\u{F0B7}"), bullet(""), bullet("-")), ("•".into(), "•".into(), "-".into()));
    }
}
