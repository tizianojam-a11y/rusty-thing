//! Una lettera da scrivere. Toccando un campo arriva la tastiera, e il campo prende il posto che resta.

use crate::{Desk, words::Word};
use alloc::{string::String, vec::Vec};
use rusty_mail::{
    Error,
    letter::{Draft, Person, addresses},
};
use rusty_type::{Look, pad::Pad};
use rusty_ui::{
    Align, Icon, Painter, R12, R16, Rect,
    font::{BODY, SMALL, TITLE},
    input::Gesture,
    keyboard::Keyboard,
    strings::Text,
    theme::Color,
    widgets::{Button, Style},
};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Act {
    Back,
    Send,
}

const BACK: Rect = Rect::new(12, 12, 72, 72);
const HEAD: Rect = Rect::new(104, 12, 660, 72);
const GO: Rect = Rect::new(784, 12, 228, 72);
const KEYS: i32 = 600 - Keyboard::HEIGHT;
/// Dove sta il cestino della conferma, e dove continuare.
const KEEP: Rect = Rect::new(262, 320, 240, 76);
const DROP: Rect = Rect::new(522, 320, 240, 76);

/// I riquadri a tastiera chiusa: a chi, l'oggetto, il testo. Le scritte stanno dentro, staccate di [`IN`].
const BOXES: [Rect; 3] = [Rect::new(140, 100, 860, 56), Rect::new(140, 168, 860, 56), Rect::new(24, 240, 976, 348)];
/// E quello del campo in cui si scrive, sopra la tastiera.
const OPEN: [Rect; 3] = [Rect::new(140, 100, 860, 56), Rect::new(140, 100, 860, 56), Rect::new(24, 92, 976, 144)];
const IN: i32 = 14;

const fn chip(i: i32) -> Rect {
    Rect::new(24 + 328 * i, 172, 320, 60)
}

pub struct Writer {
    back: Button,
    go: Button,
    keep: Button,
    drop: Button,
    pads: [Pad; 3],
    /// Il campo in cui si scrive.
    open: Option<usize>,
    keyboard: Keyboard,
    /// Chi scrive spesso: i nomi che cominciano come ciò che si sta scrivendo.
    known: Vec<Person>,
    guess: Vec<Person>,
    chips: [Button; 3],
    wrong: String,
    sending: bool,
    /// Chiede se buttarla.
    sure: bool,
    /// Com'era all'inizio: se non è cambiata si può buttare senza chiedere.
    first: String,
    pub draft: Draft,
    /// A quale lettera risponde, nella cartella aperta.
    pub answers: Option<u32>,
}

impl Writer {
    /// `known`: le persone da proposte mentre si scrive un indirizzo.
    pub fn new(d: &mut Desk, draft: Draft, answers: Option<u32>, known: Vec<Person>) -> Self {
        let look = [Look::new(22), Look::new(22), Look::new(21)];
        let mut pads = [0, 1, 2].map(|i| Pad::new(&mut d.t, inner(BOXES[i]), look[i], i == 2));
        let to: Vec<&str> = draft.to.iter().chain(&draft.cc).map(|p| p.address.as_str()).collect();
        let to = to.join(", ");
        pads[0].set(&mut d.t, &to, to.chars().count(), &mut d.dirty);
        pads[1].set(&mut d.t, &draft.subject, draft.subject.chars().count(), &mut d.dirty);
        pads[2].set(&mut d.t, &draft.text, 0, &mut d.dirty);
        let mut w = Self {
            back: Button::new(BACK),
            go: Button::new(GO),
            keep: Button::new(KEEP),
            drop: Button::new(DROP),
            pads,
            open: None,
            keyboard: Keyboard::new(KEYS),
            known,
            guess: Vec::new(),
            chips: [0, 1, 2].map(|i| Button::new(chip(i))),
            wrong: String::new(),
            sending: false,
            sure: false,
            first: String::new(),
            draft,
            answers,
        };
        w.first = w.written();
        // Chi risponde scrive subito; chi comincia dice prima a chi.
        w.edit(d, Some(if to.is_empty() { 0 } else { 2 }));
        w
    }

