//! Il pannello dell'aspetto: com'è la cella scelta, e come la si vuole.

use crate::{tint, words::Word};
use alloc::{format, rc::Rc, string::String, vec::Vec};
use rusty_calc::{Across, Look, Side, Tongue, format::is_date, value::short_date};
use rusty_desk::{Desk, Ink};
use rusty_type::{
    Look as Letters, Type,
    flow::{Flow, line},
};
use rusty_ui::{
    Bands, Icon, Painter, R12, Rect,
    input::Gesture,
    strings::Lang,
    theme::{Color, Ramp, blend},
    widgets::Button,
};

pub const TOP: i32 = 240;
pub const AREA: Rect = Rect::new(0, TOP, 1024, 360);

/// Colori di carta: chi apre il file altrove li trova adatti al bianco.
const INKS: [Option<u32>; 8] = [None, Some(0xC00000), Some(0xC55A11), Some(0x9C6500), Some(0x2E7D32), Some(0x0070C0), Some(0x7030A0), Some(0x7F7F7F)];
const FILLS: [Option<u32>; 8] = [None, Some(0xFFE699), Some(0xF8CBAD), Some(0xFFC7CE), Some(0xC6E0B4), Some(0xBDD7EE), Some(0xD9D2E9), Some(0xD9D9D9)];
const SIZES: [u16; 16] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 60, 72];
const ACROSS: [(Across, Icon); 3] = [(Across::Left, Icon::Left), (Across::Center, Icon::Center), (Across::Right, Icon::Right)];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Code {
    Auto,
    Number,
    Money,
    Percent,
    Date,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Bold,
    Italic,
    Under,
    Strike,
    Smaller,
    Bigger,
    Across(usize),
    Wrap,
    Merge,
    Code(Code),
    /// Una cifra in meno, o in più, dopo la virgola.
    Digit(bool),
    Freeze,
    Edges,
    Outline,
    Below,
    Bare,
    Csv,
    Ink(usize),
    Fill(usize),
}

/// Com'è la cella scelta, per accendere i tasti giusti.
#[derive(Clone, Copy, PartialEq)]
pub struct Now {
    bold: bool,
    italic: bool,
    under: bool,
    strike: bool,
    size: u16,
    across: Across,
    wrap: bool,
    merged: bool,
    frozen: bool,
    color: Option<u32>,
    fill: Option<u32>,
    code: Option<Code>,
}

impl Now {
    pub fn new(l: &Look, merged: bool, frozen: bool) -> Self {
        let code = match &*l.code {
            "General" => Some(Code::Auto),
            "@" => Some(Code::Text),
            c if c.contains('€') || c.contains("$") => Some(Code::Money),
            c if c.contains('%') => Some(Code::Percent),
            c if is_date(c) => Some(Code::Date),
            c if c.contains('0') => Some(Code::Number),
            _ => None,
        };
        Self { bold: l.bold, italic: l.italic, under: l.under, strike: l.strike, size: l.size, across: l.across, wrap: l.wrap, merged, frozen, color: l.color, fill: l.fill, code }
    }
}

/// Il formato di ogni tasto.
pub fn code(c: Code, t: Tongue) -> &'static str {
    match c {
        Code::Auto => "General",
        Code::Number => "#,##0.00",
        Code::Money => "#,##0.00\\ \"€\"",
        Code::Percent => "0%",
        Code::Date => short_date(t),
        Code::Text => "@",
    }
}

/// Un formato con una cifra in più, o in meno, dopo la virgola.
pub fn digits(code: &str, more: bool) -> Rc<str> {
    if code == "General" {
        return if more { "0.0" } else { "0" }.into();
    }
    if is_date(code) || code == "@" {
        return code.into();
    }
    let mut out = String::new();
    let (mut quoted, mut done) = (false, false);
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        out.push(c);
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '\\' | '_' | '*' if i < chars.len() => {
                out.push(chars[i]);
                i += 1;
            }
            ';' => done = false,
            // L'ultima cifra intera: subito dopo vanno i decimali.
            '0' | '#' | '?' if !done && !matches!(chars.get(i), Some('0' | '#' | '?' | ',')) => {
                done = true;
                let from = i + (chars.get(i) == Some(&'.')) as usize;
                let n = chars[from..].iter().take_while(|c| matches!(c, '0' | '#' | '?')).count();
                let (n, end) = if from == i { (0, i) } else { (n, from + n) };
                let want = if more { (n + 1).min(10) } else { n.saturating_sub(1) };
                if want > 0 {
                    out.push('.');
                    out.extend(core::iter::repeat_n('0', want));
                }
                i = end;
            }
            _ => {}
        }
    }
    out.as_str().into()
}

