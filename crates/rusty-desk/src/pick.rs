//! Scegliere un file dalla scheda: si entra nelle cartelle, e fra i file si vedono solo quelli che servono.

use crate::{Desk, Ink, ramps, split};
use alloc::{boxed::Box, format, string::String, vec::Vec};
use rusty_sdk::files::{self, Entry, Error, Task};
use rusty_type::{
    Look,
    flow::{Flow, line},
};
use rusty_ui::{Icon, Painter, Rect, input::Gesture, theme::Color, widgets::{Button, List}};

crate::words! {
    Nothing: "Qui non ce ne sono.", "There are none here.";
    NoCard: "La microSD non c'è.", "There is no microSD.";
    BadCard: "La microSD non si legge.", "The microSD cannot be read.";
}

const ROWS: Rect = Rect::new(112, 104, 880, 496);
const ROW: i32 = 64;
/// La scheda.
pub const ROOT: &str = "1";

#[derive(PartialEq, Eq, Debug)]
pub enum Picked {
    Nothing,
    Out,
    File(String),
}

pub struct Pick {
    path: String,
    ask: &'static str,
    /// Come finiscono i nomi dei file che servono, in minuscolo e col punto.
    kinds: &'static [&'static str],
    task: Option<Task<Result<Vec<Entry>, Error>>>,
}

/// Ciò che si vede: sta da sé perché lo disegnano due fili insieme, e un lavoro in corso non si spartisce.
pub struct Sight {
    title: Flow,
    /// Il nome, e se è una cartella.
    rows: Vec<(String, Flow, bool)>,
    note: Option<Flow>,
    list: List,
    back: Button,
}

impl Pick {
    /// `ask` è la domanda, e `path` la cartella da cui si comincia.
    pub fn new(d: &mut Desk, ask: &'static str, path: &str, kinds: &'static [&'static str]) -> (Self, Sight) {
        let mut sight = Sight { title: Flow::default(), rows: Vec::new(), note: None, list: List::new(ROWS, ROW), back: Button::new(crate::shell::BACK) };
        let mut p = Self { path: String::new(), ask, kinds, task: None };
        p.enter(d, &mut sight, path.into());
        (p, sight)
    }

    /// La cartella che si sta guardando.
    pub fn path(&self) -> &str {
        &self.path
    }

    fn enter(&mut self, d: &mut Desk, s: &mut Sight, path: String) {
        let title = if path == ROOT { self.ask } else { split(&path).0 };
        s.title = line(&mut d.t, title, Look::new(26).bold(), Ink::TEXT, ROWS.w);
        self.task = Some(Box::pin({
            let path = path.clone();
            async move { files::list(&path).await }
        }));
        self.path = path;
        s.rows.clear();
        s.note = None;
        s.list.cancel(&mut d.dirty);
        s.list.set_count(0, &mut d.dirty);
        d.redraw();
    }

    fn fill(&mut self, d: &mut Desk, s: &mut Sight, got: Result<Vec<Entry>, Error>) {
        let mut all = match got {
            Ok(all) => all,
            // La cartella dell'altra volta può non esserci più.
            Err(Error::NotFound) if self.path != ROOT => return self.enter(d, s, ROOT.into()),
            Err(e) => {
                let why = if e == Error::Gone { Word::NoCard } else { Word::BadCard };
                s.note = Some(line(&mut d.t, why.get(d.lang), Look::new(21), Ink::ERROR, ROWS.w));
                return d.redraw();
            }
        };
        let wanted = |e: &Entry| {
            let name = e.name.to_lowercase();
            !e.hidden && !name.starts_with('.') && (e.folder || self.kinds.iter().any(|k| name.ends_with(k)))
        };
        all.retain(wanted);
        all.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase()));
        s.rows = all.into_iter().map(|e| (line(&mut d.t, &e.name, Look::new(20), Ink::TEXT, ROWS.w - 100), e)).map(|(f, e)| (e.name, f, e.folder)).collect();
        if s.rows.is_empty() {
            s.note = Some(line(&mut d.t, Word::Nothing.get(d.lang), Look::new(21), Ink::DIM, ROWS.w));
        }
        s.list.set_count(s.rows.len(), &mut d.dirty);
        d.redraw();
    }

    pub fn touch(&mut self, d: &mut Desk, s: &mut Sight, g: Gesture, t: u64) -> Picked {
        if s.back.touch(g, &mut d.dirty) {
            let Some((up, _)) = self.path.rsplit_once('/') else { return Picked::Out };
            self.enter(d, s, up.into());
            return Picked::Nothing;
        }
        if let Some((name, _, folder)) = s.list.touch(g, t, &mut d.dirty).and_then(|i| s.rows.get(i)) {
            let path = format!("{}/{name}", self.path);
            if !folder {
                return Picked::File(path);
            }
            self.enter(d, s, path);
        }
        Picked::Nothing
    }

    pub fn tick(&mut self, d: &mut Desk, s: &mut Sight, t: u64) -> u64 {
        if let Some(got) = files::poll(&mut self.task) {
            self.fill(d, s, got);
        }
        s.list.tick(t, &mut d.dirty);
        if s.list.gliding() { t + 8_000 } else { u64::MAX }
    }
}

impl Sight {
    pub fn paint(&self, d: &Desk, p: &mut Painter) {
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        let ramp = ramps(p.theme(), Color::Screen);
        self.title.paint(&d.t, p, (ROWS.x, 32), &ramp);
        if let Some(n) = &self.note {
            n.paint(&d.t, p, (ROWS.x, 124), &ramp);
        }
        self.list.paint(p, |p, i, r, under| {
            let Some((_, name, folder)) = self.rows.get(i) else { return };
            p.icon(if *folder { Icon::Folder } else { Icon::Picture }, Rect::new(r.x + 12, r.y, 48, r.h), Color::Accent, under);
            name.paint(&d.t, p, (r.x + 76, r.y + (r.h - name.height) / 2), ramps(p.theme(), under));
        });
        self.list.paint_bar(p, 1008);
    }
}
