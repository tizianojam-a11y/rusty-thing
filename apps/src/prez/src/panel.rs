//! Il pannello dell'aspetto: com'è il testo, e di che colore è la forma.

use crate::words::Word;
use alloc::{format, string::String, vec::Vec};
use rusty_desk::{Desk, Ink};
use rusty_pen::ink::to_565;
use rusty_show::{color::Rgba, look::Align};
use rusty_type::{
    Look, Type,
    flow::{Flow, line},
};
use rusty_ui::{
    Bands, Icon, Painter, R8, R12, Rect,
    input::Gesture,
    strings::Lang,
    theme::{Color, Ramp, blend},
    widgets::Button,
};

pub const TOP: i32 = 240;
pub const AREA: Rect = Rect::new(0, TOP, 1024, 360);

const SIZES: [u16; 17] = [8, 10, 12, 14, 16, 18, 20, 24, 28, 32, 36, 44, 54, 66, 80, 96, 120];
const ALIGNS: [(Align, &str, Icon); 3] = [(Align::Left, "l", Icon::Left), (Align::Center, "ctr", Icon::Center), (Align::Right, "r", Icon::Right)];
/// Quanti colori ha un tema.
const COLORS: usize = 10;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Key {
    Bold,
    Italic,
    Under,
    Smaller,
    Bigger,
    Align(usize),
    Bullets,
    Numbers,
    Out,
    In,
    Ink(usize),
    Fill(Option<usize>),
    Edge(Option<usize>),
}

/// Che cosa si vuole cambiare.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wish {
    Bold(bool),
    Italic(bool),
    Under(bool),
    /// In punti.
    Size(u16),
    Align(&'static str),
    /// Un livello più dentro, o più fuori.
    Level(bool),
    /// Un pallino, un numero, o niente.
    List(Option<bool>),
    /// Uno dei colori proposti.
    Ink(usize),
    Fill(Option<usize>),
    Edge(Option<usize>),
}

impl Wish {
    /// Riguarda le lettere, e non i paragrafi o la forma.
    pub fn letters(self) -> bool {
        matches!(self, Self::Bold(_) | Self::Italic(_) | Self::Under(_) | Self::Size(_) | Self::Ink(_))
    }
}

/// Com'è il testo in cui si sta scrivendo.
#[derive(Clone, Copy, PartialEq)]
pub struct Letters {
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub size: f32,
    pub color: Rgba,
    pub align: Align,
    /// Con i pallini, o con i numeri.
    pub list: Option<bool>,
}

#[derive(Clone, PartialEq, Default)]
pub struct Now {
    pub letters: Option<Letters>,
    /// Quali colori, fra quelli proposti, se la forma può averne. `Some(None)`: nessuno.
    pub fill: Option<Option<Option<usize>>>,
    pub edge: Option<Option<Option<usize>>>,
}

pub struct Panel {
    keys: Vec<(Key, Button)>,
    letters: [Flow; 3],
    sample: Flow,
    size: Flow,
    sign: Flow,
    names: [Flow; 2],
    colors: Vec<Rgba>,
    now: Now,
}

const W: i32 = 78;

fn place(i: i32, row: i32) -> Rect {
    Rect::new(10 + 84 * i, TOP + 12 + 84 * row, W, 72)
}

