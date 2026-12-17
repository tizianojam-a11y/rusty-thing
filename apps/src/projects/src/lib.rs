//! Progetti: si chiede un'app a parole, e l'officina sul PC la costruisce.
//!
//! Qui non si compila niente: si scrive che cosa si vuole, si aspetta, si prova. Chi scrive il codice è Claude, sul PC di chi ha il tablet; il
//! filo che li lega è in [`line`]. La prima volta si scrivono l'indirizzo del PC e il codice che mostra, e restano affidati al sistema.
//!
//! [`Sight`] è ciò che si vede, e lo disegnano due fili; [`Projects`] ci aggiunge ciò che lavora.
#![no_std]

extern crate alloc;

mod line;
pub mod words;

use alloc::{
    boxed::Box,
    format,
    string::{String, ToString},
    vec::Vec,
};
use line::{Line, Lost, News, pixels};
use rusty_desk::{Desk, Face, Ink, Scene, ramps};
use rusty_link::{Ask, Code, Made, Stage, Tell, address};
use rusty_sdk::{
    App, abi,
    files::{self, Buffer, Error, Task},
    keep, kept,
};
use rusty_type::{
    Look,
    flow::{self, Flow, Shape, Span, flow},
    pad::Pad,
};
use rusty_ui::{
    Align, Icon, Painter, R12, R16, Rect,
    font::{BODY, SMALL, TITLE},
    input::Gesture,
    keyboard::{KeyEvent, Keyboard},
    strings::Text,
    theme::Color,
    widgets::{Button, List, Style, TextField},
};
use words::Word;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    /// Dov'è il PC.
    Address,
    Code,
    Calling,
    Offline,
    /// Le app che ci sono, e la domanda.
    Home,
    /// Si scrive che cosa si vuole.
    Ask,
    Work,
    /// Un'app: com'è, e i tasti per aprirla e cambiarla.
    Page,
    Failed,
}

const BACK: Rect = Rect::new(12, 12, 72, 72);
const HEAD: Rect = Rect::new(104, 12, 660, 72);
const GO: Rect = Rect::new(784, 12, 228, 72);
const KEYS: i32 = 600 - Keyboard::HEIGHT;
const FIELD: Rect = Rect::new(24, 172, 976, 60);
const HELP: (i32, i32) = (28, 96);
const BOX: Rect = Rect::new(24, 92, 976, 144);
const NEW: Rect = Rect::new(212, 104, 600, 84);
const LIST: Rect = Rect::new(212, 204, 600, 380);
const LEFT: Rect = Rect::new(262, 400, 240, 76);
const RIGHT: Rect = Rect::new(522, 400, 240, 76);
const MID: Rect = Rect::new(392, 440, 240, 76);
/// Il messaggio, quando sullo schermo c'è solo quello.
const WIDE: i32 = 800;
const FRAME: Rect = Rect::new(24, 104, 536, 324);
const SIDE: Rect = Rect::new(584, 104, 416, 56);
const NOTE: Rect = Rect::new(584, 392, 416, 40);
const PAGE_L: Rect = Rect::new(584, 452, 200, 76);
const PAGE_R: Rect = Rect::new(800, 452, 200, 76);

struct Page {
    id: String,
    name: String,
    /// Due parole di Claude.
    said: String,
    text: Flow,
    picture: Option<(usize, usize, Vec<u16>)>,
    /// Com'è andata sul tablet, se è andata male: ciò che il sistema ha raccontato.
    tale: Option<String>,
    note: Option<Word>,
}

/// Ciò che si vede.
struct Sight {
    desk: Desk,
    view: View,
    apps: Vec<(String, String)>,
    page: Option<Page>,
    stage: Stage,
    /// La parola grande, la richiesta sotto, e il messaggio quando c'è solo quello.
    big: Flow,
    wish: Flow,
    message: Flow,
    help: Flow,
    wrong: Option<Flow>,
    /// Si sta cambiando un'app, non chiedendone una nuova.
    changing: bool,
    back: Button,
    go: Button,
    new: Button,
    left: Button,
    right: Button,
    mid: Button,
    page_l: Button,
    page_r: Button,
    list: List,
    field: TextField,
    keyboard: Keyboard,
    pad: Pad,
}

