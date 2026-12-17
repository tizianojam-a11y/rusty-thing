//! La schermata Bluetooth: i dispositivi vicini finché la pagina è aperta, e il gamepad collegato.
//!
//! Come quella del Wi-Fi non conosce la radio: riceve dati semplici con i metodi `set_*` e chiede
//! azioni con [`Action`]. Per ora si collegano solo i gamepad.

use crate::{
    Align, Bands, Icon, Painter, R8, R12, R16, R20, Rect,
    font::{BODY, SMALL, TITLE, lossy},
    input::{Gesture, Pointer},
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, List, Style, bars, paint_bars},
};
use rusty_hal::{Pad, SCREEN_H, SCREEN_W, TouchState, button};

/// Un dispositivo vicino. Il nome sono i byte trasmessi, e può mancare.
#[derive(Clone, Copy)]
pub struct Device<'a> {
    /// Torna indietro in [`Action::Connect`]: che cosa contiene lo sa chi l'ha messo.
    pub id: u64,
    pub name: &'a [u8],
    /// Che cos'è, se lo dice.
    pub kind: Option<Text>,
    /// In dBm.
    pub signal: i8,
}

/// Il gamepad: quello collegato, o quello che si sta aspettando.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    Off,
    /// Abbinato ma spento: si ricollega da solo.
    Waiting,
    Connecting,
    Connected,
    Failed(Text),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Comincia o smette di cercare.
    Search(bool),
    Connect(u64),
    /// Scollega il gamepad e cancella l'abbinamento.
    Forget,
    /// Torna alla schermata da cui si è arrivati. Vale anche come `Search(false)`.
    Close,
}

pub const MAX_DEVICES: usize = 32;
const NAME: usize = 29;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Row {
    id: u64,
    name: [u8; NAME],
    len: u8,
    kind: Option<Text>,
    bars: u8,
}

impl Row {
    const EMPTY: Self = Self { id: 0, name: [0; NAME], len: 0, kind: None, bars: 0 };

    fn new(d: &Device) -> Self {
        let len = d.name.len().min(NAME);
        let mut row = Self { id: d.id, len: len as u8, kind: d.kind, bars: bars(d.signal) as u8, ..Self::EMPTY };
        row.name[..len].copy_from_slice(&d.name[..len]);
        row
    }

    fn name(&self) -> &[u8] {
        &self.name[..self.len as usize]
    }
}

const W: i32 = SCREEN_W as i32;
const H: i32 = SCREEN_H as i32;
const CARD: Rect = Rect::new(24, 88, 352, 168);
const LIST: Rect = Rect::new(400, 88, 592, H - 88);
const ROW: i32 = 72;
/// Il gamepad dal vivo: sopra grilletti e levette, sotto i tasti.
const LIVE: Rect = Rect::new(24, 272, 352, 224);
const STICKS: Rect = Rect::new(LIVE.x, LIVE.y, LIVE.w, 128);
const KEYS: Rect = Rect::new(LIVE.x, LIVE.y + 128, LIVE.w, 96);
const WELL: i32 = 88;
const LABELS: [(&str, u32); 16] = [
    ("A", button::A),
    ("B", button::B),
    ("X", button::X),
    ("Y", button::Y),
    ("LB", button::LB),
    ("RB", button::RB),
    ("L3", button::LEFT_STICK),
    ("R3", button::RIGHT_STICK),
    ("^", button::UP),
    ("v", button::DOWN),
    ("<", button::LEFT),
    (">", button::RIGHT),
    ("Vi", button::VIEW),
    ("Me", button::MENU),
    ("Xb", button::HOME),
    ("Sh", button::SHARE),
];

pub struct BluetoothScreen {
    lang: Lang,
    dirty: Bands,
    pointer: Pointer,
    rows: [Row; MAX_DEVICES],
    count: usize,
    /// Quanti non dicono né come si chiamano né che cosa sono: si contano e basta.
    nameless: usize,
    /// La radio non risponde.
    failed: bool,
    link: Link,
    peer: u64,
    pad: Pad,
    list: List,
    back: Button,
    /// "Riprova" se la radio non risponde, "Dimentica" se c'è un gamepad abbinato.
    bottom: Button,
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
            link: Link::Off,
            peer: 0,
            pad: Pad::IDLE,
            list: List::new(LIST, ROW),
            back: Button::new(Rect::new(16, 16, 64, 64)),
            bottom: Button::new(Rect::new(24, 512, 352, 64)),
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

