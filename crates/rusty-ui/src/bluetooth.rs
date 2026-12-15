//! La schermata Bluetooth: i dispositivi vicini, finché la pagina è aperta.
//!
//! Come quella del Wi-Fi non conosce la radio: riceve i dispositivi con [`BluetoothScreen::set_devices`]
//! e chiede di cercare con [`Action`]. Collegarsi non si può ancora, e la pagina lo dice.

use crate::{
    Align, Bands, Icon, Painter, R16, Rect,
    font::{BODY, SMALL, TITLE, lossy},
    input::{Gesture, Pointer},
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, List, Style, bars, paint_bars},
};
use rusty_hal::{SCREEN_H, SCREEN_W, TouchState};

/// Un dispositivo vicino. Il nome sono i byte trasmessi, e può mancare.
#[derive(Clone, Copy)]
pub struct Device<'a> {
    pub name: &'a [u8],
    /// Che cos'è, se lo dice.
    pub kind: Option<Text>,
    /// In dBm.
    pub signal: i8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Comincia o smette di cercare.
    Search(bool),
    /// Torna alla schermata da cui si è arrivati. Vale anche come `Search(false)`.
    Close,
}

pub const MAX_DEVICES: usize = 32;
const NAME: usize = 29;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Row {
    name: [u8; NAME],
    len: u8,
    kind: Option<Text>,
    bars: u8,
}

impl Row {
    const EMPTY: Self = Self { name: [0; NAME], len: 0, kind: None, bars: 0 };

    fn new(d: &Device) -> Self {
        let len = d.name.len().min(NAME);
        let mut row = Self { len: len as u8, kind: d.kind, bars: bars(d.signal) as u8, ..Self::EMPTY };
        row.name[..len].copy_from_slice(&d.name[..len]);
        row
    }
}

const W: i32 = SCREEN_W as i32;
const H: i32 = SCREEN_H as i32;
const CARD: Rect = Rect::new(24, 88, 352, 168);
const LIST: Rect = Rect::new(400, 88, 592, H - 88);
const ROW: i32 = 72;

pub struct BluetoothScreen {
    lang: Lang,
    dirty: Bands,
    pointer: Pointer,
    rows: [Row; MAX_DEVICES],
    count: usize,
    /// Quanti non dicono né come si chiamano né che cosa sono: si contano e basta.
    nameless: usize,
    failed: bool,
    list: List,
    back: Button,
    retry: Button,
}

impl BluetoothScreen {
    pub const fn new(lang: Lang) -> Self {
        Self {
            lang,
            dirty: Bands::ALL,
            pointer: Pointer::new(),
            rows: [Row::EMPTY; MAX_DEVICES],
            count: 0,
            nameless: 0,
            failed: false,
            list: List::new(LIST, ROW),
            back: Button::new(Rect::new(16, 16, 64, 64)),
            retry: Button::new(Rect::new(24, 512, 352, 64)),
        }
    }

