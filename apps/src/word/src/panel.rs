//! Il pannello dell'aspetto: prende il posto della tastiera, e mostra com'è ciò che si sta scrivendo.

use crate::{
    lay::{ink, marker},
    words::Word,
};
use alloc::{format, string::String, vec::Vec};
use rusty_desk::{Desk, Ink};
use rusty_type::{
    Look, Type,
    flow::{Flow, line},
};
use rusty_ui::{
    Bands, Icon, Painter, R12, Rect,
    input::Gesture,
    strings::Lang,
    theme::{Color, Ramp, blend},
    widgets::Button,
};
use rusty_word::{
    Change, Kind,
    look::{Align, Face, Form},
};

pub const TOP: i32 = 240;
pub const AREA: Rect = Rect::new(0, TOP, 1024, 360);

/// Colori di carta: chi apre il documento altrove li trova adatti al bianco.
const INKS: [Option<u32>; 8] = [None, Some(0xC00000), Some(0xB8441C), Some(0xBF8F00), Some(0x2E7D32), Some(0x0070C0), Some(0x5B3FA0), Some(0x7F7F7F)];
const MARKS: [Option<u32>; 8] = [None, Some(0xFFFF00), Some(0x00FF00), Some(0x00FFFF), Some(0xFF00FF), Some(0xFF0000), Some(0x0000FF), Some(0xC0C0C0)];
const SIZES: [u16; 16] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 60, 72];
const ALIGNS: [(Align, Icon); 4] = [(Align::Left, Icon::Left), (Align::Center, Icon::Center), (Align::Right, Icon::Right), (Align::Both, Icon::Both)];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Key {
    Kind(Kind),
    Bold,
    Italic,
    Under,
    Strike,
    Smaller,
    Bigger,
    Align(usize),
    Bullets,
    Numbers,
    Out,
    In,
    Ink(usize),
    Mark(usize),
}

/// Com'è ciò che si sta scrivendo, o il pezzo scelto.
#[derive(Clone, Copy, PartialEq)]
pub struct Now {
    pub face: Face,
    pub form: Form,
    pub kind: Option<Kind>,
    /// L'elenco è numerato.
    pub ordered: Option<bool>,
}

pub struct Panel {
    keys: Vec<(Key, Button)>,
    labels: Vec<Flow>,
    letters: [Flow; 4],
    sample: Flow,
    size: Flow,
    count: Flow,
    sign: Flow,
    now: Option<Now>,
}

const SIDE: i32 = 72;

fn place(x: i32, row: i32, w: i32) -> Rect {
    Rect::new(x, TOP + 12 + 84 * row, w, SIDE)
}

impl Panel {
    pub fn new(d: &mut Desk) -> Self {
        let mut keys = Vec::new();
        let mut put = |k, r| keys.push((k, Button::new(r)));
        for (i, k) in Kind::ALL.into_iter().enumerate() {
            put(Key::Kind(k), place(12 + 168 * i as i32, 0, 160));
        }
        for (i, k) in [Key::Bold, Key::Italic, Key::Under, Key::Strike].into_iter().enumerate() {
            put(k, place(12 + 80 * i as i32, 1, SIDE));
        }
        put(Key::Smaller, place(356, 1, SIDE));
        put(Key::Bigger, place(532, 1, SIDE));
        for i in 0..4 {
            put(Key::Align(i), place(700 + 80 * i as i32, 1, SIDE));
        }
        for (i, k) in [Key::Bullets, Key::Numbers, Key::Out, Key::In].into_iter().enumerate() {
            put(k, place(12 + 80 * i as i32, 2, SIDE));
        }
        for i in 0..8 {
            put(Key::Ink(i), place(380 + 80 * i as i32, 2, SIDE));
            put(Key::Mark(i), place(380 + 80 * i as i32, 3, SIDE));
        }
        let lang = d.lang;
        let names = [Word::Text, Word::Title, Word::Head1, Word::Head2, Word::Head3, Word::Quote];
        // Ogni stile si presenta da solo.
        let looks = [Look::new(19), Look::new(23).bold(), Look::new(21).bold(), Look::new(19).bold(), Look::new(17).bold(), Look::new(19).italic()];
        let labels = names.iter().zip(looks).map(|(w, l)| line(&mut d.t, w.get(lang), l, Ink::TEXT, 150)).collect();
        // Come nei programmi che già si conoscono: grassetto, corsivo, sottolineato, barrato.
        let letters = if lang.words() == Lang::It { ["G", "C", "S", "ab"] } else { ["B", "I", "U", "ab"] };
        let looks = [Look::new(26).bold(), Look::new(26).italic(), Look::new(26), Look::new(24)];
        let mut each = letters.iter().zip(looks).map(|(s, l)| line(&mut d.t, s, l, Ink::TEXT, 100));
        let letters = core::array::from_fn(|_| each.next().unwrap_or_default());
        let sample = line(&mut d.t, "A", Look::new(28).bold(), Ink::TEXT, 100);
        let sign = line(&mut d.t, "Aa", Look::new(28).bold(), Ink::TEXT, 100);
        Self { sign, keys, labels, letters, sample, size: Flow::default(), count: Flow::default(), now: None }
    }

