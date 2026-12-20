//! Ciò che sta intorno a un documento che si scrive: gli ultimi aperti, uno nuovo, il nome, salvare, uscire.
//!
//! L'app mette il [`Paper`], cioè il documento aperto col suo schermo; il resto è uguale per tutte.

use crate::{
    Desk, Face, Ink, Scene, load, ramps,
    recent::{self, Recent},
    split,
};
use alloc::{boxed::Box, format, string::String, vec::Vec};
use rusty_hal::TouchState;
use rusty_sdk::{
    App,
    files::{self, Buffer, Draft, Error, Task},
    sound,
};
use rusty_type::{
    Look,
    flow::{Flow, line},
};
use rusty_ui::{
    Icon, Painter, Rect,
    input::Gesture,
    keyboard::{KeyEvent, Keyboard},
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, List, Style, TextField},
};

/// Che cosa chiede un documento a chi gli sta intorno.
#[derive(PartialEq, Eq, Debug)]
pub enum Act {
    Nothing,
    Back,
    Save,
    /// Una copia in un altro formato, accanto al documento: come finisce il nome, e che cosa c'è dentro.
    Export(&'static str, Vec<u8>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Saved {
    Yes,
    No,
    /// Lo sta facendo.
    Now,
}

/// Ciò che di un documento si disegna. Lo fanno due fili insieme, quindi qui dentro non può esserci altro.
pub trait Pane: Sync {
    fn paint(&self, d: &Desk, p: &mut Painter, saved: Saved);
}

/// Un documento aperto, col suo schermo.
pub trait Paper: Sized {
    type Pane: Pane;
    /// Come si chiama l'app, e il pulsante per cominciare, nelle due lingue.
    const TITLE: &'static str;
    const NEW: (&'static str, &'static str);
    /// Come finisce il nome di un file nuovo, col punto.
    const ENDING: &'static str;
    /// Byte di un file, al massimo.
    const MOST: usize;

    fn blank(d: &mut Desk) -> Self;
    /// Da un file. `Err`: perché no, nella lingua giusta.
    fn open(d: &mut Desk, bytes: Vec<u8>) -> Result<Self, &'static str>;
    fn save(&mut self) -> Vec<u8>;
    /// Cambia a ogni modifica.
    fn edits(&self) -> u32;
    /// Un nome per chi non ne ha.
    fn name(&self, d: &Desk) -> String;
    /// Dove si è, in una parola; e tornarci.
    fn place(&self) -> String;
    fn go(&mut self, d: &mut Desk, place: &str);