    pub fn connected(&self) -> bool {
        self.link == Link::Connected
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
        if !changed.is_empty() {
            self.dirty.add(changed);
            // Il riquadro mostra il nome del gamepad, che può essere fra le righe cambiate.
            if matches!(self.link, Link::Connected | Link::Connecting) {
                self.dirty.mark(CARD);
            }
        }
        if nameless != self.nameless {
            self.nameless = nameless;
            self.dirty.mark(CARD);
        }
        if failed != self.failed {
            self.failed = failed;
            self.bottom.cancel(&mut self.dirty);
            self.dirty = Bands::ALL;
        }
    }

    /// A che punto è il gamepad, e qual è.
    pub fn set_link(&mut self, link: Link, peer: u64) {
        if (link, peer) != (self.link, self.peer) {
            (self.link, self.peer) = (link, peer);
            self.bottom.cancel(&mut self.dirty);
            self.dirty = Bands::ALL;
        }
    }

    /// Tasti e levette dell'ultima [`BluetoothScreen::set_pad`].
    pub fn pad(&self) -> Pad {
        self.pad
    }

    /// Tasti e levette in questo istante.
    pub fn set_pad(&mut self, pad: Pad) {
        if pad.buttons != self.pad.buttons {
            self.dirty.mark(KEYS);
        }
        if (pad.left, pad.right, pad.triggers) != (self.pad.left, self.pad.right, self.pad.triggers) {
            self.dirty.mark(STICKS);
        }
        self.pad = pad;
    }

    pub fn handle(&mut self, touch: &TouchState, now: u64) -> Option<Action> {
        let mut action = None;
        for g in self.pointer.update(touch, false).into_iter().flatten() {
            action = action.or(self.touch(g, now));
        }
        self.list.tick(now, &mut self.dirty);
        action
    }

    /// Il pulsante in basso: che cosa dice e che cosa fa.
    fn bottom(&self) -> Option<(Text, Action)> {
        match self.link {
            _ if self.failed => Some((Text::Retry, Action::Search(true))),
            Link::Waiting | Link::Connected => Some((Text::Forget, Action::Forget)),
            Link::Connecting => Some((Text::Cancel, Action::Forget)),
            _ => None,
        }
    }

