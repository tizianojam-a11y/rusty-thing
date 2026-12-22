//! Rusty-PDF: legge i PDF, e basta.
//!
//! [`press`] li apre e li stampa sul secondo filo, [`pages`] sa dove si è e che cosa serve, [`recent`] ricorda gli ultimi.
//! Qui ci sono le schermate.
#![no_std]

extern crate alloc;

pub mod pages;
pub mod press;
pub mod recent;
pub mod words;

use alloc::{boxed::Box, format, string::String, vec::Vec};
use pages::{Pages, VIEW};
use press::Order;
use recent::Recent;
use rusty_desk::{Desk, Face, Ink, Scene, load, ramps, split};
use rusty_hal::TouchState;
use rusty_pdf::Trouble;
use rusty_sdk::{
    App,
    files::{self, Error, Task},
};
use rusty_type::{
    Look,
    flow::{Flow, line},
};
use rusty_ui::{
    Align, Icon, Painter, R16, Rect,
    font::BODY,
    input::Gesture,
    keyboard::{KeyEvent, Keyboard},
    strings::Text,
    theme::Color,
    widgets::{Button, List, Slider, TextField},
};
use words::{Word, card, explain};

/// Il file più grande che si apre. Le tessere stanno nella memoria che resta col documento aperto, fino a 6 MB, lasciando
/// [`DRAWING`] a chi disegna. L'app chiede 14 MB, ma il suo programma, letto dalla microSD, ne prende 3,3 dei 12 delle app:
/// contare su 14 la chiudeva ingrandendo, quando un disegno non trovava 1 MB (2026-12-22).
const BIGGEST: usize = 6 << 20;
const TILES: usize = 6 << 20;
const DRAWING: usize = 3 << 20;
/// Le tessere di uno schermo: quelle che si vedono si tengono comunque.
const LEAST: usize = 3 << 19;

/// Quanta memoria per le tessere, con `memory` (in uso, in tutto) a documento aperto.
fn tile_room((used, total): (usize, usize)) -> usize {
    total.saturating_sub(used).saturating_sub(DRAWING).clamp(LEAST, TILES)
}

const fn button(y: i32) -> Rect {
    Rect::new(12, y, 72, 72)
}
const BACK: Rect = button(12);
const PLUS: Rect = button(128);
const MINUS: Rect = button(212);
const FIT: Rect = button(296);
const NUMBER: Rect = Rect::new(8, 500, 80, 88);
const STRIP: Rect = Rect::new(VIEW.x + 16, 488, VIEW.w - 32, 100);
const KEYS: i32 = 600 - Keyboard::HEIGHT;
const FIELD: Rect = Rect::new(112, 160, 800, 60);
const ROWS: Rect = Rect::new(112, 96, 880, 504);
const ROW: i32 = 84;

/// Dopo quanto tempo fermi si ricorda dove si è.
const KEEP_US: u64 = 4_000_000;

enum View {
    Recent,
    /// Dal file alle pagine.
    Opening(Option<Task<Result<Vec<u8>, Error>>>, usize),
    Locked(Box<(TextField, Keyboard)>),
    Read(Box<Pages>),
    /// Non si può leggere.
    Wrong(Flow),
}

struct Reader {
    desk: Desk,
    view: View,
    /// Il documento aperto.
    path: String,
    /// Aperta per un documento: indietro vuol dire fuori.
    direct: bool,
    recent: Vec<Recent>,
    names: Vec<(Flow, Flow)>,
    list: List,
    title: Flow,
    note: Option<Flow>,
    back: Button,
    tools: [Button; 3],
    number: Button,
    /// Pagina e quante: ciò che dice il tasto in basso.
    shown: (usize, Flow, Flow),
    /// La striscia per andare a una pagina.
    strip: Option<Slider>,
    /// Da quando è cambiato il posto, e non l'ha ancora scritto.
    keep_at: u64,
}