    pub fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        self.dirty = Bands::ALL;
    }

    /// Si arriva da un'altra schermata: le dita già appoggiate non contano, e l'elenco riparte vuoto.
    pub fn enter(&mut self, touch: &TouchState) {
        self.pointer.ignore(touch);
        self.set_devices(&[], false);
        self.dirty = Bands::ALL;
    }

    pub fn take_dirty(&mut self) -> Bands {
        self.dirty.take()
    }

    pub fn animating(&self) -> bool {
        self.list.gliding()
    }

    /// I dispositivi sentiti, nell'ordine in cui sono comparsi: così le righe non saltano sotto il dito.
    /// `failed`: la radio non risponde. Ridisegna solo le righe cambiate.
    pub fn set_devices(&mut self, devices: &[Device], failed: bool) {
        let (mut count, mut nameless, mut changed) = (0, 0, Bands::NONE);
        for d in devices {
            if d.name.is_empty() && d.kind.is_none() {
                nameless += 1;
            } else if count < MAX_DEVICES {
                let row = Row::new(d);
                if self.rows[count] != row {
                    self.rows[count] = row;
                    changed.mark(self.list.row_rect(count));
                }
                count += 1;
            }
        }
        if count != self.count {
            self.count = count;
            self.list.set_count(count, &mut self.dirty);
            self.dirty.mark(CARD);
        }
        self.dirty.add(changed);
        if nameless != self.nameless {
            self.nameless = nameless;
            self.dirty.mark(CARD);
        }
        if failed != self.failed {
            self.failed = failed;
            self.retry.cancel(&mut self.dirty);
            self.dirty = Bands::ALL;
        }
    }

    pub fn handle(&mut self, touch: &TouchState, now: u64) -> Option<Action> {
        let mut action = None;
        for g in self.pointer.update(touch, false).into_iter().flatten() {
            action = action.or(self.touch(g, now));
        }
        self.list.tick(now, &mut self.dirty);
        action
    }

    fn touch(&mut self, g: Gesture, now: u64) -> Option<Action> {
        if self.back.touch(g, &mut self.dirty) {
            self.list.cancel(&mut self.dirty);
            return Some(Action::Close);
        }
        if self.failed && self.retry.touch(g, &mut self.dirty) {
            return Some(Action::Search(true));
        }
        // Le righe per ora si scorrono soltanto.
        let _ = self.list.touch(g, now, &mut self.dirty);
        None
    }

    fn say(&self, t: Text) -> &'static str {
        t.get(self.lang)
    }

    pub fn paint(&self, p: &mut Painter) {
        p.fill(Rect::new(0, 0, W, H), Color::Screen);
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        p.label(&TITLE, Rect::new(96, 16, 280, 64), Align::Left, self.say(Text::Bluetooth).chars(), Color::Text, Color::Screen);
        let heading = Rect::new(LIST.x + 16, 28, 400, 52);
        p.label(&SMALL, heading, Align::Left, self.say(Text::Nearby).chars(), Color::Dim, Color::Screen);
        self.paint_card(p);
        if self.failed {
            self.retry.paint(p, self.say(Text::Retry), Some(Icon::Refresh), Style::Normal, true, Color::Screen);
        }
        if self.count == 0 {
            let text = self.say(if self.failed { Text::RadioSilent } else { Text::Scanning });
            p.label(&BODY, LIST, Align::Center, text.chars(), Color::Dim, Color::Screen);
        }
        self.list.paint(p, |p, i, r, bg| self.paint_row(p, i, r, bg));
        self.list.paint_bar(p, LIST.right() + 12);
    }

    fn paint_card(&self, p: &mut Painter) {
        if !p.touches(CARD) {
            return;
        }
        p.round(CARD, R16, Color::Panel, Color::Screen);
        let (state, ink) = if self.failed { (Text::Failed, Color::Error) } else { (Text::Scanning, Color::Accent) };
        let line = |y: i32, h: i32| Rect::new(CARD.x + 20, CARD.y + y, CARD.w - 40, h);
        p.icon(Icon::Bluetooth, Rect::new(CARD.x + 16, CARD.y + 12, 32, 36), ink, Color::Panel);
        let beside = Rect::new(CARD.x + 60, CARD.y + 12, CARD.w - 80, 36);
        p.label(&SMALL, beside, Align::Left, self.say(state).chars(), ink, Color::Panel);
        p.label(&BODY, line(52, 40), Align::Left, counted(self.say(Text::Devices), self.count), Color::Text, Color::Panel);
        p.label(&SMALL, line(90, 32), Align::Left, counted(self.say(Text::Nameless), self.nameless), Color::Dim, Color::Panel);
        p.label(&SMALL, line(122, 32), Align::Left, self.say(Text::SearchOnly).chars(), Color::Dim, Color::Panel);
    }

    fn paint_row(&self, p: &mut Painter, i: usize, r: Rect, bg: Color) {
        let row = &self.rows[i];
        paint_bars(p, r, row.bars as i32);
        let x = r.x + 68;
        let mut right = r.right() - 16;
        let kind = row.kind.map(|k| self.say(k));
        let name = &row.name[..row.len as usize];
        if name.is_empty() {
            let word = kind.unwrap_or_default();
            p.label(&BODY, Rect::new(x, r.y, right - x, r.h), Align::Left, word.chars(), Color::Text, bg);
        } else {
            if let Some(word) = kind {
                let w = SMALL.width(word.chars());
                p.label(&SMALL, Rect::new(right - w, r.y, w, r.h), Align::Left, word.chars(), Color::Dim, bg);
                right -= w + 16;
            }
            p.label(&BODY, Rect::new(x, r.y, right - x, r.h), Align::Left, lossy(name), Color::Text, bg);
        }
        if bg == Color::Screen && i + 1 < self.count {
            p.fill(Rect::new(x, r.bottom() - 1, r.right() - x, 1), Color::Line);
        }
    }
}

/// "Parola: 12". Un conto a due cifre basta: l'elenco ne tiene 32.
fn counted(word: &'static str, n: usize) -> impl Iterator<Item = char> + Clone {
    let n = n.min(99) as u8;
    let tens = (n >= 10).then_some((b'0' + n / 10) as char);
    word.chars().chain([':', ' ']).chain(tens).chain([(b'0' + n % 10) as char])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    #[test]
    fn strings_fit_where_they_go() {
        for lang in Lang::ALL {
            let small = |t: Text| SMALL.width(t.get(lang).chars());
            assert!(TITLE.width(Text::Bluetooth.get(lang).chars()) <= 280);
            assert!(small(Text::Nearby) <= 400);
            assert!(small(Text::Scanning).max(small(Text::Failed)) <= CARD.w - 80);
            assert!(BODY.width(counted(Text::Devices.get(lang), 32)) <= CARD.w - 40);
            assert!(SMALL.width(counted(Text::Nameless.get(lang), 32)) <= CARD.w - 40);
            assert!(small(Text::SearchOnly) <= CARD.w - 40);
            assert!(BODY.width(Text::Retry.get(lang).chars()) + 44 <= 352 - 32);
            assert!(BODY.width(Text::RadioSilent.get(lang).chars()) <= LIST.w);
        }
        assert_eq!(counted("N", 7).collect::<String>() + &counted(" N", 32).collect::<String>(), "N: 7 N: 32");
    }
}
