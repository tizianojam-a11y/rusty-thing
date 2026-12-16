//! Una lettera da leggere: a sinistra che cosa farne, a destra lei.

use crate::{
    Desk, Ink, ramps,
    words::{Word, full},
};
use alloc::{format, string::String, vec::Vec};
use core::ops::Range;
use rusty_desk::size;
use rusty_mail::{
    html::{Page, Shape as Kind},
    letter::{Head, Person},
};
use rusty_type::{
    Look,
    flow::{Flow, Shape, Span, flow, line},
};
use rusty_ui::{
    Icon, Painter, R12, R16, Rect,
    input::Gesture,
    theme::Color,
    widgets::{Button, List, Style},
};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Act {
    Back,
    Reply { all: bool },
    Forward,
    Unread,
    Delete,
    /// Portare sulla scheda un allegato, contando da zero.
    Save(usize),
    /// Aprire un allegato già salvato.
    Launch(String),
}

const BACK: Rect = Rect::new(12, 12, 72, 72);
const PAGE: Rect = Rect::new(244, 0, 748, 600);
const LEFT: i32 = PAGE.x + 8;
const WIDTH: i32 = PAGE.w - 32;
const BAR: i32 = 1008;
const FILE: i32 = 64;
const LINK: Rect = Rect::new(PAGE.x, 480, PAGE.w, 108);

const fn button(i: i32) -> Rect {
    Rect::new(12, 100 + 80 * i, 208, 70)
}

const ACTS: [(Word, Icon, Style); 5] = [
    (Word::Reply, Icon::Reply, Style::Normal),
    (Word::ReplyAll, Icon::Reply, Style::Normal),
    (Word::Forward, Icon::Forward, Style::Normal),
    (Word::Unread, Icon::Unread, Style::Normal),
    (Word::Delete, Icon::Trash, Style::Danger),
];

/// A che punto è un allegato.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum File {
    There,
    Coming(u32),
    /// Dove sta, e con quale app si apre.
    Here(String, Option<String>),
    Wrong(String),
}

struct Attachment {
    name: Flow,
    size: String,
    /// La seconda riga: quanto è grande, a che punto è, o che cosa non va.
    about: Flow,
    state: File,
}

enum Piece {
    Text { flow: Flow, links: Vec<(Range<usize>, u16)> },
    File(usize),
    Rule,
}

/// Un pezzo della pagina, dall'alto in basso.
struct Placed {
    y: i32,
    h: i32,
    /// Rientro, e quante barre di citazione a sinistra.
    x: i32,
    quote: u8,
    piece: Piece,
}

pub struct Reader {
    pub uid: u32,
    back: Button,
    buttons: [Button; 5],
    /// Quali servono: a tutti, e il cestino.
    all: bool,
    trash: bool,
    parts: Vec<Placed>,
    files: Vec<Attachment>,
    height: i32,
    /// Dove comincia il testo, che arriva dopo.
    body: (usize, i32),
    /// Scorre come un elenco di righe alte un pixel.
    scroll: List,
    x: i32,
    links: Vec<String>,
    link: Option<(Flow, Flow)>,
    /// Il testo senza forma, per chi risponde.
    plain: String,
}