impl Reader {
    fn new(app: &App) -> Self {
        press::start();
        let mut r = Self {
            desk: Desk::new(app),
            view: View::Recent,
            path: String::new(),
            direct: app.document.is_some(),
            recent: recent::load(),
            names: Vec::new(),
            list: List::new(ROWS, ROW),
            title: Flow::default(),
            note: None,
            back: Button::new(BACK),
            tools: [PLUS, MINUS, FIT].map(Button::new),
            number: Button::new(NUMBER),
            shown: (usize::MAX, Flow::default(), Flow::default()),
            strip: None,
            keep_at: u64::MAX,
        };
        match app.document {
            Some(path) => r.open(path.into()),
            None => r.show_recent(),
        }
        r
    }

    fn line(&mut self, text: &str, look: Look, ink: u8, width: i32) -> Flow {
        line(&mut self.desk.t, text, look, ink, width)
    }

    fn word(&self, w: Word) -> &'static str {
        w.get(self.desk.lang)
    }

    fn show(&mut self, view: View) {
        self.list.cancel(&mut self.desk.dirty);
        self.view = view;
        (self.strip, self.keep_at) = (None, u64::MAX);
        self.desk.redraw();
    }

    fn show_recent(&mut self) {
        self.title = self.line(self.word(Word::Title), Look::new(28).bold(), Ink::TEXT, ROWS.w);
        self.names = (0..self.recent.len())
            .map(|i| {
                let r = self.recent[i].clone();
                let (name, folder) = split(&r.path);
                let dot = if folder.is_empty() { "" } else { "  ·  " };
                let about = format!("{} {} {} {}{dot}{folder}", self.word(Word::Page), r.spot.page + 1, self.word(Word::Of), r.pages);
                (self.line(name, Look::new(21), Ink::TEXT, ROWS.w - 100), self.line(&about, Look::new(16), Ink::DIM, ROWS.w - 100))
            })
            .collect();
        self.list.set_count(self.names.len(), &mut self.desk.dirty);
        self.note = self.names.is_empty().then(|| self.line(self.word(Word::Empty), Look::new(21), Ink::DIM, ROWS.w));
        self.show(View::Recent);
    }

    fn open(&mut self, path: String) {
        let name = split(&path).0;
        self.title = line(&mut self.desk.t, name, Look::new(21).bold(), Ink::TEXT, STRIP.w - 220);
        let task = Box::pin({
            let path = path.clone();
            async move { load(&path, BIGGEST).await }
        });
        self.path = path;
        self.note = Some(self.line(self.word(Word::Opening), Look::new(21), Ink::DIM, VIEW.w - 40));
        self.show(View::Opening(Some(task), 0));
    }

    fn wrong(&mut self, why: Word) {
        press::order(Order::Close);
        // Ciò che non si apre più non merita un posto tra gli ultimi; ma se manca la scheda il file può tornare.
        if !matches!(why, Word::NoCard | Word::BadCard) && self.recent.iter().any(|r| r.path == self.path) {
            self.recent.retain(|r| r.path != self.path);
            recent::save(&self.recent);
        }
        let flow = self.line(self.word(why), Look::new(21), Ink::ERROR, VIEW.w - 40);
        self.show(View::Wrong(flow));
    }

    fn opened(&mut self, how: Result<Vec<(f32, f32)>, Trouble>) {
        match how {
            Ok(sizes) => {
                let memory = rusty_sdk::memory();
                let room = tile_room(memory);
                rusty_sdk::log!("pdf: {} pagine, tessere fino a {} KB; memoria libera {} KB su {}", sizes.len(), room >> 10, memory.1.saturating_sub(memory.0) >> 10, memory.1 >> 10);
                let mut p = Pages::new(sizes, room);
                if let Some(r) = self.recent.iter().find(|r| r.path == self.path) {
                    p.set_zoom(r.zoom, (VIEW.x, 0), &mut self.desk.dirty);
                    p.jump(r.spot, &mut self.desk.dirty);
                }
                self.show(View::Read(Box::new(p)));
                self.remember();
                self.number(true);
            }
            Err(Trouble::Locked) => {
                let again = matches!(self.view, View::Locked(_));
                let (word, ink) = if again { (Word::WrongPassword, Ink::ERROR) } else { (Word::Password, Ink::DIM) };
                self.note = Some(self.line(self.word(word), Look::new(21), ink, FIELD.w));
                let mut keyboard = Keyboard::new(KEYS);
                keyboard.set_ready(false, &mut self.desk.dirty);
                self.show(View::Locked(Box::new((TextField::new(FIELD), keyboard))));
            }
            Err(e) => self.wrong(explain(e)),
        }
    }

    /// Segna dove si è.
    fn remember(&mut self) {
        self.keep_at = u64::MAX;
        let View::Read(p) = &self.view else { return };
        let it = Recent { path: self.path.clone(), spot: p.place(), pages: p.count(), zoom: p.zoom() };
        if self.recent.first() != Some(&it) {
            recent::put(&mut self.recent, it);
            recent::save(&self.recent);
        }
    }

    /// Aggiorna il numero di pagina sul tasto.
    fn number(&mut self, fresh: bool) {
        let View::Read(p) = &self.view else { return };
        let (page, count) = (p.page(), p.count());
        if fresh || page != self.shown.0 {
            let of = format!("{} {count}", self.word(Word::Of));
            let now = self.line(&format!("{}", page + 1), Look::new(30).bold(), Ink::TEXT, NUMBER.w);
            self.shown = (page, now, self.line(&of, Look::new(16), Ink::DIM, NUMBER.w));
            self.desk.dirty.mark(NUMBER);
            if let Some(s) = &mut self.strip
                && s.value != page as i32
            {
                s.value = page as i32;
                self.desk.dirty.mark(STRIP);
            }
        }
    }

    /// Indietro. `false`: fuori.
    fn leave(&mut self) -> bool {
        self.remember();
        if matches!(self.view, View::Recent) || self.direct {
            return false;
        }
        press::order(Order::Close);
        self.show_recent();
        true
    }
}

