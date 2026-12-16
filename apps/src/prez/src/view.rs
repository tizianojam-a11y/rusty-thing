//! Tutto ciò che si vede: la barra, le miniature, la diapositiva, i tasti.
//!
//! La presentazione non è qui: lo schermo lo disegnano due fili insieme, e la presentazione è di uno solo.

use crate::{
    easel::{Prints, Sheet},
    grab::Grab,
    panel::Panel,
    show::Show,
    words::Word,
};
use alloc::{boxed::Box, format, string::String, sync::Arc, vec, vec::Vec};
use rusty_desk::{
    Desk, Ink as Inks, pick, ramps,
    shell::{BACK, Pane, Saved},
    slide::Slide,
};
use rusty_pen::{Area, Cap, El, Join, Move, P, ink::from_565};
use rusty_show::{
    color::Rgba,
    geom,
    scene::{Ink, Mark, Photos, Scene, Stroke, Tools, View, What, paint_marks},
};
use rusty_type::{
    Look,
    faces::Faces,
    flow::{Flow, line},
};
use rusty_ui::{
    Align, Icon, Painter, R12, Rect,
    font::SMALL,
    keyboard::Keyboard,
    strings::Text,
    theme::{Color, DARK},
    widgets::{Button, Style},
};

/// Quanto può essere larga e alta la diapositiva su cui si lavora: uguale con la tastiera e senza, e così la tela è una.
pub const ROOM: (i32, i32) = (824, 500);
/// Dove sta, senza tastiera e con.
const WIDE: Rect = Rect::new(180, 88, 844, 512);
const HALF: Rect = Rect::new(92, 0, 840, 240);
/// Spazio sopra e sotto quando c'è la tastiera.
pub const PAD: i32 = 12;
/// Le miniature.
pub const STRIP: Rect = Rect::new(0, 88, 180, 512);
pub const THUMB: i32 = 152;

const fn slot(x: i32, y: i32) -> Rect {
    Rect::new(x, 12 + 76 * y, 72, 72)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Back,
    /// Una diapositiva nuova.
    Add,
    Play,
    Text,
    Rect,
    Oval,
    Arrow,
    Line,
    Photo,
    Keys,
    Look,
    Twin,
    Raise,
    Lower,
    Trash,
    Undo,
    Redo,
    Save,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bottom {
    Nothing,
    Keys,
    Panel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    Copy,
    Cut,
    Paste,
    All,
    Twin,
    Up,
    Down,
    Delete,
}

const DOS: [(Do, Icon, Word); 8] = [
    (Do::Copy, Icon::Copy, Word::Copy),
    (Do::Cut, Icon::Cut, Word::Cut),
    (Do::Paste, Icon::Paste, Word::Paste),
    (Do::All, Icon::Fit, Word::All),
    (Do::Twin, Icon::Copy, Word::Twin),
    (Do::Up, Icon::SortUp, Word::Up),
    (Do::Down, Icon::SortDown, Word::Down),
    (Do::Delete, Icon::Trash, Word::Delete),
];

/// Una diapositiva in piccolo.
pub struct Thumb {
    /// Com'era la diapositiva quando la si è dipinta, e dove stava.
    pub stamp: u32,
    pub index: usize,
    pub sheet: Sheet,
}

/// Che diapositiva aggiungere: com'è fatta ognuna.
pub struct Chooser {
    pub cards: Vec<Card>,
    pub slide: Slide,
    pub back: Button,
    title: Flow,
    side: (i32, i32),
}

pub struct Card {
    pub layout: usize,
    name: Flow,
    pub scene: Arc<Scene>,
    /// Non c'è finché la dipinge il secondo filo.
    pub sheet: Option<Sheet>,
}

const CARDS: Rect = Rect::new(100, 88, 924, 512);
const CARD_W: i32 = 280;

impl Chooser {
    pub fn new(d: &mut Desk, size: [f32; 2], all: Vec<(usize, String, Scene)>) -> Self {
        let mut side = (CARD_W, 160);
        let mut card = |(layout, name, scene): (usize, String, Scene)| {
            let sheet = Sheet::new(size, side);
            side = (sheet.w, sheet.h);
            Card { layout, name: line(&mut d.t, &name, Look::new(17), Inks::TEXT, CARD_W), scene: Arc::new(scene), sheet: Some(sheet) }
        };
        let cards: Vec<Card> = all.into_iter().map(&mut card).collect();
        let title = line(&mut d.t, Word::New.get(d.lang), Look::new(26).bold(), Inks::TEXT, 880);
        let mut slide = Slide::default();
        let rows = (cards.len() as i32 + 2) / 3;
        slide.limit(0, rows * (side.1 + 52) - CARDS.h);
        d.redraw();
        Self { cards, slide, back: Button::new(BACK), title, side }
    }

    fn rect(&self, i: usize) -> Rect {
        let (col, row) = (i as i32 % 3, i as i32 / 3);
        Rect::new(CARDS.x + 12 + col * (CARD_W + 20), CARDS.y + 8 + row * (self.side.1 + 52) - self.slide.y, self.side.0, self.side.1)
    }

    pub fn view(&self) -> Rect {
        CARDS
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.cards.len()).find(|i| self.rect(*i).inset(-8).contains(x, y))
    }

    fn paint(&self, d: &Desk, p: &mut Painter) {
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        let ramp = ramps(p.theme(), Color::Screen);
        self.title.paint(&d.t, p, (112, 30), &ramp);
        let p = &mut p.clipped(CARDS);
        for (i, c) in self.cards.iter().enumerate() {
            let r = self.rect(i);
            if !p.touches(Rect::new(r.x, r.y, r.w, r.h + 44)) {
                continue;
            }
            p.fill(r.inset(-2), Color::Key);
            p.fill(r, Color::Panel);
            if let Some(s) = &c.sheet {
                s.paint(p, (r.x, r.y));
            }
            c.name.paint(&d.t, p, (r.x, r.bottom() + 8), &ramp);
        }
    }
}