impl Reader {
    /// `trash`: c'è un cestino in cui metterla.
    pub fn new(d: &mut Desk, h: &Head, me: &str, trash: bool) -> Self {
        let others = h.to.iter().chain(&h.cc).filter(|p| !p.address.eq_ignore_ascii_case(me)).count();
        let mut r = Self {
            uid: h.uid,
            back: Button::new(BACK),
            buttons: [0, 1, 2, 3, 5].map(|i| Button::new(button(i))),
            all: others > 0,
            trash,
            parts: Vec::new(),
            files: Vec::new(),
            height: 20,
            body: (0, 0),
            scroll: List::new(PAGE, 1),
            x: 0,
            links: Vec::new(),
            link: None,
            plain: String::new(),
        };
        let subject = if h.subject.is_empty() { Word::NoSubject.get(d.lang) } else { &h.subject };
        r.text(d, &[Span { text: subject, look: Look::new(30).bold(), ink: Ink::TEXT }], 12);
        let (strong, small) = (Look::new(21).bold(), Look::new(18));
        let address = if h.from.name.is_empty() { String::new() } else { format!("   {}", h.from.address) };
        r.text(d, &[Span { text: h.from.shown(), look: strong, ink: Ink::TEXT }, Span { text: &address, look: small, ink: Ink::DIM }], 2);
        let mut to = String::new();
        for (i, p) in h.to.iter().chain(&h.cc).enumerate() {
            if i == 8 {
                to.push('…');
                break;
            }
            to.push_str(if i == 0 { "" } else { ", " });
            to.push_str(p.shown());
        }
        let about = format!("{}  ·  {}: {to}", full(h.date, d.lang), Word::To.get(d.lang));
        r.text(d, &[Span { text: &about, look: small, ink: Ink::DIM }], 14);
        for (i, p) in h.attachments().enumerate() {
            let size = size(p.bytes(), d.lang);
            let about = line(&mut d.t, &size, Look::new(16), Ink::DIM, WIDTH - 90);
            let name = line(&mut d.t, p.name.as_deref().unwrap_or_default(), Look::new(20), Ink::TEXT, WIDTH - 90);
            r.files.push(Attachment { name, size, about, state: File::There });
            r.add(FILE, (0, 0), Piece::File(i), 8);
        }
        r.add(1, (0, 0), Piece::Rule, 20);
        r.body = (r.parts.len(), r.height);
        let what = if h.text().is_some() { Word::Reading } else { Word::NoText };
        r.text(d, &[Span { text: what.get(d.lang), look: Look::new(21), ink: Ink::DIM }], 0);
        r.measure(d);
        r
    }

    fn add(&mut self, h: i32, (x, quote): (i32, u8), piece: Piece, gap: i32) {
        self.parts.push(Placed { y: self.height, h, x, quote, piece });
        self.height += h + gap;
    }

    fn text(&mut self, d: &mut Desk, spans: &[Span], gap: i32) {
        let f = flow(&mut d.t, spans.iter().copied(), Shape::new(WIDTH));
        self.add(f.height, (0, 0), Piece::Text { flow: f, links: Vec::new() }, gap);
    }

    fn measure(&mut self, d: &mut Desk) {
        self.scroll.set_count(self.height as usize + 40, &mut d.dirty);
        d.dirty.mark(PAGE);
    }

    /// Il testo è arrivato.
    pub fn set_page(&mut self, d: &mut Desk, page: &Page) {
        self.parts.truncate(self.body.0);
        self.height = self.body.1;
        for b in &page.blocks {
            if b.shape == Kind::Rule {
                self.height += 10;
                self.add(1, (0, b.quote), Piece::Rule, 20);
                continue;
            }
            let ink = if b.quote > 0 { Ink::DIM } else { Ink::TEXT };
            let size = if b.shape == Kind::Title { 26 } else { 21 };
            let (mut spans, mut links, mut at) = (Vec::new(), Vec::new(), 0);
            let x = i32::from(b.quote.min(6)) * 18 + if b.shape == Kind::Item { 26 } else { 0 };
            if b.shape == Kind::Item {
                spans.push(Span { text: "•  ", look: Look::new(size), ink: Ink::ACCENT });
                at = 3;
            }
            for r in &b.runs {
                let look = Look { size, bold: r.bold || b.shape == Kind::Title, italic: r.italic, even: false };
                let end = at + r.text.chars().count();
                // Lo spazio prima di un collegamento non ne fa parte.
                let text = if r.link.is_some() { r.text.trim_start() } else { &r.text };
                if text.len() < r.text.len() {
                    spans.push(Span { text: &r.text[..r.text.len() - text.len()], look, ink });
                }
                spans.push(Span { text, look, ink: if r.link.is_some() { Ink::LINK } else { ink } });
                if let Some(l) = r.link {
                    links.push((at..end, l));
                }
                at = end;
            }
            if spans.is_empty() {
                // Una riga vuota.
                self.height += 14;
                continue;
            }
            let shape = Shape { leading: 122, first: if b.shape == Kind::Item { -26 } else { 0 }, ..Shape::new(WIDTH - x) };
            let f = flow(&mut d.t, spans, shape);
            self.add(f.height, (x, b.quote), Piece::Text { flow: f, links }, 8);
        }
        if page.blocks.is_empty() {
            self.text(d, &[Span { text: Word::NoText.get(d.lang), look: Look::new(21), ink: Ink::DIM }], 0);
        }
        (self.links, self.plain) = (page.links.clone(), page.text());
        self.measure(d);
    }