impl Scene for Reader {
    fn desk(&mut self) -> &mut Desk {
        &mut self.desk
    }

    fn touch(&mut self, g: Gesture, t: u64) -> bool {
        let dirty = &mut self.desk.dirty;
        if self.back.touch(g, dirty) {
            return self.leave();
        }
        match &mut self.view {
            View::Recent => {
                if let Some(i) = self.list.touch(g, t, dirty) {
                    self.open(self.recent[i].path.clone());
                }
            }
            View::Locked(b) => {
                let (field, keyboard) = &mut **b;
                field.touch(g, dirty);
                if let Some(e) = keyboard.touch(g, t, dirty) {
                    self.key(e);
                }
            }
            View::Read(p) => {
                if let Some(s) = &mut self.strip
                    && !matches!(g, Gesture::Down { x, y } if !STRIP.contains(x, y))
                {
                    if p.count() > 1
                        && let Some(page) = s.touch(g, dirty)
                    {
                        p.turn(page as usize, dirty);
                    }
                    return true;
                }
                if matches!(g, Gesture::Down { .. }) && self.strip.take().is_some() {
                    // Il tocco che chiude la striscia non fa altro.
                    dirty.mark(STRIP);
                    return true;
                }
                for (i, b) in self.tools.iter_mut().enumerate() {
                    if b.touch(g, dirty) {
                        match i {
                            0 => p.step(true, dirty),
                            1 => p.step(false, dirty),
                            _ => p.fit(dirty),
                        }
                        return true;
                    }
                }
                if self.number.touch(g, dirty) {
                    let most = p.count().saturating_sub(1).max(1) as i32;
                    self.strip = Some(Slider::new(Rect::new(STRIP.x + 16, STRIP.y + 46, STRIP.w - 32, 48), p.page() as i32, most));
                    dirty.mark(STRIP);
                    return true;
                }
                p.touch(g, t, dirty);
            }
            View::Opening(..) | View::Wrong(_) => {}
        }
        true
    }

