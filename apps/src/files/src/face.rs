//! La schermata: a sinistra dove sei, a destra che cosa c'è, al centro ciò che guardi.
//!
//! Solo stato e disegno. I file non li tocca: dice che cosa ha scelto l'utente, con un [`Act`], e la regia fa il resto.

use crate::{
    names::{self, allowed, shorten, split, wrap},
    preview::{Preview, Room},
    words::Word,
};
use alloc::{string::String, vec::Vec};
use rusty_sdk::files::Entry;
use rusty_ui::{
    Align, Bands, Icon, Painter, R4, R12, R16, Rect,
    font::{BODY, SMALL, TITLE},
    input::Gesture,
    keyboard::{KeyEvent, Keyboard},
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, Line, List, Style},
};
use core::fmt::Write;

/// Che cosa ha scelto l'utente.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Act {
    /// Un passo indietro. Dalla radice si esce.
    Back,
    /// Una delle cartelle attraversate, contando dalla prima.
    Level(usize),
    /// Una riga dell'elenco: una cartella si apre, un file si guarda.
    Open(usize),
    /// Aprire il file scelto con la sua app.
    Launch,
    /// Prendere la riga scelta, per copiarla o spostarla.
    Take { moving: bool },
    /// Metterla nella cartella che si vede.
    Put,
    /// Lasciarla dov'era.
    Drop,
    Rename(String),
    /// Eliminare la riga scelta. L'utente ha già confermato.
    Erase,
    /// Fermare il lavoro in corso.
    Stop,
}

/// Una riga dell'elenco, pronta da disegnare.
pub struct Row {
    pub entry: Entry,
    icon: Icon,
    short: String,
}

impl Row {
    pub fn new(entry: Entry, volume: bool) -> Self {
        let icon = match () {
            () if volume => Icon::Card,
            () if entry.folder => Icon::Folder,
            () if names::is_picture(&entry.name) => Icon::Picture,
            () => Icon::Page,
        };
        Self { icon, short: shorten(&entry.name, &SMALL, LIST.w - NAME - 12), entry }
    }
}

/// Che cosa si vede al centro, oltre a ciò che si è scelto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Look,
    /// Che cosa fare della riga tenuta premuta.
    Choose,
    /// Eliminare davvero?
    Sure,
    /// La tastiera, a tutto schermo.
    Rename,
    /// Un lavoro in corso.
    Work(Word),
    /// Qualcosa è andato storto.
    Said(Word),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Looking,
    Missing,
    In,
}

/// Ciò che si sta portando in giro per le cartelle.
pub struct Carried {
    pub moving: bool,
    /// Nella cartella che si vede si può posare.
    pub fits: bool,
    name: Vec<String>,
    how: Vec<String>,
}

const SCREEN: Rect = Rect::new(0, 0, 1024, 600);
const BACK: Rect = Rect::new(12, 12, 72, 72);
const CRUMBS: Rect = Rect::new(8, 96, 212, 440);
const CRUMB: i32 = 56;
const FREE: Rect = Rect::new(20, 548, 200, 36);
const CENTER: Rect = Rect::new(232, 0, 400, 600);
/// L'anteprima, e sotto il nome e i dettagli.
const BOX: Rect = Rect::new(CENTER.x, 24, 400, 400);
const PAD: i32 = 18;
const LINE: i32 = 26;
const LIST: Rect = Rect::new(652, 0, 348, 600);
const ROW: i32 = 60;
const BAR: i32 = 1008;
/// Dove comincia il nome in una riga.
const NAME: i32 = 56;
const WIDE: Rect = Rect::new(CENTER.x, 440, CENTER.w, 76);
/// Il pulsante che apre il file con la sua app, sotto il nome.
const WITH: Rect = Rect::new(CENTER.x, 516, CENTER.w, 72);
const LEFT: Rect = Rect::new(CENTER.x, 440, 192, 76);
const RIGHT: Rect = Rect::new(CENTER.right() - 192, 440, 192, 76);
const FIELD: Rect = Rect::new(24, 104, 976, 72);
const KEYS: i32 = SCREEN.h - Keyboard::HEIGHT;

/// Lo spazio dell'anteprima.
pub const ROOM: Room = Room { side: BOX.w as u32, width: BOX.w - 2 * PAD, lines: ((BOX.h - 2 * PAD) / LINE) as usize, under: [16, 16, 16] };