    fn touch(&mut self, d: &mut Desk, g: Gesture, t: u64) -> Act;
    fn pinch(&mut self, _d: &mut Desk, _fingers: &TouchState, _t: u64) -> bool {
        false
    }
    fn typing(&self) -> bool {
        false
    }
    /// Fa passare il tempo, e dice quando richiamarlo.
    fn tick(&mut self, d: &mut Desk, t: u64) -> u64;
    fn pane(&self) -> &Self::Pane;
    /// Una cosa da dire a chi scrive.
    fn told(&mut self, _d: &mut Desk, _what: &str) {}
    /// Viene da un file che non si può riscrivere uguale, un modello o un testo: si salva altrove.
    fn copy(&self) -> bool {
        false
    }
}

crate::words! {
    Empty: "Apri un documento da Sfoglia, o comincia da qui.", "Open a document from Browse, or start here.";
    Opening: "Si apre…", "Opening…";
    Big: "È troppo grande per la memoria.", "It is too big for the memory.";
    NoCard: "La microSD non c'è.", "There is no microSD.";
    NotFound: "Il file non c'è più.", "The file is no longer there.";
    BadCard: "La microSD non si legge.", "The microSD cannot be read.";
    FullCard: "La microSD è piena.", "The microSD is full.";
    ReadOnly: "In questa microSD non si può scrivere.", "This microSD cannot be written.";
    NotSaved: "Non salvato:", "Not saved:";
    Done: "Salvato accanto:", "Saved next to it:";
    Taken: "C'è già un documento con questo nome.", "There is already a document with this name.";
    Name: "Come si chiama? Va nella cartella Documenti.", "What is its name? It goes in the Documents folder.";
    Folder: "Documenti", "Documents";
    Ask: "Salvare prima di chiudere?", "Save before closing?";
    Save: "Salva", "Save";
    Drop: "Non salvare", "Don't save";
}

const fn corner(y: i32) -> Rect {
    Rect::new(12, y, 72, 72)
}
pub const BACK: Rect = corner(12);
const ROWS: Rect = Rect::new(112, 104, 880, 496);
const ROW: i32 = 84;
const NEW: Rect = Rect::new(692, 16, 300, 68);
const KEYS: i32 = 600 - Keyboard::HEIGHT;
const FIELD: Rect = Rect::new(112, 160, 640, 60);
const GO: Rect = Rect::new(772, 160, 220, 60);
const KEEP: Rect = Rect::new(272, 320, 230, 76);
const DROP: Rect = Rect::new(522, 320, 230, 76);

enum View {
    Start,
    Opening(Option<Task<Result<Vec<u8>, Error>>>),
    Wrong(Flow),
    Paper,
    /// Salvare prima di uscire?
    Ask,
    Naming(Box<(TextField, Keyboard)>),
}

enum Saving {
    /// Prima si fa vedere che si salva: preparare un documento lungo prende un momento.
    Soon(u8),
    Going(Option<Task<Result<(), Error>>>),
}

pub struct Shell<P> {
    desk: Desk,
    view: View,
    paper: Option<P>,
    path: Option<String>,
    /// A che punto delle modifiche era quando si è salvato, e quando si sta salvando.
    saved: u32,
    saving: Option<(Saving, u32)>,
    /// Una copia in un altro formato.
    export: Option<Task<Result<String, Error>>>,
    /// Finito di salvare, si esce.
    leaving: bool,
    over: bool,
    /// Il nome è di un file che ancora non c'è: non deve prendere il posto di un altro.
    fresh: bool,
    /// Aperta per un documento: indietro vuol dire fuori.
    direct: bool,
    recent: Vec<Recent>,
    names: Vec<(Flow, Flow)>,
    list: List,
    title: Flow,
    note: Option<Flow>,
    back: Button,
    new: Button,
    go: Button,
    keep: Button,
    drop: Button,
    keep_at: u64,
}

/// Dopo quanto tempo fermi si ricorda dove si è.
const KEEP_US: u64 = 4_000_000;

async fn draft(path: &str, bytes: &[u8]) -> Result<Draft, Error> {
    let mut draft = files::create(path, bytes.len() as u64).await?;
    let mut room = Buffer::new(Buffer::MOST.min(bytes.len().max(1)));
    for piece in bytes.chunks(Buffer::MOST) {
        room[..piece.len()].copy_from_slice(piece);
        room = draft.write(room, piece.len()).await?;
    }
    Ok(draft)
}

/// Scrive un file accanto agli altri, con un numero se il nome c'è già. Dice come si chiama.
async fn beside(stem: String, ending: &'static str, bytes: Vec<u8>) -> Result<String, Error> {
    let mut draft = draft(&format!("{stem}{ending}"), &bytes).await?;
    for n in 1..100 {
        let path = if n == 1 { format!("{stem}{ending}") } else { format!("{stem} {n}{ending}") };
        match draft.save(&path, None).await {
            Err(Error::Exists) => {}
            done => return done.map(|()| split(&path).0.into()),
        }
    }
    Err(Error::Exists)
}

/// Scrive un file intero. `over`: al posto di quello che c'è, senza che manchi mai.
pub async fn store(path: String, bytes: Vec<u8>, over: bool) -> Result<(), Error> {
    let mut draft = draft(&path, &bytes).await?;
    if over {
        return draft.replace(&path).await;
    }
    if let Some((folder, _)) = path.rsplit_once('/') {
        match files::make_folder(folder).await {
            Ok(()) | Err(Error::Exists) => {}
            Err(e) => return Err(e),
        }
    }
    draft.save(&path, None).await
}

fn not_saved(e: Error, lang: Lang) -> String {
    let why = match e {
        Error::Full => Word::FullCard,
        Error::Gone => Word::NoCard,
        Error::Refused => Word::ReadOnly,
        _ => Word::BadCard,
    };
    format!("{} {}", Word::NotSaved.get(lang), why.get(lang))
}

impl<P: Paper> Shell<P> {
    pub fn new(app: &App) -> Self {
        let mut s = Self {
            desk: Desk::new(app),
            view: View::Start,
            paper: None,
            path: None,
            saved: 0,
            saving: None,
            export: None,
            leaving: false,
            over: false,
            fresh: false,
            direct: app.document.is_some(),
            recent: recent::load(),
            names: Vec::new(),
            list: List::new(ROWS, ROW),
            title: Flow::default(),
            note: None,
            back: Button::new(BACK),
            new: Button::new(NEW),
            go: Button::new(GO),
            keep: Button::new(KEEP),
            drop: Button::new(DROP),
            keep_at: u64::MAX,
        };
        match app.document {
            Some(path) => s.open(path.into()),
            None => s.show_start(),
        }
        s
    }