    /// Il tasto toccato, come cambiamento da fare.
    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> Option<Change> {
        let mut hit = None;
        for (k, b) in &mut self.keys {
            if b.touch(g, dirty) {
                hit = Some(*k);
            }
        }
        let now = self.now?;
        let f = now.face;
        Some(match hit? {
            Key::Kind(k) => Change::Kind(k),
            Key::Bold => Change::Bold(!f.bold),
            Key::Italic => Change::Italic(!f.italic),
            Key::Under => Change::Under(!f.under),
            Key::Strike => Change::Strike(!f.strike),
            Key::Smaller => Change::Size(SIZES.iter().rev().find(|s| **s * 2 < f.half)? * 2),
            Key::Bigger => Change::Size(SIZES.iter().find(|s| **s * 2 > f.half)? * 2),
            Key::Align(i) => Change::Align(ALIGNS[i].0),
            Key::Bullets => Change::List((now.ordered != Some(false)).then_some(false)),
            Key::Numbers => Change::List((now.ordered != Some(true)).then_some(true)),
            Key::Out => Change::Indent(false),
            Key::In => Change::Indent(true),
            Key::Ink(i) => Change::Color(INKS[i]),
            Key::Mark(i) => Change::Mark(MARKS[i]),
        })
    }

    pub fn cancel(&mut self, dirty: &mut Bands) {
        self.keys.iter_mut().for_each(|(_, b)| b.cancel(dirty));
    }

    /// Dice com'è ciò che c'è sotto il cursore.
    pub fn tell(&mut self, d: &mut Desk, now: Now, (chars, words): (usize, usize)) {
        if self.now != Some(now) {
            self.now = Some(now);
            d.dirty.mark(AREA);
        }
        let half = now.face.half;
        let size = if half % 2 == 0 { format!("{}", half / 2) } else { format!("{}{}5", half / 2, if d.lang.comma() { ',' } else { '.' }) };
        self.size = line(&mut d.t, &size, Look::new(24), Ink::TEXT, 90);
        let count: String = format!("{words} {}, {chars} {}", Word::Words.get(d.lang), Word::Letters.get(d.lang));
        self.count = line(&mut d.t, &count, Look::new(18), Ink::DIM, 330);
    }

    fn on(&self, k: Key) -> bool {
        let Some(n) = &self.now else { return false };
        match k {
            Key::Kind(k) => n.kind == Some(k),
            Key::Bold => n.face.bold,
            Key::Italic => n.face.italic,
            Key::Under => n.face.under,
            Key::Strike => n.face.strike,
            Key::Align(i) => n.form.align == ALIGNS[i].0,
            Key::Bullets => n.ordered == Some(false),
            Key::Numbers => n.ordered == Some(true),
            Key::Ink(i) => n.face.color == INKS[i],
            Key::Mark(i) => n.face.mark == MARKS[i],
            _ => false,
        }
    }

