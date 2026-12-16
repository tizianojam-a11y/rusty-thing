//! L'elenco delle lettere: a sinistra le cartelle, a destra chi ha scritto, che cosa e quando.

use crate::{
    Desk, Ink, ramps,
    words::{self, Word, brief},
};
use alloc::{string::String, vec::Vec};
use rusty_mail::{imap::Folder, letter::Head};
use rusty_sdk::clock;
use rusty_type::{
    Look,
    flow::{Flow, Shape, Span, flow, line},
};
use rusty_ui::{
    Align, Icon, Painter, R4, Rect,
    font::TITLE,
    input::Gesture,
    theme::Color,
    widgets::{Button, List, Style},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Leave,
    Accounts,
    Write,
    Folder(usize),
    Letter(usize),
    /// Si è arrivati in fondo: servono le lettere prima.
    More,
    Again,
}

const BACK: Rect = Rect::new(12, 12, 72, 72);
const WHO: Rect = Rect::new(148, 12, 72, 72);
const ADDRESS: Rect = Rect::new(20, 90, 204, 28);
const FOLDERS: Rect = Rect::new(8, 126, 216, 374);
const FOLDER: i32 = 54;
const WRITE: Rect = Rect::new(12, 512, 208, 76);
const LIST: Rect = Rect::new(244, 0, 748, 600);
const ROW: i32 = 84;
const BAR: i32 = 1008;
const AGAIN: Rect = Rect::new(LIST.x + 254, 360, 240, 76);

/// Dove cominciano le scritte di una riga, e quanto spazio ha la data.
const TEXT: i32 = 34;
const DATE: i32 = 120;

struct Row {
    who: Flow,
    what: Flow,
    when: Flow,
    seen: bool,
    clip: bool,
}

pub struct Shelf {
    back: Button,
    who: Button,
    write: Button,
    again: Button,
    address: Flow,
    folders: List,
    names: Vec<Flow>,
    open: usize,
    list: List,
    rows: Vec<Row>,
    below: u32,
    /// Le lettere prima sono già in arrivo.
    asked: bool,
    /// Che cosa dire al posto delle lettere, o sopra di esse se è un guaio.
    note: Option<(Flow, bool)>,
}

impl Shelf {
    pub fn new() -> Self {
        Self {
            back: Button::new(BACK),
            who: Button::new(WHO),
            write: Button::new(WRITE),
            again: Button::new(AGAIN),
            address: Flow::default(),
            folders: List::new(FOLDERS, FOLDER),
            names: Vec::new(),
            open: 0,
            list: List::new(LIST, ROW),
            rows: Vec::new(),
            below: 0,
            asked: false,
            note: None,
        }
    }

    pub fn set_account(&mut self, d: &mut Desk, address: &str) {
        self.address = line(&mut d.t, address, Look::new(16), Ink::DIM, ADDRESS.w);
        self.names.clear();
        self.folders.set_count(0, &mut d.dirty);
        self.set_heads(d, &[], 0);
        d.redraw();
    }

    pub fn set_folders(&mut self, d: &mut Desk, folders: &[Folder], open: usize) {
        let name = |f: &Folder| words::folder(f.role).map_or_else(|| f.name.clone(), |w| w.get(d.lang).into());
        let names: Vec<String> = folders.iter().map(name).collect();
        self.names = names.iter().map(|n| line(&mut d.t, n, Look::new(21), Ink::TEXT, FOLDERS.w - 32)).collect();
        self.folders.set_count(self.names.len(), &mut d.dirty);
        self.set_open(d, open);
    }

    pub fn set_open(&mut self, d: &mut Desk, open: usize) {
        self.open = open;
        self.folders.reveal(open, &mut d.dirty);
        d.dirty.mark(FOLDERS);
    }

    /// Una scritta al posto delle lettere. `bad`: è un guaio, e si può riprovare.
    pub fn set_note(&mut self, d: &mut Desk, text: &str, bad: bool) {
        let span = Span { text, look: Look::new(21), ink: if bad { Ink::TEXT } else { Ink::DIM } };
        let shape = Shape { align: rusty_type::flow::Align::Center, ..Shape::new(600) };
        self.note = (!text.is_empty()).then(|| (flow(&mut d.t, [span], shape), bad));
        d.dirty.mark(LIST);
    }

    /// Tutte le lettere da capo, dalla più nuova. `below`: quante ce n'è sotto.
    pub fn set_heads(&mut self, d: &mut Desk, heads: &[Head], below: u32) {
        self.rows = heads.iter().map(|h| row(d, h)).collect();
        (self.below, self.asked, self.note) = (below, false, None);
        self.list.set_count(self.rows.len(), &mut d.dirty);
        self.list.jump(0, &mut d.dirty);
    }

    pub fn add_below(&mut self, d: &mut Desk, heads: &[Head], below: u32) {
        self.rows.extend(heads.iter().map(|h| row(d, h)));
        (self.below, self.asked) = (below, false);
        self.list.set_count(self.rows.len(), &mut d.dirty);
    }

    /// Posta nuova. Chi stava leggendo più giù resta dov'era.
    pub fn add_above(&mut self, d: &mut Desk, heads: &[Head]) {
        self.rows.splice(0..0, heads.iter().map(|h| row(d, h)));
        self.note = None;
        self.list.set_count(self.rows.len(), &mut d.dirty);
        let place = self.list.place();
        if place > 0 {
            self.list.jump(place + ((heads.len() as i32 * ROW) << 8), &mut d.dirty);
        }
    }