impl Key {
    /// Che cosa fa all'aspetto di una cella. `None` per i tasti che fanno altro.
    pub fn change(self, n: Now, t: Tongue) -> Option<impl Fn(&mut Look)> {
        let bold = !n.bold;
        let half = |s: &u16| s * 10;
        let size = match self {
            Self::Smaller => SIZES.iter().rev().map(half).find(|s| *s < n.size)?,
            Self::Bigger => SIZES.iter().map(half).find(|s| *s > n.size)?,
            Self::Merge | Self::Freeze | Self::Csv | Self::Edges | Self::Outline | Self::Below | Self::Bare => return None,
            _ => 0,
        };
        Some(move |l: &mut Look| match self {
            Self::Bold => l.bold = bold,
            Self::Italic => l.italic = !n.italic,
            Self::Under => l.under = !n.under,
            Self::Strike => l.strike = !n.strike,
            Self::Smaller | Self::Bigger => l.size = size,
            Self::Across(i) => l.across = if n.across == ACROSS[i].0 { Across::Auto } else { ACROSS[i].0 },
            Self::Wrap => l.wrap = !n.wrap,
            Self::Code(c) => l.code = code(c, t).into(),
            Self::Digit(more) => l.code = digits(&l.code, more),
            Self::Ink(i) => l.color = INKS[i],
            Self::Fill(i) => l.fill = FILLS[i],
            _ => {}
        })
    }

    /// I bordi di un pezzo: quali lati, e se sono anche dentro.
    pub fn sides(self) -> Option<([bool; 4], bool, Side)> {
        let thin = Side { weight: 1, color: None };
        Some(match self {
            Self::Edges => ([true; 4], true, thin),
            Self::Outline => ([true; 4], false, thin),
            Self::Below => ([false, false, false, true], false, thin),
            Self::Bare => ([true; 4], true, Side::default()),
            _ => return None,
        })
    }
}

pub struct Panel {
    keys: Vec<(Key, Button)>,
    letters: [Flow; 4],
    codes: [Flow; 6],
    places: [Flow; 2],
    csv: Flow,
    sample: Flow,
    size: Flow,
    sign: Flow,
    now: Option<Now>,
}

const W: i32 = 78;

fn place(i: i32, row: i32, n: i32) -> Rect {
    Rect::new(10 + 84 * i, TOP + 12 + 84 * row, 84 * n - (84 - W), 72)
}

const CODES: [Code; 6] = [Code::Auto, Code::Number, Code::Money, Code::Percent, Code::Date, Code::Text];

impl Panel {
    pub fn new(d: &mut Desk) -> Self {
        let mut keys = Vec::new();
        let mut row = |r: i32, from: i32, all: &[Key]| all.iter().enumerate().for_each(|(i, k)| keys.push((*k, Button::new(place(from + i as i32, r, 1)))));
        row(0, 0, &[Key::Bold, Key::Italic, Key::Under, Key::Strike, Key::Smaller]);
        row(0, 6, &[Key::Bigger, Key::Across(0), Key::Across(1), Key::Across(2), Key::Wrap, Key::Merge]);
        row(1, 0, &CODES.map(Key::Code));
        row(1, 6, &[Key::Digit(false), Key::Digit(true), Key::Edges, Key::Outline, Key::Below, Key::Bare]);
        row(2, 0, &[Key::Freeze]);
        row(2, 4, &core::array::from_fn::<_, 8, _>(Key::Ink));
        row(3, 4, &core::array::from_fn::<_, 8, _>(Key::Fill));
        keys.push((Key::Csv, Button::new(place(0, 3, 3))));
        let it = d.lang.words() == Lang::It;
        let mut text = |s: &str, l: Letters| line(&mut d.t, s, l, Ink::TEXT, 260);
        // Come nei programmi che già si conoscono: grassetto, corsivo, sottolineato, barrato.
        let names = if it { ["G", "C", "S", "ab"] } else { ["B", "I", "U", "ab"] };
        let looks = [Letters::new(26).bold(), Letters::new(26).italic(), Letters::new(26), Letters::new(24)];
        let letters = core::array::from_fn(|i| text(names[i], looks[i]));
        let lang = d.lang;
        let mut text = |s: &str, l: Letters| line(&mut d.t, s, l, Ink::TEXT, 260);
        let codes = [Word::Auto.get(lang), if it { "1.234,5" } else { "1,234.5" }, "€", "%", Word::Date.get(lang), Word::Text.get(lang)];
        let codes = core::array::from_fn(|i| text(codes[i], Letters::new(if i == 2 || i == 3 { 26 } else { 19 })));
        let places = if it { [",0←", ",0→"] } else { [".0←", ".0→"] };
        let places = places.map(|s| text(s, Letters::new(19)));
        let csv = text(Word::Csv.get(lang), Letters::new(19));
        let sample = text("A", Letters::new(28).bold());
        let sign = text("Aa", Letters::new(28).bold());
        Self { keys, letters, codes, places, csv, sample, size: Flow::default(), sign, now: None }
    }

    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> Option<(Key, Now)> {
        let mut hit = None;
        for (k, b) in &mut self.keys {
            if b.touch(g, dirty) {
                hit = Some(*k);
            }
        }
        Some((hit?, self.now?))
    }