    fn line(&mut self, text: &str, look: Look, ink: u8, width: i32) -> Flow {
        line(&mut self.desk.t, text, look, ink, width)
    }

    fn say(&mut self, w: Word, ink: u8) -> Flow {
        self.line(w.get(self.desk.lang), Look::new(21), ink, ROWS.w)
    }

    fn show(&mut self, view: View) {
        self.list.cancel(&mut self.desk.dirty);
        (self.view, self.keep_at) = (view, u64::MAX);
        self.desk.redraw();
    }

    fn show_start(&mut self) {
        (self.paper, self.path, self.saving, self.leaving) = (None, None, None, false);
        self.title = self.line(P::TITLE, Look::new(28).bold(), Ink::TEXT, 560);
        self.names = (0..self.recent.len())
            .map(|i| {
                let path = self.recent[i].path.clone();
                let (name, folder) = split(&path);
                (self.line(name, Look::new(21), Ink::TEXT, ROWS.w - 100), self.line(folder, Look::new(16), Ink::DIM, ROWS.w - 100))
            })
            .collect();
        self.list.set_count(self.names.len(), &mut self.desk.dirty);
        self.note = self.names.is_empty().then(|| self.say(Word::Empty, Ink::DIM));
        self.show(View::Start);
    }

    fn open(&mut self, path: String) {
        self.title = self.line(split(&path).0, Look::new(21).bold(), Ink::TEXT, ROWS.w);
        let task = Box::pin({
            let path = path.clone();
            async move { load(&path, P::MOST).await }
        });
        (self.path, self.fresh) = (Some(path), false);
        self.note = Some(self.say(Word::Opening, Ink::DIM));
        self.show(View::Opening(Some(task)));
    }

    fn opened(&mut self, bytes: Vec<u8>) {
        match P::open(&mut self.desk, bytes) {
            Ok(mut paper) => {
                if let Some(r) = self.recent.iter().find(|r| Some(&r.path) == self.path.as_ref()) {
                    paper.go(&mut self.desk, &r.place);
                }
                let copy = paper.copy();
                self.begin(paper);
                self.remember();
                self.fresh = copy;
            }
            Err(why) => {
                sound::cue(sound::Cue::Error);
                self.forget();
                let why = self.line(why, Look::new(21), Ink::ERROR, ROWS.w);
                self.show(View::Wrong(why));
            }
        }
    }

    fn begin(&mut self, paper: P) {
        self.saved = paper.edits();
        self.paper = Some(paper);
        self.show(View::Paper);
    }

    /// Ciò che non si apre non merita un posto tra gli ultimi.
    fn forget(&mut self) {
        let n = self.recent.len();
        self.recent.retain(|r| Some(&r.path) != self.path.as_ref());
        if self.recent.len() != n {
            recent::save(&self.recent);
        }
    }

    fn remember(&mut self) {
        self.keep_at = u64::MAX;
        let (Some(paper), Some(path), false) = (&self.paper, &self.path, self.fresh) else { return };
        let it = Recent { path: path.clone(), place: paper.place() };
        if self.recent.first() != Some(&it) {
            recent::put(&mut self.recent, it);
            recent::save(&self.recent);
        }
    }

    fn is_saved(&self) -> Saved {
        match &self.saving {
            Some(_) => Saved::Now,
            None if self.paper.as_ref().is_some_and(|p| p.edits() != self.saved) => Saved::No,
            None => Saved::Yes,
        }
    }

    /// Indietro. `false`: fuori.
    fn leave(&mut self) -> bool {
        self.remember();
        if self.direct {
            return false;
        }
        self.show_start();
        true
    }

