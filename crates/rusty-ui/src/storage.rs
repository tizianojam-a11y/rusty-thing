//! La pagina della memoria: la microSD, i suoi volumi e quanto sono pieni.
//!
//! I nomi dei volumi sono dell'utente: si vedono qui, e non finiscono nei messaggi di servizio.

use crate::{
    Align, Bands, Icon, Painter, R12, R16, Rect,
    font::{BODY, SMALL},
    input::Gesture,
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, Line, Style},
};
use core::fmt::Write;
use rusty_fs::Format;

/// Volumi che si vedono. Su una scheda ce n'è quasi sempre uno; degli altri si dice quanti sono.
pub const SHOWN: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Health {
    /// Si legge. I byte liberi, se si sono potuti contare.
    Good { free: Option<u64> },
    /// Un formato che non si legge: docs/adr/0013.
    Unreadable,
    /// Ciò che c'è scritto non torna.
    Broken,
}

/// Il nome di un volume, pronto da disegnare. exFAT e FAT ne tengono 11 lettere: così una notizia pesa
/// poco, e le pile dei task restano piccole.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Label([Option<char>; 11]);

impl Label {
    /// Ciò che non ci sta si perde, e ciò che non si può disegnare diventa un segnaposto.
    pub fn new(name: impl Iterator<Item = char>) -> Self {
        let mut label = Self::default();
        for (to, c) in label.0.iter_mut().zip(name) {
            *to = Some(if c.is_control() { char::REPLACEMENT_CHARACTER } else { c });
        }
        label
    }

    fn chars(&self) -> impl Iterator<Item = char> + Clone + '_ {
        self.0.iter().flatten().copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    pub name: Label,
    pub format: Format,
    /// In byte.
    pub size: u64,
    pub health: Health,
}

/// Una scheda riconosciuta.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Card {
    /// In byte.
    pub size: u64,
    pub volumes: [Option<Volume>; SHOWN],
    /// Quanti altri non si vedono.
    pub more: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Looking,
    Missing,
    /// C'è qualcosa, ma non si riesce a leggere.
    Faulty,
    In(Card),
    /// Chiusa: si può sfilare.
    Out,
}

/// Che cosa ha toccato l'utente.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Chiudere tutto, per sfilare la scheda.
    Remove,
    /// Ripensarci: la scheda è ancora lì.
    Use,
}

const TOP: Rect = Rect::new(24, 96, 976, 96);
const BUTTON: Rect = Rect::new(TOP.right() - 16 - 216, TOP.y + 16, 216, 64);
const VALUE: Rect = Rect::new(360, TOP.y, BUTTON.x - 24 - 360, TOP.h);
const NOTE: Rect = Rect::new(32, 552, 800, 36);
const MORE: Rect = Rect::new(840, NOTE.y, 160, NOTE.h);
/// Dove comincia la metà destra di un volume: quanto è pieno.
const USE: i32 = 520;

const fn row(i: usize) -> Rect {
    Rect::new(TOP.x, 204 + 86 * i as i32, TOP.w, 78)
}

pub struct StoragePage {
    state: State,
    button: Button,
}

impl StoragePage {
    pub const fn new() -> Self {
        Self { state: State::Looking, button: Button::new(BUTTON) }
    }

    pub fn set_state(&mut self, state: State, dirty: &mut Bands) {
        if self.state != state {
            self.state = state;
            // Un dito già sul pulsante premerebbe quello nuovo, che fa un'altra cosa.
            self.button.cancel(dirty);
            *dirty = Bands::ALL;
        }
    }

    /// In breve, per il menu: quanto è grande la scheda, o che cosa succede.
    pub fn summary(&self, line: &mut Line<24>, lang: Lang) {
        let _ = match &self.state {
            State::In(card) => size(line, card.size, lang),
            State::Looking => line.write_str(Text::CardLooking.get(lang)),
            State::Missing => line.write_str(Text::CardMissing.get(lang)),
            State::Faulty => line.write_str(Text::CardFaulty.get(lang)),
            State::Out => line.write_str(Text::CardOut.get(lang)),
        };
    }

    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> Option<Action> {
        let action = match self.state {
            State::In(_) => Action::Remove,
            State::Out => Action::Use,
            _ => return None,
        };
        self.button.touch(g, dirty).then_some(action)
    }