const fn choice(i: i32) -> Rect {
    Rect::new(CENTER.x + i % 2 * 204, 216 + i / 2 * 100, 196, 88)
}

const CHOICES: [(Word, Icon, Style); 4] =
    [(Word::Copy, Icon::Copy, Style::Normal), (Word::Move, Icon::Move, Style::Normal), (Word::Rename, Icon::Pen, Style::Normal), (Word::Erase, Icon::Trash, Style::Danger)];

pub struct Face {
    pub lang: Lang,
    dirty: Bands,
    slot: Slot,
    mode: Mode,
    back: Button,
    /// Le cartelle attraversate, e il loro elenco.
    trail: Vec<String>,
    crumbs: List,
    free: String,
    /// Il volume si può cambiare; e l'elenco è di file, non di volumi.
    writable: bool,
    inside: bool,
    rows: Vec<Row>,
    list: List,
    chosen: Option<usize>,
    preview: Option<Preview>,
    /// «Apri con…», se c'è un'app per il file scelto.
    with: Option<String>,
    /// Nome e dettagli della riga scelta, già a capo.
    name: Vec<String>,
    details: [String; 2],
    /// Un errore spiegato, o che cosa comporta eliminare.
    said: Vec<String>,
    /// Di questa cartella, quando non si è scelto niente.
    about: [String; 2],
    hint: Vec<String>,
    carried: Option<Carried>,
    choices: [Button; 4],
    left: Button,
    right: Button,
    wide: Button,
    open: Button,
    percent: Option<u32>,
    slow: bool,
    /// Il nome che si sta scrivendo, il suo tipo che resta com'è, e che cosa non va.
    field: String,
    kind: String,
    wrong: Option<Word>,
    keyboard: Keyboard,
}

impl Face {
    pub fn new(lang: Lang) -> Self {
        Self {
            lang,
            dirty: Bands::ALL,
            slot: Slot::Looking,
            mode: Mode::Look,
            back: Button::new(BACK),
            trail: Vec::new(),
            crumbs: List::new(CRUMBS, CRUMB),
            free: String::new(),
            writable: false,
            inside: false,
            rows: Vec::new(),
            list: List::new(LIST, ROW),
            chosen: None,
            preview: None,
            with: None,
            name: Vec::new(),
            details: Default::default(),
            about: Default::default(),
            hint: wrap(Word::Hint.get(lang), &SMALL, CENTER.w - 40, 4),
            said: Vec::new(),
            carried: None,
            choices: [0, 1, 2, 3].map(|i| Button::new(choice(i))),
            left: Button::new(LEFT),
            right: Button::new(RIGHT),
            wide: Button::new(WIDE),
            open: Button::new(WITH),
            percent: None,
            slow: false,
            field: String::new(),
            kind: String::new(),
            wrong: None,
            keyboard: Keyboard::new(KEYS),
        }
    }