    fn save(&mut self) {
        if self.saving.is_some() || self.path.is_some() && !self.fresh && self.is_saved() == Saved::Yes {
            return;
        }
        if self.path.is_none() || self.fresh {
            return self.ask_name(None);
        }
        let edits = self.paper.as_ref().map_or(0, P::edits);
        self.saving = Some((Saving::Soon(2), edits));
        self.show(View::Paper);
    }

    fn export(&mut self, ending: &'static str, bytes: Vec<u8>) {
        if self.export.is_none() {
            let stem = match (&self.path, &self.paper) {
                (Some(p), _) => p.rsplit_once('.').map_or(p.as_str(), |p| p.0).into(),
                (None, Some(p)) => format!("1/{}", p.name(&self.desk)),
                _ => return,
            };
            self.export = Some(Box::pin(beside(stem, ending, bytes)));
        }
    }

    fn ask_name(&mut self, wrong: Option<Word>) {
        let old = self.path.as_deref().map(|p| String::from(split(p).0.rsplit_once('.').map_or(split(p).0, |n| n.0)));
        let name = old.or_else(|| self.paper.as_ref().map(|p| p.name(&self.desk))).unwrap_or_default();
        self.note = Some(match wrong {
            Some(w) => self.say(w, Ink::ERROR),
            None => self.say(Word::Name, Ink::DIM),
        });
        let (mut field, mut keyboard) = (TextField::new(FIELD), Keyboard::new(KEYS));
        field.reveal();
        name.chars().for_each(|c| field.push(c, &mut self.desk.dirty));
        keyboard.set_ready(!name.is_empty(), &mut self.desk.dirty);
        self.show(View::Naming(Box::new((field, keyboard))));
    }

    fn named(&mut self) {
        let View::Naming(b) = &self.view else { return };
        let mut name: String = b.0.text().trim().into();
        name.retain(|c| !"\\/:*?\"<>|".contains(c));
        if name.is_empty() {
            return;
        }
        self.path = Some(format!("1/{}/{name}{}", Word::Folder.get(self.desk.lang), P::ENDING));
        self.fresh = true;
        self.saving = Some((Saving::Soon(2), self.paper.as_ref().map_or(0, P::edits)));
        self.show(View::Paper);
    }

    /// Porta avanti il salvataggio. `false`: era l'ultima cosa da fare prima di uscire.
    fn go_on(&mut self) -> bool {
        let Some((saving, edits)) = &mut self.saving else { return true };
        let done = match saving {
            Saving::Soon(0) => {
                let (Some(paper), Some(path)) = (&mut self.paper, &self.path) else { return true };
                *edits = paper.edits();
                *saving = Saving::Going(Some(Box::pin(store(path.clone(), paper.save(), !self.fresh))));
                return true;
            }
            Saving::Soon(n) => {
                *n -= 1;
                return true;
            }
            Saving::Going(task) => match files::poll(task) {
                None => return true,
                Some(done) => done,
            },
        };
        let edits = *edits;
        self.saving = None;
        self.desk.redraw();
        match done {
            Ok(()) => {
                sound::cue(sound::Cue::Saved);
                (self.saved, self.fresh) = (edits, false);
                self.remember();
                if core::mem::take(&mut self.leaving) && self.is_saved() == Saved::Yes {
                    return self.leave();
                }
            }
            Err(e) => {
                self.leaving = false;
                sound::cue(sound::Cue::Error);
                if e == Error::Exists {
                    self.ask_name(Some(Word::Taken));
                } else {
                    if self.fresh {
                        self.path = None;
                    }
                    let why = not_saved(e, self.desk.lang);
                    self.note = Some(self.line(&why, Look::new(21), Ink::ERROR, ROWS.w));
                    self.show(View::Ask);
                }
            }
        }
        true
    }

    fn key(&mut self, e: KeyEvent) {
        let View::Naming(b) = &mut self.view else { return };
        let dirty = &mut self.desk.dirty;
        match e {
            KeyEvent::Char(c) => b.0.push(c, dirty),
            KeyEvent::Backspace => b.0.pop(dirty),
            KeyEvent::Enter => return self.named(),
        }
        b.1.set_ready(!b.0.as_bytes().is_empty(), dirty);
        dirty.mark(GO);
    }
}

impl<P: Paper> Scene for Shell<P> {
    fn desk(&mut self) -> &mut Desk {
        &mut self.desk
    }

