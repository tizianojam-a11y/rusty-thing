//! La tastiera a schermo: lettere, simboli, accenti. Cinque righe, con i numeri sempre in vista.
//!
//! Un carattere si scrive quando il dito si stacca, e fino ad allora il dito può scivolare sul tasto
//! giusto. Il tasto toccato si accende subito. Cancella agisce alla pressione e poi si ripete.

use crate::{
    Align, Bands, Icon, Painter, R8, Rect,
    font::{self, BODY, SMALL},
    input::Gesture,
    strings::{Lang, Text},
    theme::Color,
};
use rusty_hal::SCREEN_W;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Letters,
    Symbols,
    Accents,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Shift,
    Backspace,
    Go(Page),
    Enter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyEvent {
    Char(char),
    Backspace,
    Enter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shift {
    Off,
    /// Solo la prossima lettera.
    Once,
    Lock,
}

/// Altezza di una riga: nove fasce giuste, così premere un tasto ne ridisegna il minimo.
const ROW: i32 = 72;
const ROWS: i32 = 5;
/// Larghezza di mezzo tasto. Una riga piena ne ha venti.
const HALF: i32 = 50;
const MARGIN: i32 = (SCREEN_W as i32 - 20 * HALF) / 2;
/// Quanto il dito può sporgere da un tasto prima che conti quello accanto: staccandosi rotola.
const STICKY: i32 = 10;

const REPEAT_FIRST_US: u64 = 450_000;
const REPEAT_US: u64 = 60_000;
/// Due tocchi di maiuscole entro questo tempo le bloccano.
const DOUBLE_US: u64 = 400_000;

/// Un tasto e quanti mezzi tasti è largo.
type Wide = (Key, i32);

/// Una riga: un eventuale tasto di servizio, caratteri larghi due mezzi, altri tasti.
struct Row {
    lead: Option<Wide>,
    chars: &'static str,
    tail: &'static [Wide],
}

const LETTERS_END: &[Wide] =
    &[(Key::Go(Page::Symbols), 3), (Key::Go(Page::Accents), 3), (Key::Char(','), 2), (Key::Char(' '), 6), (Key::Char('.'), 2), (Key::Enter, 4)];
const ACCENTS_END: &[Wide] =
    &[(Key::Go(Page::Symbols), 3), (Key::Go(Page::Letters), 3), (Key::Char(','), 2), (Key::Char(' '), 6), (Key::Char('.'), 2), (Key::Enter, 4)];
const SYMBOLS_END: &[Wide] = &[
    (Key::Go(Page::Letters), 3),
    (Key::Char(','), 2),
    (Key::Char('-'), 2),
    (Key::Char(' '), 5),
    (Key::Char('_'), 2),
    (Key::Char('.'), 2),
    (Key::Enter, 4),
];

fn row(page: Page, i: i32) -> Row {
    let chars = match (i, page) {
        (0, _) => "1234567890",
        (1, Page::Letters) => "qwertyuiop",
        (2, Page::Letters) => "asdfghjkl",
        (3, Page::Letters) => "zxcvbnm",
        (1, Page::Symbols) => "@#$%&*()+=",
        (2, Page::Symbols) => "!?\"'/:;<>|",
        (3, Page::Symbols) => "[]{}\\^~`",
        (1, Page::Accents) => "àèéìòùáíóú",
        (2, Page::Accents) => "äöüâêîôûçñ",
        (3, Page::Accents) => "ßøåæ€£§",
        _ => "",
    };
    let (lead, tail): (_, &[Wide]) = match (i, page) {
        (3, Page::Symbols) => (None, &[(Key::Backspace, 4)]),
        (3, _) => (Some((Key::Shift, 3)), &[(Key::Backspace, 3)]),
        (4, Page::Letters) => (None, LETTERS_END),
        (4, Page::Symbols) => (None, SYMBOLS_END),
        (4, Page::Accents) => (None, ACCENTS_END),
        _ => (None, &[]),
    };
    Row { lead, chars, tail }
}

/// Maiuscola di una lettera Latin-1, senza le tabelle Unicode di `char::to_uppercase`.
fn upper(c: char) -> char {
    match c {
        'a'..='z' | 'à'..='ö' | 'ø'..='þ' => char::from(c as u8 - 32),
        _ => c,
    }
}

pub struct Keyboard {
    top: i32,
    page: Page,
    shift: Shift,
    shift_at: u64,
    pressed: Option<(Key, Rect)>,
    repeat_at: u64,
    /// Invio si può usare.
    ready: bool,
}

impl Keyboard {
    pub const HEIGHT: i32 = ROW * ROWS;

    /// Larga quanto lo schermo, a partire dalla riga `top`.
    pub const fn new(top: i32) -> Self {
        Self { top, page: Page::Letters, shift: Shift::Off, shift_at: 0, pressed: None, repeat_at: 0, ready: false }
    }

    /// Torna alle lettere minuscole, senza tasti premuti.
    pub fn reset(&mut self, dirty: &mut Bands) {
        *self = Self::new(self.top);
        dirty.mark(self.rect());
    }

    pub fn rect(&self) -> Rect {
        Rect::new(0, self.top, SCREEN_W as i32, Self::HEIGHT)
    }

    /// I tasti della riga `i` e lo spazio che occupano, margini compresi: tra un tasto e l'altro
    /// non ci sono zone morte.
    fn keys(&self, i: i32) -> impl Iterator<Item = (Key, Rect)> + use<> {
        let r = row(self.page, i);
        let chars = r.chars.chars().map(|c| (Key::Char(c), 2));
        let keys = r.lead.into_iter().chain(chars).chain(r.tail.iter().copied());
        let units: i32 = keys.clone().map(|k| k.1).sum();
        let (mut x, y) = (MARGIN + (20 - units) * HALF / 2, self.top + i * ROW);
        keys.map(move |(key, w)| {
            let cell = Rect::new(x, y, w * HALF, ROW);
            x = cell.right();
            (key, cell)
        })
    }

    /// Dove si trova un tasto, se c'è nella pagina corrente.
    pub fn find(&self, key: Key) -> Option<Rect> {
        (0..ROWS).flat_map(|i| self.keys(i)).find(|k| k.0 == key).map(|k| k.1)
    }

    fn at(&self, x: i32, y: i32) -> Option<(Key, Rect)> {
        let inside = self.rect().contains(x, y);
        inside.then(|| self.keys((y - self.top) / ROW).find(|k| k.1.contains(x, y))).flatten()
    }

    /// Il carattere che un tasto scrive adesso.
    fn typed(&self, c: char) -> char {
        if self.shift == Shift::Off { c } else { upper(c) }
    }

    fn press(&mut self, key: Option<(Key, Rect)>, dirty: &mut Bands) {
        if key != self.pressed {
            for (_, r) in [self.pressed, key].into_iter().flatten() {
                dirty.mark(r);
            }
            self.pressed = key;
        }
    }

    pub fn cancel(&mut self, dirty: &mut Bands) {
        self.press(None, dirty);
    }

    pub fn set_ready(&mut self, ready: bool, dirty: &mut Bands) {
        if ready != self.ready {
            self.ready = ready;
            dirty.mark(Rect::new(0, self.top + 4 * ROW, 1, ROW));
        }
    }

    fn set_shift(&mut self, shift: Shift, dirty: &mut Bands) {
        if shift != self.shift {
            self.shift = shift;
            dirty.mark(Rect::new(0, self.top + ROW, 1, 3 * ROW));
        }
    }

    pub fn touch(&mut self, g: Gesture, now: u64, dirty: &mut Bands) -> Option<KeyEvent> {
        match g {
            Gesture::Down { x, y } => {
                let key = self.at(x, y);
                if key.is_some() {
                    crate::clicks::key();
                }
                self.press(key, dirty);
                if !self.repeating() {
                    return None;
                }
                self.repeat_at = now + REPEAT_FIRST_US;
                Some(KeyEvent::Backspace)
            }
            Gesture::Move { x, y } => {
                let (key, cell) = self.pressed?;
                if !cell.inset(-STICKY).contains(x, y) {
                    // Cancella ha già agito: da lì non si scivola su una lettera, né viceversa.
                    let to = self.at(x, y).filter(|k| key != Key::Backspace && k.0 != Key::Backspace);
                    self.press(to, dirty);
                }
                None
            }
            Gesture::Up => {
                let (key, _) = self.pressed?;
                self.press(None, dirty);
                self.release(key, now, dirty)
            }
        }
    }

    /// Il dito si è staccato da `key`.
    fn release(&mut self, key: Key, now: u64, dirty: &mut Bands) -> Option<KeyEvent> {
        match key {
            Key::Char(c) => {
                let c = self.typed(c);
                if self.shift == Shift::Once {
                    self.set_shift(Shift::Off, dirty);
                }
                return Some(KeyEvent::Char(c));
            }
            Key::Enter => return self.ready.then_some(KeyEvent::Enter),
            Key::Backspace => {}
            Key::Go(page) => {
                self.page = page;
                self.shift = Shift::Off;
                dirty.mark(self.rect());
            }
            Key::Shift => {
                let double = now.saturating_sub(self.shift_at) < DOUBLE_US;
                self.shift_at = now;
                let next = match self.shift {
                    Shift::Off => Shift::Once,
                    Shift::Once if double => Shift::Lock,
                    _ => Shift::Off,
                };
                self.set_shift(next, dirty);
            }
        }
        None
    }

    /// Le ripetizioni di cancella, finché il dito resta giù.
    pub fn tick(&mut self, now: u64) -> Option<KeyEvent> {
        if self.repeating() && now >= self.repeat_at {
            self.repeat_at = now + REPEAT_US;
            return Some(KeyEvent::Backspace);
        }
        None
    }

    /// Quando cancella si ripeterà, se il dito resta giù.
    pub fn repeats_at(&self) -> Option<u64> {
        self.repeating().then_some(self.repeat_at)
    }

    pub fn repeating(&self) -> bool {
        matches!(self.pressed, Some((Key::Backspace, _)))
    }

    /// `enter` è la scritta sul tasto di invio.
    pub fn paint(&self, p: &mut Painter, lang: Lang, enter: Text) {
        for i in 0..ROWS {
            if p.touches(Rect::new(0, self.top + i * ROW, 1, ROW)) {
                for (key, cell) in self.keys(i) {
                    let pressed = self.pressed == Some((key, cell));
                    self.paint_key(p, key, cell.inset(4), pressed, lang, enter);
                }
            }
        }
    }

    fn paint_key(&self, p: &mut Painter, key: Key, r: Rect, pressed: bool, lang: Lang, enter: Text) {
        let (face, ink) = match key {
            Key::Enter if !self.ready => (Color::KeyAlt, Color::Dim),
            Key::Enter if pressed => (Color::AccentPressed, Color::OnAccent),
            Key::Enter => (Color::Accent, Color::OnAccent),
            _ if pressed => (Color::Pressed, Color::Text),
            Key::Char(_) => (Color::Key, Color::Text),
            _ => (Color::KeyAlt, Color::Text),
        };
        p.round(r, R8, face, Color::Screen);
        let word = match key {
            Key::Char(' ') => return p.label(&SMALL, r, Align::Center, Text::Space.get(lang).chars(), Color::Dim, face),
            Key::Char(c) => {
                let c = font::unambiguous(self.typed(c));
                return p.label(&BODY, r, Align::Center, core::iter::once(c), ink, face);
            }
            Key::Backspace => return p.icon(Icon::Backspace, r, ink, face),
            Key::Shift => {
                let (icon, ink) = match self.shift {
                    Shift::Off => (Icon::Shift, ink),
                    Shift::Once => (Icon::ShiftOn, Color::Accent),
                    Shift::Lock => (Icon::Caps, Color::Accent),
                };
                return p.icon(icon, r, ink, face);
            }
            Key::Enter => enter.get(lang),
            Key::Go(Page::Letters) => "abc",
            Key::Go(Page::Symbols) => "#+=",
            Key::Go(Page::Accents) => "àèì",
        };
        p.label(&BODY, r, Align::Center, word.chars(), ink, face);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn tap(k: &mut Keyboard, key: Key, now: u64) -> Option<KeyEvent> {
        let r = k.find(key).unwrap_or_else(|| panic!("{key:?} non c'è in questa pagina"));
        let mut d = Bands::NONE;
        let down = k.touch(Gesture::Down { x: r.x + r.w / 2, y: r.y + r.h / 2 }, now, &mut d);
        assert!(d.contains(r.y as usize / 8), "il tasto non si accende");
        down.or(k.touch(Gesture::Up, now, &mut d))
    }

    #[test]
    fn rows_are_full_and_keys_do_not_overlap() {
        for page in [Page::Letters, Page::Symbols, Page::Accents] {
            let mut k = Keyboard::new(232);
            k.page = page;
            for i in 0..ROWS {
                let keys: Vec<_> = k.keys(i).collect();
                assert!(keys.windows(2).all(|w| w[0].1.right() == w[1].1.x));
                let width: i32 = keys.iter().map(|k| k.1.w).sum();
                assert!(width == 20 * HALF || (page, i, width) == (Page::Letters, 2, 18 * HALF));
            }
        }
    }

    #[test]
    fn shift_once_lock_and_off() {
        let mut k = Keyboard::new(232);
        let a = Key::Char('a');
        assert_eq!(tap(&mut k, Key::Shift, 1_000_000), None);
        assert_eq!(tap(&mut k, a, 1_100_000), Some(KeyEvent::Char('A')));
        assert_eq!(tap(&mut k, a, 1_200_000), Some(KeyEvent::Char('a')));
        tap(&mut k, Key::Shift, 3_000_000);
        tap(&mut k, Key::Shift, 3_200_000);
        assert_eq!(tap(&mut k, a, 4_000_000), Some(KeyEvent::Char('A')));
        assert_eq!(tap(&mut k, a, 4_100_000), Some(KeyEvent::Char('A')));
        tap(&mut k, Key::Shift, 5_000_000);
        assert_eq!(tap(&mut k, a, 5_100_000), Some(KeyEvent::Char('a')));
        tap(&mut k, Key::Go(Page::Accents), 6_000_000);
        tap(&mut k, Key::Shift, 7_000_000);
        assert_eq!(tap(&mut k, Key::Char('è'), 7_100_000), Some(KeyEvent::Char('È')));
        tap(&mut k, Key::Shift, 8_000_000);
        assert_eq!(tap(&mut k, Key::Char('ß'), 8_100_000), Some(KeyEvent::Char('ß')));
    }

    #[test]
    fn backspace_repeats_and_enter_waits() {
        let mut k = Keyboard::new(232);
        let mut d = Bands::NONE;
        let r = k.find(Key::Backspace).unwrap();
        assert_eq!(k.touch(Gesture::Down { x: r.x + 5, y: r.y + 5 }, 0, &mut d), Some(KeyEvent::Backspace));
        let n = (0..1_000_000).step_by(10_000).filter(|&t| k.tick(t).is_some()).count();
        assert_eq!(n, 10);
        // Scivolare via ferma la ripetizione e non scrive lettere.
        k.touch(Gesture::Move { x: r.x - 60, y: r.y + 5 }, 1_000_000, &mut d);
        assert_eq!((k.tick(9_000_000), k.touch(Gesture::Up, 9_000_000, &mut d)), (None, None));
        assert_eq!(tap(&mut k, Key::Enter, 0), None);
        k.set_ready(true, &mut d);
        assert_eq!(tap(&mut k, Key::Enter, 0), Some(KeyEvent::Enter));
    }

    #[test]
    fn finger_can_slide_to_the_right_key_or_out() {
        let mut k = Keyboard::new(232);
        let mut d = Bands::NONE;
        let (q, w) = (k.find(Key::Char('q')).unwrap(), k.find(Key::Char('w')).unwrap());
        k.touch(Gesture::Down { x: q.right() - 2, y: q.y + 30 }, 0, &mut d);
        k.touch(Gesture::Move { x: w.x + 5, y: w.y + 30 }, 0, &mut d);
        assert_eq!(k.touch(Gesture::Up, 0, &mut d), Some(KeyEvent::Char('q')), "un tremolio non cambia tasto");
        k.touch(Gesture::Down { x: q.right() - 2, y: q.y + 30 }, 0, &mut d);
        k.touch(Gesture::Move { x: w.x + 40, y: w.y + 30 }, 0, &mut d);
        assert_eq!(k.touch(Gesture::Up, 0, &mut d), Some(KeyEvent::Char('w')));
        k.touch(Gesture::Down { x: q.x + 2, y: q.y + 30 }, 0, &mut d);
        k.touch(Gesture::Move { x: 50, y: 100 }, 0, &mut d);
        assert_eq!(k.touch(Gesture::Up, 0, &mut d), None);
    }
}
