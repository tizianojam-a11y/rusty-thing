//! Una cartella di lavoro aperta: ciò che le dita fanno ai fogli.

use crate::{
    grid::{HEAD, Hit, MARKS, ZOOMS, chars},
    pad::Press,
    panel::{Key, Now},
    typed::Typed,
    view::{Ask, Bottom, Do, HERE, HINT, TABS, TOOLS, TOP, Tab, Tool, View, tongue},
    words::Word,
};
use alloc::{format, string::String, vec::Vec};
use rusty_calc::{
    Area, At, Book, Clip, Look, No, Tongue, Trouble, Value,
    date::serial,
    format::show,
    place::{COLS, ROWS, name},
    value::plain,
};
use rusty_desk::{
    Desk, Ink,
    shell::{Act, Paper},
    slide::Felt,
};
use rusty_hal::TouchState;
use rusty_time::DateTime;
use rusty_type::{
    Look as Letters,
    flow::{Shape, Span, flow, line},
};
use rusty_ui::{
    Rect,
    input::Gesture,
    keyboard::KeyEvent,
    widgets::{Button, TextField},
};

const BAR: Letters = Letters::new(21);
/// Colonne che si adattano in un colpo.
const FITS: u16 = 64;

/// Un dito che sta spostando qualcosa.
#[derive(Clone, Copy)]
enum Drag {
    /// Un angolo di ciò che si è scelto; l'altro sta fermo.
    Knob { still: At, off: (i32, i32), at: (i32, i32) },
    /// La fine di una riga o di una colonna: quali, e quanto è grande ora.
    Size { rows: bool, from: u32, to: u32, start: i32, size: i32 },
    /// Altre righe o colonne, dall'intestazione.
    Head { rows: bool, from: u32 },
}

pub struct Page {
    book: Book,
    sheet: u16,
    typed: Option<Typed>,
    clip: Option<Clip>,
    view: View,
    drag: Option<Drag>,
    pinch: Option<(f32, usize)>,
    scrolled_at: u64,
    /// Per ogni foglio già visto, la cella scelta e quanto si era scorso: tornandoci si è dove si era.
    places: Vec<(u16, At, i32, i32)>,
    /// Viene da un modello o da un testo.
    copy: bool,
    stale: bool,
}

/// Adesso, in giorni dal 1900.
fn now() -> f64 {
    let Some(at) = rusty_sdk::clock() else { return 0.0 };
    let t = rusty_time::Zone::from_number(rusty_sdk::zone()).local(at);
    let day = serial(t.year as i64, t.month as i64, t.day as i64).unwrap_or(0.0);
    day + (t.hour as u32 * 3600 + t.minute as u32 * 60 + t.second as u32) as f64 / 86_400.0
}

fn why(n: No) -> Word {
    match n {
        No::Formula(_) => Word::BadFormula,
        No::Edge => Word::Edge,
        No::Table => Word::Table,
        No::Merged => Word::Merged,
        No::Big => Word::Many,
        No::Array => Word::Array,
        No::Name => Word::BadName,
    }
}

impl Page {
    fn with(d: &mut Desk, book: Book, copy: bool) -> Self {
        let mut p = Self {
            sheet: book.tabs.iter().copied().find(|t| !book.sheets[*t as usize].hidden).unwrap_or(0),
            book,
            typed: None,
            clip: None,
            view: View::new(d),
            drag: None,
            pinch: None,
            scrolled_at: 0,
            places: Vec::new(),
            copy,
            stale: false,
        };
        p.set_area();
        p.show_sheet(d, p.sheet);
        p
    }

    fn set_area(&mut self) {
        let area = Rect::new(0, TOP, 1024, self.view.bottom.top() - TOP);
        self.view.grid.resize(&self.book, self.sheet, area);
    }

    fn mark(&mut self, d: &mut Desk) {
        d.dirty.mark(Rect::new(0, TOP, 1024, self.view.bottom.top() - TOP));
    }

    /// Passa a un foglio, dove lo si era lasciato.
    fn show_sheet(&mut self, d: &mut Desk, n: u16) {
        let (g, old) = (&self.view.grid, self.sheet);
        self.places.retain(|p| p.0 != old);
        self.places.push((old, g.active, g.slide.x, g.slide.y));
        let (_, at, x, y) = self.places.iter().find(|p| p.0 == n && n != old).copied().unwrap_or((n, At::default(), 0, 0));
        self.sheet = n;
        self.view.sheet = n;
        let whole = self.book.sheets[n as usize].whole(at);
        self.view.grid.choose(&self.book, n, whole, at);
        self.view.grid.measure(&self.book, n, &mut d.t, None);
        self.view.grid.slide.stop();
        self.view.grid.slide.go(x, y);
        self.tabs(d);
        self.tell(d);
        d.redraw();
    }

    /// Le schede dei fogli.
    fn tabs(&mut self, d: &mut Desk) {
        let (mut x, mut tabs) = (0, Vec::new());
        for &sheet in self.book.tabs.iter().filter(|t| !self.book.sheets[**t as usize].hidden) {
            let name = line(&mut d.t, &self.book.sheets[sheet as usize].name, Letters::new(19), 0, 260);
            let w = (name.width() + 40).max(84);
            tabs.push(Tab { sheet, name, x, w });
            x += w;
        }
        if let Some(t) = tabs.iter().find(|t| t.sheet == self.sheet) {
            let room = self.view.tabs_area().w;
            self.view.tab_slide.limit(x + 64 - room, 0);
            let to = self.view.tab_slide.x.max(t.x + t.w + 40 - room).min(t.x);
            self.view.tab_slide.go(to, 0);
        }
        self.view.tabs = tabs;
        d.dirty.mark(TABS);
    }

    fn tongue(&self) -> Tongue {
        self.book.tongue
    }