    /// Una lettera è cambiata: letta, o di nuovo da leggere.
    pub fn renew(&mut self, d: &mut Desk, i: usize, head: &Head) {
        if let Some(r) = self.rows.get_mut(i) {
            *r = row(d, head);
            d.dirty.mark(self.list.row_rect(i));
        }
    }

    pub fn remove(&mut self, d: &mut Desk, i: usize) {
        if i < self.rows.len() {
            self.rows.remove(i);
            self.list.set_count(self.rows.len(), &mut d.dirty);
        }
    }

    /// Il server non ha dato le lettere prima: si potrà richiederle.
    pub fn forgive(&mut self) {
        self.asked = false;
    }

    pub fn touch(&mut self, d: &mut Desk, g: Gesture, now: u64) -> Option<Act> {
        let dirty = &mut d.dirty;
        let hit = [(self.back.touch(g, dirty), Act::Leave), (self.who.touch(g, dirty), Act::Accounts), (self.write.touch(g, dirty), Act::Write)];
        if let Some((_, act)) = hit.into_iter().find(|h| h.0) {
            return Some(act);
        }
        if matches!(self.note, Some((_, true))) && self.again.touch(g, dirty) {
            return Some(Act::Again);
        }
        if let Some(i) = self.folders.touch(g, now, dirty) {
            return Some(Act::Folder(i));
        }
        self.list.touch(g, now, dirty).map(Act::Letter)
    }

    pub fn tick(&mut self, d: &mut Desk, now: u64) -> Option<Act> {
        self.list.tick(now, &mut d.dirty);
        self.folders.tick(now, &mut d.dirty);
        // Una schermata prima della fine: chi scorre piano non se ne accorge.
        let end = self.list.row_rect(self.rows.len()).y;
        if self.below > 0 && !self.asked && !self.rows.is_empty() && end < 2 * LIST.h {
            self.asked = true;
            return Some(Act::More);
        }
        None
    }

    pub fn next(&self, now: u64) -> u64 {
        if self.list.gliding() || self.folders.gliding() { now + 8_000 } else { u64::MAX }
    }

    pub fn cancel(&mut self, d: &mut Desk) {
        for b in [&mut self.back, &mut self.who, &mut self.write, &mut self.again] {
            b.cancel(&mut d.dirty);
        }
        self.list.cancel(&mut d.dirty);
        self.folders.cancel(&mut d.dirty);
    }

    pub fn paint(&self, d: &Desk, p: &mut Painter) {
        let plain = ramps(p.theme(), Color::Screen);
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        self.who.paint_icon(p, Icon::Person, Color::Dim, Color::Screen);
        self.address.paint(&d.t, p, (ADDRESS.x, ADDRESS.y), &plain);
        self.folders.paint(p, |p, i, r, under| {
            let lit = i == self.open;
            if lit {
                p.round(Rect::new(r.x + 4, r.y + r.h / 2 - 11, 4, 22).inset(-2), R4, Color::Accent, under);
            }
            let ramp = p.theme().ramp(under, if lit { Color::Accent } else { Color::Text });
            self.names[i].paint(&d.t, p, (r.x + 22, r.y + (r.h - self.names[i].height) / 2), |_| ramp);
        });
        self.write.paint(p, Word::Write.get(d.lang), Some(Icon::Pen), Style::Primary, true, Color::Screen);
        self.paint_list(d, p);
    }

    fn paint_list(&self, d: &Desk, p: &mut Painter) {
        if let Some((note, bad)) = &self.note {
            note.paint(&d.t, p, (LIST.x + 74, 300 - note.height), ramps(p.theme(), Color::Screen));
            if *bad {
                self.again.paint(p, Word::Again.get(d.lang), Some(Icon::Refresh), Style::Normal, true, Color::Screen);
            }
            return;
        }
        if self.rows.is_empty() {
            let r = Rect::new(LIST.x, 240, LIST.w, 60);
            return p.label(&TITLE, r, Align::Center, Word::Empty.get(d.lang).chars(), Color::Dim, Color::Screen);
        }
        self.list.paint(p, |p, i, r, under| {
            let (Some(row), ramp) = (self.rows.get(i), ramps(p.theme(), under)) else { return };
            if !row.seen {
                p.round(Rect::new(r.x + 10, r.y + 23, 10, 10), R4, Color::Accent, under);
            }
            row.who.paint(&d.t, p, (r.x + TEXT, r.y + 12), &ramp);
            row.when.paint(&d.t, p, (r.right() - 16 - row.when.rows.first().map_or(0, |r| r.end), r.y + 15), &ramp);
            row.what.paint(&d.t, p, (r.x + TEXT, r.y + 45), &ramp);
            if row.clip {
                p.icon(Icon::Clip, Rect::new(r.right() - 46, r.y + 42, 32, 32), Color::Dim, under);
            }
        });
        self.list.paint_bar(p, BAR);
    }
}

fn row(d: &mut Desk, h: &Head) -> Row {
    let (who, what) = (Look::new(22), Look::new(19));
    let (who, ink) = if h.seen { (who, Ink::DIM) } else { (who.bold(), Ink::TEXT) };
    let subject = if h.subject.is_empty() { Word::NoSubject.get(d.lang) } else { &h.subject };
    let clip = h.attachments().next().is_some();
    Row {
        who: line(&mut d.t, h.from.shown(), who, Ink::TEXT, LIST.w - TEXT - DATE - 24),
        what: line(&mut d.t, subject, what, ink, LIST.w - TEXT - if clip { 60 } else { 20 }),
        when: line(&mut d.t, &brief(h.date, clock(), d.lang), Look::new(17), Ink::DIM, DATE),
        seen: h.seen,
        clip,
    }
}
