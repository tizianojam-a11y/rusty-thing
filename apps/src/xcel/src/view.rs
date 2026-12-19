//! Tutto ciò che si vede: la barra con la formula, la griglia, le schede dei fogli, i tasti.
//!
//! Il libro non è qui: lo disegnano due fili insieme, e il libro è di uno solo.

use crate::{
    grid::{Grid, MARKS},
    pad::{self, Pad},
    panel::{self, Panel},
    words::Word,
};
use alloc::vec::Vec;
use rusty_calc::{Tongue, func::Func};
use rusty_desk::{
    Desk, Ink, ramps,
    shell::{BACK, Pane, Saved},
    slide::Slide,
};
use rusty_type::flow::Flow;
use rusty_ui::{
    Align, Icon, Painter, R8, R12, R16, Rect,
    font::{BODY, SMALL},
    keyboard::Keyboard,
    strings::{Lang, Text},
    theme::{Color, DARK, Ramp, blend},
    widgets::{Button, List, Style, TextField},
};

/// Dove comincia il foglio, e dove le schede.
pub const TOP: i32 = 88;
pub const TABS: Rect = Rect::new(0, 552, 1024, 48);
/// Quanto spazio hanno le schede quando in fondo ci sono anche i conti del pezzo scelto.
pub const TABS_SHORT: i32 = 560;
pub const BAR_X: i32 = 96;
/// Alta abbastanza per un suggerimento sopra ai tasti.
pub const HINT: i32 = 56;

const fn slot(i: i32) -> Rect {
    Rect::new(560 + 76 * i, 12, 72, 72)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Back,
    Search,
    Keys,
    Look,
    Undo,
    Redo,
    Save,
}

pub const TOOLS: [(Tool, Icon, Rect); 7] = [
    (Tool::Back, Icon::Back, BACK),
    (Tool::Search, Icon::Search, slot(0)),
    (Tool::Keys, Icon::Keyboard, slot(1)),
    (Tool::Look, Icon::Pen, slot(2)),
    (Tool::Undo, Icon::Undo, slot(3)),
    (Tool::Redo, Icon::Redo, slot(4)),
    (Tool::Save, Icon::Save, slot(5)),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bottom {
    Nothing,
    Pad,
    Keys,
    Panel,
    Functions,
}

impl Bottom {
    pub fn top(self) -> i32 {
        match self {
            Self::Nothing => TABS.y,
            Self::Pad => pad::TOP,
            _ => panel::TOP,
        }
    }
}

/// Che cosa si può fare di ciò che si è scelto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    Copy,
    Cut,
    Paste,
    Clear,
    Fill,
    Up,
    Down,
    Insert,
    Delete,
    Hide,
    Show,
    Fit,
    /// Del foglio.
    Rename,
    Before,
    After,
    Drop,
}

impl Do {
    fn sign(self) -> (Icon, Word) {
        match self {
            Self::Copy => (Icon::Copy, Word::Copy),
            Self::Cut => (Icon::Cut, Word::Cut),
            Self::Paste => (Icon::Paste, Word::Paste),
            Self::Clear => (Icon::Backspace, Word::Clear),
            Self::Fill => (Icon::Forward, Word::Fill),
            Self::Up => (Icon::SortUp, Word::Up),
            Self::Down => (Icon::SortDown, Word::Down),
            Self::Insert => (Icon::AddLine, Word::Insert),
            Self::Delete => (Icon::DropLine, Word::Delete),
            Self::Hide => (Icon::EyeOff, Word::Hide),
            Self::Show => (Icon::Eye, Word::Show),
            Self::Fit => (Icon::Fit, Word::Fit),
            Self::Rename => (Icon::Pen, Word::Rename),
            Self::Before => (Icon::Back, Word::Before),
            Self::After => (Icon::Next, Word::After),
            Self::Drop => (Icon::Trash, Word::Delete),
        }
    }
}

/// Una scheda: quale foglio, come si chiama, dove sta.
pub struct Tab {
    pub sheet: u16,
    pub name: Flow,
    pub x: i32,
    pub w: i32,
}