    /// Rimette d'accordo ciò che si vede con ciò che si è scelto o scritto.
    fn tell(&mut self, d: &mut Desk) {
        self.stale = true;
        let (t, n) = (self.tongue(), self.sheet);
        let v = &mut self.view;
        v.undo = (self.book.can_undo(), self.book.can_redo());
        let home = self.typed.as_ref().map_or((n, v.grid.active), |t| t.home);
        v.name = line(&mut d.t, &name(home.1), Letters::new(19), 0, 78);
        v.grid.marks.clear();
        v.hints.clear();
        v.hint = None;
        let one = |s: &str| -> String { s.chars().map(|c| if c == '\n' { ' ' } else { c }).collect() };
        if let Some(y) = &self.typed {
            let named = y.named();
            let (mut spans, mut at) = (Vec::new(), 0);
            let text = one(&y.text);
            let mut colors: Vec<(Option<&str>, Area)> = Vec::new();
            for m in &named {
                let key = (m.sheet.as_deref(), m.area);
                let i = colors.iter().position(|c| *c == key).unwrap_or_else(|| {
                    colors.push(key);
                    colors.len() - 1
                });
                spans.push(Span { text: &text[at..m.chars.start], look: BAR, ink: 0 });
                spans.push(Span { text: &text[m.chars.clone()], look: BAR, ink: (i % MARKS.len()) as u8 + 1 });
                at = m.chars.end;
                let sheet = m.sheet.as_deref().map_or(Some(home.0), |s| self.book.tabs.iter().copied().find(|t| *self.book.sheets[*t as usize].name == *s));
                if sheet == Some(n) {
                    v.grid.marks.push((m.area, MARKS[i % MARKS.len()]));
                }
            }
            spans.push(Span { text: &text[at..], look: BAR, ink: 0 });
            v.text = flow(&mut d.t, spans, Shape::new(i32::from(i16::MAX)));
            v.caret = Some(y.text[..y.at].chars().count());
            // Ciò che si può scrivere adesso.
            let guesses = y.guesses(t, 5);
            let done = guesses.len() == 1 && y.word().is_some_and(|w| y.text[w].eq_ignore_ascii_case(guesses[0].name(t))) && y.text[y.at..].starts_with('(');
            if !guesses.is_empty() && !done {
                let widths: Vec<i32> = guesses.iter().map(|f| rusty_ui::font::SMALL.width(f.name(t).chars()) + 36).collect();
                let mut x = (1024 - widths.iter().sum::<i32>() - 8 * (widths.len() as i32 - 1)) / 2;
                for (f, w) in guesses.into_iter().zip(widths) {
                    v.hints.push((f, Button::new(Rect::new(x, v.bottom.top() - HINT, w, HINT - 8))));
                    x += w + 8;
                }
            } else if let Some((f, n)) = y.inside(t) {
                let comma = if t == Tongue::En { ", " } else { "; " };
                let open = format!("{}(", f.name(t));
                let look = Letters::new(19);
                let mut spans = alloc::vec![Span { text: &open, look, ink: Ink::TEXT }];
                let wants: Vec<&str> = f.wants(t).split(comma).collect();
                for (i, w) in wants.iter().enumerate() {
                    if i > 0 {
                        spans.push(Span { text: comma, look, ink: Ink::DIM });
                    }
                    let here = i == n || i + 1 == wants.len() && n > i;
                    spans.push(Span { text: w, look, ink: if here { HERE } else { Ink::DIM } });
                }
                spans.push(Span { text: ")", look, ink: Ink::TEXT });
                v.hint = Some(flow(&mut d.t, spans, Shape::new(i32::from(i16::MAX))));
            }
            let caret = v.text.caret(v.caret.unwrap_or(0)).x;
            let room = v.field().w;
            v.shift = v.shift.max(caret + 6 - room).min(caret).min((v.text.width() + 6 - room).max(0)).max(0);
            v.grid.knobs = y.pointed.as_ref().and_then(|p| named.iter().find(|m| m.chars == *p)).map(|m| m.area).filter(|_| !v.grid.marks.is_empty());
        } else {
            let at = v.grid.active;
            let text: String = one(&self.book.text(n, at)).chars().take(2000).collect();
            v.text = flow(&mut d.t, [Span { text: &text, look: BAR, ink: 0 }], Shape::new(i32::from(i16::MAX)));
            (v.caret, v.shift) = (None, 0);
            v.grid.knobs = Some(v.grid.chosen).filter(|a| a.to.row + 1 < ROWS && a.to.col + 1 < COLS);
        }
        self.sum(d);
        if self.view.bottom == Bottom::Panel {
            self.dress(d);
        }
        d.dirty.mark(Rect::new(0, 0, 1024, TOP));
        d.dirty.mark(TABS);
        self.mark(d);
    }

    /// Com'è la cella scelta, per il pannello.
    fn dress(&mut self, d: &mut Desk) {
        let at = self.view.grid.active;
        let s = &self.book.sheets[self.sheet as usize];
        let now = Now::new(self.book.look(self.sheet, at), !s.whole(at).single(), s.frozen != (0, 0));
        self.view.panel.tell(d, now);
    }

    /// Somma, media e quante, del pezzo scelto.
    fn sum(&mut self, d: &mut Desk) {
        let (a, t) = (self.view.grid.chosen, self.tongue());
        let had = self.view.sum.rows.is_empty();
        self.view.sum = Default::default();
        if self.typed.is_none() && self.drag.is_none() && !a.single() {
            let (mut sum, mut many, mut full) = (0.0, 0u32, 0u32);
            for (_, c) in self.book.sheets[self.sheet as usize].each(a) {
                match c.value {
                    Value::Number(v) => (sum, many, full) = (sum + v, many + 1, full + 1),
                    Value::Empty => {}
                    _ => full += 1,
                }
            }
            if full > 1 {
                let code = &self.book.look(self.sheet, self.view.grid.active).code;
                let tell = |v: f64| if &**code == "General" { plain(v, t, 8) } else { show(&Value::Number(v), code, t).0 };
                let look = Letters::new(19);
                let mut parts: Vec<(Word, String)> = Vec::new();
                if many > 0 {
                    parts.extend([(Word::Sum, tell(sum)), (Word::Mean, tell(sum / many as f64))]);
                }
                parts.push((Word::Count, format!("{full}")));
                let mut spans = Vec::new();
                for (i, (w, v)) in parts.iter().enumerate() {
                    spans.push(Span { text: if i == 0 { "" } else { "    " }, look, ink: Ink::DIM });
                    spans.push(Span { text: w.get(d.lang), look, ink: Ink::DIM });
                    spans.push(Span { text: " ", look, ink: Ink::DIM });
                    spans.push(Span { text: v, look, ink: Ink::TEXT });
                }
                let f = flow(&mut d.t, spans, Shape::new(i32::from(i16::MAX)));
                if f.width() < 440 {
                    self.view.sum = f;
                }
            }
        }
        if had != self.view.sum.rows.is_empty() {
            self.tabs(d);
        }
    }

    fn say(&mut self, d: &mut Desk, what: &str, ink: u8) {
        self.view.note = Some(line(&mut d.t, what, Letters::new(19), ink, 960));
        self.mark(d);
    }

    fn refuse(&mut self, d: &mut Desk, w: Word) {
        self.say(d, w.get(d.lang), Ink::ERROR);
    }

    fn choose(&mut self, d: &mut Desk, a: Area, active: At) {
        let whole = self.book.sheets[self.sheet as usize].whole(active);
        // Le celle unite si prendono intere.
        self.view.grid.choose(&self.book, self.sheet, a.with(&whole), active);
        self.set_strip(d, false);
        self.tell(d);
    }

    fn go_to(&mut self, d: &mut Desk, at: At) {
        self.choose(d, Area::one(at), at);
        self.reveal();
    }

    /// Ciò che si sta facendo resta in vista, anche sopra ai suggerimenti.
    fn reveal(&mut self) {
        let low = if self.typed.is_some() { HINT } else { 0 };
        self.view.grid.reveal(&self.book, self.sheet, self.view.grid.active, low);
        self.stale = true;
    }