fn centered(d: &mut Desk, text: &str, size: u16, ink: u8) -> Flow {
    flow(&mut d.t, [Span { text, look: Look::new(size), ink }], Shape { align: flow::Align::Center, ..Shape::new(WIDE) })
}

fn paragraph(d: &mut Desk, text: &str, ink: u8, width: i32) -> Flow {
    flow(&mut d.t, [Span { text, look: Look::new(20), ink }], Shape::new(width))
}

impl Sight {
    fn new(app: &App) -> Self {
        let mut desk = Desk::upright(app);
        let pad = Pad::new(&mut desk.t, BOX.inset(14), Look::new(22), true);
        Self {
            desk,
            view: View::Calling,
            apps: Vec::new(),
            page: None,
            stage: Stage::Thinking,
            big: Flow::default(),
            wish: Flow::default(),
            message: Flow::default(),
            help: Flow::default(),
            wrong: None,
            changing: false,
            back: Button::new(BACK),
            go: Button::new(GO),
            new: Button::new(NEW),
            left: Button::new(LEFT),
            right: Button::new(RIGHT),
            mid: Button::new(MID),
            page_l: Button::new(PAGE_L),
            page_r: Button::new(PAGE_R),
            list: List::new(LIST, 76),
            field: TextField::new(FIELD),
            keyboard: Keyboard::new(KEYS),
            pad,
        }
    }