    fn touch(&mut self, g: Gesture, t: u64) -> bool {
        let dirty = &mut self.desk.dirty;
        if matches!(self.view, View::Paper) {
            let Some(paper) = &mut self.paper else { return false };
            match paper.touch(&mut self.desk, g, t) {
                Act::Nothing => {}
                // Mentre salva si può continuare, ma non andarsene.
                Act::Back if self.saving.is_some() => self.leaving = true,
                Act::Back if self.is_saved() == Saved::No => {
                    self.note = Some(self.say(Word::Ask, Ink::TEXT));
                    self.show(View::Ask);
                }
                Act::Back => return self.leave(),
                Act::Save => self.save(),
                Act::Export(ending, bytes) => self.export(ending, bytes),
            }
            return true;
        }
        if self.back.touch(g, dirty) {
            match self.view {
                View::Start => return false,
                View::Naming(_) | View::Ask => {
                    self.leaving = false;
                    if self.fresh {
                        (self.path, self.fresh) = (None, false);
                    }
                    self.show(View::Paper);
                }
                _ => return self.leave(),
            }
            return true;
        }
        match &mut self.view {
            View::Start => {
                if self.new.touch(g, dirty) {
                    let paper = P::blank(&mut self.desk);
                    self.begin(paper);
                } else if let Some(i) = self.list.touch(g, t, dirty) {
                    self.open(self.recent[i].path.clone());
                }
            }
            View::Naming(b) => {
                b.0.touch(g, dirty);
                if let Some(e) = b.1.touch(g, t, dirty) {
                    self.key(e);
                } else if self.go.touch(g, &mut self.desk.dirty) {
                    self.named();
                }
            }
            View::Ask => {
                if self.keep.touch(g, dirty) {
                    self.leaving = true;
                    self.save();
                } else if self.drop.touch(g, dirty) {
                    // Il segno di dove si era vale anche senza salvare, ma non per un documento che non c'è.
                    return self.leave();
                }
            }
            _ => {}
        }
        true
    }

    fn pinch(&mut self, f: &TouchState, t: u64) -> bool {
        match (&self.view, &mut self.paper) {
            (View::Paper, Some(p)) => p.pinch(&mut self.desk, f, t),
            _ => false,
        }
    }

    fn typing(&self) -> bool {
        match self.view {
            View::Paper => self.paper.as_ref().is_some_and(P::typing),
            View::Naming(_) => true,
            _ => false,
        }
    }

    fn over(&self) -> bool {
        self.over
    }

    fn tick(&mut self, t: u64) -> u64 {
        if !self.go_on() {
            self.over = true;
            return t;
        }
        if let Some(done) = files::poll(&mut self.export) {
            let lang = self.desk.lang;
            sound::cue(if done.is_ok() { sound::Cue::Saved } else { sound::Cue::Error });
            let said = done.map_or_else(|e| not_saved(e, lang), |name| format!("{} {name}", Word::Done.get(lang)));
            if let Some(p) = &mut self.paper {
                p.told(&mut self.desk, &said);
            }
        }
        let mut next = if matches!(self.saving, Some((Saving::Soon(_), _))) { t } else { u64::MAX };
        // Prima di tutto: un documento appena aperto deve avere il suo turno qui sotto, o si vedrebbe vuoto.
        if let View::Opening(task) = &mut self.view {
            match files::poll(task) {
                Some(Ok(bytes)) => self.opened(bytes),
                Some(Err(e)) => {
                    sound::cue(sound::Cue::Error);
                    let why = match e {
                        Error::Full => Word::Big,
                        Error::Gone => Word::NoCard,
                        Error::NotFound => Word::NotFound,
                        _ => Word::BadCard,
                    };
                    if e == Error::NotFound {
                        self.forget();
                    }
                    let why = self.say(why, Ink::ERROR);
                    self.show(View::Wrong(why));
                }
                None => {}
            }
        }
        match &mut self.view {
            View::Start => {
                self.list.tick(t, &mut self.desk.dirty);
                if self.list.gliding() {
                    next = t + 8_000;
                }
            }
            View::Naming(b) => {
                let e = b.1.tick(t);
                next = next.min(b.1.repeats_at().unwrap_or(u64::MAX));
                if let Some(e) = e {
                    self.key(e);
                }
            }
            View::Paper => {
                if let Some(p) = &mut self.paper {
                    next = next.min(p.tick(&mut self.desk, t));
                    // Qualcosa si è mosso: il segno di dove si è aspetta che ci si fermi.
                    if !self.desk.dirty.is_empty() {
                        self.keep_at = t + KEEP_US;
                    }
                }
                if t >= self.keep_at {
                    self.remember();
                }
                next = next.min(self.keep_at);
            }
            _ => {}
        }
        next
    }