    fn written(&self) -> String {
        self.pads.iter().flat_map(|p| [p.text(), "\n"]).collect()
    }

    fn edit(&mut self, d: &mut Desk, open: Option<usize>) {
        self.open = open;
        self.keyboard.reset(&mut d.dirty);
        self.keyboard.set_ready(true, &mut d.dirty);
        for (i, p) in self.pads.iter_mut().enumerate() {
            p.set_rect(&mut d.t, inner(if open == Some(i) { OPEN[i] } else { BOXES[i] }), &mut d.dirty);
        }
        self.look_up();
        d.redraw();
    }

    /// Chi potrebbe essere, da ciò che si è scritto finora.
    fn look_up(&mut self) {
        self.guess.clear();
        if self.open != Some(0) {
            return;
        }
        let text = self.pads[0].text().to_lowercase();
        let word = text.rsplit([',', ' ']).next().unwrap_or_default();
        if word.is_empty() {
            return;
        }
        let fits = |p: &&Person| {
            let a = p.address.to_lowercase();
            !text.contains(&a) && (a.starts_with(word) || p.name.to_lowercase().split(' ').any(|n| n.starts_with(word)))
        };
        self.guess = self.known.iter().filter(fits).take(3).cloned().collect();
    }

    fn take_guess(&mut self, d: &mut Desk, i: usize) {
        let Some(p) = self.guess.get(i) else { return };
        let text = self.pads[0].text();
        let kept = text.rfind([',', ' ']).map_or("", |at| &text[..=at]);
        let text = alloc::format!("{kept}{}, ", p.address);
        self.pads[0].set(&mut d.t, &text, text.chars().count(), &mut d.dirty);
        self.look_up();
        d.redraw();
    }

    pub fn typing(&self) -> bool {
        self.open.is_some()
    }

    pub fn set_wrong(&mut self, d: &mut Desk, why: String) {
        (self.wrong, self.sending) = (why, false);
        d.redraw();
    }

    /// Legge i campi. `Err`: che cosa manca.
    fn collect(&mut self, d: &Desk) -> Result<(), String> {
        match addresses(self.pads[0].text()) {
            Ok(to) if to.is_empty() => return Err(Word::ToWhom.get(d.lang).into()),
            Ok(to) => (self.draft.to, self.draft.cc) = (to, Vec::new()),
            Err(Error::Address(a)) => return Err(alloc::format!("{} ({a})", Word::BadAddress.get(d.lang))),
            Err(_) => return Err(Word::BadAddress.get(d.lang).into()),
        }
        self.draft.subject = self.pads[1].text().into();
        self.draft.text = self.pads[2].text().into();
        Ok(())
    }

    pub fn touch(&mut self, d: &mut Desk, g: Gesture, now: u64) -> Option<Act> {
        if self.sending {
            return None;
        }
        if self.sure {
            let (keep, drop) = (self.keep.touch(g, &mut d.dirty), self.drop.touch(g, &mut d.dirty));
            if keep {
                self.sure = false;
                d.redraw();
            }
            return drop.then_some(Act::Back);
        }
        if self.back.touch(g, &mut d.dirty) {
            if self.typing() {
                self.edit(d, None);
                return None;
            }
            if self.written() == self.first {
                return Some(Act::Back);
            }
            self.sure = true;
            d.redraw();
            return None;
        }
        if self.go.touch(g, &mut d.dirty) {
            return self.go(d);
        }
        for i in 0..self.guess.len() {
            if self.chips[i].touch(g, &mut d.dirty) {
                self.take_guess(d, i);
                return None;
            }
        }
        match self.open {
            Some(i) => {
                self.pads[i].touch(g, &mut d.dirty);
                if let Some(event) = self.keyboard.touch(g, now, &mut d.dirty) {
                    return self.write(d, i, event);
                }
            }
            None => {
                for i in 0..3 {
                    if self.pads[i].touch(g, &mut d.dirty) {
                        self.edit(d, Some(i));
                        break;
                    }
                }
            }
        }
        None
    }