    fn word(&self, w: Word) -> &'static str {
        w.get(self.desk.lang)
    }

    fn show(&mut self, view: View) {
        self.view = view;
        self.list.cancel(&mut self.desk.dirty);
        self.desk.redraw();
    }

    /// Una schermata con un campo: l'indirizzo, o il codice. `start`: ciò che c'è già scritto.
    fn show_field(&mut self, view: View, start: &str, wrong: Option<Word>) {
        let help = self.word(if view == View::Address { Word::AddressHelp } else { Word::CodeHelp });
        self.help = paragraph(&mut self.desk, help, Ink::DIM, 968);
        let lang = self.desk.lang;
        self.wrong = wrong.map(|w| paragraph(&mut self.desk, w.get(lang), Ink::ERROR, 968));
        self.field.wipe(&mut self.desk.dirty);
        self.field.reveal();
        for c in start.chars() {
            self.field.push(c, &mut self.desk.dirty);
        }
        self.keyboard.reset(&mut self.desk.dirty);
        self.keyboard.set_ready(!start.is_empty(), &mut self.desk.dirty);
        self.show(view);
    }

    fn show_message(&mut self, view: View, text: &str) {
        self.message = centered(&mut self.desk, text, 24, Ink::TEXT);
        self.show(view);
    }

    fn show_work(&mut self, stage: Stage) {
        self.stage = stage;
        let word = self.word(match stage {
            Stage::Thinking => Word::Thinking,
            Stage::Writing => Word::Writing,
            Stage::Trying => Word::Trying,
            Stage::Fixing => Word::Fixing,
            Stage::Looking => Word::Looking,
        });
        self.big = flow(&mut self.desk.t, [Span { text: word, look: Look::new(72).bold(), ink: Ink::ACCENT }], Shape { align: flow::Align::Center, ..Shape::new(WIDE) });
        self.show(View::Work);
    }

    fn set_wish(&mut self, text: &str) {
        self.wish = centered(&mut self.desk, text, 20, Ink::DIM);
    }

    fn show_ask(&mut self, changing: bool) {
        self.changing = changing;
        self.pad.set(&mut self.desk.t, "", 0, &mut self.desk.dirty);
        self.keyboard.reset(&mut self.desk.dirty);
        self.keyboard.set_ready(true, &mut self.desk.dirty);
        self.show(View::Ask);
    }

    fn show_page(&mut self, id: &str, name: &str, said: &str, last: Option<&Made>) {
        let made = last.filter(|m| m.id == id);
        let said = made.map_or(said, |m| &m.text).to_string();
        let page = Page { id: id.into(), name: made.map_or(name, |m| &m.name).into(), text: paragraph(&mut self.desk, &said, Ink::TEXT, SIDE.w), said, picture: made.and_then(|m| pixels(&m.picture)), tale: None, note: None };
        self.page = Some(page);
        self.show(View::Page);
    }

    fn set_note(&mut self, note: Option<Word>) {
        if let Some(p) = &mut self.page {
            p.note = note;
            self.desk.dirty.mark(NOTE);
        }
    }

    fn typing(&self) -> bool {
        matches!(self.view, View::Address | View::Code | View::Ask)
    }

    fn paint(&self, p: &mut Painter) {
        let d = &self.desk;
        let word = |w: Word| w.get(d.lang);
        let ramp = ramps(p.theme(), Color::Screen);
        let line = |p: &mut Painter, y: i32, text: &str, ink: Color| p.label(&BODY, Rect::new(0, y, 1024, 48), Align::Center, text.chars(), ink, Color::Screen);
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        let title = match self.view {
            View::Address => Word::Pc,
            View::Code => Word::Code,
            View::Ask if self.changing => Word::Change,
            View::Ask => Word::New,
            View::Failed => Word::Failed,
            _ => Word::Title,
        };
        p.label(&TITLE, HEAD, Align::Left, word(title).chars(), Color::Text, Color::Screen);
        match self.view {
            View::Address | View::Code => {
                self.wrong.as_ref().unwrap_or(&self.help).paint(&d.t, p, HELP, &ramp);
                self.field.paint(p);
                self.keyboard.paint(p, d.lang, Text::Next);
            }
            View::Calling => line(p, 270, word(Word::Calling), Color::Dim),
            View::Offline => {
                self.message.paint(&d.t, p, ((1024 - WIDE) / 2, 220), &ramp);
                self.left.paint(p, word(Word::OtherPc), None, Style::Normal, true, Color::Screen);
                self.right.paint(p, word(Word::Retry), None, Style::Primary, true, Color::Screen);
            }
            View::Failed => {
                self.message.paint(&d.t, p, ((1024 - WIDE) / 2, 200), &ramp);
                self.mid.paint(p, word(Word::Back), None, Style::Normal, true, Color::Screen);
            }
            View::Home => {
                self.go.paint(p, word(Word::OtherPc), None, Style::Normal, true, Color::Screen);
                self.new.paint(p, word(Word::New), Some(Icon::Plus), Style::Primary, true, Color::Screen);
                if self.apps.is_empty() {
                    return p.label(&SMALL, Rect::new(0, 300, 1024, 40), Align::Center, word(Word::Empty).chars(), Color::Dim, Color::Screen);
                }
                self.list.paint(p, |p, i, r, under| {
                    if let Some((_, name)) = self.apps.get(i) {
                        p.label(&BODY, Rect::new(r.x + 24, r.y, r.w - 48, r.h), Align::Left, name.chars(), Color::Text, under);
                        p.fill(Rect::new(r.x + 16, r.bottom() - 1, r.w - 32, 1), Color::Panel);
                    }
                });
                self.list.paint_bar(p, LIST.right() + 8);
            }
            View::Ask => {
                let ready = !self.pad.text().trim().is_empty();
                self.go.paint(p, word(if self.changing { Word::ChangeGo } else { Word::Build }), None, Style::Primary, ready, Color::Screen);
                p.round(BOX, R16, Color::Accent, Color::Screen);
                p.round(BOX.inset(2), R16, Color::Panel, Color::Accent);
                self.pad.paint(&d.t, p, true, Color::Panel);
                self.keyboard.paint(p, d.lang, Text::NewLine);
            }
            View::Work => {
                line(p, 150, "Claude", Color::Dim);
                self.big.paint(&d.t, p, ((1024 - WIDE) / 2, 196), &ramp);
                self.wish.paint(&d.t, &mut p.clipped(Rect::new(0, 310, 1024, 110)), ((1024 - WIDE) / 2, 310), &ramp);
                self.mid.paint(p, word(Word::Stop), None, Style::Normal, true, Color::Screen);
            }
            View::Page => {
                let Some(page) = &self.page else { return };
                p.round(FRAME, R12, Color::Panel, Color::Screen);
                match &page.picture {
                    Some((w, h, pixels)) => {
                        let at = Rect::new(FRAME.x + (FRAME.w - *w as i32) / 2, FRAME.y + (FRAME.h - *h as i32) / 2, *w as i32, *h as i32);
                        p.rows(at, |y, x, row| {
                            let from = (y - at.y) as usize * w + (x - at.x) as usize;
                            if let Some(line) = pixels.get(from..from + row.len()) {
                                row.copy_from_slice(line);
                            }
                        });
                    }
                    None => p.label(&TITLE, FRAME.inset(24), Align::Center, page.name.chars(), Color::Dim, Color::Panel),
                }
                p.label(&TITLE, SIDE, Align::Left, page.name.chars(), Color::Text, Color::Screen);
                page.text.paint(&d.t, &mut p.clipped(Rect::new(SIDE.x, 172, SIDE.w, 212)), (SIDE.x, 172), &ramp);
                let fell = page.tale.is_some();
                if let Some(note) = page.note {
                    let ink = if matches!(note, Word::Installing) { Color::Dim } else { Color::Error };
                    p.label(&SMALL, NOTE, Align::Left, word(note).chars(), ink, Color::Screen);
                }
                let busy = page.note == Some(Word::Installing);
                self.page_l.paint(p, word(if fell { Word::Fix } else { Word::Open }), None, Style::Primary, !busy, Color::Screen);
                self.page_r.paint(p, word(Word::ChangeGo), None, Style::Normal, !busy, Color::Screen);
            }
        }
    }
}