    /// «Aa», il segno che apre il pannello.
    pub fn sign(&self, t: &Type, p: &mut Painter, r: Rect, ramp: &Ramp) {
        self.sign.paint(t, p, (r.x + (r.w - self.sign.width()) / 2, r.y + (r.h - self.sign.height) / 2), |_| ramp);
    }

    pub fn paint(&self, t: &Type, p: &mut Painter) {
        if !p.touches(AREA) {
            return;
        }
        p.fill(AREA, Color::Panel);
        let middle = |p: &mut Painter, f: &Flow, r: Rect, ramp: &Ramp| f.paint(t, p, (r.x + (r.w - f.width()) / 2, r.y + (r.h - f.height) / 2), |_| ramp);
        for (k, b) in &self.keys {
            let (r, on) = (b.rect, self.on(*k));
            if !p.touches(r) {
                continue;
            }
            let face = if b.pressed() { Color::Pressed } else if on { Color::Accent } else { Color::Key };
            let text = if on && !b.pressed() { Color::OnAccent } else { Color::Text };
            let theme = p.theme();
            match k {
                Key::Ink(i) | Key::Mark(i) => {
                    // Quello scelto ha un bordo, perché il suo colore deve restare il suo.
                    p.round(r, R12, if on { Color::Accent } else { face }, Color::Panel);
                    let under = if b.pressed() { Color::Pressed } else { Color::Key };
                    if on {
                        p.round(r.inset(4), R12, under, Color::Accent);
                    }
                    if let Key::Ink(_) = k {
                        middle(p, &self.sample, r, &blend(theme.color(under), ink(INKS[*i])));
                    } else {
                        let back = MARKS[*i].map(marker);
                        if let Some(c) = back {
                            p.paint(Rect::new(r.x + 16, r.y + 18, 40, 36), c);
                        }
                        middle(p, &self.sample, r, &blend(back.unwrap_or(theme.color(under)), theme.color(Color::Text)));
                    }
                }
                _ => {
                    p.round(r, R12, face, Color::Panel);
                    let ramp = theme.ramp(face, text);
                    let label = match k {
                        Key::Kind(k) => self.labels.get(Kind::ALL.iter().position(|x| x == k).unwrap_or(0)),
                        Key::Bold => Some(&self.letters[0]),
                        Key::Italic => Some(&self.letters[1]),
                        Key::Under => Some(&self.letters[2]),
                        Key::Strike => Some(&self.letters[3]),
                        _ => None,
                    };
                    if let Some(f) = label {
                        middle(p, f, r, ramp);
                        let x = r.x + (r.w - f.width()) / 2;
                        match k {
                            Key::Under => p.fill(Rect::new(x, r.y + 50, f.width(), 2), text),
                            Key::Strike => p.fill(Rect::new(x - 2, r.y + 38, f.width() + 4, 2), text),
                            _ => {}
                        }
                    }
                    let icon = match k {
                        Key::Smaller => Icon::Minus,
                        Key::Bigger => Icon::Plus,
                        Key::Align(i) => ALIGNS[*i].1,
                        Key::Bullets => Icon::Bullets,
                        Key::Numbers => Icon::Numbers,
                        Key::Out => Icon::Outdent,
                        Key::In => Icon::Indent,
                        _ => continue,
                    };
                    p.icon(icon, r, text, face);
                }
            }
        }
        let ramp = p.theme().ramp(Color::Panel, Color::Text);
        middle(p, &self.size, place(428, 1, 104), ramp);
        let r = place(16, 3, 330);
        let dim = p.theme().ramp(Color::Panel, Color::Dim);
        self.count.paint(t, p, (r.x, r.y + (r.h - self.count.height) / 2), |_| dim);
    }
}