/// Cosa si sta chiedendo, al posto della formula.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Find,
    Rename(u16),
}

pub struct View {
    pub grid: Grid,
    pub bottom: Bottom,
    pub pad: Pad,
    pub keyboard: Keyboard,
    pub panel: Panel,
    pub functions: List,
    pub order: Vec<Func>,
    pub tools: [Button; 7],
    pub undo: (bool, bool),
    /// La cella scelta, e che cosa c'è scritto dentro.
    pub name: Flow,
    pub text: Flow,
    /// Dove si scrive, in caratteri, se si sta scrivendo; e quanto è spostata la scritta perché lo si veda.
    pub caret: Option<usize>,
    pub shift: i32,
    /// La cella in cui si scrive, se si vede.
    pub cell: Option<Rect>,
    pub strip: Vec<(Do, Button)>,
    pub hints: Vec<(Func, Button)>,
    pub hint: Option<Flow>,
    pub tabs: Vec<Tab>,
    pub tab_slide: Slide,
    pub sheet: u16,
    pub sum: Flow,
    pub note: Option<Flow>,
    pub ask: Option<(Ask, TextField)>,
    /// Dove finirebbe una riga o una colonna che si allarga.
    pub guide: Option<Rect>,
    pub marks: [Ramp; 5],
}

impl View {
    pub fn new(d: &mut Desk) -> Self {
        let t = tongue(d.lang);
        let mut order = Func::ALL.to_vec();
        order.sort_by_key(|f| f.name(t));
        let mut functions = List::new(panel::AREA, 60);
        functions.set_count(order.len(), &mut d.dirty);
        Self {
            grid: Grid::default(),
            bottom: Bottom::Nothing,
            pad: Pad::default(),
            keyboard: Keyboard::new(600 - Keyboard::HEIGHT),
            panel: Panel::new(d),
            functions,
            order,
            tools: TOOLS.map(|t| Button::new(t.2)),
            undo: (false, false),
            name: Flow::default(),
            text: Flow::default(),
            caret: None,
            shift: 0,
            cell: None,
            strip: Vec::new(),
            hints: Vec::new(),
            hint: None,
            tabs: Vec::new(),
            tab_slide: Slide::default(),
            sheet: 0,
            sum: Flow::default(),
            note: None,
            ask: None,
            guide: None,
            marks: MARKS.map(|m| blend(DARK.color(Color::Key), m)),
        }
    }

    /// La barra della formula. Mentre si scrive prende anche il posto di ciò che allora non serve.
    pub fn bar(&self) -> Rect {
        Rect::new(BAR_X, 12, if self.caret.is_some() || self.ask.is_some() { 532 } else { 456 }, 60)
    }

    /// Il posto della formula dentro alla barra.
    pub fn field(&self) -> Rect {
        let b = self.bar();
        Rect::new(b.x + 92, b.y, b.w - 100, b.h)
    }

    /// Un pulsante che adesso c'è.
    pub fn there(&self, t: Tool) -> bool {
        t != Tool::Search || self.caret.is_none() && !matches!(self.ask, Some((Ask::Rename(_), _)))
    }

    pub fn tabs_area(&self) -> Rect {
        Rect::new(0, TABS.y, if self.sum.rows.is_empty() { TABS.w } else { TABS_SHORT }, TABS.h)
    }

    fn bar_text(&self, p: &mut Painter, t: &rusty_type::Type, r: Rect, under: Color) {
        let mut p = p.clipped(r);
        let (x, y) = (r.x - self.shift, r.y + (r.h - self.text.height) / 2);
        let theme = p.theme();
        self.text.paint(t, &mut p, (x, y), |ink| if ink == 0 { theme.ramp(under, Color::Text) } else { &self.marks[(ink - 1) as usize % MARKS.len()] });
        if let Some(c) = self.caret.map(|c| self.text.caret(c)) {
            p.fill(Rect::new(x + c.x - 1, y + 1, 2, self.text.height - 2), Color::Accent);
        }
    }