struct Show<'a>(&'a Sight);

impl Face for Show<'_> {
    fn paint(&self, p: &mut Painter) {
        self.0.paint(p);
    }
}

/// Scrive i file di un'app nella sua cartella, e dice qual è.
async fn install(id: String, parcel: Vec<(String, Vec<u8>)>) -> Result<String, Error> {
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) && !s.starts_with('.');
    if !plain(&id) || parcel.iter().any(|(name, _)| !name.split('/').all(plain)) {
        return Err(Error::Name);
    }
    files::card().await?;
    let folder = format!("1/App/{id}.app");
    let make = async |path: &str| match files::make_folder(path).await {
        Ok(()) | Err(Error::Exists) => Ok(()),
        Err(e) => Err(e),
    };
    make("1/App").await?;
    make(&folder).await?;
    for (name, data) in parcel {
        let path = format!("{folder}/{name}");
        for (slash, _) in path.match_indices('/').filter(|s| s.0 > folder.len()) {
            make(&path[..slash]).await?;
        }
        let mut draft = files::create(&path, data.len() as u64).await?;
        let mut room = Buffer::new(Buffer::MOST.min(data.len().max(1)));
        for piece in data.chunks(room.len()) {
            room[..piece.len()].copy_from_slice(piece);
            room = draft.write(room, piece.len()).await?;
        }
        draft.replace(&path).await?;
    }
    Ok(folder)
}

struct Projects {
    s: Sight,
    /// Dov'è l'officina, e il suo codice.
    pc: Option<(String, u16, Code)>,
    /// L'indirizzo scritto, finché manca il codice.
    host: Option<(String, u16)>,
    line: Option<Line>,
    /// Da dire appena ci si è riconosciuti.
    queued: Option<Ask>,
    /// Si è chiesto un lavoro, e l'officina non ha ancora detto di averlo cominciato.
    asked: bool,
    /// L'ultima app costruita, con la sua immagine.
    last: Option<Made>,
    installing: Option<Task<Result<String, Error>>>,
}

