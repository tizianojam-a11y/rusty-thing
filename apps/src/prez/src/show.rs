//! La presentazione a tutto schermo: una diapositiva alla volta, e la prossima già dipinta che aspetta.

use crate::{
    easel::{Back, Gallery, Sheet},
    words::Word,
};
use alloc::sync::Arc;
use rusty_desk::{Desk, Ink};
use rusty_show::{
    deck::Deck,
    scene::{Choice, Scene},
};
use rusty_type::{
    Look,
    faces::Faces,
    flow::{Flow, line},
};
use rusty_ui::{Painter, Rect, input::Gesture, theme::Color};

const SCREEN: Rect = Rect::new(0, 0, 1024, 600);
/// Quanto si vede come si fa.
const HELP_US: u64 = 4_000_000;
const HOLD_US: u64 = 600_000;
const PLAIN: Choice = Choice { hints: false, without: None };

/// Una diapositiva grande quanto lo schermo.
struct Slide {
    at: usize,
    scene: Arc<Scene>,
    /// Non c'è finché la dipinge il secondo filo.
    sheet: Option<Sheet>,
}

pub struct Show {
    /// `None`: dopo l'ultima.
    now: Option<Slide>,
    next: Option<Slide>,
    /// Dove si è: oltre l'ultima, alla fine.
    pub at: usize,
    count: usize,
    down: Option<(u64, i32)>,
    help: Option<(u64, Flow)>,
    end: Flow,
}

impl Show {
    pub fn new(d: &mut Desk, deck: &mut Deck, faces: &Arc<Faces>, at: usize, t: u64) -> Self {
        let mut say = |w: Word, size| line(&mut d.t, w.get(d.lang), Look::new(size), Ink::TEXT, 900);
        let (help, end) = (say(Word::Leave, 18), say(Word::End, 24));
        d.redraw();
        let mut s = Self { now: None, next: None, at, count: deck.len(), down: None, help: Some((t + HELP_US, help)), end };
        s.now = Some(s.make(deck, faces, at));
        s
    }

    fn make(&self, deck: &mut Deck, faces: &Faces, at: usize) -> Slide {
        Slide { at, scene: Arc::new(deck.scene(faces, at, false)), sheet: Some(Sheet::new(deck.size, (SCREEN.w, SCREEN.h))) }
    }

    /// Dove va l'angolo della diapositiva.
    fn corner(s: &Sheet) -> (i32, i32) {
        ((SCREEN.w - s.w) / 2, (SCREEN.h - s.h) / 2)
    }

    /// Va a un'altra. `false`: si esce.
    fn turn(&mut self, d: &mut Desk, deck: &mut Deck, faces: &Faces, back: &mut Back, on: bool) -> bool {
        if on && self.at >= self.count {
            return false;
        }
        if !on && self.at == 0 {
            return true;
        }
        self.at = if on { self.at + 1 } else { self.at - 1 };
        d.redraw();
        self.help = None;
        let ready = self.next.take().filter(|n| n.at == self.at);
        let before = if self.at < self.count {
            let new = match ready {
                Some(mut n) => {
                    if n.sheet.is_none() {
                        n.sheet = back.rush();
                    }
                    if n.sheet.is_some() { n } else { self.make(deck, faces, self.at) }
                }
                None => self.make(deck, faces, self.at),
            };
            self.now.replace(new)
        } else {
            self.now.take()
        };
        // Quella appena vista è la più probabile, se si torna indietro.
        if !on || self.at >= self.count {
            self.next = before;
        }
        true
    }

    /// `false`: si esce.
    pub fn touch(&mut self, d: &mut Desk, deck: &mut Deck, faces: &Faces, back: &mut Back, g: Gesture, t: u64) -> bool {
        match g {
            Gesture::Down { x, .. } => self.down = Some((t, x)),
            Gesture::Up => {
                if let Some((_, x)) = self.down.take() {
                    return self.turn(d, deck, faces, back, x >= SCREEN.w / 3);
                }
            }
            Gesture::Move { .. } => {}
        }
        true
    }

    /// Una tela che il secondo filo ha finito.
    pub fn take(&mut self, sheet: Sheet) {
        if let Some(n) = self.next.as_mut().filter(|n| n.sheet.is_none()) {
            n.sheet = Some(sheet);
        }
    }

    /// Un'immagine nuova: se serviva qui, si rifà.
    pub fn arrived(&mut self) {
        for s in [&mut self.now, &mut self.next].into_iter().flatten() {
            if let Some(sheet) = &mut s.sheet {
                if !s.scene.photos(sheet.scale).is_empty() {
                    sheet.spoil(None);
                }
            }
        }
    }

    /// `None`: il dito è rimasto giù, e si esce.
    pub fn tick(&mut self, d: &mut Desk, deck: &mut Deck, faces: &Arc<Faces>, gallery: &mut Gallery, back: &mut Back, t: u64) -> Option<u64> {
        if self.down.is_some_and(|(at, _)| t >= at + HOLD_US) {
            return None;
        }
        let mut next = self.down.map_or(u64::MAX, |(at, _)| at + HOLD_US);
        if let Some((until, _)) = &self.help {
            if t >= *until {
                self.help = None;
                d.redraw();
            } else {
                next = next.min(*until);
            }
        }
        let mut whole = true;
        if let Some(Slide { scene, sheet: Some(sheet), .. }) = &mut self.now {
            let needs = scene.photos(sheet.scale);
            whole = gallery.want(&needs, |n| deck.photo(n));
            if sheet.draw(scene, faces, gallery.prints(&needs), PLAIN) {
                d.redraw();
            }
        }
        // Con calma, quella dopo: prima le sue immagini, e poi lei.
        if whole && back.is_free() {
            let after = self.at + 1;
            if after < self.count && self.next.as_ref().is_none_or(|n| n.at != after) {
                self.next = Some(self.make(deck, faces, after));
            }
            if let Some(n) = &mut self.next {
                if let Some(sheet) = n.sheet.take_if(|s| s.is_stale()) {
                    let needs = n.scene.photos(sheet.scale);
                    if gallery.want(&needs, |n| deck.photo(n)) {
                        back.start(sheet, &n.scene, faces, gallery.prints(&needs), PLAIN);
                    } else {
                        n.sheet = Some(sheet);
                    }
                }
            }
        }
        Some(next)
    }

    pub fn paint(&self, d: &Desk, p: &mut Painter) {
        p.black(SCREEN);
        match &self.now {
            Some(Slide { sheet: Some(s), .. }) => s.paint(p, Self::corner(s)),
            Some(_) => {}
            None => {
                let ramp = rusty_ui::theme::blend(0, p.theme().color(Color::Dim));
                self.end.paint(&d.t, p, ((SCREEN.w - self.end.width()) / 2, (SCREEN.h - self.end.height) / 2), |_| &ramp);
            }
        }
        if let Some((_, f)) = &self.help {
            let r = Rect::new((SCREEN.w - f.width()) / 2 - 24, 528, f.width() + 48, 52);
            p.fill(Rect::new(r.x, r.y, r.w, r.h), Color::Panel);
            let ramp = p.theme().ramp(Color::Panel, Color::Text);
            f.paint(&d.t, p, (r.x + 24, r.y + (r.h - f.height) / 2), |_| ramp);
        }
    }
}