    pub fn take_dirty(&mut self) -> Bands {
        self.dirty.take()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Cambia ciò che si può fare: un dito già appoggiato non deve premere il pulsante nuovo.
    pub fn set_mode(&mut self, mode: Mode) {
        for b in self.choices.iter_mut().chain([&mut self.back, &mut self.left, &mut self.right, &mut self.wide, &mut self.open]) {
            b.cancel(&mut self.dirty);
        }
        if mode == Mode::Rename
            && let Some(row) = self.chosen.and_then(|i| self.rows.get(i))
        {
            let (stem, kind) = split(&row.entry.name, row.entry.folder);
            (self.field, self.kind, self.wrong) = (stem.into(), kind.into(), None);
            self.keyboard.reset(&mut self.dirty);
            self.keyboard.set_ready(false, &mut self.dirty);
        }
        let said = match mode {
            Mode::Said(word) => word,
            Mode::Sure if self.chosen().is_some_and(|r| r.entry.folder) => Word::ForeverAll,
            _ => Word::Forever,
        };
        self.said = wrap(said.get(self.lang), &SMALL, CENTER.w - 40, 4);
        (self.mode, self.percent) = (mode, None);
        self.dirty = Bands::ALL;
    }

    pub fn set_slot(&mut self, slot: Slot) {
        if slot == self.slot {
            return;
        }
        self.slot = slot;
        self.dirty = Bands::ALL;
        if slot != Slot::In {
            self.rows.clear();
            self.trail.clear();
            self.free.clear();
            (self.carried, self.inside) = (None, false);
            self.list.set_count(0, &mut self.dirty);
            self.crumbs.set_count(0, &mut self.dirty);
            self.choose(None);
            self.set_mode(Mode::Look);
        }
    }

    pub fn set_free(&mut self, free: Option<u64>) {
        let text = free.map(|f| alloc::format!("{} {}", names::size(f, self.lang), Word::Free.get(self.lang))).unwrap_or_default();
        if text != self.free {
            self.free = text;
            self.dirty.mark(FREE);
        }
    }

    /// Una cartella nuova, scorsa fino a `place`. `hidden` è quante cose non si mostrano.
    pub fn show(&mut self, trail: Vec<String>, rows: Vec<Row>, hidden: usize, place: i32, (inside, writable): (bool, bool)) {
        let how_many = |n: usize, one: Word, many: Word| alloc::format!("{} {}", names::count(n, self.lang), if n == 1 { one } else { many }.get(self.lang));
        self.about = [
            if rows.is_empty() { Word::Empty.get(self.lang).into() } else { how_many(rows.len(), Word::One, Word::Many) },
            if hidden > 0 { alloc::format!("+ {}", how_many(hidden, Word::HiddenOne, Word::Hidden)) } else { String::new() },
        ];
        (self.trail, self.rows, self.inside, self.writable, self.slow) = (trail, rows, inside, writable, false);
        self.list.set_count(self.rows.len(), &mut self.dirty);
        self.list.jump(place, &mut self.dirty);
        self.crumbs.set_count(self.trail.len(), &mut self.dirty);
        self.crumbs.reveal(self.trail.len().saturating_sub(1), &mut self.dirty);
        self.choose(None);
        self.dirty = Bands::ALL;
    }

    /// La cartella è grande, o la scheda lenta: si dice che si sta leggendo.
    pub fn set_slow(&mut self) {
        if !core::mem::replace(&mut self.slow, true) {
            self.dirty.mark(CENTER);
        }
    }

    pub fn place(&self) -> i32 {
        self.list.place()
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn chosen(&self) -> Option<&Row> {
        self.chosen.and_then(|i| self.rows.get(i))
    }

    /// Sceglie una riga, o nessuna. L'anteprima arriva dopo.
    pub fn choose(&mut self, i: Option<usize>) {
        (self.chosen, self.preview, self.with) = (i, None, None);
        if let Some(e) = self.chosen().map(|r| r.entry.clone()) {
            self.name = wrap(&e.name, &BODY, CENTER.w, 2);
            let what = if e.folder { Word::Folder.get(self.lang).into() } else { names::size(e.size, self.lang) };
            self.details = [what, names::date(e.changed, self.lang)];
        }
        self.dirty = Bands::ALL;
    }

    /// L'app che apre il file scelto.
    pub fn set_program(&mut self, name: Option<&str>) {
        self.with = name.map(|n| shorten(&alloc::format!("{} {n}", Word::OpenWith.get(self.lang)), &BODY, WITH.w - 32));
        self.dirty.mark(CENTER);
    }

    /// Porta in vista la riga scelta.
    pub fn reveal(&mut self) {
        if let Some(i) = self.chosen {
            self.list.reveal(i, &mut self.dirty);
        }
    }

    pub fn set_preview(&mut self, preview: Preview) {
        if let Preview::Picture(p) = &preview {
            self.details[0].push_str(&alloc::format!(" · {} × {}", p.full.0, p.full.1));
        }
        self.preview = Some(preview);
        self.dirty.mark(CENTER);
    }

    /// `(nome, si sposta, qui si può posare)`.
    pub fn set_carried(&mut self, carried: Option<(&str, bool, bool)>) {
        self.carried = carried.map(|(name, moving, fits)| Carried { moving, fits, name: wrap(name, &BODY, CENTER.w, 2), how: wrap(Word::Where.get(self.lang), &SMALL, CENTER.w, 2) });
        self.dirty = Bands::ALL;
    }

    pub fn set_percent(&mut self, percent: Option<u32>) {
        if percent != self.percent {
            self.percent = percent;
            self.dirty.mark(Rect::new(CENTER.x, 300, CENTER.w, 70));
        }
    }

    /// Il nome scritto non va: si resta lì a correggerlo.
    pub fn set_wrong(&mut self, word: Word) {
        self.wrong = Some(word);
        self.dirty.mark(FIELD.inset(-60));
    }

    /// Scrive con due pollici: un dito nuovo chiude il gesto di quello prima.
    pub fn typing(&self) -> bool {
        self.mode == Mode::Rename
    }

    /// Quando va richiamato [`Face::tick`], se non succede altro.
    pub fn next(&self, now: u64) -> u64 {
        if self.list.gliding() || self.crumbs.gliding() {
            // Quando è lento, tra un pixel e l'altro non c'è niente da disegnare.
            return now + 8_000;
        }
        let hold = self.list.hold_at().filter(|_| self.can_choose()).unwrap_or(u64::MAX);
        hold.min(if self.typing() { self.keyboard.repeats_at().unwrap_or(u64::MAX) } else { u64::MAX })
    }

    /// Tenere premuto serve a qualcosa.
    fn can_choose(&self) -> bool {
        self.inside && self.carried.is_none() && !matches!(self.mode, Mode::Work(_) | Mode::Rename)
    }

    /// Fa passare il tempo. Restituisce la riga tenuta premuta, quando succede.
    pub fn tick(&mut self, now: u64) -> Option<usize> {
        self.list.tick(now, &mut self.dirty);
        self.crumbs.tick(now, &mut self.dirty);
        if self.typing() {
            if let Some(event) = self.keyboard.tick(now) {
                self.write(event);
            }
            return None;
        }
        if !self.can_choose() {
            return None;
        }
        self.list.hold(now, &mut self.dirty)
    }

    pub fn touch(&mut self, g: Gesture, now: u64) -> Option<Act> {
        if let Mode::Work(_) = self.mode {
            return self.wide.touch(g, &mut self.dirty).then_some(Act::Stop);
        }
        let d = &mut self.dirty;
        if self.back.touch(g, d) {
            return match self.mode {
                Mode::Look => Some(Act::Back),
                _ => (self.set_mode(Mode::Look), None).1,
            };
        }
        if self.mode == Mode::Rename {
            let event = self.keyboard.touch(g, now, d)?;
            return self.write(event);
        }
        if let Some(i) = self.crumbs.touch(g, now, d) {
            return Some(Act::Level(i));
        }
        if let Some(i) = self.list.touch(g, now, d) {
            let folder = self.rows.get(i).is_some_and(|r| r.entry.folder);
            // Toccare di nuovo il file che si guarda lo apre.
            if self.chosen == Some(i) && self.with.is_some() && self.carried.is_none() && self.mode == Mode::Look {
                return Some(Act::Launch);
            }
            return (folder || self.carried.is_none()).then_some(Act::Open(i));
        }
        match self.mode {
            Mode::Choose => {
                for (i, b) in self.choices.iter_mut().enumerate() {
                    if (i > 0 && !self.writable) || !b.touch(g, &mut self.dirty) {
                        continue;
                    }
                    match i {
                        0 | 1 => return Some(Act::Take { moving: i == 1 }),
                        2 => self.set_mode(Mode::Rename),
                        _ => self.set_mode(Mode::Sure),
                    }
                    return None;
                }
                self.leave(g);
            }
            Mode::Sure => {
                let (keep, erase) = (self.left.touch(g, d), self.right.touch(g, d));
                if erase {
                    return Some(Act::Erase);
                }
                if keep {
                    self.set_mode(Mode::Look);
                }
            }
            Mode::Said(_) => self.leave(g),
            Mode::Look => {
                let Some(carried) = &self.carried else {
                    return (self.with.is_some() && self.open.touch(g, &mut self.dirty)).then_some(Act::Launch);
                };
                let drop = self.left.touch(g, d);
                if carried.fits && self.right.touch(g, d) {
                    return Some(Act::Put);
                }
                return drop.then_some(Act::Drop);
            }
            Mode::Work(_) | Mode::Rename => {}
        }
        None
    }

    /// Un tocco nel vuoto, al centro, chiude ciò che si era aperto.
    fn leave(&mut self, g: Gesture) {
        if let Gesture::Down { x, y } = g
            && CENTER.contains(x, y)
            && (self.mode != Mode::Choose || self.choices.iter().all(|b| !b.rect.inset(-12).contains(x, y)))
        {
            self.set_mode(Mode::Look);
        }
    }

    fn write(&mut self, event: KeyEvent) -> Option<Act> {
        match event {
            KeyEvent::Char(c) if allowed(c) && self.field.len() + self.kind.len() < 250 => self.field.push(c),
            KeyEvent::Char(_) => return None,
            KeyEvent::Backspace => _ = self.field.pop(),
            KeyEvent::Enter => return self.named().map(Act::Rename),
        }
        self.wrong = None;
        self.dirty.mark(FIELD.inset(-60));
        let ready = self.named().is_some();
        self.keyboard.set_ready(ready, &mut self.dirty);
        None
    }

    /// Il nome nuovo, se va bene ed è diverso. Spazi ai bordi e punti in fondo Windows non li vuole.
    fn named(&self) -> Option<String> {
        let stem = self.field.trim();
        let stem = if self.kind.is_empty() { stem.trim_end_matches([' ', '.']) } else { stem };
        let name = alloc::format!("{stem}{}", self.kind);
        (!stem.is_empty() && self.chosen().is_some_and(|r| r.entry.name != name)).then_some(name)
    }

    pub fn paint(&self, p: &mut Painter) {
        p.fill(SCREEN, Color::Screen);
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        if self.mode == Mode::Rename {
            return self.paint_rename(p);
        }
        self.paint_trail(p);
        self.list.paint(p, |p, i, r, under| {
            let Some(row) = self.rows.get(i) else { return };
            let lit = self.chosen == Some(i);
            let dim = self.carried.is_some() && !row.entry.folder;
            let (ink, icon) = match (lit, dim) {
                (true, _) => (Color::Accent, Color::Accent),
                (_, true) => (Color::Pressed, Color::Pressed),
                _ => (Color::Text, Color::Dim),
            };
            p.icon(row.icon, Rect::new(r.x + 12, r.y, 32, r.h), icon, under);
            p.label(&SMALL, Rect::new(r.x + NAME, r.y, r.w - NAME, r.h), Align::Left, row.short.chars(), ink, under);
        });
        self.list.paint_bar(p, BAR);
        self.paint_center(p);
    }

    /// Le cartelle attraversate: un filo, con un punto per ognuna.
    fn paint_trail(&self, p: &mut Painter) {
        let last = self.trail.len().saturating_sub(1);
        self.crumbs.paint(p, |p, i, r, under| {
            let Some(name) = self.trail.get(i) else { return };
            let (x, y) = (r.x + 24, r.y + r.h / 2);
            if i > 0 {
                p.fill(Rect::new(x - 1, r.y, 2, r.h / 2 - 10), Color::Pressed);
            }
            if i < last {
                p.fill(Rect::new(x - 1, y + 10, 2, r.h / 2 - 10), Color::Pressed);
            }
            let ink = if i == last { Color::Accent } else { Color::Text };
            p.round(Rect::new(x - 5, y - 5, 10, 10), R4, if i == last { Color::Accent } else { Color::Dim }, under);
            p.label(&SMALL, Rect::new(r.x + 44, r.y, r.w - 48, r.h), Align::Left, name.chars(), ink, under);
        });
        p.label(&SMALL, FREE, Align::Left, self.free.chars(), Color::Dim, Color::Screen);
    }

    fn paint_center(&self, p: &mut Painter) {
        let word = |w: Word| w.get(self.lang);
        let middle = |y: i32, h: i32| Rect::new(CENTER.x, y, CENTER.w, h);
        let lines = |p: &mut Painter, y: i32, lines: &[String]| {
            for (i, l) in lines.iter().enumerate() {
                p.label(&SMALL, middle(y + 30 * i as i32, 30), Align::Center, l.chars(), Color::Dim, Color::Screen);
            }
        };
        match self.mode {
            Mode::Work(what) => {
                p.label(&TITLE, middle(160, 48), Align::Center, word(what).chars(), Color::Text, Color::Screen);
                self.paint_name(p, 216);
                let bar = Rect::new(CENTER.x, 320, CENTER.w, 8);
                p.round(bar, R4, Color::Key, Color::Screen);
                if let Some(n) = self.percent {
                    p.round(Rect { w: (bar.w * n as i32 / 100).max(8), ..bar }, R4, Color::Accent, Color::Screen);
                    let mut line = Line::<8>::new();
                    let _ = write!(line, "{n} %");
                    p.label(&SMALL, middle(336, 32), Align::Center, line.chars(), Color::Dim, Color::Screen);
                }
                return self.wide.paint(p, word(Word::Stop), None, Style::Normal, true, Color::Screen);
            }
            Mode::Said(_) => {
                p.label(&BODY, middle(220, 40), Align::Center, word(Word::Failed).chars(), Color::Error, Color::Screen);
                return lines(p, 268, &self.said);
            }
            Mode::Sure => {
                let folder = self.chosen().is_some_and(|r| r.entry.folder);
                p.label(&BODY, middle(150, 40), Align::Center, word(if folder { Word::EraseFolder } else { Word::EraseFile }).chars(), Color::Text, Color::Screen);
                self.paint_name(p, 210);
                lines(p, 300, &self.said);
                self.left.paint(p, word(Word::Cancel), None, Style::Normal, true, Color::Screen);
                return self.right.paint(p, word(Word::Erase), None, Style::Danger, true, Color::Screen);
            }
            Mode::Choose => {
                self.paint_name(p, 130);
                for (i, (b, (what, icon, style))) in self.choices.iter().zip(CHOICES).enumerate() {
                    b.paint(p, word(what), Some(icon), style, i == 0 || self.writable, Color::Screen);
                }
                return;
            }
            Mode::Look | Mode::Rename => {}
        }
        if self.slot != Slot::In || self.slow {
            let missing = self.slot == Slot::Missing;
            p.label(&BODY, middle(256, 40), Align::Center, word(if missing { Word::Missing } else { Word::Looking }).chars(), Color::Text, Color::Screen);
            if missing {
                p.label(&SMALL, middle(300, 32), Align::Center, word(Word::Insert).chars(), Color::Dim, Color::Screen);
            }
            return;
        }
        if let Some(c) = &self.carried {
            p.label(&SMALL, middle(196, 32), Align::Center, word(if c.moving { Word::ToMove } else { Word::ToCopy }).chars(), Color::Dim, Color::Screen);
            self.paint_lines(p, 232, &c.name);
            lines(p, 320, &c.how);
            self.left.paint(p, word(Word::Cancel), None, Style::Normal, true, Color::Screen);
            return self.right.paint(p, word(Word::PutHere), None, Style::Primary, c.fits, Color::Screen);
        }
        if self.chosen().is_some() {
            return self.paint_chosen(p);
        }
        if let Some(name) = self.trail.last() {
            p.label(&TITLE, middle(200, 48), Align::Center, name.chars(), Color::Text, Color::Screen);
            lines(p, 256, &self.about);
            if self.inside && !self.rows.is_empty() {
                lines(p, 480, &self.hint);
            }
        }
    }

    fn paint_name(&self, p: &mut Painter, y: i32) {
        self.paint_lines(p, y, &self.name);
    }

    fn paint_lines(&self, p: &mut Painter, y: i32, lines: &[String]) {
        for (i, l) in lines.iter().enumerate() {
            p.label(&BODY, Rect::new(CENTER.x, y + 36 * i as i32, CENTER.w, 36), Align::Center, l.chars(), Color::Accent, Color::Screen);
        }
    }

    /// Ciò che si è scelto: l'anteprima, il nome, i dettagli.
    fn paint_chosen(&self, p: &mut Painter) {
        match &self.preview {
            Some(Preview::Picture(i)) => {
                let (w, h) = (i.width as i32, i.height as i32);
                let at = Rect::new(BOX.x + (BOX.w - w) / 2, BOX.y + (BOX.h - h) / 2, w, h);
                p.rows(at, |y, x, to| {
                    let from = (y - at.y) as usize * i.width + (x - at.x) as usize;
                    to.copy_from_slice(&i.pixels[from..from + to.len()]);
                });
            }
            Some(Preview::Text(lines)) => {
                p.round(BOX, R16, Color::Panel, Color::Screen);
                for (i, l) in lines.iter().enumerate() {
                    let r = Rect::new(BOX.x + PAD, BOX.y + PAD + LINE * i as i32, BOX.w - 2 * PAD, LINE);
                    p.label(&SMALL, r, Align::Left, l.chars(), Color::Text, Color::Panel);
                }
            }
            // Finché non si sa che cos'è, e quando non c'è niente da mostrare.
            _ => {
                let icon = self.chosen().map_or(Icon::Page, |r| r.icon);
                p.round(BOX, R16, Color::Panel, Color::Screen);
                p.icon(icon, BOX, Color::Dim, Color::Panel);
            }
        }
        let nothing = matches!(self.preview, Some(Preview::Plain)) && self.with.is_none();
        if nothing && self.chosen().is_some_and(|r| !r.entry.folder) {
            p.label(&SMALL, Rect::new(BOX.x, BOX.bottom() - 60, BOX.w, 32), Align::Center, Word::NoApp.get(self.lang).chars(), Color::Dim, Color::Panel);
        }
        // Sopra il pulsante ci stanno due righe: il nome viene prima dei dettagli.
        let lines = if self.with.is_some() { 2 } else { 4 };
        if let Some(with) = &self.with {
            self.open.paint(p, with, None, Style::Primary, true, Color::Screen);
        }
        for (i, l) in self.name.iter().enumerate() {
            p.label(&BODY, Rect::new(CENTER.x, 434 + 34 * i as i32, CENTER.w, 34), Align::Left, l.chars(), Color::Text, Color::Screen);
        }
        let y = 438 + 34 * self.name.len() as i32;
        for (i, l) in self.details.iter().take(lines - self.name.len()).enumerate() {
            p.label(&SMALL, Rect::new(CENTER.x, y + 30 * i as i32, CENTER.w, 30), Align::Left, l.chars(), Color::Dim, Color::Screen);
        }
    }

    fn paint_rename(&self, p: &mut Painter) {
        p.label(&TITLE, Rect::new(104, 12, 800, 72), Align::Left, Word::NewName.get(self.lang).chars(), Color::Text, Color::Screen);
        if p.touches(FIELD) {
            p.round(FIELD, R12, Color::Accent, Color::Screen);
            p.round(FIELD.inset(2), R12, Color::Panel, Color::Accent);
            let room = Rect::new(FIELD.x + 22, FIELD.y + 2, FIELD.w - 44, FIELD.h - 4);
            // Se non ci sta tutto si vede la fine, che è ciò che si sta scrivendo.
            let w = BODY.width(self.field.chars().chain(self.kind.chars())) + 6;
            let mut p = p.clipped(room);
            let base = room.y + (room.h + BODY.cap) / 2;
            let end = p.text(&BODY, room.x + (room.w - w).min(0), base, self.field.chars(), Color::Text, Color::Panel);
            p.fill(Rect::new(end + 1, room.y + room.h / 2 - 16, 2, 32), Color::Accent);
            p.text(&BODY, end + 5, base, self.kind.chars(), Color::Dim, Color::Panel);
        }
        if let Some(w) = self.wrong {
            p.label(&SMALL, Rect::new(FIELD.x + 4, FIELD.bottom() + 8, FIELD.w, 36), Align::Left, w.get(self.lang).chars(), Color::Error, Color::Screen);
        }
        self.keyboard.paint(p, self.lang, Text::Rename);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_ui::font::REPLACEMENT;

    #[test]
    fn every_word_fits_where_it_goes() {
        for lang in Lang::ALL {
            for w in Word::ALL {
                assert!(w.get(lang).chars().all(|c| BODY.glyph(c).at != BODY.glyph(REPLACEMENT).at), "{w:?}");
            }
            let fits = |w: Word, font: &rusty_ui::font::Font, room: i32| {
                let wide = font.width(w.get(lang).chars());
                assert!(wide <= room, "{:?}: {wide} in {room}", w.get(lang));
            };
            CHOICES.iter().for_each(|c| fits(c.0, &BODY, 196 - 16 - 44));
            [Word::Cancel, Word::Erase, Word::PutHere].iter().for_each(|w| fits(*w, &BODY, LEFT.w - 16));
            [Word::Copying, Word::Moving, Word::Erasing].iter().for_each(|w| fits(*w, &TITLE, CENTER.w));
            [Word::EraseFile, Word::EraseFolder, Word::Missing, Word::Failed].iter().for_each(|w| fits(*w, &BODY, CENTER.w));
            fits(Word::Insert, &SMALL, CENTER.w);
            fits(Word::NoApp, &SMALL, BOX.w - 2 * PAD);
        }
    }

    #[test]
    fn the_two_dangerous_buttons_never_overlap() {
        let (first, sure) = (choice(3), RIGHT);
        assert!(first.bottom() + 20 <= sure.y, "chi preme due volte Elimina non conferma niente");
    }
}