impl Projects {
    fn new(app: &App) -> Self {
        let mut room = [0; 256];
        let pc = kept(&mut room).and_then(|n| {
            let mut parts = core::str::from_utf8(&room[..n]).ok()?.splitn(3, '\n');
            Some((parts.next()?.to_string(), parts.next()?.parse().ok()?, Code::read(parts.next()?)?))
        });
        let mut me = Self { s: Sight::new(app), pc, host: None, line: None, queued: None, asked: false, last: None, installing: None };
        // Si torna da una prova: la pagina di quell'app, con ciò che è successo.
        let mut back = core::str::from_utf8(app.state).unwrap_or_default().splitn(3, '\n');
        if let (Some(id), Some(name), Some(said), true) = (back.next(), back.next(), back.next(), me.pc.is_some()) {
            me.s.show_page(id, name, said, None);
            let how = app.tale.split('\n').next().unwrap_or_default();
            let note = [(abi::tale::FELL, Word::Fell), (abi::tale::ABSENT, Word::Absent)].into_iter().find(|n| n.0 == how).map(|n| n.1);
            if let (Some(page), Some(_)) = (&mut me.s.page, note) {
                (page.tale, page.note) = (Some(app.tale.into()), note);
            }
            me.call(rusty_sdk::now());
        } else if me.pc.is_some() {
            me.retry(rusty_sdk::now());
        } else {
            me.s.show_field(View::Address, "", None);
        }
        me
    }

    fn call(&mut self, t: u64) {
        let Some((host, port, code)) = &self.pc else { return };
        match Line::call(host, *port, code, t) {
            Ok(line) => self.line = Some(line),
            Err(lost) => self.lost(lost),
        }
    }

    fn retry(&mut self, t: u64) {
        self.s.show(View::Calling);
        self.call(t);
    }

    /// Dice una cosa all'officina, richiamandola se serve.
    fn send(&mut self, ask: Ask, t: u64) {
        match &mut self.line {
            Some(line) if line.is_open() => line.send(&ask),
            Some(_) => self.queued = Some(ask),
            None => {
                self.queued = Some(ask);
                self.call(t);
            }
        }
    }

    fn lost(&mut self, lost: Lost) {
        self.line = None;
        let waiting = self.queued.take().is_some() || self.asked || self.s.page.as_ref().is_some_and(|p| p.note == Some(Word::Installing));
        self.asked = false;
        if lost == Lost::Stranger {
            let code = self.pc.take().map(|p| p.2.text()).unwrap_or_default();
            return self.s.show_field(View::Code, &code, Some(Word::WrongCode));
        }
        // Chi sta guardando un'app o scrivendo non viene interrotto: se ne accorge quando chiede qualcosa.
        if waiting || matches!(self.s.view, View::Calling | View::Home | View::Work) {
            self.s.set_note(None);
            let text = self.s.word(if lost == Lost::Unreachable { Word::Unreachable } else { Word::Dropped });
            self.s.show_message(View::Offline, text);
        }
    }

    fn told(&mut self, tell: Tell) {
        let view = self.s.view;
        match tell {
            Tell::Apps(apps) => {
                self.s.list.set_count(apps.len(), &mut self.s.desk.dirty);
                self.s.apps = apps;
            }
            Tell::Idle if self.asked => {}
            Tell::Idle => {
                if matches!(view, View::Calling | View::Work) {
                    self.s.show(View::Home);
                }
            }
            Tell::Working(stage) => {
                self.asked = false;
                if matches!(view, View::Calling | View::Home | View::Work) {
                    self.s.show_work(stage);
                }
            }
            Tell::Busy => {
                self.asked = false;
                let text = self.s.word(Word::Busy);
                self.s.set_wish(text);
                self.s.show_work(self.s.stage);
            }
            Tell::Done(made) => {
                self.asked = false;
                match (view, &mut self.s.page) {
                    (View::Work, _) => self.s.show_page(&made.id, &made.name, &made.text, Some(&made)),
                    (View::Calling, _) => self.s.show(View::Home),
                    (View::Page, Some(page)) if page.id == made.id && page.picture.is_none() => {
                        page.picture = pixels(&made.picture);
                        self.s.desk.dirty.mark(FRAME);
                    }
                    _ => {}
                }
                self.last = Some(made);
            }
            Tell::Failed(why) => {
                let waiting = core::mem::take(&mut self.asked) || self.s.page.as_ref().is_some_and(|p| p.note == Some(Word::Installing));
                self.s.set_note(None);
                match view {
                    View::Calling => self.s.show(View::Home),
                    View::Work | View::Page if waiting || view == View::Work => self.s.show_message(View::Failed, &why),
                    _ => {}
                }
            }
            Tell::Parcel { id, files } => self.installing = Some(Box::pin(install(id, files))),
        }
    }

