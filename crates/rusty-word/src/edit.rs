//! Scrivere, cancellare, cambiare aspetto, e tornare indietro.

use crate::{
    Doc, Kind,
    look::{self, Align, Face, MARKS},
    para::{Para, Pin, Sign},
};
use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use core::ops::Range;

/// Un posto fra due lettere: il paragrafo, e il byte del suo testo.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Spot {
    pub para: usize,
    pub at: usize,
}

impl Spot {
    pub const fn new(para: usize, at: usize) -> Self {
        Self { para, at }
    }
}

/// Un pezzo di documento, dal primo posto al secondo.
pub type Reach = (Spot, Spot);

/// `old` paragrafi da `at` sono diventati `new`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Splice {
    pub at: usize,
    pub old: usize,
    pub new: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Bold(bool),
    Italic(bool),
    Under(bool),
    Strike(bool),
    /// Mezzi punti.
    Size(u16),
    /// `0xRRGGBB`, o quello della pagina.
    Color(Option<u32>),
    /// L'evidenziatore: uno di [`MARKS`].
    Mark(Option<u32>),
    Kind(Kind),
    Align(Align),
    /// Un elenco, numerato o con i punti; o niente.
    List(Option<bool>),
    /// Un rientro in più, o in meno.
    Indent(bool),
}

impl Change {
    /// Riguarda le lettere, e non i paragrafi.
    pub fn letters(&self) -> bool {
        !matches!(self, Self::Kind(_) | Self::Align(_) | Self::List(_) | Self::Indent(_))
    }
}

struct Step {
    splice: Splice,
    old: Vec<Para>,
    caret: Reach,
    /// Lettere scritte una dopo l'altra, fin qui: la prossima è lo stesso passo.
    typed: Option<Spot>,
    /// Byte che occupa.
    weight: usize,
}

#[derive(Default)]
pub(crate) struct History {
    back: VecDeque<Step>,
    /// Byte di tutti i passi in `back`.
    weight: usize,
    forth: Vec<Step>,
    pub news: Vec<Splice>,
    edits: u32,
}

/// Byte di vecchi paragrafi che si tengono per poter tornare indietro.
const MEMORY: usize = 1 << 20;

fn weight(old: &[Para]) -> usize {
    64 + old.iter().map(|p| 160 + p.text.len() + p.runs.len() * 8 + p.pins.iter().map(|x| 32 + x.raw.len()).sum::<usize>()).sum::<usize>()
}

impl History {
    fn push(&mut self, s: Step) {
        self.weight += s.weight;
        self.back.push_back(s);
    }
}

impl Doc {
    /// Che cosa è cambiato dall'ultima volta che lo si è chiesto, in ordine.
    pub fn news(&mut self) -> Vec<Splice> {
        core::mem::take(&mut self.history.news)
    }

    /// Sale a ogni modifica: chi salva se lo segna, e poi sa se c'è altro da salvare.
    pub fn edits(&self) -> u32 {
        self.history.edits
    }

    /// Si può tornare indietro, e rifare.
    pub fn can_undo(&self) -> (bool, bool) {
        (!self.history.back.is_empty(), !self.history.forth.is_empty())
    }

    /// Da chiamare prima di cambiare i paragrafi `at..at + old`, che diventeranno `new`.
    fn step(&mut self, at: usize, old: usize, new: usize, caret: Reach) {
        let splice = Splice { at, old, new };
        let h = &mut self.history;
        h.forth.clear();
        let old = self.paras[at..at + old].to_vec();
        h.push(Step { splice, weight: weight(&old), old, caret, typed: None });
        while h.back.len() > 1 && h.weight > MEMORY {
            h.weight -= h.back.pop_front().map_or(0, |s| s.weight);
        }
        self.tell(splice);
    }

    fn tell(&mut self, splice: Splice) {
        self.history.edits = self.history.edits.wrapping_add(1);
        self.history.news.push(splice);
    }

    fn swap(&mut self, forth: bool) -> Option<Reach> {
        let h = &mut self.history;
        let step = if forth { h.forth.pop() } else { h.back.pop_back() }?;
        if !forth {
            h.weight -= step.weight;
        }
        let Splice { at, old, new } = step.splice;
        let now: Vec<Para> = self.paras.splice(at..at + new, step.old).collect();
        // Chi rifà si ritrova alla fine di ciò che è cambiato.
        let end = now.last().map_or(Spot::new(at, 0), |p| Spot::new(at + now.len() - 1, p.text.len()));
        let other = Step { splice: Splice { at, old: new, new: old }, weight: weight(&now), old: now, caret: (end, end), typed: None };
        if forth {
            self.history.push(other);
        } else {
            self.history.forth.push(other);
        }
        self.tell(Splice { at, old: new, new: old });
        self.renumber();
        Some(step.caret)
    }