    pub fn paint(&self, p: &mut Painter, lang: Lang) {
        if p.touches(TOP) {
            p.round(TOP, R16, Color::Panel, Color::Screen);
            p.icon(Icon::Card, Rect::new(TOP.x + 24, TOP.y, 32, TOP.h), Color::Accent, Color::Panel);
            p.label(&BODY, Rect::new(TOP.x + 76, TOP.y, 240, TOP.h), Align::Left, "microSD".chars(), Color::Text, Color::Panel);
            let mut line = Line::new();
            self.summary(&mut line, lang);
            let ink = match self.state {
                State::Faulty => Color::Error,
                State::In(_) | State::Out => Color::Text,
                _ => Color::Dim,
            };
            let button = matches!(self.state, State::In(_) | State::Out);
            let value = if button { VALUE } else { Rect { w: TOP.right() - 24 - VALUE.x, ..VALUE } };
            p.label(&BODY, value, Align::Right, line.chars(), ink, Color::Panel);
            match self.state {
                State::In(_) => self.button.paint(p, Text::CardRemove.get(lang), None, Style::Normal, true, Color::Panel),
                State::Out => self.button.paint(p, Text::CardUse.get(lang), None, Style::Normal, true, Color::Panel),
                _ => {}
            }
        }
        let note = match &self.state {
            State::In(card) => {
                for (i, v) in card.volumes.iter().enumerate() {
                    if let Some(v) = v
                        && p.touches(row(i))
                    {
                        volume(p, row(i), v, lang);
                    }
                }
                if card.volumes[0].is_none() {
                    p.label(&BODY, row(0), Align::Center, Text::CardEmpty.get(lang).chars(), Color::Dim, Color::Screen);
                }
                if card.more > 0 {
                    let mut line = Line::<8>::new();
                    let _ = write!(line, "+{}", card.more);
                    p.label(&SMALL, MORE, Align::Right, line.chars(), Color::Dim, Color::Screen);
                }
                Text::CardReadOnly
            }
            State::Missing => Text::CardInsert,
            State::Faulty => Text::CardTryAgain,
            State::Looking | State::Out => return,
        };
        p.label(&SMALL, NOTE, Align::Left, note.get(lang).chars(), Color::Dim, Color::Screen);
    }
}

impl Default for StoragePage {
    fn default() -> Self {
        Self::new()
    }
}

fn volume(p: &mut Painter, r: Rect, v: &Volume, lang: Lang) {
    p.round(r, R12, Color::Panel, Color::Screen);
    let left = Rect::new(r.x + 24, r.y + 8, USE - r.x - 48, 34);
    if v.name == Label::default() {
        p.label(&BODY, left, Align::Left, Text::Nameless.get(lang).chars(), Color::Dim, Color::Panel);
    } else {
        p.label(&BODY, left, Align::Left, v.name.chars(), Color::Text, Color::Panel);
    }
    let format = match v.format {
        Format::ExFat => "exFAT",
        Format::Fat32 => "FAT32",
        Format::Fat16 => "FAT16",
        Format::Fat12 => "FAT12",
        Format::Ntfs => "NTFS",
        Format::Ext => "ext",
        Format::Apple => "Apple",
        Format::Other => Text::FormatUnknown.get(lang),
    };
    let low = Rect { y: r.y + 42, h: 28, ..left };
    let mut line = Line::<48>::new();
    let _ = line.write_str(format);
    if !matches!(v.health, Health::Good { .. }) {
        let _ = line.write_str("   ").and_then(|()| size(&mut line, v.size, lang));
    }
    p.label(&SMALL, low, Align::Left, line.chars(), Color::Dim, Color::Panel);

    let right = Rect { x: USE, w: r.right() - 24 - USE, ..left };
    let mut line = Line::<48>::new();
    let (ink, used) = match v.health {
        Health::Good { free: Some(free) } => {
            let _ = size(&mut line, free, lang).and_then(|()| write!(line, " {} ", Text::FreeOf.get(lang))).and_then(|()| size(&mut line, v.size, lang));
            (Color::Text, Some(v.size.saturating_sub(free)))
        }
        Health::Good { free: None } => {
            let _ = size(&mut line, v.size, lang);
            (Color::Text, None)
        }
        Health::Unreadable => {
            let _ = line.write_str(Text::FormatUnreadable.get(lang));
            (Color::Dim, None)
        }
        Health::Broken => {
            let _ = line.write_str(Text::VolumeBroken.get(lang));
            (Color::Error, None)
        }
    };
    p.label(&SMALL, right, Align::Right, line.chars(), ink, Color::Panel);
    if let Some(used) = used {
        let bar = Rect::new(right.x, r.y + 52, right.w, 8);
        p.fill(bar, Color::Pressed);
        p.fill(Rect { w: filled(used, v.size, bar.w), ..bar }, Color::Accent);
    }
}