    fn paint_bar(&self, d: &Desk, p: &mut Painter, saved: Saved) {
        if !p.touches(Rect::new(0, 0, 1024, TOP)) {
            return;
        }
        for (b, (t, icon, _)) in self.tools.iter().zip(TOOLS).filter(|(_, t)| self.there(t.0)) {
            let ink = match t {
                Tool::Save => match saved {
                    Saved::Yes => Color::Dim,
                    Saved::No => Color::Accent,
                    Saved::Now => Color::AccentPressed,
                },
                // Mentre si scrive, «indietro» lascia perdere.
                Tool::Undo if !self.undo.0 && self.caret.is_none() => Color::Pressed,
                Tool::Redo if !self.undo.1 || self.caret.is_some() => Color::Pressed,
                Tool::Keys if matches!(self.bottom, Bottom::Pad | Bottom::Keys) && self.ask.is_none() => Color::Accent,
                Tool::Search if self.ask.is_some() => Color::Accent,
                _ => Color::Text,
            };
            if t == Tool::Look {
                let face = if b.pressed() { Color::Pressed } else { Color::Screen };
                if b.pressed() {
                    p.round(b.rect, R12, face, Color::Screen);
                }
                let ramp = p.theme().ramp(face, if self.bottom == Bottom::Panel { Color::Accent } else { Color::Text });
                self.panel.sign(&d.t, p, b.rect, ramp);
            } else {
                b.paint_icon(p, icon, ink, Color::Screen);
            }
        }
        if let Some((_, f)) = &self.ask {
            return f.paint(p);
        }
        let b = self.bar();
        p.round(b, R12, Color::Key, Color::Screen);
        let name = Rect::new(b.x + 4, b.y, 80, b.h);
        self.name.paint(&d.t, p, (name.x + (name.w - self.name.width()) / 2, name.y + (name.h - self.name.height) / 2), |_| p_ramp(Color::Key, Color::Dim));
        p.fill(Rect::new(b.x + 86, b.y + 12, 1, b.h - 24), Color::Pressed);
        self.bar_text(p, &d.t, self.field(), Color::Key);
    }

    fn paint_tabs(&self, d: &Desk, p: &mut Painter) {
        if !p.touches(TABS) {
            return;
        }
        p.fill(TABS, Color::Panel);
        let area = self.tabs_area();
        let x0 = -self.tab_slide.x;
        {
            let mut p = p.clipped(area);
            for t in &self.tabs {
                let r = Rect::new(x0 + t.x, TABS.y, t.w, TABS.h);
                let on = t.sheet == self.sheet;
                let (bg, ink) = if on { (Color::Screen, Color::Text) } else { (Color::Panel, Color::Dim) };
                if on {
                    p.fill(r, bg);
                    p.fill(Rect::new(r.x, r.bottom() - 4, r.w, 4), Color::Accent);
                }
                t.name.paint(&d.t, &mut p, (r.x + (r.w - t.name.width()) / 2, r.y + (r.h - t.name.height) / 2 - 1), |_| p_ramp(bg, ink));
                p.fill(Rect::new(r.right() - 1, r.y + 14, 1, r.h - 28), Color::Key);
            }
            let end = self.tabs.last().map_or(0, |t| t.x + t.w);
            p.icon(Icon::Plus, Rect::new(x0 + end, TABS.y, 64, TABS.h), Color::Dim, Color::Panel);
        }
        if !self.sum.rows.is_empty() {
            let x = 1024 - 16 - self.sum.width();
            self.sum.paint(&d.t, p, (x, TABS.y + (TABS.h - self.sum.height) / 2), ramps(p.theme(), Color::Panel));
        }
    }

    /// Una scritta larga quanto serve, appoggiata sopra ai tasti.
    fn float(&self, d: &Desk, p: &mut Painter, f: &Flow) {
        let w = (f.width() + 32).min(1000);
        let r = Rect::new((1024 - w) / 2, self.bottom.top() - HINT, w, HINT - 8);
        p.round(r, R12, Color::Panel, Color::Screen);
        f.paint(&d.t, p, (r.x + 16, r.y + (r.h - f.height) / 2), ramps(p.theme(), Color::Panel));
    }
}