    /// Torna indietro di un passo, e dice dove guardare.
    pub fn undo(&mut self) -> Option<Reach> {
        self.swap(false)
    }

    pub fn redo(&mut self) -> Option<Reach> {
        self.swap(true)
    }

    /// È la continuazione di ciò che si stava scrivendo?
    fn goes_on(&self, s: Spot) -> bool {
        self.history.forth.is_empty() && self.history.back.back().is_some_and(|l| l.typed == Some(s))
    }

    /// Scrive nel mezzo di un paragrafo. `kind`: l'aspetto, o quello di chi c'è prima.
    pub fn write(&mut self, s: Spot, text: &str, kind: Option<u16>) -> Spot {
        let end = Spot::new(s.para, s.at + text.len());
        // Si torna indietro di una parola per volta.
        if self.goes_on(s) && !text.starts_with(char::is_whitespace) {
            self.tell(Splice { at: s.para, old: 1, new: 1 });
        } else {
            self.step(s.para, 1, 1, (s, s));
        }
        let p = &mut self.paras[s.para];
        let run = p.run_at(s.at);
        // In fondo a un collegamento si scrive fuori.
        let inside = run.link != 0 && p.stretches().any(|(r, x)| x.link == run.link && r.start < s.at && s.at < r.end);
        p.insert(s.at, text, kind.unwrap_or(run.kind), if inside { run.link } else { 0 });
        if let Some(l) = self.history.back.back_mut() {
            l.typed = Some(end);
        }
        end
    }

    /// A capo. In una voce d'elenco vuota esce dall'elenco, e dopo un titolo si torna al testo.
    pub fn enter(&mut self, s: Spot) -> Spot {
        let p = &self.paras[s.para];
        if p.text.is_empty() && !p.has_signs() && self.form(p).list.is_some() {
            self.change((s, s), Change::List(None));
            return s;
        }
        let end = s.at == p.text.len() && s.at > 0;
        let heading = !matches!(self.kind(p), None | Some(Kind::Text | Kind::Quote));
        self.step(s.para, 1, 2, (s, s));
        let mut next = self.paras[s.para].split(s.at);
        if end && heading {
            let raw = look::put_form(&self.shapes[next.form as usize].raw, "pStyle", "");
            next.form = self.mold(&raw);
        }
        self.paras.insert(s.para + 1, next);
        self.renumber();
        Spot::new(s.para + 1, 0)
    }

    /// Cancella ciò che c'è prima: una lettera, un'immagine, il segno dell'elenco, la fine del paragrafo precedente.
    pub fn backspace(&mut self, s: Spot) -> Spot {
        let p = &self.paras[s.para];
        if let Some(i) = p.pins.iter().rposition(|x| x.at as usize == s.at && x.sign != Sign::Quiet) {
            self.step(s.para, 1, 1, (s, s));
            self.paras[s.para].pins.remove(i);
            self.paras[s.para].changed();
            return s;
        }
        if s.at > 0 {
            let len = p.text[..s.at].chars().next_back().map_or(1, char::len_utf8);
            let from = Spot::new(s.para, s.at - len);
            if self.goes_on(s) {
                self.tell(Splice { at: s.para, old: 1, new: 1 });
            } else {
                self.step(s.para, 1, 1, (s, s));
            }
            self.paras[s.para].remove(from.at..s.at);
            if let Some(l) = self.history.back.back_mut() {
                l.typed = Some(from);
            }
            return from;
        }
        if self.form(p).list.is_some() {
            self.change((s, s), Change::List(None));
            return s;
        }
        if s.para == 0 || p.walled() {
            return s;
        }
        self.step(s.para - 1, 2, 1, (s, s));
        let mut p = self.paras.remove(s.para);
        let above = &mut self.paras[s.para - 1];
        let at = Spot::new(s.para - 1, above.text.len());
        if above.text.is_empty() && !above.has_signs() {
            // Una riga vuota tolta da sopra non cambia quella sotto.
            p.before = above.before.clone();
            p.pins.splice(0..0, core::mem::take(&mut above.pins));
            p.changed();
            *above = p;
        } else {
            above.join(p);
        }
        self.renumber();
        at
    }