    fn pinch(&mut self, f: &TouchState, _: u64) -> bool {
        let View::Read(p) = &mut self.view else { return false };
        let point = |i: usize| (f.points[i].x as i32, f.points[i].y as i32);
        p.pinch((f.count > 1).then(|| [point(0), point(1)]), &mut self.desk.dirty);
        for b in self.tools.iter_mut().chain([&mut self.back, &mut self.number]) {
            b.cancel(&mut self.desk.dirty);
        }
        true
    }

    fn typing(&self) -> bool {
        matches!(self.view, View::Locked(_))
    }

    fn tick(&mut self, t: u64) -> u64 {
        if let Some(how) = press::opened() {
            self.opened(how);
        }
        let mut next = u64::MAX;
        match &mut self.view {
            View::Recent => {
                self.list.tick(t, &mut self.desk.dirty);
                if self.list.gliding() {
                    next = t + 8_000;
                }
            }
            View::Opening(task, size) => match files::poll(task) {
                Some(Ok(bytes)) => {
                    *size = bytes.len();
                    press::order(Order::Open(bytes));
                }
                Some(Err(e)) => self.wrong(card(e)),
                None => {}
            },
            View::Locked(b) => {
                let e = b.1.tick(t);
                next = b.1.repeats_at().unwrap_or(u64::MAX);
                if let Some(e) = e {
                    self.key(e);
                }
            }
            View::Read(p) => {
                let dirty = &mut self.desk.dirty;
                for tile in press::done() {
                    p.add(tile, dirty);
                }
                p.tick(t, dirty);
                if let Some(keys) = p.plan() {
                    press::ask(keys);
                    self.keep_at = t + KEEP_US;
                }
                next = if p.gliding() { t + 8_000 } else { self.keep_at };
                self.number(false);
                if t >= self.keep_at {
                    self.remember();
                    next = u64::MAX;
                }
            }
            View::Wrong(_) => {}
        }
        next
    }

    fn face(&self) -> impl Face {
        self.sight()
    }
}

impl Reader {
    fn key(&mut self, e: KeyEvent) {
        let View::Locked(b) = &mut self.view else { return };
        let dirty = &mut self.desk.dirty;
        match e {
            KeyEvent::Char(c) => b.0.push(c, dirty),
            KeyEvent::Backspace => b.0.pop(dirty),
            KeyEvent::Enter => {
                if !b.0.as_bytes().is_empty() {
                    press::order(Order::Password(b.0.text().into()));
                }
            }
        }
        b.1.set_ready(!b.0.as_bytes().is_empty(), dirty);
    }

    /// Ciò che si vede. Il lavoro di lettura non si spartisce tra due fili, e non serve a disegnare.
    fn sight(&self) -> Sight<'_> {
        let what = match &self.view {
            View::Recent => What::Recent,
            View::Opening(..) => What::Note(self.note.as_ref()),
            View::Wrong(f) => What::Note(Some(f)),
            View::Locked(b) => What::Locked(&b.0, &b.1),
            View::Read(p) => What::Read(p),
        };
        Sight {
            desk: &self.desk,
            what,
            names: &self.names,
            list: &self.list,
            title: &self.title,
            note: self.note.as_ref(),
            back: &self.back,
            tools: &self.tools,
            number: &self.number,
            shown: (&self.shown.1, &self.shown.2),
            strip: self.strip.as_ref(),
        }
    }
}

enum What<'a> {
    Recent,
    Note(Option<&'a Flow>),
    Locked(&'a TextField, &'a Keyboard),
    Read(&'a Pages),
}

struct Sight<'a> {
    desk: &'a Desk,
    what: What<'a>,
    names: &'a [(Flow, Flow)],
    list: &'a List,
    title: &'a Flow,
    note: Option<&'a Flow>,
    back: &'a Button,
    tools: &'a [Button; 3],
    number: &'a Button,
    shown: (&'a Flow, &'a Flow),
    strip: Option<&'a Slider>,
}