    /// Il libro è cambiato, in queste righe.
    fn changed(&mut self, d: &mut Desk, rows: Option<(u32, u32)>) {
        self.view.grid.measure(&self.book, self.sheet, &mut d.t, rows);
        self.tell(d);
    }

    fn try_it(&mut self, d: &mut Desk, done: Result<(), No>) -> bool {
        match done {
            Ok(()) => {
                let a = self.view.grid.chosen;
                let rows = (a.to.row - a.from.row < 1000).then_some((a.from.row, a.to.row));
                self.changed(d, rows);
                true
            }
            Err(n) => {
                self.refuse(d, why(n));
                false
            }
        }
    }

    fn set_bottom(&mut self, d: &mut Desk, to: Bottom) {
        let v = &mut self.view;
        if v.bottom == to {
            return;
        }
        v.keyboard.reset(&mut d.dirty);
        v.keyboard.set_ready(true, &mut d.dirty);
        v.panel.cancel(&mut d.dirty);
        v.pad.cancel(&mut d.dirty);
        v.functions.cancel(&mut d.dirty);
        v.bottom = to;
        self.set_area();
        self.set_strip(d, false);
        if to != Bottom::Nothing {
            self.reveal();
        }
        self.tell(d);
        d.redraw();
    }

    /// Comincia a scrivere nella cella scelta: da capo, o da ciò che c'è.
    fn write(&mut self, text: Option<&str>) -> &mut Typed {
        if self.typed.is_none() {
            let home = (self.sheet, self.book.sheets[self.sheet as usize].whole(self.view.grid.active).from);
            let text = text.map_or_else(|| self.book.text(home.0, home.1), String::from);
            self.view.strip.clear();
            self.view.shift = 0;
            self.typed = Some(Typed::new(text, home));
        }
        self.typed.get_or_insert_with(|| Typed::new(String::new(), (0, At::default())))
    }

    /// Finisce di scrivere, e passa alla cella accanto. `false` se non si può.
    fn commit(&mut self, d: &mut Desk, (rows, cols): (i32, i32)) -> bool {
        if let Some(y) = &self.typed {
            let (home, text) = (y.home, y.closed());
            self.book.now = now();
            let since = self.book.edits();
            match self.book.enter(home.0, home.1, &text) {
                Err(no) => {
                    if let (No::Formula(w), Some(y)) = (no, &mut self.typed) {
                        // Il cursore va dove la formula smette di avere senso: dopo l'uguale.
                        let at = (w.0 + 1).min(y.text.len());
                        y.at = (0..=at).rev().find(|i| y.text.is_char_boundary(*i)).unwrap_or(0);
                        y.pointed = None;
                    }
                    self.tell(d);
                    self.refuse(d, why(no));
                    return false;
                }
                Ok(()) => {
                    self.typed = None;
                    self.widen(d, home);
                    self.book.join(since);
                    if home.0 != self.sheet {
                        self.show_sheet(d, home.0);
                    }
                    self.view.grid.choose(&self.book, self.sheet, Area::one(home.1), home.1);
                    self.changed(d, Some((home.1.row, home.1.row)));
                }
            }
        }
        let to = self.view.grid.next(&self.book, self.sheet, self.view.grid.active, rows, cols);
        self.go_to(d, to);
        true
    }

    /// Un numero appena scritto che non ci sta allarga la sua colonna, se nessuno ne ha scelto la larghezza.
    fn widen(&mut self, d: &mut Desk, (n, at): (u16, At)) {
        let s = &self.book.sheets[n as usize];
        if s.col(at.col).size == 0.0 && matches!(s.value(at), Value::Number(_)) && s.whole(at).single() {
            let w = self.view.grid.fit_one(&self.book, n, &mut d.t, at);
            if w > s.width {
                // Una larghezza non può non riuscire.
                _ = self.book.resize(n, false, at.col as u32, at.col as u32, &|b| b.size = w);
            }
        }
    }

    fn give_up(&mut self, d: &mut Desk) {
        if let Some(y) = self.typed.take() {
            if y.home.0 != self.sheet {
                self.show_sheet(d, y.home.0);
            }
            self.go_to(d, y.home.1);
        }
    }

    fn press(&mut self, d: &mut Desk, k: Press) {
        let t = self.tongue();
        match k {
            Press::Char(c) => self.write(Some("")).put(c.encode_utf8(&mut [0; 4])),
            Press::Back if self.typed.is_none() => return self.act(d, Do::Clear),
            Press::Back => self.write(None).back(),
            Press::Letters => return self.set_bottom(d, Bottom::Keys),
            Press::Functions => return self.set_bottom(d, Bottom::Functions),
            Press::Sum => self.add_up(t),
            Press::Down | Press::Right => {
                self.commit(d, if k == Press::Down { (1, 0) } else { (0, 1) });
                return;
            }
        }
        self.set_strip(d, false);
        self.tell(d);
        self.reveal();
    }

    /// La somma dei numeri che stanno sopra, o a sinistra.
    fn add_up(&mut self, t: Tongue) {
        let sum = rusty_calc::func::Func::find("SUM", Tongue::En);
        let Some(sum) = sum else { return };
        if self.typed.is_some() {
            return self.write(None).take(sum, t);
        }
        let (at, chosen) = (self.view.grid.active, self.view.grid.chosen);
        let s = &self.book.sheets[self.sheet as usize];
        let number = |a: At| matches!(s.value(a), Value::Number(_));
        let reach = |step: &dyn Fn(At) -> Option<At>| {
            let (mut last, mut first) = (None, None);
            let mut a = step(at);
            while let Some(x) = a.filter(|x| number(*x)) {
                last = last.or(Some(x));
                first = Some(x);
                a = step(x);
            }
            first.zip(last).map(|(a, b)| Area::new(a, b))
        };
        let up = reach(&|a| a.row.checked_sub(1).map(|r| At::new(r, a.col)));
        let left = reach(&|a| a.col.checked_sub(1).map(|c| At::new(a.row, c)));
        let what = up.filter(|u| u.rows() > 1 || left.is_none()).or(left);
        // Con un pezzo di colonna scelto, la somma va sotto.
        let below = (chosen.rows() > 1 && chosen.cols() == 1 && chosen.to.row + 1 < ROWS).then(|| At::new(chosen.to.row + 1, chosen.from.col)).filter(|b| *s.value(*b) == Value::Empty);
        let what = if let Some(b) = below {
            self.view.grid.choose(&self.book, self.sheet, Area::one(b), b);
            Some(chosen)
        } else {
            what
        };
        let y = self.write(Some("="));
        y.take(sum, t);
        if let Some(a) = what {
            y.point(None, a);
        }
    }