/// Ciò che copre tutto il resto.
pub enum Over {
    Nothing,
    Show(Box<Show>),
    Pick(Box<pick::Sight>),
    Choose(Chooser),
}

pub struct Sight {
    pub faces: Arc<Faces>,
    pub over: Over,
    pub bottom: Bottom,
    /// La diapositiva su cui si lavora, la sua tela, e le immagini che mostra.
    pub scene: Option<Arc<Scene>>,
    pub sheet: Sheet,
    pub prints: Arc<Prints>,
    /// Ciò che sta sopra, in punti della diapositiva: il cursore, la cornice, i pomelli.
    pub signs: Vec<Mark>,
    /// Un oggetto che segue il dito, e di quanto si è spostato.
    pub moving: Option<(usize, P)>,
    /// Fin dove si è scesi, con la tastiera.
    pub scroll: Slide,
    pub strip: Slide,
    pub thumbs: Vec<Thumb>,
    pub stamps: Vec<u32>,
    pub at: usize,
    /// Quanto è alta una miniatura.
    pub high: i32,
    pub tools: Vec<(Tool, Icon, Button)>,
    pub dos: Vec<(Do, Button)>,
    pub keyboard: Keyboard,
    pub panel: Panel,
    pub can: (bool, bool),
    pub note: Option<(u64, Flow)>,
    none: Flow,
}

pub fn accent(alpha: u8) -> Rgba {
    let [r, g, b, _] = from_565(DARK.color(Color::Accent)).to_le_bytes();
    [r, g, b, alpha]
}

/// Un tondo, con il centro in `c`.
pub fn disc(c: P, r: f32, ink: Rgba) -> Mark {
    let els = geom::preset("ellipse", r * 2.0, r * 2.0, &[]).outlines.swap_remove(0).els;
    Mark::new(Move::from_parts([1.0, 0.0, 0.0, 1.0, c[0] - r, c[1] - r]), What::Fill(els, Ink::Flat(ink)))
}

/// Una spezzata, chiusa o no.
pub fn path(points: &[P], close: bool, width: f32, ink: Rgba) -> Mark {
    let mut els: Vec<El> = points.iter().enumerate().map(|(i, p)| if i == 0 { El::Move(*p) } else { El::Line(*p) }).collect();
    if close {
        els.push(El::Close);
    }
    Mark::new(Move::STILL, What::Line(els, Stroke { width, dash: &[], cap: Cap::Butt, join: Join::Miter }, Ink::Flat(ink)))
}