    pub fn cancel(&mut self, dirty: &mut Bands) {
        self.keys.iter_mut().for_each(|(_, b)| b.cancel(dirty));
    }

    /// Dice com'è la cella scelta.
    pub fn tell(&mut self, d: &mut Desk, now: Now) {
        if self.now != Some(now) {
            self.now = Some(now);
            d.dirty.mark(AREA);
            let (whole, part) = (now.size / 10, now.size % 10);
            let size = if part == 0 { format!("{whole}") } else { format!("{whole}{}{part}", if d.lang.comma() { ',' } else { '.' }) };
            self.size = line(&mut d.t, &size, Letters::new(24), Ink::TEXT, W);
        }
    }

    fn on(&self, k: Key) -> bool {
        let Some(n) = &self.now else { return false };
        match k {
            Key::Bold => n.bold,
            Key::Italic => n.italic,
            Key::Under => n.under,
            Key::Strike => n.strike,
            Key::Across(i) => n.across == ACROSS[i].0,
            Key::Wrap => n.wrap,
            Key::Merge => n.merged,
            Key::Freeze => n.frozen,
            Key::Code(c) => n.code == Some(c),
            Key::Ink(i) => n.color == INKS[i],
            Key::Fill(i) => n.fill == FILLS[i],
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
        for (k, b) in &self.keys {
            let (r, on) = (b.rect, self.on(*k));
            if !p.touches(r) {
                continue;
            }
            if let Key::Ink(i) | Key::Fill(i) = k {
                // Quello scelto ha un bordo, perché il suo colore deve restare il suo.
                let under = if b.pressed() { Color::Pressed } else { Color::Key };
                p.round(r, R12, if on { Color::Accent } else { under }, Color::Panel);
                if on {
                    p.round(r.inset(4), R12, under, Color::Accent);
                }
                let (back, ink) = match k {
                    Key::Ink(_) => (theme.color(under), tint::ink(INKS[*i], theme.color(under))),
                    _ => (FILLS[*i].map_or(theme.color(Color::Screen), tint::fill), theme.color(Color::Text)),
                };
                if let Key::Fill(_) = k {
                    p.paint(r.inset(14), back);
                }
                middle(t, p, &self.sample, r, &blend(back, ink));
                continue;
            }
            let face = if b.pressed() { Color::Pressed } else if on { Color::Accent } else { Color::Key };
            let text = if on && !b.pressed() { Color::OnAccent } else { Color::Text };
            p.round(r, R12, face, Color::Panel);
            let label = match k {
                Key::Bold => Some(&self.letters[0]),
                Key::Italic => Some(&self.letters[1]),
                Key::Under => Some(&self.letters[2]),
                Key::Strike => Some(&self.letters[3]),
                Key::Code(c) => CODES.iter().position(|x| x == c).map(|i| &self.codes[i]),
                Key::Digit(more) => Some(&self.places[*more as usize]),
                Key::Csv => Some(&self.csv),
                _ => None,
            };
            if let Some(f) = label {
                middle(t, p, f, r, theme.ramp(face, text));
                let x = r.x + (r.w - f.width()) / 2;
                match k {
                    Key::Under => p.fill(Rect::new(x, r.y + 50, f.width(), 2), text),
                    Key::Strike => p.fill(Rect::new(x - 2, r.y + 38, f.width() + 4, 2), text),
                    _ => {}
                }
                continue;
            }
            let icon = match k {
                Key::Smaller => Icon::Minus,
                Key::Bigger => Icon::Plus,
                Key::Across(i) => ACROSS[*i].1,
                Key::Wrap => Icon::Wrap,
                Key::Merge => Icon::Merge,
                Key::Freeze => Icon::Freeze,
                Key::Edges => Icon::Edges,
                Key::Outline => Icon::Outline,
                Key::Below => Icon::Below,
                _ => Icon::Bare,
            };
            p.icon(icon, r, text, face);
        }
        middle(t, p, &self.size, place(5, 0, 1), theme.ramp(Color::Panel, Color::Text));
    }
}

fn middle(t: &Type, p: &mut Painter, f: &Flow, r: Rect, ramp: &Ramp) {
    f.paint(t, p, (r.x + (r.w - f.width()) / 2, r.y + (r.h - f.height) / 2), |_| ramp);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_come_and_go() {
        for (from, more, less) in [
            ("General", "0.0", "0"),
            ("#,##0.00", "#,##0.000", "#,##0.0"),
            ("0.0", "0.00", "0"),
            ("0%", "0.0%", "0%"),
            ("#,##0.00\\ \"€\";[Red]-#,##0.00\\ \"€\"", "#,##0.000\\ \"€\";[Red]-#,##0.000\\ \"€\"", "#,##0.0\\ \"€\";[Red]-#,##0.0\\ \"€\""),
            ("dd/mm/yyyy", "dd/mm/yyyy", "dd/mm/yyyy"),
        ] {
            assert_eq!((&*digits(from, true), &*digits(from, false)), (more, less), "{from}");
        }
    }
}