    fn key(&mut self, d: &mut Desk, e: KeyEvent) {
        if let Some((ask, f)) = &mut self.view.ask {
            match e {
                KeyEvent::Char(c) => f.push(c, &mut d.dirty),
                KeyEvent::Backspace => f.pop(&mut d.dirty),
                KeyEvent::Enter => {
                    let (ask, text) = (*ask, String::from(f.text()));
                    return self.answer(d, ask, &text);
                }
            }
            return;
        }
        self.press(
            d,
            match e {
                KeyEvent::Char(c) => Press::Char(c),
                KeyEvent::Backspace => Press::Back,
                KeyEvent::Enter => Press::Down,
            },
        );
    }

    fn set_ask(&mut self, d: &mut Desk, ask: Option<(Ask, &str)>) {
        self.view.ask = None;
        if let Some((ask, text)) = ask {
            let mut f = TextField::new(Rect::new(96, 12, 532, 60));
            f.reveal();
            text.chars().for_each(|c| f.push(c, &mut d.dirty));
            self.view.ask = Some((ask, f));
            self.set_bottom(d, Bottom::Keys);
        } else {
            self.set_bottom(d, Bottom::Nothing);
        }
        d.redraw();
    }

    fn answer(&mut self, d: &mut Desk, ask: Ask, text: &str) {
        match ask {
            Ask::Rename(n) => match self.book.rename_sheet(n, text) {
                Ok(()) => {
                    self.set_ask(d, None);
                    self.tabs(d);
                    self.changed(d, None);
                }
                Err(no) => self.refuse(d, why(no)),
            },
            Ask::Find => match self.find(text) {
                Some(at) => self.go_to(d, at),
                None => self.refuse(d, Word::NotThere),
            },
        }
    }

    /// La prossima cella che mostra un testo, dopo quella scelta, e poi da capo.
    fn find(&self, text: &str) -> Option<At> {
        let low = text.to_lowercase();
        if low.is_empty() {
            return None;
        }
        let (s, from) = (&self.book.sheets[self.sheet as usize], self.view.grid.active);
        let has = |a: At, v: &Value| match v {
            Value::Empty => false,
            Value::Text(x) => x.to_lowercase().contains(&low),
            _ => self.book.shown(self.sheet, a).0.to_lowercase().contains(&low),
        };
        let all = |a: Area| s.each(a).filter(move |(at, _)| *at != from);
        let (first, last) = (At::default(), At::new(ROWS - 1, COLS - 1));
        all(Area { from: At::new(from.row, 0), to: last }).filter(|(a, _)| *a > from).chain(all(Area { from: first, to: At::new(from.row, COLS - 1) }).filter(|(a, _)| *a < from)).find(|(a, c)| has(*a, &c.value)).map(|f| f.0)
    }

    /// Mostra, o toglie, ciò che si può fare del pezzo scelto.
    fn set_strip(&mut self, d: &mut Desk, on: bool) {
        if !on {
            if !self.view.strip.is_empty() {
                self.view.strip.clear();
                self.mark(d);
            }
            return;
        }
        let a = self.view.grid.chosen;
        let (cols, rows) = (a.to.row + 1 == ROWS, a.to.col + 1 == COLS);
        let mut list = alloc::vec![Do::Copy, Do::Cut];
        list.extend(self.clip.as_ref().map(|_| Do::Paste));
        if cols != rows {
            let s = &self.book.sheets[self.sheet as usize];
            let hidden = if rows { s.between(a.from.row, a.to.row).iter().any(|r| r.look.hidden) } else { s.cols.iter().any(|c| c.look.hidden && c.from <= a.to.col && c.to >= a.from.col) };
            list.extend([Do::Insert, Do::Delete, Do::Clear, if hidden { Do::Show } else { Do::Hide }, Do::Fit]);
        } else {
            list.push(Do::Clear);
            if !a.single() && !cols {
                list.push(Do::Fill);
            }
            if a.rows() > 1 && !cols {
                list.extend([Do::Up, Do::Down]);
            }
        }
        self.lay_strip(d, &list);
    }

    fn lay_strip(&mut self, d: &mut Desk, list: &[Do]) {
        const W: i32 = 186;
        let view = self.view.grid.area;
        let rows = list.len().div_ceil(5) as i32;
        let h = rows * 64 - 8;
        // In fondo, o in cima se in fondo c'è ciò che si è scelto.
        let chosen = self.view.grid.rect(Area::one(self.view.grid.active));
        let low = view.bottom() - h - 16;
        let y = if chosen.bottom() > low - 16 && chosen.y - HEAD - 24 > view.y + h { view.y + HEAD + 12 } else { low };
        let each = list.len().div_ceil(rows.max(1) as usize).max(1);
        self.view.strip = list
            .chunks(each)
            .enumerate()
            .flat_map(|(r, line)| {
                let x = (1024 - each as i32 * (W + 8) + 8) / 2;
                line.iter().enumerate().map(move |(i, w)| (*w, Button::new(Rect::new(x + i as i32 * (W + 8), y + r as i32 * 64, W, 56))))
            })
            .collect();
        self.mark(d);
    }

    fn act(&mut self, d: &mut Desk, what: Do) {
        let (n, a, at, since) = (self.sheet, self.view.grid.chosen, self.view.grid.active, self.book.edits());
        self.set_strip(d, false);
        let rows = a.to.col + 1 == COLS;
        let (from, to) = if rows { (a.from.row, a.to.row) } else { (a.from.col as u32, a.to.col as u32) };
        let done = match what {
            Do::Copy | Do::Cut => match self.book.copy(n, a, what == Do::Cut) {
                Ok(c) => {
                    self.clip = Some(c);
                    return;
                }
                Err(e) => Err(e),
            },
            Do::Paste => {
                let Some(c) = self.clip.take() else { return };
                let done = self.book.paste(&c, n, a);
                if !c.cut || done.is_err() {
                    self.clip = Some(c);
                }
                done.map(|to| {
                    self.view.grid.choose(&self.book, n, to, to.from);
                })
            }
            Do::Clear => self.book.clear(n, a),
            Do::Fill => self.fill(a),
            Do::Up | Do::Down => {
                let a = self.without_titles(a, at.col);
                self.book.sort(n, a, at.col, what == Do::Down)
            }
            Do::Insert | Do::Delete => {
                let count = (to - from + 1) as i32;
                let done = self.book.lines_at(n, rows, from, if what == Do::Insert { count } else { -count });
                if done.is_ok() {
                    return self.changed(d, None);
                }
                done
            }
            Do::Hide | Do::Show => self.book.resize(n, rows, from, to, &|b| b.hidden = what == Do::Hide),
            Do::Fit if rows => self.book.resize(n, true, from, to, &|b| b.size = 0.0),
            Do::Fit => (from as u16..=(to as u16).min(from as u16 + FITS)).try_for_each(|c| {
                let w = self.view.grid.fit(&self.book, n, &mut d.t, c);
                if w > 0.0 { self.book.resize(n, false, c as u32, c as u32, &|b| b.size = w) } else { Ok(()) }
            }),
            Do::Rename => {
                let name = self.book.sheets[n as usize].name.clone();
                return self.set_ask(d, Some((Ask::Rename(n), &name)));
            }
            Do::Before | Do::After => {
                let i = self.book.tabs.iter().position(|t| *t == n).unwrap_or(0);
                self.book.move_sheet(n, if what == Do::After { i + 1 } else { i.saturating_sub(1) });
                self.tabs(d);
                self.tell(d);
                return self.sheet_strip(d);
            }
            Do::Drop => {
                let seen: Vec<u16> = self.view.tabs.iter().map(|t| t.sheet).collect();
                let i = seen.iter().position(|t| *t == n).unwrap_or(0);
                if !self.book.drop_sheet(n) {
                    return self.refuse(d, Word::Last);
                }
                let next = seen.get(i + 1).or(i.checked_sub(1).and_then(|i| seen.get(i))).copied().unwrap_or(0);
                return self.show_sheet(d, next);
            }
        };
        self.book.join(since);
        if self.try_it(d, done) && matches!(what, Do::Up | Do::Down | Do::Paste) {
            self.changed(d, None);
        }
    }