    /// Il tasto in alto a destra, o invio.
    fn enter(&mut self, t: u64) {
        let text: String = self.s.field.text().trim().into();
        match self.s.view {
            View::Address => match address(&text) {
                Some(host) => {
                    self.host = Some(host);
                    self.s.show_field(View::Code, "", None);
                }
                None => self.s.show_field(View::Address, &text, Some(Word::BadAddress)),
            },
            View::Code => match (Code::read(&text), self.host.clone().or(self.pc.as_ref().map(|p| (p.0.clone(), p.1)))) {
                (Some(code), Some((host, port))) => {
                    // Resta affidato al sistema: la prossima volta non si chiede.
                    let _ = keep(format!("{host}\n{port}\n{}", code.text()).as_bytes());
                    self.pc = Some((host, port, code));
                    self.line = None;
                    self.retry(t);
                }
                _ => self.s.show_field(View::Code, &text, Some(Word::BadCode)),
            },
            View::Ask => {
                let text = self.s.pad.text().trim().to_string();
                if text.is_empty() {
                    return;
                }
                let page = self.s.page.as_ref().filter(|_| self.s.changing);
                let ask = Ask::Wish { id: page.map(|p| p.id.clone()), trail: page.and_then(|p| p.tale.clone()), text: text.clone() };
                self.wish(ask, &text, t);
            }
            _ => {}
        }
    }

    fn wish(&mut self, ask: Ask, text: &str, t: u64) {
        self.asked = true;
        self.s.set_wish(text);
        self.s.show_work(Stage::Thinking);
        self.send(ask, t);
    }

    fn write(&mut self, event: KeyEvent, t: u64) {
        let d = &mut self.s.desk;
        if self.s.view == View::Ask {
            self.s.pad.write(&mut d.t, event, &mut d.dirty);
            return d.dirty.mark(GO);
        }
        match event {
            KeyEvent::Char(c) => self.s.field.push(c, &mut d.dirty),
            KeyEvent::Backspace => self.s.field.pop(&mut d.dirty),
            KeyEvent::Enter => return self.enter(t),
        }
        self.s.keyboard.set_ready(!self.s.field.as_bytes().is_empty(), &mut d.dirty);
    }

    /// La pagina di un'app: i due tasti.
    fn page_touch(&mut self, g: Gesture, t: u64) {
        let (left, right) = (self.s.page_l.touch(g, &mut self.s.desk.dirty), self.s.page_r.touch(g, &mut self.s.desk.dirty));
        let Some(page) = &self.s.page else { return };
        if page.note == Some(Word::Installing) {
            return;
        }
        if left && page.tale.is_some() {
            let text = self.s.word(Word::FixWish);
            self.s.changing = true;
            self.wish(Ask::Wish { id: Some(page.id.clone()), text: text.into(), trail: page.tale.clone() }, text, t);
        } else if left {
            let id = page.id.clone();
            self.s.set_note(Some(Word::Installing));
            self.send(Ask::Fetch { id }, t);
        } else if right {
            self.s.show_ask(true);
        }
    }
}

impl Scene for Projects {
    fn desk(&mut self) -> &mut Desk {
        &mut self.s.desk
    }

