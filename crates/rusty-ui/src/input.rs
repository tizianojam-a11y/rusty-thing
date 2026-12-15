//! Dalle fotografie del touch ai gesti di un dito solo.

use rusty_hal::{MAX_TOUCHES, SCREEN_H, SCREEN_W, TouchPoint, TouchState};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gesture {
    Down { x: i32, y: i32 },
    Move { x: i32, y: i32 },
    Up,
}

/// Segue un dito alla volta.
pub struct Pointer {
    active: Option<u8>,
    x: i32,
    y: i32,
    /// Le dita già presenti nella fotografia precedente: solo quelle nuove iniziano un gesto.
    before: TouchState,
}

/// Coordinate sempre dentro lo schermo: chi le riceve può farci i conti senza controllarle.
fn inside(p: &TouchPoint) -> (i32, i32) {
    ((p.x as i32).min(SCREEN_W as i32 - 1), (p.y as i32).min(SCREEN_H as i32 - 1))
}

impl Pointer {
    pub const fn new() -> Self {
        let nobody = TouchState { points: [TouchPoint { id: 0, x: 0, y: 0 }; MAX_TOUCHES], count: 0 };
        Self { active: None, x: 0, y: 0, before: nobody }
    }

    /// I gesti da quest'ultima fotografia, in ordine.
    ///
    /// Con `rolling` un secondo dito chiude il gesto del primo e ne apre uno suo: chi scrive a due
    /// pollici appoggia un tasto prima di lasciare l'altro, e senza perderebbe lettere.
    /// Altrimenti il secondo dito non conta nulla.
    pub fn update(&mut self, touch: &TouchState, rolling: bool) -> [Option<Gesture>; 2] {
        let before = core::mem::replace(&mut self.before, *touch);
        let fresh = touch.active().iter().find(|p| before.active().iter().all(|b| b.id != p.id));
        let held = self.active.and_then(|id| touch.active().iter().find(|p| p.id == id));
        let mut out = [None; 2];
        if let Some(p) = held {
            let (x, y) = inside(p);
            if (x, y) != (self.x, self.y) {
                (self.x, self.y) = (x, y);
                out[0] = Some(Gesture::Move { x, y });
            }
            if !rolling || fresh.is_none() {
                return out;
            }
        }
        if self.active.take().is_some() {
            // Lo spostamento arrivato insieme al secondo dito è un tremolio: conta il distacco.
            out[0] = Some(Gesture::Up);
        }
        if let Some(p) = fresh {
            self.active = Some(p.id);
            (self.x, self.y) = inside(p);
            out[1] = Some(Gesture::Down { x: self.x, y: self.y });
        }
        out
    }

    /// Abbandona il gesto in corso: il dito non conta più finché non si stacca.
    pub fn release(&mut self) {
        self.active = None;
    }

    /// Le dita di questa fotografia non iniziano gesti: erano lì per un'altra schermata.
    pub fn ignore(&mut self, touch: &TouchState) {
        (self.active, self.before) = (None, *touch);
    }
}

impl Default for Pointer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(points: &[(u8, u16, u16)]) -> TouchState {
        let mut s = TouchState::default();
        for (p, &(id, x, y)) in s.points.iter_mut().zip(points) {
            *p = TouchPoint { id, x, y };
        }
        s.count = points.len() as u8;
        s
    }

    #[test]
    fn one_finger() {
        let mut p = Pointer::new();
        assert_eq!(p.update(&state(&[(0, 5, 6)]), false), [None, Some(Gesture::Down { x: 5, y: 6 })]);
        assert_eq!(p.update(&state(&[(0, 5, 6)]), false), [None, None]);
        assert_eq!(p.update(&state(&[(0, 7, 6)]), false), [Some(Gesture::Move { x: 7, y: 6 }), None]);
        assert_eq!(p.update(&state(&[]), false), [Some(Gesture::Up), None]);
        assert_eq!(p.update(&state(&[]), false), [None, None]);
    }

    #[test]
    fn second_finger_is_ignored_or_takes_over() {
        for rolling in [false, true] {
            let mut p = Pointer::new();
            p.update(&state(&[(0, 5, 6)]), rolling);
            let both = p.update(&state(&[(0, 5, 6), (1, 90, 6)]), rolling);
            let after = p.update(&state(&[(1, 90, 6)]), rolling);
            if rolling {
                assert_eq!(both, [Some(Gesture::Up), Some(Gesture::Down { x: 90, y: 6 })]);
                assert_eq!(after, [None, None]);
            } else {
                assert_eq!((both, after), ([None, None], [Some(Gesture::Up), None]));
            }
        }
    }

    #[test]
    fn released_finger_must_lift_first() {
        let mut p = Pointer::new();
        p.update(&state(&[(3, 5, 6)]), false);
        p.release();
        assert_eq!(p.update(&state(&[(3, 50, 60)]), false), [None, None]);
        assert_eq!(p.update(&state(&[]), false), [None, None]);
        assert!(p.update(&state(&[(3, 5, 6)]), false)[1].is_some());
    }
}