    /// Le celle già scritte continuano in quelle vuote; se non ce ne sono, la prima riga si ripete.
    fn fill(&mut self, a: Area) -> Result<(), No> {
        let s = &self.book.sheets[self.sheet as usize];
        let full = |line: Area| s.each(line).any(|(_, c)| c.value != Value::Empty);
        if a.rows() > 1 {
            let row = |r: u32| Area { from: At::new(r, a.from.col), to: At::new(r, a.to.col) };
            let n = (a.from.row..=a.to.row).take_while(|r| full(row(*r))).count() as u32;
            let last = if n == 0 || n as usize == a.rows() { a.from.row } else { a.from.row + n - 1 };
            return self.book.fill(self.sheet, Area { to: At::new(last, a.to.col), ..a }, a);
        }
        let col = |c: u16| Area { from: At::new(a.from.row, c), to: At::new(a.from.row, c) };
        let n = (a.from.col..=a.to.col).take_while(|c| full(col(*c))).count() as u16;
        let last = if n == 0 || n as usize == a.cols() { a.from.col } else { a.from.col + n - 1 };
        self.book.fill(self.sheet, Area { to: At::new(a.to.row, last), ..a }, a)
    }

    /// Una prima riga di titoli, sopra a una colonna che non è di testi, resta dov'è.
    fn without_titles(&self, a: Area, col: u16) -> Area {
        let s = &self.book.sheets[self.sheet as usize];
        let text = |r: u32, c: u16| matches!(s.value(At::new(r, c)), Value::Text(_));
        let titles = a.rows() > 2 && (a.from.col..=a.to.col).all(|c| text(a.from.row, c)) && !text(a.from.row + 1, col);
        if titles { Area { from: At::new(a.from.row + 1, a.from.col), ..a } } else { a }
    }

    fn sheet_strip(&mut self, d: &mut Desk) {
        self.lay_strip(d, &[Do::Rename, Do::Before, Do::After, Do::Drop]);
    }

    /// Un tasto del pannello.
    fn paint_with(&mut self, d: &mut Desk, k: Key, now: Now) -> Act {
        let (n, a, at) = (self.sheet, self.view.grid.chosen, self.view.grid.active);
        if let Some(change) = k.change(now, self.tongue()) {
            let done = self.book.restyle(n, a, &change);
            self.try_it(d, done);
        } else if let Some((sides, inside, side)) = k.sides() {
            let done = self.edge(a, sides, inside, side);
            self.try_it(d, done);
        } else {
            match k {
                Key::Merge => {
                    let done = self.book.merge(n, a);
                    self.try_it(d, done);
                }
                Key::Freeze => {
                    let s = &self.book.sheets[n as usize];
                    let to = match (s.frozen, (at.row, at.col)) {
                        ((0, 0), (0, 0)) => (1, 0),
                        ((0, 0), to) => to,
                        _ => (0, 0),
                    };
                    self.book.freeze(n, to.0, to.1);
                    self.changed(d, Some((at.row, at.row)));
                }
                Key::Csv => return Act::Export(".csv", self.book.to_csv(n)),
                _ => {}
            }
        }
        Act::Nothing
    }

    /// I bordi di un riquadro: solo di fuori, o anche dentro. Una cella per lato, perché ognuna ha i suoi.
    fn edge(&mut self, a: Area, sides: [bool; 4], inside: bool, side: rusty_calc::Side) -> Result<(), No> {
        let n = self.sheet;
        if inside {
            return self.book.restyle(n, a, &|l: &mut Look| l.sides = [side; 4]);
        }
        let (f, t, since) = (a.from, a.to, self.book.edits());
        let lines = [Area { from: f, to: At::new(t.row, f.col) }, Area { from: At::new(f.row, t.col), to: t }, Area { from: f, to: At::new(f.row, t.col) }, Area { from: At::new(t.row, f.col), to: t }];
        for (i, line) in lines.into_iter().enumerate().filter(|(i, _)| sides[*i]) {
            self.book.restyle(n, line, &|l: &mut Look| l.sides[i] = side)?;
        }
        self.book.join(since);
        Ok(())
    }

    fn tool(&mut self, d: &mut Desk, t: Tool) -> Act {
        let typing = self.typed.is_some();
        match t {
            Tool::Back | Tool::Save => {
                if typing && !self.commit(d, (0, 0)) {
                    return Act::Nothing;
                }
                return if t == Tool::Back { Act::Back } else { Act::Save };
            }
            Tool::Undo if typing => self.give_up(d),
            Tool::Redo if typing => {}
            Tool::Undo | Tool::Redo => {
                let to = if t == Tool::Undo { self.book.undo() } else { self.book.redo() };
                if let Some((n, a)) = to {
                    let n = if self.book.gone(n) { self.book.tabs[0] } else { n };
                    self.show_sheet_at(d, n, a);
                }
            }
            Tool::Search => {
                let on = self.view.ask.is_none();
                self.set_ask(d, on.then_some((Ask::Find, "")));
            }
            Tool::Keys => {
                self.view.ask = None;
                let to = match self.view.bottom {
                    Bottom::Pad => Bottom::Nothing,
                    _ => Bottom::Pad,
                };
                self.set_bottom(d, to);
                d.redraw();
            }
            Tool::Look => {
                if typing && !self.commit(d, (0, 0)) {
                    return Act::Nothing;
                }
                self.view.ask = None;
                let to = if self.view.bottom == Bottom::Panel { Bottom::Nothing } else { Bottom::Panel };
                self.set_bottom(d, to);
                d.redraw();
            }
        }
        Act::Nothing
    }