    fn face(&self) -> impl Face {
        let what = match &self.view {
            View::Start => What::Start,
            View::Opening(_) => What::Note(self.note.as_ref()),
            View::Wrong(f) => What::Note(Some(f)),
            View::Paper => What::Paper(self.paper.as_ref().map(P::pane)),
            View::Ask => What::Ask,
            View::Naming(b) => What::Naming(&b.0, &b.1),
        };
        let new = if self.desk.lang.words() == Lang::It { P::NEW.0 } else { P::NEW.1 };
        Sight { shell: Frame { desk: &self.desk, names: &self.names, list: &self.list, title: &self.title, note: self.note.as_ref(), back: &self.back, new: &self.new, go: &self.go, keep: &self.keep, drop: &self.drop }, what, new, saved: self.is_saved() }
    }
}

enum What<'a, P> {
    Start,
    Note(Option<&'a Flow>),
    Paper(Option<&'a P>),
    Ask,
    Naming(&'a TextField, &'a Keyboard),
}

struct Frame<'a> {
    desk: &'a Desk,
    names: &'a [(Flow, Flow)],
    list: &'a List,
    title: &'a Flow,
    note: Option<&'a Flow>,
    back: &'a Button,
    new: &'a Button,
    go: &'a Button,
    keep: &'a Button,
    drop: &'a Button,
}

/// Ciò che si vede. Il lavoro in corso non si spartisce tra due fili, e non serve a disegnare.
struct Sight<'a, P> {
    shell: Frame<'a>,
    what: What<'a, P>,
    /// La scritta per cominciare.
    new: &'static str,
    saved: Saved,
}

impl<P: Pane> Face for Sight<'_, P> {
    fn paint(&self, p: &mut Painter) {
        let s = &self.shell;
        let (t, lang) = (&s.desk.t, s.desk.lang);
        if let What::Paper(paper) = self.what {
            return paper.into_iter().for_each(|x| x.paint(s.desk, p, self.saved));
        }
        s.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        let ramp = ramps(p.theme(), Color::Screen);
        let note = |p: &mut Painter, y: i32| s.note.into_iter().for_each(|n| n.paint(t, p, (ROWS.x, y), &ramp));
        match self.what {
            What::Start => {
                s.title.paint(t, p, (ROWS.x, 30), &ramp);
                s.new.paint(p, self.new, Some(Icon::Plus), Style::Primary, true, Color::Screen);
                if s.names.is_empty() {
                    return note(p, 130);
                }
                s.list.paint(p, |p, i, r, under| {
                    let ramp = ramps(p.theme(), under);
                    p.icon(Icon::Page, Rect::new(r.x + 12, r.y, 48, r.h), Color::Accent, under);
                    s.names[i].0.paint(t, p, (r.x + 76, r.y + 14), &ramp);
                    s.names[i].1.paint(t, p, (r.x + 76, r.y + 45), &ramp);
                });
                s.list.paint_bar(p, 1008);
            }
            What::Note(n) => {
                s.title.paint(t, p, (ROWS.x, 34), &ramp);
                n.into_iter().for_each(|n| n.paint(t, p, (ROWS.x, 120), &ramp));
            }
            What::Ask => {
                let x = (1024 - s.note.map_or(0, Flow::width)) / 2;
                s.note.into_iter().for_each(|n| n.paint(t, p, (x, 248), &ramp));
                s.keep.paint(p, Word::Save.get(lang), Some(Icon::Save), Style::Primary, true, Color::Screen);
                s.drop.paint(p, Word::Drop.get(lang), None, Style::Danger, true, Color::Screen);
            }
            What::Naming(field, keyboard) => {
                note(p, 112);
                field.paint(p);
                s.go.paint(p, Word::Save.get(lang), Some(Icon::Save), Style::Primary, !field.as_bytes().is_empty(), Color::Screen);
                keyboard.paint(p, lang, Text::Next);
            }
            What::Paper(_) => {}
        }
    }
}