impl Panel {
    pub fn new(d: &mut Desk) -> Self {
        let mut keys = Vec::new();
        let mut row = |r: i32, from: i32, all: &[Key]| all.iter().enumerate().for_each(|(i, k)| keys.push((*k, Button::new(place(from + i as i32, r)))));
        row(0, 0, &[Key::Bold, Key::Italic, Key::Under, Key::Smaller]);
        row(0, 5, &[Key::Bigger, Key::Align(0), Key::Align(1), Key::Align(2), Key::Bullets, Key::Numbers]);
        row(1, 0, &[Key::Out, Key::In]);
        row(1, 2, &core::array::from_fn::<_, COLORS, _>(Key::Ink));
        row(2, 1, &[Key::Fill(None)]);
        row(2, 2, &core::array::from_fn::<_, COLORS, _>(|i| Key::Fill(Some(i))));
        row(3, 1, &[Key::Edge(None)]);
        row(3, 2, &core::array::from_fn::<_, COLORS, _>(|i| Key::Edge(Some(i))));
        let names = if d.lang.words() == Lang::It { ["G", "C", "S"] } else { ["B", "I", "U"] };
        let looks = [Look::new(26).bold(), Look::new(26).italic(), Look::new(26)];
        let mut text = |s: &str, l: Look, ink| line(&mut d.t, s, l, ink, 260);
        let letters = core::array::from_fn(|i| text(names[i], looks[i], Ink::TEXT));
        let sample = text("A", Look::new(28).bold(), Ink::TEXT);
        let sign = text("Aa", Look::new(28).bold(), Ink::TEXT);
        let names = [Word::Fill, Word::Edge].map(|w| text(w.get(d.lang), Look::new(18), Ink::DIM));
        Self { keys, letters, sample, size: Flow::default(), sign, names, colors: Vec::new(), now: Now::default() }
    }

    fn there(&self, k: Key) -> bool {
        match k {
            Key::Fill(_) => self.now.fill.is_some(),
            Key::Edge(_) => self.now.edge.is_some(),
            _ => self.now.letters.is_some(),
        }
    }

    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> Option<Wish> {
        let mut hit = None;
        for i in 0..self.keys.len() {
            if self.there(self.keys[i].0) && self.keys[i].1.touch(g, dirty) {
                hit = Some(self.keys[i].0);
            }
        }
        match hit? {
            Key::Fill(i) => return Some(Wish::Fill(i)),
            Key::Edge(i) => return Some(Wish::Edge(i)),
            _ => {}
        }
        let n = self.now.letters?;
        let size = |s: &&u16| f32::from(**s);
        Some(match hit? {
            Key::Bold => Wish::Bold(!n.bold),
            Key::Italic => Wish::Italic(!n.italic),
            Key::Under => Wish::Under(!n.under),
            Key::Smaller => Wish::Size(*SIZES.iter().rev().find(|s| size(s) < n.size - 0.1)?),
            Key::Bigger => Wish::Size(*SIZES.iter().find(|s| size(s) > n.size + 0.1)?),
            Key::Align(i) => Wish::Align(ALIGNS[i].1),
            Key::Bullets => Wish::List((n.list != Some(false)).then_some(false)),
            Key::Numbers => Wish::List((n.list != Some(true)).then_some(true)),
            Key::Out => Wish::Level(false),
            Key::In => Wish::Level(true),
            Key::Ink(i) => Wish::Ink(i),
            Key::Fill(_) | Key::Edge(_) => return None,
        })
    }

    pub fn cancel(&mut self, dirty: &mut Bands) {
        self.keys.iter_mut().for_each(|(_, b)| b.cancel(dirty));
    }

    pub fn tell(&mut self, d: &mut Desk, now: Now, colors: &[Rgba]) {
        if self.now == now && self.colors == colors {
            return;
        }
        d.dirty.mark(AREA);
        if let Some(l) = now.letters {
            let tenths = rusty_math::roundf(l.size * 10.0) as i32;
            let part = if tenths % 10 == 0 { String::new() } else { format!("{}{}", if d.lang.comma() { ',' } else { '.' }, tenths % 10) };
            self.size = line(&mut d.t, &format!("{}{part}", tenths / 10), Look::new(24), Ink::TEXT, W);
        }
        (self.now, self.colors) = (now, colors.to_vec());
    }