/// Un riquadro pieno, nelle misure di `to`.
pub fn slab([x0, y0, x1, y1]: [f32; 4], to: Move, ink: Rgba) -> Mark {
    let els = vec![El::Move([x0, y0]), El::Line([x1, y0]), El::Line([x1, y1]), El::Line([x0, y1]), El::Close];
    Mark::new(to, What::Fill(els, Ink::Flat(ink)))
}

impl Sight {
    pub fn new(d: &mut Desk, size: [f32; 2]) -> Self {
        let none = line(&mut d.t, Word::None.get(d.lang), Look::new(21), Inks::DIM, 800);
        Self {
            faces: Arc::new(Faces::new()),
            over: Over::Nothing,
            bottom: Bottom::Nothing,
            scene: None,
            sheet: Sheet::new(size, ROOM),
            prints: Arc::default(),
            signs: Vec::new(),
            moving: None,
            scroll: Slide::default(),
            strip: Slide::default(),
            thumbs: Vec::new(),
            stamps: Vec::new(),
            at: 0,
            high: Sheet::new(size, (THUMB, 200)).h,
            tools: Vec::new(),
            dos: Vec::new(),
            keyboard: Keyboard::new(600 - Keyboard::HEIGHT),
            panel: Panel::new(d),
            can: (false, false),
            note: None,
            none,
        }
    }

    /// Dove si vede la diapositiva.
    pub fn stage(&self) -> Rect {
        if self.bottom == Bottom::Nothing { WIDE } else { HALF }
    }

    /// Dove cade il suo angolo.
    pub fn corner(&self) -> (i32, i32) {
        let r = self.stage();
        let y = if self.bottom == Bottom::Nothing { r.y + (r.h - self.sheet.h) / 2 } else { PAD - self.scroll.y };
        (r.x + (r.w - self.sheet.w) / 2, y)
    }

    /// Da un punto dello schermo a uno della diapositiva.
    pub fn to_slide(&self, x: i32, y: i32) -> P {
        let (cx, cy) = self.corner();
        [(x - cx) as f32 / self.sheet.scale, (y - cy) as f32 / self.sheet.scale]
    }

    pub fn thumb_rect(&self, i: usize) -> Rect {
        Rect::new(STRIP.x + 16, STRIP.y + 6 + i as i32 * self.pitch() - self.strip.y, THUMB, self.high)
    }

    /// Da una miniatura alla prossima.
    pub fn pitch(&self) -> i32 {
        self.high + 32
    }

    pub fn seen_thumbs(&self) -> impl Iterator<Item = usize> {
        (0..self.stamps.len()).filter(|i| {
            let r = self.thumb_rect(*i);
            r.bottom() > STRIP.y && r.y < STRIP.bottom()
        })
    }

    pub fn thumb(&self, i: usize) -> Option<&Thumb> {
        let stamp = self.stamps[i];
        self.thumbs.iter().find(|t| t.stamp == stamp).or_else(|| self.thumbs.iter().find(|t| t.index == i))
    }

    /// Mette i pulsanti di `list` in fondo alla diapositiva, o in cima.
    pub fn set_dos(&mut self, d: &mut Desk, list: &[Do], top: bool) {
        let r = self.stage();
        let w = if list.len() > 4 { 150 } else { 170 };
        let x = r.x + (r.w - w * list.len() as i32 + 10) / 2;
        let y = if top { r.y + 14 } else { r.bottom() - 76 };
        self.dos = list.iter().enumerate().map(|(i, a)| (*a, Button::new(Rect::new(x + w * i as i32, y, w - 10, 60)))).collect();
        d.dirty.mark(r);
    }

    fn marks(&self, p: &mut Painter, clip: Rect, marks: &[Mark], view: View) {
        let c = p.clipped(clip).area();
        if c.w <= 0 || c.h <= 0 || marks.is_empty() {
            return;
        }
        let (y0, rows) = p.raw();
        let area = Area::new(0, y0, 1024, y0 + rows.len() as i32 / 1024);
        let photos: &dyn Photos = &*self.prints;
        paint_marks(marks, view, area, Area::new(c.x, c.y, c.right(), c.bottom()), rows, &mut Tools::default(), &self.faces, photos);
    }