    /// Al posto del testo, che cosa non va.
    pub fn set_wrong(&mut self, d: &mut Desk, why: &str) {
        self.parts.truncate(self.body.0);
        self.height = self.body.1;
        self.text(d, &[Span { text: why, look: Look::new(21), ink: Ink::ERROR }], 0);
        self.measure(d);
    }

    pub fn plain(&self) -> String {
        self.plain.clone()
    }

    pub fn set_file(&mut self, d: &mut Desk, i: usize, state: File) {
        let Some(f) = self.files.get_mut(i) else { return };
        let (text, ink) = match &state {
            File::There => (f.size.clone(), Ink::DIM),
            File::Coming(n) => (format!("{n} %"), Ink::ACCENT),
            File::Here(_, Some(app)) => (format!("{} {app}", Word::OpenWith.get(d.lang)), Ink::ACCENT),
            File::Here(_, None) => (Word::Saved.get(d.lang).into(), Ink::DIM),
            File::Wrong(why) => (why.clone(), Ink::ERROR),
        };
        f.about = line(&mut d.t, &text, Look::new(16), ink, WIDTH - 90);
        f.state = state;
        d.dirty.mark(PAGE);
    }

    pub fn touch(&mut self, d: &mut Desk, g: Gesture, now: u64) -> Option<Act> {
        if self.back.touch(g, &mut d.dirty) {
            return Some(Act::Back);
        }
        for (i, b) in self.buttons.iter_mut().enumerate() {
            let works = match i {
                1 => self.all,
                4 => self.trash,
                _ => true,
            };
            if works && b.touch(g, &mut d.dirty) {
                return Some([Act::Reply { all: false }, Act::Reply { all: true }, Act::Forward, Act::Unread, Act::Delete][i].clone());
            }
        }
        if let Gesture::Down { x, .. } = g {
            self.x = x;
            if self.link.take().is_some() {
                d.dirty.mark(LINK);
                return None;
            }
        }
        let y = self.scroll.touch(g, now, &mut d.dirty)? as i32;
        self.tap(d, y)
    }

    /// Un tocco a `y` pixel dall'inizio della pagina.
    fn tap(&mut self, d: &mut Desk, y: i32) -> Option<Act> {
        let i = self.parts.partition_point(|p| p.y + p.h <= y);
        let p = self.parts.get(i).filter(|p| p.y <= y)?;
        match &p.piece {
            Piece::File(n) => match &self.files[*n].state {
                File::There | File::Wrong(_) => Some(Act::Save(*n)),
                File::Here(path, Some(_)) => Some(Act::Launch(path.clone())),
                _ => None,
            },
            Piece::Text { flow: f, links } => {
                let at = f.hit(self.x - LEFT - p.x, y - p.y);
                let link = links.iter().find(|l| l.0.contains(&at))?.1;
                let url = self.links.get(usize::from(link))?;
                let shape = Shape::new(LINK.w - 40);
                let shown: String = url.chars().take(180).collect();
                self.link = Some((
                    line(&mut d.t, Word::LinkGoes.get(d.lang), Look::new(17), Ink::DIM, LINK.w - 40),
                    flow(&mut d.t, [Span { text: &shown, look: Look::new(18), ink: Ink::TEXT }], shape),
                ));
                d.dirty.mark(LINK);
                None
            }
            Piece::Rule => None,
        }
    }

    pub fn tick(&mut self, d: &mut Desk, now: u64) {
        self.scroll.tick(now, &mut d.dirty);
    }

    pub fn next(&self, now: u64) -> u64 {
        if self.scroll.gliding() { now + 8_000 } else { u64::MAX }
    }