impl Face for Sight<'_> {
    fn paint(&self, p: &mut Painter) {
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        let t = &self.desk.t;
        let ramp = ramps(p.theme(), Color::Screen);
        match &self.what {
            What::Recent => {
                self.title.paint(t, p, (ROWS.x, 30), &ramp);
                if let Some(n) = self.note {
                    return n.paint(t, p, (ROWS.x, 120), &ramp);
                }
                self.list.paint(p, |p, i, r, under| {
                    let ramp = ramps(p.theme(), under);
                    p.icon(Icon::Page, Rect::new(r.x + 12, r.y, 48, r.h), Color::Accent, under);
                    self.names[i].0.paint(t, p, (r.x + 76, r.y + 14), &ramp);
                    self.names[i].1.paint(t, p, (r.x + 76, r.y + 45), &ramp);
                });
                self.list.paint_bar(p, 1008);
            }
            What::Note(n) => {
                self.title.paint(t, p, (ROWS.x, 34), &ramp);
                if let Some(n) = n {
                    n.paint(t, p, (ROWS.x, 120), &ramp);
                }
            }
            What::Locked(field, keyboard) => {
                self.title.paint(t, p, (ROWS.x, 34), &ramp);
                if let Some(n) = self.note {
                    n.paint(t, p, (ROWS.x, 112), &ramp);
                }
                field.paint(p);
                keyboard.paint(p, self.desk.lang, Text::Next);
            }
            What::Read(pages) => {
                for (b, icon) in self.tools.iter().zip([Icon::Plus, Icon::Minus, Icon::Fit]) {
                    b.paint_icon(p, icon, Color::Text, Color::Screen);
                }
                if p.touches(NUMBER) {
                    let under = if self.number.pressed() { Color::Pressed } else { Color::Panel };
                    p.round(NUMBER, R16, under, Color::Screen);
                    let ramp = ramps(p.theme(), under);
                    let middle = |f: &Flow| NUMBER.x + (NUMBER.w - f.width()) / 2;
                    self.shown.0.paint(t, p, (middle(self.shown.0), NUMBER.y + 12), &ramp);
                    self.shown.1.paint(t, p, (middle(self.shown.1), NUMBER.y + 52), &ramp);
                }
                pages.paint(p);
                if let Some(s) = self.strip
                    && p.touches(STRIP)
                {
                    p.round(STRIP, R16, Color::Panel, Color::Screen);
                    self.title.paint(t, p, (STRIP.x + 36, STRIP.y + 12), &ramps(p.theme(), Color::Panel));
                    let at = format!("{} / {}", s.value + 1, pages.count());
                    p.label(&BODY, Rect::new(STRIP.right() - 200, STRIP.y + 4, 164, 44), Align::Right, at.chars(), Color::Accent, Color::Panel);
                    if pages.count() > 1 {
                        s.paint(p, Color::Panel);
                    }
                }
            }
        }
    }
}

pub fn main(app: App) {
    rusty_pdf::photos_by(rusty_sdk::jpeg::decode);
    let reader = Reader::new(&app);
    rusty_desk::run(app, reader);
}

#[cfg(test)]
mod room {
    use super::tile_room;

    #[test]
    fn le_tessere_lasciano_posto_a_chi_disegna() {
        // Come sul tablet: 8,6 MB in tutto, 2 col documento aperto. Restano 3 MB a chi disegna.
        assert_eq!(tile_room((2 << 20, 8806 << 10)), (8806 << 10) - (5 << 20));
        // Con tanta memoria, al più 6 MB; con poca, almeno uno schermo.
        assert_eq!(tile_room((0, 64 << 20)), 6 << 20);
        assert_eq!(tile_room((8 << 20, 8 << 20)), 3 << 19);
    }
}
