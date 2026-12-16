//! Un riquadro in cui si scrive: il cursore va dove si tocca, e il testo scorre.

use crate::{
    Look, Type,
    flow::{Flow, Shape, Span, flow},
};
use alloc::string::String;
use rusty_ui::{Bands, Painter, Rect, input::Gesture, keyboard::KeyEvent, theme::Color, widgets::SLOP};

pub struct Pad {
    rect: Rect,
    look: Look,
    /// Si può andare a capo.
    long: bool,
    text: String,
    /// Il cursore sta prima di questo carattere.
    at: usize,
    flow: Flow,
    scroll: i32,
    /// Dov'era il dito, e se sta trascinando.
    finger: Option<(i32, i32, bool)>,
}

impl Pad {
    pub fn new(t: &mut Type, rect: Rect, look: Look, long: bool) -> Self {
        let mut p = Self { rect, look, long, text: String::new(), at: 0, flow: Flow::default(), scroll: 0, finger: None };
        p.lay(t);
        p
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// Cambia posto: quando arriva la tastiera ce n'è meno.
    pub fn set_rect(&mut self, t: &mut Type, rect: Rect, dirty: &mut Bands) {
        if rect != self.rect {
            dirty.mark(self.rect);
            let narrower = rect.w != self.rect.w;
            self.rect = rect;
            if narrower {
                self.lay(t);
            }
            self.follow();
            dirty.mark(self.rect);
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Un testo nuovo, col cursore prima del carattere `at`.
    pub fn set(&mut self, t: &mut Type, text: &str, at: usize, dirty: &mut Bands) {
        self.text = text.into();
        (self.at, self.scroll) = (at.min(self.text.chars().count()), 0);
        self.lay(t);
        self.follow();
        dirty.mark(self.rect);
    }

    fn lay(&mut self, t: &mut Type) {
        let spans = [Span { text: &self.text, look: self.look, ink: 0 }];
        self.flow = flow(t, spans, Shape::new(if self.long { self.rect.w } else { 1 << 14 }));
    }

    fn byte(&self, at: usize) -> usize {
        self.text.char_indices().nth(at).map_or(self.text.len(), |c| c.0)
    }

    /// Scrive o cancella. `true`: si è premuto invio, e qui non va a capo.
    pub fn write(&mut self, t: &mut Type, event: KeyEvent, dirty: &mut Bands) -> bool {
        let c = match event {
            KeyEvent::Enter if !self.long => return true,
            KeyEvent::Enter => '\n',
            KeyEvent::Char(c) => c,
            KeyEvent::Backspace => {
                if self.at > 0 {
                    self.at -= 1;
                    self.text.remove(self.byte(self.at));
                    self.changed(t, dirty);
                }
                return false;
            }
        };
        self.text.insert(self.byte(self.at), c);
        self.at += 1;
        self.changed(t, dirty);
        false
    }

    fn changed(&mut self, t: &mut Type, dirty: &mut Bands) {
        self.lay(t);
        self.follow();
        dirty.mark(self.rect);
    }

    /// Scorre quel che basta per vedere il cursore.
    fn follow(&mut self) {
        let c = self.flow.caret(self.at);
        if self.long {
            self.scroll = self.scroll.min(c.y).max(c.bottom() - self.rect.h).clamp(0, self.most());
        } else {
            self.scroll = self.scroll.min(c.x).max(c.right() - self.rect.w).max(0);
        }
    }

    fn most(&self) -> i32 {
        (self.flow.height - self.rect.h).max(0)
    }

    /// `true` se il dito ha scelto un punto del testo.
    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> bool {
        match g {
            Gesture::Down { x, y } if self.rect.inset(-8).contains(x, y) => self.finger = Some((x, y, false)),
            Gesture::Down { .. } => self.finger = None,
            Gesture::Move { x, y } => {
                let Some((x0, y0, moving)) = self.finger else { return false };
                if moving || (x - x0).abs().max((y - y0).abs()) > SLOP {
                    self.finger = Some((x, y, true));
                    if self.long {
                        let to = (self.scroll + if moving { y0 - y } else { 0 }).clamp(0, self.most());
                        if to != self.scroll {
                            self.scroll = to;
                            dirty.mark(self.rect);
                        }
                    }
                }
            }
            Gesture::Up => {
                if let Some((x, y, false)) = self.finger.take() {
                    let (dx, dy) = self.shift();
                    self.at = self.flow.hit(x - self.rect.x + dx, (y - self.rect.y + dy).max(0));
                    dirty.mark(self.rect);
                    return true;
                }
            }
        }
        false
    }

    fn shift(&self) -> (i32, i32) {
        if self.long { (0, self.scroll) } else { (self.scroll, (self.flow.height - self.rect.h) / 2) }
    }

    /// `lit`: si sta scrivendo qui, e si vede il cursore.
    pub fn paint(&self, t: &Type, p: &mut Painter, lit: bool, under: Color) {
        if !p.touches(self.rect) {
            return;
        }
        let (dx, dy) = self.shift();
        let (x, y) = (self.rect.x - dx, self.rect.y - dy);
        // Il cursore sta anche sul bordo.
        let mut p = p.clipped(Rect::new(self.rect.x - 2, self.rect.y, self.rect.w + 4, self.rect.h));
        let ramp = p.theme().ramp(under, Color::Text);
        self.flow.paint(t, &mut p, (x, y), |_| ramp);
        if lit {
            let c = self.flow.caret(self.at);
            p.fill(Rect::new(x + c.x - 1, y + c.y + c.h / 8, 2, c.h - c.h / 4), Color::Accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writing_in_the_middle() {
        let (t, d) = (&mut Type::new(), &mut Bands::default());
        let mut p = Pad::new(t, Rect::new(0, 0, 200, 60), Look::new(20), true);
        p.set(t, "caè", 2, d);
        for e in [KeyEvent::Char('s'), KeyEvent::Enter, KeyEvent::Backspace, KeyEvent::Char('ù'), KeyEvent::Backspace] {
            assert!(!p.write(t, e, d));
        }
        assert_eq!((p.text(), p.at), ("casè", 3));
        p.touch(Gesture::Down { x: 1, y: 5 }, d);
        assert!(p.touch(Gesture::Up, d));
        p.write(t, KeyEvent::Backspace, d);
        p.write(t, KeyEvent::Char('→'), d);
        assert_eq!(p.text(), "→casè");
        for _ in 0..9 {
            p.write(t, KeyEvent::Enter, d);
        }
        let c = p.flow.caret(p.at);
        assert!(c.y >= p.scroll && c.bottom() <= p.scroll + 60, "il cursore si vede sempre");
        let mut one = Pad::new(t, Rect::new(0, 0, 50, 40), Look::new(20), false);
        for _ in 0..40 {
            one.write(t, KeyEvent::Char('m'), d);
        }
        assert!(one.write(t, KeyEvent::Enter, d) && one.flow.rows.len() == 1 && one.scroll > 100);
    }
}