    /// Un fondo con gli angoli tondi sopra a ciò che c'è.
    fn plate(&self, p: &mut Painter, r: Rect) {
        let half = r.w.min(r.h) as f32;
        let els = geom::preset("roundRect", r.w as f32, r.h as f32, &[("adj".into(), 14.0 / half * 100_000.0)]).outlines.swap_remove(0).els;
        let [red, green, blue, _] = from_565(p.theme().color(Color::Panel)).to_le_bytes();
        let mark = Mark::new(Move::from_parts([1.0, 0.0, 0.0, 1.0, r.x as f32, r.y as f32]), What::Fill(els, Ink::Flat([red, green, blue, 255])));
        self.marks(p, r, &[mark], View { scale: 1.0, left: 0.0, top: 0.0 });
    }

    fn paint_stage(&self, d: &Desk, p: &mut Painter) {
        let r = self.stage();
        if !p.touches(r) {
            return;
        }
        let Some(scene) = &self.scene else {
            return self.none.paint(&d.t, p, (r.x + (r.w - self.none.width()) / 2, r.y + r.h / 2 - 20), ramps(p.theme(), Color::Screen));
        };
        let (x, y) = self.corner();
        self.sheet.paint(&mut p.clipped(r), (x, y));
        let view = View { scale: self.sheet.scale, left: x as f32, top: y as f32 };
        if let Some((n, by)) = self.moving {
            let moved = View { left: view.left + by[0] * view.scale, top: view.top + by[1] * view.scale, ..view };
            self.marks(p, r, scene.marks_of(n), moved);
        }
        self.marks(p, r, &self.signs, view);
        if let (Some((_, a)), Some((_, z))) = (self.dos.first(), self.dos.last()) {
            self.plate(p, Rect::new(a.rect.x - 8, a.rect.y - 8, z.rect.right() - a.rect.x + 16, a.rect.h + 16));
        }
        for (w, b) in &self.dos {
            let (_, icon, label) = DOS[DOS.iter().position(|x| x.0 == *w).unwrap_or(0)];
            b.paint(p, label.get(d.lang), Some(icon), if *w == Do::Delete { Style::Danger } else { Style::Normal }, true, Color::Panel);
        }
    }

    fn paint_strip(&self, p: &mut Painter) {
        if !p.touches(STRIP) {
            return;
        }
        let p = &mut p.clipped(STRIP);
        for i in self.seen_thumbs() {
            let (r, here) = (self.thumb_rect(i), i == self.at);
            if here {
                p.round(r.inset(-5), R12, Color::Accent, Color::Screen);
            }
            p.fill(r, Color::Panel);
            if let Some(t) = self.thumb(i) {
                t.sheet.paint(p, (r.x, r.y));
            }
            let number = Rect::new(r.x, r.bottom() + 5, r.w, 22);
            p.label(&SMALL, number, Align::Center, format!("{}", i + 1).chars(), if here { Color::Accent } else { Color::Dim }, Color::Screen);
        }
    }

    fn paint_tools(&self, d: &Desk, p: &mut Painter, saved: Saved) {
        for (t, icon, b) in &self.tools {
            let ink = match t {
                Tool::Save => match saved {
                    Saved::Yes => Color::Dim,
                    Saved::No => Color::Accent,
                    Saved::Now => Color::AccentPressed,
                },
                Tool::Undo if !self.can.0 => Color::Pressed,
                Tool::Redo if !self.can.1 => Color::Pressed,
                Tool::Play if self.scene.is_none() => Color::Pressed,
                Tool::Keys if self.bottom == Bottom::Keys => Color::Accent,
                Tool::Look if self.bottom == Bottom::Panel => Color::Accent,
                _ => Color::Text,
            };
            if *t == Tool::Look {
                if p.touches(b.rect) {
                    let face = if b.pressed() { Color::Pressed } else { Color::Screen };
                    if b.pressed() {
                        p.round(b.rect, R12, face, Color::Screen);
                    }
                    self.panel.sign(&d.t, p, b.rect, p.theme().ramp(face, ink));
                }
            } else {
                b.paint_icon(p, *icon, ink, Color::Screen);
            }
        }
    }
}