    fn show_sheet_at(&mut self, d: &mut Desk, n: u16, a: Area) {
        if n != self.sheet {
            self.show_sheet(d, n);
        }
        self.view.grid.choose(&self.book, n, a, a.from);
        self.set_strip(d, false);
        self.tabs(d);
        self.changed(d, None);
        self.reveal();
    }

    fn tab_at(&self, x: i32) -> Option<Option<u16>> {
        let x = x + self.view.tab_slide.x;
        let end = self.view.tabs.last().map_or(0, |t| t.x + t.w);
        if (end..end + 64).contains(&x) {
            return Some(None);
        }
        self.view.tabs.iter().find(|t| (t.x..t.x + t.w).contains(&x)).map(|t| Some(t.sheet))
    }

    /// Un tocco sulla griglia.
    fn tap(&mut self, d: &mut Desk, (x, y): (i32, i32), twice: bool) {
        let t = self.tongue();
        let hit = self.view.grid.hit(x, y);
        let area = match hit {
            Hit::Cell(a) => Area::one(a),
            Hit::Col(c) => Area { from: At::new(0, c), to: At::new(ROWS - 1, c) },
            Hit::Row(r) => Area { from: At::new(r, 0), to: At::new(r, COLS - 1) },
            Hit::Corner => Area { from: At::default(), to: At::new(ROWS - 1, COLS - 1) },
            Hit::Out => return,
        };
        if let Some(y) = self.typed.as_mut().filter(|y| y.points(t) && hit != Hit::Corner) {
            let home = y.home.0;
            let a = area.with(&self.book.sheets[self.sheet as usize].whole(area.from));
            y.point((home != self.sheet).then(|| &*self.book.sheets[self.sheet as usize].name), if area.single() { a } else { area });
            self.tell(d);
            return;
        }
        if self.typed.is_some() && !self.commit(d, (0, 0)) {
            return;
        }
        if self.view.ask.is_some() {
            self.set_ask(d, None);
        }
        if let Hit::Cell(at) = hit {
            let again = self.book.sheets[self.sheet as usize].whole(at).has(self.view.grid.active);
            if twice && again {
                let long = matches!(self.book.value(self.sheet, at), Value::Text(_)) && !self.book.text(self.sheet, at).starts_with('=');
                self.write(None);
                self.set_bottom(d, if long { Bottom::Keys } else { Bottom::Pad });
                self.tell(d);
                return self.reveal();
            }
            let had = !self.view.strip.is_empty();
            let inside = self.view.grid.chosen.has(at);
            if !inside || self.view.grid.chosen.single() && !again {
                self.choose(d, Area::one(at), at);
            } else if again && !twice {
                // Toccando di nuovo ciò che si è scelto, si vede che cosa se ne può fare.
                self.set_strip(d, !had);
            } else {
                self.choose(d, Area::one(at), at);
            }
        } else {
            self.choose(d, area, if hit == Hit::Corner { At::default() } else { At::new(area.from.row, area.from.col) });
            self.set_strip(d, true);
        }
    }

    /// Un dito che trascina un angolo.
    fn pull(&mut self, d: &mut Desk) {
        let Some(Drag::Knob { still, off, at }) = self.drag else { return };
        let g = &self.view.grid;
        let to = g.cell(at.0 + off.0, (at.1 + off.1).clamp(g.area.y + HEAD, g.area.bottom() - 1));
        let a = Area::new(still, to);
        if let Some(y) = &mut self.typed {
            let home = y.home.0;
            y.point((home != self.sheet).then(|| &*self.book.sheets[self.sheet as usize].name), a);
        } else {
            let s = &self.book.sheets[self.sheet as usize];
            let a = a.with(&s.whole(still)).with(&s.whole(to));
            let active = if a.has(g.active) { g.active } else { still };
            self.view.grid.choose(&self.book, self.sheet, a, active);
        }
        self.tell(d);
    }

    /// Un dito che si appoggia dove c'è qualcosa da trascinare.
    fn grab(&mut self, d: &mut Desk, x: i32, y: i32) -> bool {
        let g = &self.view.grid;
        let near = |r: &Rect| (r.x + r.w / 2 - x).pow(2) + (r.y + r.h / 2 - y).pow(2);
        if let Some((_, rows)) = g.handle().filter(|(r, _)| near(r) < 36 * 36 && self.typed.is_none()) {
            let a = g.chosen;
            let (from, to) = if rows { (a.from.row, a.to.row) } else { (a.from.col as u32, a.to.col as u32) };
            self.drag = Some(Drag::Size { rows, from, to, start: if rows { y } else { x }, size: g.size(rows, to) });
            self.set_strip(d, false);
            return true;
        }
        match g.hit(x, y) {
            // Dalle colonne già scelte se ne prendono altre accanto.
            Hit::Col(c) if g.chosen.to.row + 1 == ROWS && g.chosen.has(At::new(0, c)) && g.chosen.to.col + 1 < COLS => {
                self.drag = Some(Drag::Head { rows: false, from: g.chosen.from.col as u32 });
                return true;
            }
            Hit::Row(r) if g.chosen.to.col + 1 == COLS && g.chosen.has(At::new(r, 0)) && g.chosen.to.row + 1 < ROWS => {
                self.drag = Some(Drag::Head { rows: true, from: g.chosen.from.row });
                return true;
            }
            _ => {}
        }
        let Some((r, last)) = g.knobs().filter(|(r, _)| near(r) < 30 * 30).min_by_key(|(r, _)| near(r)) else { return false };
        let Some(a) = g.knobs else { return false };
        let (still, off) = if last { (a.from, -14) } else { (a.to, 14) };
        self.drag = Some(Drag::Knob { still, off: (r.x + r.w / 2 - x + off, r.y + r.h / 2 - y + off), at: (x, y) });
        self.set_strip(d, false);
        true
    }

    fn dragged(&mut self, d: &mut Desk, g: Gesture) {
        match (&mut self.drag, g) {
            (Some(Drag::Knob { at, .. }), Gesture::Move { x, y }) => {
                *at = (x, y);
                self.pull(d);
            }
            (Some(Drag::Size { rows, start, size, .. }), Gesture::Move { x, y }) => {
                // Di quanto si muove il dito, di tanto cambia la misura.
                let by = (if *rows { y } else { x } - *start).max(4 - *size);
                (*size, *start) = (*size + by, *start + by);
                let (rows, size) = (*rows, *size);
                self.guide(d, rows, size);
            }
            (Some(Drag::Head { rows, from }), Gesture::Move { x, y }) => {
                let (rows, from) = (*rows, *from);
                let at = self.view.grid.cell(x, y);
                let a = if rows { Area { from: At::new(from.min(at.row), 0), to: At::new(from.max(at.row), COLS - 1) } } else { Area { from: At::new(0, at.col.min(from as u16)), to: At::new(ROWS - 1, at.col.max(from as u16)) } };
                if a != self.view.grid.chosen {
                    self.view.grid.choose(&self.book, self.sheet, a, a.from);
                    self.set_strip(d, false);
                    self.tell(d);
                }
            }
            (_, Gesture::Up) => {
                let drag = self.drag.take();
                self.view.guide = None;
                if let Some(Drag::Size { rows, from, to, size, .. }) = drag {
                    self.resized(d, rows, (from, to), size);
                }
                self.tell(d);
                if self.typed.is_none() && !matches!(drag, Some(Drag::Size { .. })) {
                    self.set_strip(d, !self.view.grid.chosen.single());
                }
            }
            _ => {}
        }
    }