    fn touch(&mut self, g: Gesture, t: u64) -> bool {
        let s = &mut self.s;
        if s.back.touch(g, &mut s.desk.dirty) {
            match s.view {
                View::Address if self.pc.is_some() => self.retry(t),
                View::Code => {
                    let host = self.host.as_ref().map(|h| h.0.clone()).unwrap_or_default();
                    s.show_field(View::Address, &host, None);
                }
                View::Ask if s.changing => s.show(View::Page),
                View::Ask | View::Page | View::Failed => s.show(View::Home),
                // Il lavoro continua sul PC: lo si ritrova tornando.
                _ => return false,
            }
            return true;
        }
        match s.view {
            View::Address | View::Code | View::Ask => {
                if s.view == View::Ask {
                    if s.go.touch(g, &mut s.desk.dirty) {
                        self.enter(t);
                        return true;
                    }
                    s.pad.touch(g, &mut s.desk.dirty);
                } else {
                    s.field.touch(g, &mut s.desk.dirty);
                }
                if let Some(event) = s.keyboard.touch(g, t, &mut s.desk.dirty) {
                    self.write(event, t);
                }
            }
            View::Offline => {
                let (other, again) = (s.left.touch(g, &mut s.desk.dirty), s.right.touch(g, &mut s.desk.dirty));
                if other {
                    let host = self.pc.as_ref().map(|p| p.0.clone()).unwrap_or_default();
                    self.host = None;
                    s.show_field(View::Address, &host, None);
                } else if again {
                    self.retry(t);
                }
            }
            View::Failed => {
                if s.mid.touch(g, &mut s.desk.dirty) {
                    s.show(View::Home);
                }
            }
            View::Home => {
                if s.go.touch(g, &mut s.desk.dirty) {
                    let host = self.pc.as_ref().map(|p| p.0.clone()).unwrap_or_default();
                    self.host = None;
                    s.show_field(View::Address, &host, None);
                } else if s.new.touch(g, &mut s.desk.dirty) {
                    s.show_ask(false);
                } else if let Some((id, name)) = s.list.touch(g, t, &mut s.desk.dirty).and_then(|i| s.apps.get(i).cloned()) {
                    s.show_page(&id, &name, "", self.last.as_ref());
                }
            }
            View::Work => {
                if s.mid.touch(g, &mut s.desk.dirty) {
                    self.asked = false;
                    self.send(Ask::Stop, t);
                }
            }
            View::Page => self.page_touch(g, t),
            View::Calling => {}
        }
        true
    }

    fn typing(&self) -> bool {
        self.s.typing()
    }

    fn tick(&mut self, t: u64) -> u64 {
        while let Some(news) = self.line.as_mut().and_then(|l| l.turn(t)) {
            match news {
                News::Open => {
                    if let (Some(ask), Some(line)) = (self.queued.take(), &mut self.line) {
                        line.send(&ask);
                    }
                }
                News::Tell(tell) => self.told(tell),
                News::Lost(lost) => self.lost(lost),
            }
        }
        if let Some(done) = files::poll(&mut self.installing) {
            let state = self.s.page.as_ref().map(|p| format!("{}\n{}\n{}", p.id, p.name, p.said)).unwrap_or_default();
            // Se va, da qui non si torna: l'app si apre, e alla fine si riparte.
            let trouble = match done {
                Ok(folder) => Some(files::hand(&folder, state.as_bytes())),
                Err(e) => Some(e),
            };
            self.s.set_note(trouble.map(|e| if e == Error::Gone { Word::NoCard } else { Word::CardTrouble }));
            self.s.desk.dirty.mark(PAGE_L);
        }
        let mut next = u64::MAX;
        if self.s.typing() {
            if let Some(event) = self.s.keyboard.tick(t) {
                self.write(event, t);
            }
            next = self.s.keyboard.repeats_at().unwrap_or(u64::MAX);
        }
        if self.s.view == View::Home {
            self.s.list.tick(t, &mut self.s.desk.dirty);
            if self.s.list.gliding() {
                next = t + 8_000;
            }
        }
        // La rete non sveglia: si guarda spesso solo quando si aspetta qualcosa.
        let waiting = self.installing.is_some() || self.asked || self.queued.is_some() || self.s.view == View::Calling;
        match &self.line {
            Some(line) if waiting || !line.is_open() || line.sending() => next.min(t + 30_000),
            Some(_) => next.min(t + 200_000),
            None if self.installing.is_some() => next.min(t + 30_000),
            None => next,
        }
    }

    fn face(&self) -> impl Face {
        Show(&self.s)
    }
}

pub fn main(app: App) {
    let projects = Projects::new(&app);
    rusty_desk::run(app, projects);
}