/// I pulsanti che ci sono: dipende da che cosa si è scelto.
pub fn tools(bottom: Bottom, slides: bool, chosen: bool, writes: bool, looks: bool) -> Vec<(Tool, Icon, Button)> {
    let mut all = vec![(Tool::Back, Icon::Back, BACK)];
    let last = [(Tool::Undo, Icon::Undo), (Tool::Redo, Icon::Redo), (Tool::Save, Icon::Save)];
    if bottom == Bottom::Nothing {
        all.push((Tool::Add, Icon::Plus, slot(92, 0)));
        all.push((Tool::Play, Icon::Play, slot(184, 0)));
        let middle: Vec<(Tool, Icon)> = if chosen {
            let all = [(Tool::Keys, Icon::Keyboard, writes), (Tool::Look, Icon::Pen, looks), (Tool::Twin, Icon::Copy, true), (Tool::Raise, Icon::Raise, true), (Tool::Lower, Icon::Lower, true), (Tool::Trash, Icon::Trash, true)];
            all.into_iter().filter(|x| x.2).map(|x| (x.0, x.1)).collect()
        } else if slides {
            vec![(Tool::Text, Icon::Letter), (Tool::Rect, Icon::Square), (Tool::Oval, Icon::Oval), (Tool::Arrow, Icon::Arrow), (Tool::Line, Icon::Line), (Tool::Photo, Icon::Picture)]
        } else {
            Vec::new()
        };
        all.extend(middle.into_iter().enumerate().map(|(i, (t, icon))| (t, icon, slot(280 + 76 * i as i32, 0))));
        all.extend(last.into_iter().enumerate().map(|(i, (t, icon))| (t, icon, slot(788 + 76 * i as i32, 0))));
    } else {
        if looks {
            all.push((Tool::Look, Icon::Pen, slot(12, 1)));
        }
        if writes {
            all.push((Tool::Keys, Icon::Keyboard, slot(12, 2)));
        }
        let at = [1, 2, 0];
        all.extend(last.into_iter().zip(at).map(|((t, icon), y)| (t, icon, slot(940, y))));
    }
    all.into_iter().map(|(t, icon, r)| (t, icon, Button::new(r))).collect()
}

impl Pane for Sight {
    fn paint(&self, d: &Desk, p: &mut Painter, saved: Saved) {
        match &self.over {
            Over::Show(s) => return s.paint(d, p),
            Over::Pick(s) => return s.paint(d, p),
            Over::Choose(c) => return c.paint(d, p),
            Over::Nothing => {}
        }
        if self.bottom == Bottom::Nothing {
            self.paint_strip(p);
        }
        self.paint_stage(d, p);
        self.paint_tools(d, p, saved);
        match self.bottom {
            Bottom::Keys => self.keyboard.paint(p, d.lang, Text::NewLine),
            Bottom::Panel => self.panel.paint(&d.t, p),
            Bottom::Nothing => {}
        }
        if let Some((_, f)) = &self.note {
            let r = Rect::new((1024 - f.width()) / 2 - 24, 520, f.width() + 48, 56);
            if p.touches(r) {
                self.plate(p, r);
                f.paint(&d.t, p, (r.x + 24, r.y + (r.h - f.height) / 2), ramps(p.theme(), Color::Panel));
            }
        }
    }
}

/// I pomelli di un oggetto scelto, e la sua cornice.
pub fn frame_signs(corners: &[P], knobs: &[(Grab, P)], line: bool, scale: f32) -> Vec<Mark> {
    let mut all = vec![path(corners, !line, 2.0 / scale, accent(255))];
    for (g, c) in knobs {
        all.push(disc(*c, 10.0 / scale, [255, 255, 255, 255]));
        let inner = if *g == Grab::Turn { [60, 64, 72, 255] } else { accent(255) };
        all.push(disc(*c, 7.5 / scale, inner));
    }
    all
}
