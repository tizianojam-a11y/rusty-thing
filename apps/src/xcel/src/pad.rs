//! Il tastierino dei conti: cifre e segni a portata di pollice, e metà del foglio resta in vista.

use rusty_ui::{
    Align, Bands, Icon, Painter, R8, Rect,
    font::BODY,
    input::Gesture,
    strings::Lang,
    theme::Color,
};

pub const TOP: i32 = 600 - 3 * ROW;
const ROW: i32 = 72;
const WIDE: i32 = 100;
const COLS: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Press {
    Char(char),
    Back,
    /// Le lettere.
    Letters,
    /// Tutte le funzioni.
    Functions,
    Sum,
    /// Finito: avanti in giù, o a destra.
    Down,
    Right,
}

use Press::*;
const KEYS: [Press; 30] = [
    Char('7'), Char('8'), Char('9'), Char('+'), Char('-'), Char('('), Char(')'), Char(':'), Char('>'), Back,
    Char('4'), Char('5'), Char('6'), Char('*'), Char('/'), Char('^'), Char('%'), Char(';'), Char('='), Letters,
    Char('1'), Char('2'), Char('3'), Char('0'), Char(','), Char('&'), Functions, Sum, Right, Down,
];

#[derive(Default)]
pub struct Pad {
    pressed: Option<usize>,
    repeat_at: u64,
}

const fn cell(i: usize) -> Rect {
    Rect::new(12 + WIDE * (i % COLS) as i32, TOP + ROW * (i / COLS) as i32, WIDE, ROW)
}

/// Il segno di un tasto in una lingua: dove i decimali hanno il punto, la virgola divide gli argomenti. Segue le formule
/// ([`crate::view::tongue`]): finché il foglio conosce solo le formule italiane e inglesi, le altre lingue usano le inglesi.
fn own(k: Press, lang: Lang) -> Press {
    match (k, lang.words() == Lang::It) {
        (Char(','), false) => Char('.'),
        (Char(';'), false) => Char(','),
        _ => k,
    }
}

impl Pad {
    /// Dov'è un tasto.
    #[cfg(test)]
    pub fn find(k: Press) -> Rect {
        cell(KEYS.iter().position(|x| *x == k).unwrap())
    }

    fn press(&mut self, to: Option<usize>, dirty: &mut Bands) {
        for i in [self.pressed, to].into_iter().flatten().filter(|_| self.pressed != to) {
            dirty.mark(cell(i));
        }
        self.pressed = to;
    }

    pub fn cancel(&mut self, dirty: &mut Bands) {
        self.press(None, dirty);
    }

    /// Un tasto scrive quando si tocca, e chi comanda quando si lascia.
    pub fn touch(&mut self, g: Gesture, now: u64, lang: Lang, dirty: &mut Bands) -> Option<Press> {
        match g {
            Gesture::Down { x, y } => {
                let i = (0..KEYS.len()).find(|i| cell(*i).contains(x, y))?;
                self.press(Some(i), dirty);
                self.repeat_at = now + 450_000;
                matches!(KEYS[i], Char(_) | Back).then(|| own(KEYS[i], lang))
            }
            Gesture::Move { x, y } => {
                if self.pressed.is_some_and(|i| !cell(i).inset(-14).contains(x, y)) {
                    self.press(None, dirty);
                }
                None
            }
            Gesture::Up => {
                let k = self.pressed.map(|i| KEYS[i]);
                self.press(None, dirty);
                k.filter(|k| !matches!(k, Char(_) | Back))
            }
        }
    }

    pub fn repeats_at(&self) -> Option<u64> {
        self.pressed.filter(|i| KEYS[*i] == Back).map(|_| self.repeat_at)
    }

    pub fn tick(&mut self, now: u64) -> Option<Press> {
        self.repeats_at().filter(|at| now >= *at)?;
        self.repeat_at = now + 60_000;
        Some(Back)
    }

    pub fn paint(&self, p: &mut Painter, lang: Lang) {
        p.fill(Rect::new(0, TOP, 1024, 3 * ROW), Color::Screen);
        for (i, k) in KEYS.iter().enumerate() {
            let r = cell(i).inset(4);
            if !p.touches(r) {
                continue;
            }
            let on = self.pressed == Some(i);
            let (face, ink) = match k {
                Down => (if on { Color::AccentPressed } else { Color::Accent }, Color::OnAccent),
                _ if on => (Color::Pressed, Color::Text),
                Char('0'..='9' | ',') => (Color::Key, Color::Text),
                _ => (Color::KeyAlt, Color::Text),
            };
            p.round(r, R8, face, Color::Screen);
            let icon = match own(*k, lang) {
                Char(c) => {
                    // Gli stessi segni della carta.
                    let c = match c {
                        '*' => '×',
                        '-' => '–',
                        c => c,
                    };
                    p.label(&BODY, r, Align::Center, core::iter::once(c), ink, face);
                    continue;
                }
                Letters | Functions => {
                    p.label(&BODY, r, Align::Center, if *k == Letters { "abc" } else { "fx" }.chars(), ink, face);
                    continue;
                }
                Back => Icon::Backspace,
                Sum => Icon::Sum,
                Right => Icon::Next,
                Down => Icon::Check,
            };
            p.icon(icon, r, ink, face);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_write_and_command() {
        let (mut p, mut d) = (Pad::default(), Bands::NONE);
        let down = |k| {
            let r = Pad::find(k);
            Gesture::Down { x: r.x + 50, y: r.y + 30 }
        };
        assert_eq!((p.touch(down(Char(',')), 0, Lang::En, &mut d), p.touch(Gesture::Up, 0, Lang::En, &mut d)), (Some(Char('.')), None));
        assert_eq!((p.touch(down(Down), 0, Lang::It, &mut d), p.touch(Gesture::Up, 0, Lang::It, &mut d)), (None, Some(Down)));
        assert_eq!(p.touch(down(Back), 0, Lang::It, &mut d), Some(Back));
        assert_eq!((p.tick(400_000), p.tick(460_000), p.tick(470_000), p.tick(530_000)), (None, Some(Back), None, Some(Back)));
        assert_eq!(cell(29).right(), 1012);
    }
}