    /// Cancella un pezzo. Se passa per una tabella le celle restano, vuote.
    pub fn erase(&mut self, (a, b): Reach) -> Spot {
        if a == b {
            return a;
        }
        let count = b.para - a.para + 1;
        if self.paras[a.para + 1..=b.para].iter().any(Para::walled) {
            self.step(a.para, count, count, (a, b));
            for i in a.para..=b.para {
                let p = &mut self.paras[i];
                let range = (if i == a.para { a.at } else { 0 })..(if i == b.para { b.at } else { p.text.len() });
                if range == (0..p.text.len()) {
                    p.pins.retain(|x| x.sign == Sign::Quiet);
                }
                p.remove(range);
                p.changed();
            }
            return a;
        }
        self.step(a.para, count, 1, (a, b));
        let mut gone = self.paras.drain(a.para + 1..=b.para).collect::<Vec<_>>();
        let first = &mut self.paras[a.para];
        match gone.pop() {
            None => first.remove(a.at..b.at),
            Some(mut last) => {
                first.remove(a.at..first.text.len());
                first.pins.retain(|x| x.sign == Sign::Quiet || (x.at as usize) < a.at || a.at > 0);
                // Gli inizi e le fini che non si vedono restano: senza, il documento non sarebbe più giusto.
                for p in gone {
                    first.pins.extend(p.pins.into_iter().filter(|x| x.sign == Sign::Quiet).map(|x| Pin { at: a.at as u32, ..x }));
                }
                last.remove(0..b.at);
                last.pins.retain(|x| x.sign == Sign::Quiet || x.at > 0 || b.at == 0);
                first.join(last);
            }
        }
        self.renumber();
        a
    }

    /// I byte del paragrafo `i` che stanno in un pezzo.
    pub fn part(&self, (a, b): Reach, i: usize) -> Range<usize> {
        (if i == a.para { a.at } else { 0 })..(if i == b.para { b.at } else { self.paras[i].text.len() })
    }

    /// Il pezzo, da incollare altrove.
    pub fn copy(&self, reach: Reach) -> Vec<Para> {
        let piece = |i: usize| Para { cell: None, label: String::new(), ..self.paras[i].piece(self.part(reach, i)) };
        (reach.0.para..=reach.1.para).map(piece).collect()
    }

    pub fn paste(&mut self, s: Spot, what: &[Para]) -> Spot {
        let Some((first, rest)) = what.split_first() else { return s };
        self.step(s.para, 1, what.len(), (s, s));
        let cell = self.paras[s.para].cell;
        let mut tail = self.paras[s.para].split(s.at);
        let here = &mut self.paras[s.para];
        if here.text.is_empty() && !here.has_signs() && !rest.is_empty() {
            here.form = first.form;
        }
        here.join(first.clone());
        let mut new: Vec<Para> = rest.iter().map(|p| Para { cell, ..p.clone() }).collect();
        let last = new.last_mut().unwrap_or(here);
        let at = last.text.len();
        // Chi veniva dopo continua com'era.
        if !tail.text.is_empty() || tail.has_signs() {
            last.form = if rest.is_empty() { last.form } else { tail.form };
        }
        tail.cell = cell;
        last.join(tail);
        self.paras.splice(s.para + 1..s.para + 1, new);
        self.renumber();
        Spot::new(s.para + rest.len(), at)
    }

    /// Cambia l'aspetto di un pezzo.
    pub fn change(&mut self, reach: Reach, what: Change) {
        let (a, b) = reach;
        if what.letters() && a == b {
            return;
        }
        let count = b.para - a.para + 1;
        self.step(a.para, count, count, reach);
        // Un elenco solo per tutti i paragrafi scelti.
        let list = match what {
            Change::List(Some(ordered)) => Some(self.list_for(a.para, ordered)),
            _ => None,
        };
        for i in a.para..=b.para {
            if what.letters() {
                let range = self.part(reach, i);
                let mut p = core::mem::take(&mut self.paras[i]);
                let base = self.base(&p);
                p.repaint(range, |k| self.dress(base, k, what));
                self.paras[i] = p;
            } else {
                let form = self.bend(self.paras[i].form, what, list);
                let p = &mut self.paras[i];
                if form != p.form {
                    p.form = form;
                    p.changed();
                }
            }
        }
        if !what.letters() {
            self.renumber();
        }
    }

    /// L'aspetto `kind` con una cosa diversa, su lettere che per il resto sarebbero `base`.
    pub fn dress(&mut self, base: Face, kind: u16, what: Change) -> u16 {
        let raw = self.inks[kind as usize].raw.clone();
        // Il primo nome prende il valore nuovo, gli altri sono suoi doppioni.
        let set = |names: &[&str], new: &str| {
            let first = look::put_run(&raw, names[0], new);
            names[1..].iter().fold(first, |raw, n| look::put_run(&raw, n, ""))
        };
        let (names, tag, on): (&[&str], _, _) = match what {
            Change::Bold(on) => (&["b", "bCs"], "b", on),
            Change::Italic(on) => (&["i", "iCs"], "i", on),
            Change::Strike(on) => (&["strike", "dstrike"], "strike", on),
            Change::Under(on) => (&["u"], "u", on),
            Change::Size(half) => {
                let raw = set(&["sz", "szCs"], &format!("<w:sz w:val=\"{half}\"/>"));
                return self.ink(&raw);
            }
            Change::Color(c) => {
                let raw = set(&["color"], &c.map_or(String::new(), |c| format!("<w:color w:val=\"{c:06X}\"/>")));
                return self.ink(&raw);
            }
            Change::Mark(m) => {
                let name = m.and_then(|m| MARKS.iter().find(|k| k.1 == m)).map_or(String::new(), |k| format!("<w:highlight w:val=\"{}\"/>", k.0));
                let raw = set(&["highlight", "shd"], &name);
                return self.ink(&raw);
            }
            _ => return kind,
        };
        // Se tolto è già così, lo dice lo stile: non serve scriverlo.
        let bare = set(names, "");
        let bare = self.ink(&bare);
        let f = self.face(base, bare);
        let now = match what {
            Change::Bold(_) => f.bold,
            Change::Italic(_) => f.italic,
            Change::Strike(_) => f.strike,
            _ => f.under,
        };
        if now == on {
            return bare;
        }
        let value = match (tag, on) {
            ("u", true) => " w:val=\"single\"",
            ("u", false) => " w:val=\"none\"",
            (_, true) => "",
            (_, false) => " w:val=\"0\"",
        };
        let raw = set(names, &format!("<w:{tag}{value}/>"));
        self.ink(&raw)
    }