    fn touch(&mut self, g: Gesture, now: u64) -> Option<Action> {
        if self.back.touch(g, &mut self.dirty) {
            self.list.cancel(&mut self.dirty);
            return Some(Action::Close);
        }
        if let Some((_, action)) = self.bottom()
            && self.bottom.touch(g, &mut self.dirty)
        {
            return Some(action);
        }
        let row = self.rows[self.list.touch(g, now, &mut self.dirty)?];
        let free = !matches!(self.link, Link::Connecting | Link::Connected);
        (free && row.kind == Some(Text::Gamepad)).then_some(Action::Connect(row.id))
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
        if self.connected() {
            self.paint_live(p);
        }
        if let Some((text, _)) = self.bottom() {
            self.bottom.paint(p, self.say(text), None, Style::Normal, true, Color::Screen);
        }
        if self.count == 0 && !(self.connected() || self.link == Link::Connecting) {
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
        let line = |y: i32, h: i32| Rect::new(CARD.x + 20, CARD.y + y, CARD.w - 40, h);
        let (state, ink) = match self.link {
            _ if self.failed => (Text::Failed, Color::Error),
            Link::Connected => (Text::Connected, Color::Accent),
            Link::Connecting => (Text::Connecting, Color::Text),
            _ => (Text::Scanning, Color::Accent),
        };
        p.icon(Icon::Bluetooth, Rect::new(CARD.x + 16, CARD.y + 12, 32, 36), ink, Color::Panel);
        let beside = Rect::new(CARD.x + 60, CARD.y + 12, CARD.w - 80, 36);
        p.label(&SMALL, beside, Align::Left, self.say(state).chars(), ink, Color::Panel);
        if matches!(self.link, Link::Connected | Link::Connecting) {
            let name = self.rows[..self.count].iter().find(|r| r.id == self.peer).map(Row::name).filter(|n| !n.is_empty());
            let name = name.unwrap_or(self.say(Text::Gamepad).as_bytes());
            p.label(&BODY, line(52, 40), Align::Left, lossy(name), Color::Text, Color::Panel);
            return;
        }
        p.label(&BODY, line(52, 40), Align::Left, counted(self.say(Text::Devices), self.count), Color::Text, Color::Panel);
        p.label(&SMALL, line(90, 32), Align::Left, counted(self.say(Text::Nameless), self.nameless), Color::Dim, Color::Panel);
        let (hint, ink) = match self.link {
            Link::Failed(why) => (why, Color::Error),
            Link::Waiting => (Text::TurnOn, Color::Dim),
            _ => (Text::PickGamepad, Color::Dim),
        };
        p.label(&SMALL, line(122, 32), Align::Left, self.say(hint).chars(), ink, Color::Panel);
    }

    /// Ciò che fa il gamepad in questo istante.
    fn paint_live(&self, p: &mut Painter) {
        if !p.touches(LIVE) {
            return;
        }
        p.round(LIVE, R16, Color::Panel, Color::Screen);
        let lit = |on: bool| if on { Color::Accent } else { Color::Key };
        if p.touches(STICKS) {
            for (i, (stick, trigger)) in [(self.pad.left, self.pad.triggers.0), (self.pad.right, self.pad.triggers.1)].into_iter().enumerate() {
                let x = LIVE.x + 24 + 160 * i as i32;
                let well = Rect::new(x, LIVE.y + 24, WELL, WELL);
                p.round(well, R20, Color::Key, Color::Panel);
                // Il pallino si sposta al massimo di 30 px dal centro.
                let at = |v: i16| WELL / 2 - 12 + ((v as i32 * 30) >> 15);
                p.round(Rect::new(well.x + at(stick.0), well.y + at(stick.1), 24, 24), R12, Color::Accent, Color::Key);
                // Il grilletto è una colonna che si riempie dal basso.
                let column = Rect::new(well.right() + 16, well.y, 24, WELL);
                p.fill(column, Color::Key);
                let full = trigger as i32 * WELL / 1023;
                p.fill(Rect::new(column.x, column.bottom() - full, 24, full), Color::Accent);
            }
        }
        if p.touches(KEYS) {
            for (i, (label, bit)) in LABELS.into_iter().enumerate() {
                let (column, row) = (i as i32 % 8, i as i32 / 8);
                let key = Rect::new(LIVE.x + 12 + 41 * column, KEYS.y + 4 + 44 * row, 37, 40);
                let on = self.pad.buttons & bit != 0;
                p.round(key, R8, lit(on), Color::Panel);
                p.label(&SMALL, key, Align::Center, label.chars(), if on { Color::OnAccent } else { Color::Text }, lit(on));
            }
        }
    }

    fn paint_row(&self, p: &mut Painter, i: usize, r: Rect, bg: Color) {
        let row = &self.rows[i];
        paint_bars(p, r, row.bars as i32);
        let x = r.x + 68;
        let mut right = r.right() - 16;
        let kind = row.kind.map(|k| self.say(k));
        if row.len == 0 {
            let word = kind.unwrap_or_default();
            p.label(&BODY, Rect::new(x, r.y, right - x, r.h), Align::Left, word.chars(), Color::Text, bg);
        } else {
            if let Some(word) = kind {
                // I gamepad si possono toccare: si vede dal colore.
                let ink = if row.kind == Some(Text::Gamepad) { Color::Accent } else { Color::Dim };
                let w = SMALL.width(word.chars());
                p.label(&SMALL, Rect::new(right - w, r.y, w, r.h), Align::Left, word.chars(), ink, bg);
                right -= w + 16;
            }
            p.label(&BODY, Rect::new(x, r.y, right - x, r.h), Align::Left, lossy(row.name()), Color::Text, bg);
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
            for t in [Text::Scanning, Text::Failed, Text::Connected, Text::Connecting] {
                assert!(small(t) <= CARD.w - 80, "{t:?} {lang:?}");
            }
            assert!(BODY.width(counted(Text::Devices.get(lang), 32)) <= CARD.w - 40);
            assert!(SMALL.width(counted(Text::Nameless.get(lang), 32)) <= CARD.w - 40);
            for t in [Text::PickGamepad, Text::TurnOn, Text::PadSilent, Text::PairingFailed, Text::OtherFailure] {
                assert!(small(t) <= CARD.w - 40, "{t:?} {lang:?}");
            }
            for t in [Text::Retry, Text::Forget, Text::Cancel] {
                assert!(BODY.width(t.get(lang).chars()) <= 352 - 32);
            }
            assert!(BODY.width(Text::RadioSilent.get(lang).chars()) <= LIST.w);
        }
        assert!(LABELS.iter().all(|l| SMALL.width(l.0.chars()) <= 37));
        assert_eq!(counted("N", 7).collect::<String>() + &counted(" N", 32).collect::<String>(), "N: 7 N: 32");
    }
}