    fn resized(&mut self, d: &mut Desk, rows: bool, (from, to): (u32, u32), size: i32) {
        let points = self.view.grid.points(size.max(4));
        let done = self.book.resize(self.sheet, rows, from, to, &|b| {
            b.size = if rows { points } else { chars(points) };
            b.hidden = false;
        });
        self.try_it(d, done);
    }
}

impl Paper for Page {
    type Pane = View;
    const TITLE: &'static str = "Rusty-Xc3l";
    const NEW: (&'static str, &'static str) = ("Nuovo", "New");
    const ENDING: &'static str = ".xlsx";
    const MOST: usize = 5 << 20;

    fn blank(d: &mut Desk) -> Self {
        let mut p = Self::with(d, Book::blank(tongue(d.lang), now()), false);
        p.set_bottom(d, Bottom::Pad);
        p
    }

    fn open(d: &mut Desk, bytes: Vec<u8>) -> Result<Self, &'static str> {
        let old = bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]);
        let zip = bytes.starts_with(b"PK");
        let t = tongue(d.lang);
        let book = if zip || old { Book::open(bytes, t, now()) } else { Book::from_csv(&bytes, t, now()) };
        let copy = !zip || book.as_ref().is_ok_and(Book::template);
        book.map(|b| Self::with(d, b, copy)).map_err(|e| {
            let w = match e {
                _ if old => Word::Old,
                Trouble::Locked => Word::Locked,
                Trouble::Big => Word::Big,
                Trouble::Not | Trouble::Old | Trouble::Unknown => Word::NotOne,
                Trouble::Broken => Word::Broken,
            };
            w.get(d.lang)
        })
    }

    fn save(&mut self) -> Vec<u8> {
        self.book.save()
    }

    fn edits(&self) -> u32 {
        // Ciò che si sta scrivendo è già una modifica.
        self.book.edits().wrapping_mul(2).wrapping_add(self.typed.is_some() as u32)
    }

    fn name(&self, d: &Desk) -> String {
        Word::Untitled.get(d.lang).into()
    }

    fn copy(&self) -> bool {
        self.copy
    }

    fn place(&self) -> String {
        let g = &self.view.grid;
        let i = self.book.tabs.iter().position(|t| *t == self.sheet).unwrap_or(0);
        let first = g.first();
        format!("{i}:{}:{}:{}:{}:{}", g.active.row, g.active.col, first.row, first.col, g.zoom)
    }

    fn go(&mut self, d: &mut Desk, place: &str) {
        let n: Vec<u32> = place.split(':').filter_map(|n| n.parse().ok()).collect();
        let [tab, row, col, top, left, zoom] = n[..] else { return };
        // Se il file è cambiato altrove il segno può cadere fuori: si va dove si può.
        let Some(&sheet) = self.book.tabs.get(tab as usize).filter(|t| !self.book.sheets[**t as usize].hidden) else { return };
        let at = |r: u32, c: u32| At::new(r.min(ROWS - 1), c.min(COLS as u32 - 1) as u16);
        self.view.grid.zoom = (zoom as usize).min(ZOOMS.len() - 1);
        self.show_sheet(d, sheet);
        self.go_to(d, at(row, col));
        self.view.grid.put_first(at(top, left));
        self.stale = true;
    }

    fn told(&mut self, d: &mut Desk, what: &str) {
        self.say(d, what, Ink::TEXT);
    }

    fn touch(&mut self, d: &mut Desk, g: Gesture, t: u64) -> Act {
        if matches!(g, Gesture::Down { .. }) && self.view.note.take().is_some() {
            self.mark(d);
        }
        if self.drag.is_some() {
            self.dragged(d, g);
            return Act::Nothing;
        }
        let mut hit = None;
        for (i, b) in self.view.tools.iter_mut().enumerate() {
            if b.touch(g, &mut d.dirty) {
                hit = Some(TOOLS[i].0);
            }
        }
        if let Some(t) = hit.filter(|t| self.view.there(*t)) {
            return self.tool(d, t);
        }
        // Ciò che sta sopra alla griglia sente per primo.
        let mut over = false;
        let (mut done, mut taken) = (None, None);
        let down = |r: Rect| matches!(g, Gesture::Down { x, y } if r.contains(x, y));
        for (w, b) in &mut self.view.strip {
            over |= down(b.rect.inset(-8));
            if b.touch(g, &mut d.dirty) {
                done = Some(*w);
            }
        }
        for (f, b) in &mut self.view.hints {
            over |= down(b.rect);
            if b.touch(g, &mut d.dirty) {
                taken = Some(*f);
            }
        }
        if let Some(w) = done {
            self.act(d, w);
            return Act::Nothing;
        }
        if let Some(f) = taken {
            let t = self.tongue();
            self.write(None).take(f, t);
            self.tell(d);
            return Act::Nothing;
        }
        if over {
            return Act::Nothing;
        }
        match self.view.bottom {
            Bottom::Pad => {
                if let Some(k) = self.view.pad.touch(g, t, d.lang, &mut d.dirty) {
                    self.press(d, k);
                }
            }
            Bottom::Keys => {
                if let Some(e) = self.view.keyboard.touch(g, t, &mut d.dirty) {
                    self.key(d, e);
                }
            }
            Bottom::Panel => {
                if let Some((k, now)) = self.view.panel.touch(g, &mut d.dirty) {
                    return self.paint_with(d, k, now);
                }
            }
            Bottom::Functions => {
                if let Some(i) = self.view.functions.touch(g, t, &mut d.dirty) {
                    let (f, t) = (self.view.order[i], self.tongue());
                    self.write(Some("")).take(f, t);
                    self.set_bottom(d, Bottom::Pad);
                }
            }
            Bottom::Nothing => match self.view.tab_slide.touch(g, self.view.tabs_area(), t) {
                Felt::Moved => d.dirty.mark(TABS),
                Felt::Tap { x, .. } => match self.tab_at(x) {
                    Some(None) if self.typed.is_none() => {
                        let n = self.book.add_sheet();
                        self.show_sheet(d, n);
                    }
                    Some(Some(n)) if n != self.sheet => {
                        self.set_strip(d, false);
                        self.show_sheet(d, n);
                    }
                    Some(Some(_)) if self.typed.is_none() => {
                        if self.view.strip.first().is_some_and(|s| s.0 == Do::Rename) {
                            self.set_strip(d, false);
                        } else {
                            self.sheet_strip(d);
                        }
                    }
                    _ => {}
                },
                Felt::Nothing => {}
            },
        }
        if let Gesture::Down { x, y } = g {
            if self.view.ask.is_none() && self.view.bar().contains(x, y) {
                // Si scrive dove si tocca.
                let f = self.view.field();
                let n = self.view.text.hit(x - f.x + self.view.shift, self.view.text.height / 2);
                let typing = self.typed.is_some();
                let y = self.write(None);
                y.at = y.text.char_indices().nth(n).map_or(y.text.len(), |c| c.0);
                y.pointed = None;
                let letters = !y.text.is_empty() && !y.formula() && !y.text.starts_with(|c: char| c.is_ascii_digit());
                if !typing && !matches!(self.view.bottom, Bottom::Pad | Bottom::Keys) {
                    self.set_bottom(d, if letters { Bottom::Keys } else { Bottom::Pad });
                }
                self.tell(d);
                return Act::Nothing;
            }
            if self.view.grid.area.contains(x, y) && self.grab(d, x, y) {
                return Act::Nothing;
            }
        }
        let area = self.view.grid.area;
        match self.view.grid.slide.touch(g, area, t) {
            Felt::Moved => {
                self.scrolled_at = t;
                self.set_strip(d, false);
                self.stale = true;
                self.mark(d);
            }
            Felt::Tap { x, y, twice } => self.tap(d, (x, y), twice),
            Felt::Nothing => {}
        }
        Act::Nothing
    }

    fn pinch(&mut self, d: &mut Desk, f: &TouchState, _t: u64) -> bool {
        if f.count < 2 {
            self.pinch = None;
            return true;
        }
        let [a, b] = [f.points[0], f.points[1]].map(|p| (p.x as i32, p.y as i32));
        let (dx, dy) = ((a.0 - b.0) as f32, (a.1 - b.1) as f32);
        let apart = (dx * dx + dy * dy).max(1600.0);
        self.view.grid.slide.stop();
        self.drag = None;
        let (first, zoom) = *self.pinch.get_or_insert((apart, self.view.grid.zoom));
        // Le grandezze sono poche e fisse: le lettere restano nitide, e quelle già disegnate servono ancora.
        // Si confrontano i quadrati, e non serve la radice.
        let want = (ZOOMS[zoom] * ZOOMS[zoom]) as f32 * apart / first;
        let away = |z: &i32| ((*z * *z) as f32 / want).max(want / (*z * *z) as f32);
        let to = (0..ZOOMS.len()).min_by(|i, j| away(&ZOOMS[*i]).total_cmp(&away(&ZOOMS[*j]))).unwrap_or(zoom);
        if to != self.view.grid.zoom {
            self.view.grid.rezoom(&self.book, self.sheet, &mut d.t, to, ((a.0 + b.0) / 2, (a.1 + b.1) / 2));
            self.set_strip(d, false);
            self.stale = true;
            self.mark(d);
        }
        true
    }

    fn typing(&self) -> bool {
        matches!(self.view.bottom, Bottom::Pad | Bottom::Keys)
    }

    fn tick(&mut self, d: &mut Desk, t: u64) -> u64 {
        let mut next = u64::MAX;
        match self.view.bottom {
            Bottom::Keys => {
                if let Some(e) = self.view.keyboard.tick(t) {
                    self.key(d, e);
                }
                next = next.min(self.view.keyboard.repeats_at().unwrap_or(u64::MAX));
            }
            Bottom::Pad => {
                if let Some(k) = self.view.pad.tick(t) {
                    // Tenendo premuto si cancella ciò che si scrive, non le celle.
                    if self.typed.is_some() {
                        self.press(d, k);
                    }
                }
                next = next.min(self.view.pad.repeats_at().unwrap_or(u64::MAX));
            }
            Bottom::Functions => {
                self.view.functions.tick(t, &mut d.dirty);
                if self.view.functions.gliding() {
                    next = t + 8_000;
                }
            }
            Bottom::Panel => {}
            Bottom::Nothing => {
                if self.view.tab_slide.tick(t) {
                    d.dirty.mark(TABS);
                }
                if self.view.tab_slide.gliding() {
                    next = t + 8_000;
                }
            }
        }
        if self.view.grid.slide.tick(t) {
            self.stale = true;
            self.mark(d);
        }
        if let Some((x, y)) = self.view.grid.slide.held(t)
            && self.typed.is_none()
            && let Hit::Cell(at) = self.view.grid.hit(x, y)
        {
            if !self.view.grid.chosen.has(at) {
                self.choose(d, Area::one(at), at);
            }
            self.set_strip(d, true);
        }
        if let Some(Drag::Knob { off, at, .. }) = self.drag {
            // Vicino ai bordi il foglio scorre, tanto più in fretta quanto più si è in là.
            let a = self.view.grid.area;
            let out = |v: i32, from: i32, to: i32| ((v - (to - 30)).max(0) - (from + 30 - v).max(0)) / 3;
            let (dx, dy) = (out(at.0 + off.0, a.x + 40, a.right()).clamp(-24, 24), out(at.1 + off.1, a.y + HEAD, a.bottom()).clamp(-24, 24));
            if (dx, dy) != (0, 0) {
                if t >= self.scrolled_at + 16_000 {
                    self.scrolled_at = t;
                    let s = &mut self.view.grid.slide;
                    if s.go(s.x + dx, s.y + dy) {
                        self.pull(d);
                    }
                }
                next = next.min(t + 16_000);
            }
        }
        if core::mem::take(&mut self.stale) {
            self.view.grid.settle(&self.book, self.sheet, &mut d.t);
            self.view.cell = self.typed.as_ref().filter(|y| y.home.0 == self.sheet).map(|y| {
                let a = self.book.sheets[self.sheet as usize].whole(y.home.1);
                let r = self.view.grid.rect(a);
                let w = r.w.max(self.view.text.width() + 18).min((1020 - r.x).max(r.w));
                let h = r.h.max(32);
                Rect::new(r.x - 1, r.y - 1, w, h)
            });
        }
        if self.view.grid.slide.gliding() {
            next = t + 8_000;
        }
        next.min(self.view.grid.slide.hold_at().unwrap_or(u64::MAX))
    }

    fn pane(&self) -> &View {
        &self.view
    }
}

impl Page {
    /// La riga che mostra dove finirebbe ciò che si allarga.
    fn guide(&mut self, d: &mut Desk, rows: bool, size: i32) {
        let (g, a) = (&self.view.grid, self.view.grid.chosen);
        let r = g.rect(a);
        let was = g.size(rows, if rows { a.to.row } else { a.to.col as u32 });
        let at = if rows { r.bottom() - was + size } else { r.right() - was + size };
        self.view.guide = Some(if rows { Rect::new(0, at - 1, 1024, 2) } else { Rect::new(at - 1, g.area.y, 2, g.area.h) });
        self.mark(d);
    }
}