    /// La forma `form` con una cosa diversa.
    fn bend(&mut self, form: u16, what: Change, list: Option<u32>) -> u16 {
        let raw = self.shapes[form as usize].raw.clone();
        let now = self.form(&Para { form, ..Para::default() });
        let number = |raw: &str, id: u32, deep: u8| look::put_form(raw, "numPr", &format!("<w:numPr><w:ilvl w:val=\"{deep}\"/><w:numId w:val=\"{id}\"/></w:numPr>"));
        let raw = match what {
            Change::Kind(k) => {
                // Lo stile porta il suo allineamento.
                let raw = look::put_form(&look::put_form(&raw, "outlineLvl", ""), "jc", "");
                let style = if k == Kind::Text { String::new() } else { format!("<w:pStyle w:val=\"{}\"/>", self.style_for(k)) };
                look::put_form(&raw, "pStyle", &style)
            }
            Change::Align(a) => {
                let name = match a {
                    Align::Left => "left",
                    Align::Center => "center",
                    Align::Right => "right",
                    Align::Both => "both",
                };
                look::put_form(&raw, "jc", &format!("<w:jc w:val=\"{name}\"/>"))
            }
            Change::List(_) => {
                let raw = look::put_form(&look::put_form(&raw, "ind", ""), "numPr", "");
                let bare = self.mold(&raw);
                match list {
                    Some(id) => number(&raw, id, now.list.map_or(0, |l| l.1)),
                    // Se lo stile ne ha uno suo, bisogna dire che qui no.
                    None if self.form(&Para { form: bare, ..Para::default() }).list.is_some() => number(&raw, 0, 0),
                    None => raw,
                }
            }
            Change::Indent(more) => match now.list {
                Some((id, deep)) => number(&look::put_form(&raw, "ind", ""), id, if more { (deep + 1).min(8) } else { deep.saturating_sub(1) }),
                None => look::indent(&raw, (now.left + if more { STEP } else { -STEP }).clamp(0, 10 * STEP)),
            },
            _ => raw,
        };
        self.mold(&raw)
    }

    /// I byte della parola in cui cade `s`.
    pub fn word(&self, s: Spot) -> Range<usize> {
        let text = &self.paras[s.para].text;
        let part = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’' | '_');
        let (left, right) = text.split_at(s.at);
        let from = left.char_indices().rev().take_while(|c| part(c.1)).last().map_or(s.at, |c| c.0);
        let to = right.char_indices().find(|c| !part(c.1)).map_or(text.len(), |c| s.at + c.0);
        from..to
    }

    /// Cerca un testo da un posto in poi, e ricomincia da capo se serve. Le maiuscole non contano.
    pub fn find(&self, what: &str, from: Spot) -> Option<Reach> {
        let what: Vec<char> = what.chars().flat_map(char::to_lowercase).collect();
        if what.is_empty() {
            return None;
        }
        let n = self.paras.len();
        (0..=n).find_map(|i| {
            let para = (from.para + i) % n;
            let text = &self.paras[para].text;
            let mut starts = text.char_indices().map(|c| c.0).filter(|at| i != 0 || *at >= from.at).filter(|at| i != n || *at < from.at);
            starts.find_map(|at| {
                let (mut left, mut end) = (what.iter(), at);
                for c in text[at..].chars() {
                    if !c.to_lowercase().all(|l| left.next() == Some(&l)) {
                        return None;
                    }
                    end += c.len_utf8();
                    if left.as_slice().is_empty() {
                        return Some((Spot::new(para, at), Spot::new(para, end)));
                    }
                }
                None
            })
        })
    }
}

/// Un rientro: 1,27 cm, come fanno tutti.
const STEP: i32 = 720;