    fn on(&self, k: Key) -> bool {
        if let Key::Fill(i) | Key::Edge(i) = k {
            let said = if matches!(k, Key::Fill(_)) { self.now.fill } else { self.now.edge };
            return said == Some(Some(i));
        }
        let Some(n) = &self.now.letters else { return false };
        match k {
            Key::Bold => n.bold,
            Key::Italic => n.italic,
            Key::Under => n.under,
            Key::Align(i) => n.align == ALIGNS[i].0,
            Key::Bullets => n.list == Some(false),
            Key::Numbers => n.list == Some(true),
            Key::Ink(i) => self.colors.get(i) == Some(&n.color),
            _ => false,
        }
    }

    /// «Aa», il segno che apre il pannello.
    pub fn sign(&self, t: &Type, p: &mut Painter, r: Rect, ramp: &Ramp) {
        middle(t, p, &self.sign, r, ramp);
    }

    pub fn paint(&self, t: &Type, p: &mut Painter) {
        if !p.touches(AREA) {
            return;
        }
        p.fill(AREA, Color::Panel);
        let theme = p.theme();
        for (k, b) in self.keys.iter().filter(|k| self.there(k.0)) {
            let (r, on) = (b.rect, self.on(*k));
            if !p.touches(r) {
                continue;
            }
            let under = if b.pressed() { Color::Pressed } else { Color::Key };
            let color = |i: &usize| self.colors.get(*i).map_or(0, |c| to_565(u32::from_le_bytes([c[0], c[1], c[2], 255])));
            if let Key::Ink(_) | Key::Fill(_) | Key::Edge(_) = k {
                // Quello scelto ha un bordo, perché il suo colore deve restare il suo.
                p.round(r, R12, if on { Color::Accent } else { under }, Color::Panel);
                if on {
                    p.round(r.inset(4), R8, under, Color::Accent);
                }
                let dot = Rect::new(r.x + r.w / 2 - 17, r.y + r.h / 2 - 17, 34, 34);
                match k {
                    Key::Ink(i) => middle(t, p, &self.sample, r, &blend(theme.color(under), color(i))),
                    Key::Fill(Some(i)) => p.paint(dot, color(i)),
                    Key::Edge(Some(i)) => {
                        p.paint(dot, color(i));
                        p.fill(dot.inset(6), under);
                    }
                    _ => p.icon(Icon::Bare, r, Color::Dim, under),
                }
                continue;
            }
            let face = if b.pressed() { Color::Pressed } else if on { Color::Accent } else { Color::Key };
            let text = if on && !b.pressed() { Color::OnAccent } else { Color::Text };
            p.round(r, R12, face, Color::Panel);
            let label = match k {
                Key::Bold => &self.letters[0],
                Key::Italic => &self.letters[1],
                Key::Under => &self.letters[2],
                _ => {
                    let icon = match k {
                        Key::Smaller => Icon::Minus,
                        Key::Bigger => Icon::Plus,
                        Key::Align(i) => ALIGNS[*i].2,
                        Key::Bullets => Icon::Bullets,
                        Key::Numbers => Icon::Numbers,
                        Key::Out => Icon::Outdent,
                        _ => Icon::Indent,
                    };
                    p.icon(icon, r, text, face);
                    continue;
                }
            };
            middle(t, p, label, r, theme.ramp(face, text));
            if *k == Key::Under {
                p.fill(Rect::new(r.x + (r.w - label.width()) / 2, r.y + 50, label.width(), 2), text);
            }
        }
        if self.now.letters.is_some() {
            middle(t, p, &self.size, place(4, 0), theme.ramp(Color::Panel, Color::Text));
        }
        for (i, there) in [self.now.fill.is_some(), self.now.edge.is_some()].into_iter().enumerate().filter(|x| x.1) {
            middle(t, p, &self.names[i], place(0, 2 + i as i32), theme.ramp(Color::Panel, if there { Color::Dim } else { Color::Panel }));
        }
    }
}

fn middle(t: &Type, p: &mut Painter, f: &Flow, r: Rect, ramp: &Ramp) {
    f.paint(t, p, (r.x + (r.w - f.width()) / 2, r.y + (r.h - f.height) / 2), |_| ramp);
}