/// Quanto è lunga la parte piena. Qualcosa si vede anche con un file solo, e il pieno solo se è pieno.
fn filled(used: u64, size: u64, w: i32) -> i32 {
    if used == 0 {
        return 0;
    }
    let len = (used as u128 * w as u128 / size.max(1) as u128) as i32;
    len.clamp(1, if used >= size { w } else { w - 1 })
}

/// Come Windows: 1 GB sono 1024 MB. Così i numeri si confrontano col PC.
fn size<const N: usize>(line: &mut Line<N>, bytes: u64, lang: Lang) -> core::fmt::Result {
    let (unit, shift) = match bytes {
        0..0x10_0000 => ("KB", 10),
        0x10_0000..0x4000_0000 => ("MB", 20),
        0x4000_0000..0x100_0000_0000 => ("GB", 30),
        _ => ("TB", 40),
    };
    let tenths = (bytes >> (shift - 10)) * 10 >> 10;
    let (whole, part) = (tenths / 10, tenths % 10);
    if whole >= 100 || shift == 10 {
        return write!(line, "{whole} {unit}");
    }
    write!(line, "{whole}{}{part} {unit}", if lang == Lang::It { ',' } else { '.' })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_on_the_pc() {
        let show = |bytes, lang| {
            let mut l = Line::<24>::new();
            size(&mut l, bytes, lang).unwrap();
            std::string::String::from(l.as_str())
        };
        for (bytes, text) in [(0, "0 KB"), (1023 << 10, "1023 KB"), (1 << 20, "1,0 MB"), (7600 << 20, "7,4 GB"), (120 << 30, "120 GB"), (1 << 40, "1,0 TB"), (u64::MAX, "16777215 TB")] {
            assert_eq!(show(bytes, Lang::It), text);
        }
        assert_eq!(show(7600 << 20, Lang::En), "7.4 GB");
    }

    #[test]
    fn the_bar_is_honest_at_both_ends() {
        assert_eq!([filled(0, 100, 400), filled(1, 1 << 40, 400), filled(50, 100, 400), filled(99_999, 100_000, 400), filled(100, 100, 400)], [0, 1, 200, 399, 400]);
        assert_eq!((filled(5, 0, 400), filled(u64::MAX, u64::MAX, 400)), (400, 400));
    }

    #[test]
    fn words_fit_where_they_go() {
        for lang in Lang::ALL {
            let body = |t: Text| BODY.width(t.get(lang).chars());
            let small = |t: Text| SMALL.width(t.get(lang).chars());
            for t in [Text::CardLooking, Text::CardMissing, Text::CardFaulty, Text::CardOut] {
                assert!(body(t) <= VALUE.w, "{t:?} {lang:?}");
                assert!(t.get(lang).len() <= 24, "{t:?} {lang:?}: non entra nella riga del menu");
            }
            assert!(body(Text::CardRemove) <= BUTTON.w - 24 && body(Text::CardUse) <= BUTTON.w - 24, "{lang:?}");
            for t in [Text::CardReadOnly, Text::CardInsert, Text::CardTryAgain] {
                assert!(small(t) <= NOTE.w, "{t:?} {lang:?}");
            }
            let room = TOP.right() - 24 - USE;
            assert!(small(Text::FormatUnreadable) <= room && small(Text::VolumeBroken) <= room);
            assert!(small(Text::FreeOf) + SMALL.width("1023 MB  1023 MB".chars()) <= room);
        }
        assert!(row(SHOWN - 1).bottom() <= NOTE.y && NOTE.bottom() <= 600);
    }
}