    pub fn paint(&self, d: &Desk, p: &mut Painter) {
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        for (i, (b, (word, icon, style))) in self.buttons.iter().zip(ACTS).enumerate() {
            if i != 1 || self.all {
                b.paint(p, word.get(d.lang), Some(icon), style, i != 4 || self.trash, Color::Screen);
            }
        }
        let top = self.scroll.row_rect(0).y;
        {
            let p = &mut p.clipped(PAGE);
            let area = p.area();
            let first = self.parts.partition_point(|s| top + s.y + s.h + 30 <= area.y);
            let ramp = ramps(p.theme(), Color::Screen);
            for s in self.parts[first..].iter().take_while(|s| top + s.y - 30 < area.bottom()) {
                let y = top + s.y;
                for q in 0..i32::from(s.quote.min(6)) {
                    p.fill(Rect::new(LEFT + 18 * q, y, 3, s.h + 8), Color::Key);
                }
                match &s.piece {
                    Piece::Rule => p.fill(Rect::new(LEFT, y, WIDTH, 1), Color::Pressed),
                    Piece::File(i) => self.paint_file(d, p, &self.files[*i], y),
                    Piece::Text { flow, links } => {
                        flow.paint(&d.t, p, (LEFT + s.x, y), &ramp);
                        if !links.is_empty() {
                            for r in flow.stretches(Ink::LINK) {
                                p.fill(Rect::new(LEFT + s.x + r.x, y + r.y + r.h * 7 / 8, r.w, 1), Color::Accent);
                            }
                        }
                    }
                }
            }
        }
        self.scroll.paint_bar(p, BAR);
        if let Some((about, url)) = &self.link
            && p.touches(LINK)
        {
            p.round(LINK, R16, Color::Key, Color::Screen);
            let ramp = ramps(p.theme(), Color::Key);
            let p = &mut p.clipped(LINK.inset(12));
            about.paint(&d.t, p, (LINK.x + 20, LINK.y + 12), &ramp);
            url.paint(&d.t, p, (LINK.x + 20, LINK.y + 40), &ramp);
        }
    }

    fn paint_file(&self, d: &Desk, p: &mut Painter, f: &Attachment, y: i32) {
        let r = Rect::new(LEFT, y, WIDTH, FILE);
        if !p.touches(r) {
            return;
        }
        p.round(r, R12, Color::Panel, Color::Screen);
        let ready = matches!(f.state, File::Here(_, Some(_)));
        p.icon(Icon::Clip, Rect::new(r.x + 12, y, 40, FILE), if ready { Color::Accent } else { Color::Dim }, Color::Panel);
        let ramp = ramps(p.theme(), Color::Panel);
        f.name.paint(&d.t, p, (r.x + 66, y + 7), &ramp);
        f.about.paint(&d.t, p, (r.x + 66, y + 36), &ramp);
    }
}

/// A chi va una risposta: a chi ha scritto, e se `all` a tutti gli altri tranne chi risponde.
pub fn answer_to(h: &Head, me: &str, all: bool) -> Vec<Person> {
    let mut to = Vec::from([h.reply_to.clone().unwrap_or_else(|| h.from.clone())]);
    if all {
        for p in h.to.iter().chain(&h.cc) {
            if !p.address.eq_ignore_ascii_case(me) && to.iter().all(|t| !t.address.eq_ignore_ascii_case(&p.address)) {
                to.push(p.clone());
            }
        }
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_go_to_everyone_once() {
        let p = |a: &str| Person { name: String::new(), address: a.into() };
        let mut h = Head { from: p("a@x.it"), to: Vec::from([p("IO@x.it"), p("b@x.it")]), cc: Vec::from([p("B@x.it"), p("c@x.it")]), ..Head::default() };
        let names = |v: Vec<Person>| v.into_iter().map(|p| p.address).collect::<Vec<_>>();
        assert_eq!(names(answer_to(&h, "io@x.it", false)), ["a@x.it"]);
        assert_eq!(names(answer_to(&h, "io@x.it", true)), ["a@x.it", "b@x.it", "c@x.it"]);
        h.reply_to = Some(p("lista@x.it"));
        assert_eq!(names(answer_to(&h, "io@x.it", false)), ["lista@x.it"]);
    }
}