    fn write(&mut self, d: &mut Desk, i: usize, event: rusty_ui::keyboard::KeyEvent) -> Option<Act> {
        if self.pads[i].write(&mut d.t, event, &mut d.dirty) {
            return self.go(d);
        }
        if !self.wrong.is_empty() {
            self.wrong.clear();
            d.dirty.mark(HEAD);
        }
        if i == 0 {
            self.look_up();
            d.dirty.mark(chip(0));
        }
        None
    }

    /// Il pulsante in alto: avanti nei campi, poi chiude la tastiera, poi spedisce.
    fn go(&mut self, d: &mut Desk) -> Option<Act> {
        match self.open {
            Some(0 | 1) => {
                self.edit(d, self.open.map(|i| i + 1));
                None
            }
            Some(_) => {
                self.edit(d, None);
                None
            }
            None => match self.collect(d) {
                Ok(()) => {
                    (self.sending, self.wrong) = (true, String::new());
                    d.redraw();
                    Some(Act::Send)
                }
                Err(why) => {
                    self.set_wrong(d, why);
                    None
                }
            },
        }
    }

    pub fn tick(&mut self, d: &mut Desk, now: u64) {
        if let (Some(i), Some(event)) = (self.open, self.keyboard.tick(now)) {
            self.write(d, i, event);
        }
    }

    pub fn next(&self) -> u64 {
        self.keyboard.repeats_at().unwrap_or(u64::MAX)
    }

    pub fn paint(&self, d: &Desk, p: &mut Painter) {
        let word = |w: Word| w.get(d.lang);
        self.back.paint_icon(p, Icon::Back, if self.sending { Color::Pressed } else { Color::Text }, Color::Screen);
        if self.sure {
            p.label(&TITLE, Rect::new(0, 230, 1024, 60), Align::Center, word(Word::Discard).chars(), Color::Text, Color::Screen);
            self.keep.paint(p, word(Word::DiscardNo), None, Style::Normal, true, Color::Screen);
            return self.drop.paint(p, word(Word::DiscardYes), None, Style::Danger, true, Color::Screen);
        }
        if self.wrong.is_empty() {
            let title = match self.open {
                _ if self.sending => Word::Sending,
                Some(0) => Word::ToWhom,
                Some(1) => Word::Subject,
                _ => Word::NewLetter,
            };
            p.label(&TITLE, HEAD, Align::Left, word(title).chars(), Color::Text, Color::Screen);
        } else {
            p.label(&SMALL, HEAD, Align::Left, self.wrong.chars(), Color::Error, Color::Screen);
        }
        let (label, icon) = match self.open {
            Some(0 | 1) => (Word::Forward2, None),
            Some(_) => (Word::Finish, None),
            None => (Word::Send, Some(Icon::Send)),
        };
        self.go.paint(p, word(label), icon, Style::Primary, !self.sending, Color::Screen);
        for (i, pad) in self.pads.iter().enumerate() {
            if self.open.is_some_and(|o| o != i) {
                continue;
            }
            let lit = self.open == Some(i);
            let at = if lit { OPEN[i] } else { BOXES[i] };
            if !p.touches(at) {
                continue;
            }
            if i < 2 {
                let label = if i == 0 { Word::To } else { Word::Subject };
                p.label(&BODY, Rect::new(24, at.y, 108, at.h), Align::Left, word(label).chars(), Color::Dim, Color::Screen);
            }
            let corner = if i == 2 { R16 } else { R12 };
            if lit {
                p.round(at, corner, Color::Accent, Color::Screen);
                p.round(at.inset(2), corner, Color::Panel, Color::Accent);
            } else {
                p.round(at, corner, Color::Panel, Color::Screen);
            }
            pad.paint(&d.t, p, lit, Color::Panel);
        }
        if self.typing() {
            for (b, who) in self.chips.iter().zip(&self.guess) {
                b.paint(p, who.shown(), None, Style::Normal, true, Color::Screen);
            }
            self.keyboard.paint(p, d.lang, if self.open == Some(2) { Text::NewLine } else { Text::Next });
        }
    }
}

fn inner(r: Rect) -> Rect {
    r.inset(IN)
}