/// Una sfumatura del tema, che vive quanto il programma.
fn p_ramp(bg: Color, fg: Color) -> &'static Ramp {
    DARK.ramp(bg, fg)
}

pub fn tongue(lang: Lang) -> Tongue {
    if lang.words() == Lang::It { Tongue::It } else { Tongue::En }
}

impl Pane for View {
    fn paint(&self, d: &Desk, p: &mut Painter, saved: Saved) {
        self.grid.paint(&d.t, p);
        let floor = &mut p.clipped(Rect::new(0, TOP, 1024, self.bottom.top() - TOP));
        if let Some(g) = self.guide {
            floor.fill(g, Color::Accent);
        }
        if let Some(r) = self.cell.filter(|r| floor.touches(*r)) {
            // Si scrive anche nella cella, che intanto si allarga.
            floor.fill(r, Color::Accent);
            let r = r.inset(2);
            floor.fill(r, Color::Key);
            let wide = Rect::new(r.x + 6, r.y, r.w - 10, r.h);
            let shift = (self.caret.map_or(0, |c| self.text.caret(c).x) - wide.w + 4).max(0);
            let mut p = floor.clipped(wide);
            let (x, y) = (wide.x - shift, wide.y + (wide.h - self.text.height) / 2);
            self.text.paint(&d.t, &mut p, (x, y), |ink| if ink == 0 { p_ramp(Color::Key, Color::Text) } else { &self.marks[(ink - 1) as usize % MARKS.len()] });
            if let Some(c) = self.caret.map(|c| self.text.caret(c)) {
                p.fill(Rect::new(x + c.x - 1, y + 1, 2, self.text.height - 2), Color::Accent);
            }
        }
        if let Some((_, a)) = self.strip.first() {
            let end = self.strip.iter().fold(a.rect, |r, (_, b)| Rect::new(r.x, r.y, r.w.max(b.rect.right() - r.x), b.rect.bottom() - r.y));
            floor.round(end.inset(-8), R16, Color::Panel, Color::Screen);
        }
        for (w, b) in &self.strip {
            let (icon, label) = w.sign();
            b.paint(floor, label.get(d.lang), Some(icon), if *w == Do::Drop { Style::Danger } else { Style::Normal }, true, Color::Panel);
        }
        for (f, b) in &self.hints {
            let (face, r) = (if b.pressed() { Color::Pressed } else { Color::Panel }, b.rect);
            floor.round(r, R8, face, Color::Screen);
            floor.label(&SMALL, r, Align::Center, f.name(tongue(d.lang)).chars(), Color::Text, face);
        }
        if let Some(f) = self.note.as_ref().or(self.hint.as_ref()) {
            self.float(d, p, f);
        }
        self.paint_bar(d, p, saved);
        match self.bottom {
            Bottom::Nothing => self.paint_tabs(d, p),
            Bottom::Pad => self.pad.paint(p, d.lang),
            Bottom::Keys => {
                p.fill(self.keyboard.rect(), Color::Screen);
                self.keyboard.paint(p, d.lang, Text::Next);
            }
            Bottom::Panel => self.panel.paint(&d.t, p),
            Bottom::Functions => {
                p.fill(panel::AREA, Color::Screen);
                p.fill(Rect::new(0, panel::TOP, 1024, 1), Color::Pressed);
                let t = tongue(d.lang);
                self.functions.paint(p, |p, i, r, bg| {
                    let f = self.order[i];
                    let name = Rect::new(r.x + 24, r.y, 380, r.h);
                    p.label(&BODY, name, Align::Left, f.name(t).chars(), Color::Text, bg);
                    p.label(&SMALL, Rect::new(r.x + 420, r.y, 580, r.h), Align::Left, f.wants(t).chars(), Color::Dim, bg);
                });
                self.functions.paint_bar(p, 1010);
            }
        }
    }
}

/// L'inchiostro della parte di un suggerimento che si sta scrivendo.
pub const HERE: u8 = Ink::ACCENT;
