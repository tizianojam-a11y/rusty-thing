//! Quando lo schermo si abbassa e si spegne da solo.
//!
//! Il tocco che lo riaccende non deve premere ciò che c'è sotto: al buio non si vede dov'è. Perciò le
//! dita passano da qui prima di arrivare alle schermate.

use rusty_hal::{Pad, TouchState};

/// Quanto prima di spegnersi si abbassa: il tempo di accorgersene e toccare.
pub const WARNING_US: u64 = 10_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Light {
    Full,
    /// Sta per spegnersi: si vede ancora, e un tocco vale come sempre.
    Dim,
    Off,
}

pub struct Idle {
    /// Dopo quanto si spegne, in microsecondi. `None`: mai.
    pub limit: Option<u64>,
    /// L'ultima volta che qualcuno l'ha usato.
    last: u64,
    off: bool,
    /// Le dita che l'hanno riacceso sono ancora giù.
    waking: bool,
}

impl Idle {
    /// `now`: l'attesa comincia qui, perché l'orologio di chi chiama può non partire da zero.
    pub const fn new(limit: Option<u64>, now: u64) -> Self {
        Self { limit, last: now, off: false, waking: false }
    }

    /// Va chiamata a ogni giro, e a [`Idle::deadline`]. Restituisce le dita che la schermata può vedere.
    pub fn step(&mut self, touch: &TouchState, pad: &Pad, now: u64) -> (TouchState, Light) {
        let touched = touch.count > 0;
        if touched || used(pad) {
            self.last = now;
            self.waking |= self.off && touched;
            self.off = false;
        }
        self.waking &= touched;
        let still = now.saturating_sub(self.last);
        let light = match self.limit {
            Some(limit) if still >= limit => Light::Off,
            Some(limit) if still + WARNING_US >= limit => Light::Dim,
            _ => Light::Full,
        };
        self.off = light == Light::Off;
        (if self.waking { TouchState::default() } else { *touch }, light)
    }

    /// Quando la luce cambierà, se nessuno tocca niente.
    pub fn deadline(&self, now: u64) -> Option<u64> {
        let end = self.last + self.limit?;
        [end.saturating_sub(WARNING_US), end].into_iter().find(|&t| t > now)
    }
}

/// Il controller è in mano a qualcuno. Le levette ferme non stanno mai proprio a zero.
fn used(p: &Pad) -> bool {
    let far = |(x, y): (i16, i16)| x.unsigned_abs().max(y.unsigned_abs()) > 8_000;
    p.buttons != 0 || far(p.left) || far(p.right) || p.triggers.0.max(p.triggers.1) > 100
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_hal::TouchPoint;

    const SECOND: u64 = 1_000_000;

    fn finger() -> TouchState {
        let mut t = TouchState { count: 1, ..TouchState::default() };
        t.points[0] = TouchPoint { id: 0, x: 5, y: 6 };
        t
    }

    #[test]
    fn it_dims_then_goes_dark_and_a_touch_only_wakes_it() {
        let nobody = TouchState::default();
        let mut i = Idle::new(Some(60 * SECOND), 3 * SECOND);
        assert_eq!(i.deadline(4 * SECOND), Some(53 * SECOND));
        assert_eq!(i.step(&finger(), &Pad::IDLE, 5 * SECOND), (finger(), Light::Full));
        // Ci si sveglia solo quando la luce deve cambiare.
        assert_eq!(i.deadline(5 * SECOND), Some(55 * SECOND));
        assert_eq!(i.step(&nobody, &Pad::IDLE, 55 * SECOND - 1).1, Light::Full);
        assert_eq!(i.step(&nobody, &Pad::IDLE, 55 * SECOND).1, Light::Dim);
        assert_eq!(i.deadline(55 * SECOND), Some(65 * SECOND));
        assert_eq!(i.step(&nobody, &Pad::IDLE, 65 * SECOND).1, Light::Off);
        assert_eq!(i.deadline(65 * SECOND), None);
        // Il dito che riaccende non arriva alla schermata finché non si stacca.
        for t in 100..103 {
            assert_eq!(i.step(&finger(), &Pad::IDLE, t * SECOND), (nobody, Light::Full));
        }
        assert_eq!(i.step(&nobody, &Pad::IDLE, 103 * SECOND), (nobody, Light::Full));
        assert_eq!(i.step(&finger(), &Pad::IDLE, 104 * SECOND), (finger(), Light::Full));
        // Da abbassato invece si vede: il tocco vale.
        i.step(&nobody, &Pad::IDLE, 105 * SECOND);
        assert_eq!(i.step(&nobody, &Pad::IDLE, 155 * SECOND).1, Light::Dim);
        assert_eq!(i.step(&finger(), &Pad::IDLE, 156 * SECOND), (finger(), Light::Full));
    }

    #[test]
    fn a_held_finger_and_the_gamepad_keep_it_on() {
        let nobody = TouchState::default();
        let mut i = Idle::new(Some(30 * SECOND), 0);
        i.step(&finger(), &Pad::IDLE, 0);
        assert_eq!(i.step(&finger(), &Pad::IDLE, 500 * SECOND).1, Light::Full);
        // Le levette tremano da ferme: non conta. Un tasto riaccende.
        let still = Pad { left: (900, -1200), ..Pad::IDLE };
        assert_eq!(i.step(&nobody, &still, 600 * SECOND).1, Light::Off);
        let press = Pad { buttons: 1, ..still };
        assert_eq!(i.step(&nobody, &press, 601 * SECOND), (nobody, Light::Full));
        assert_eq!(i.step(&finger(), &still, 602 * SECOND), (finger(), Light::Full));
        i.limit = None;
        assert_eq!((i.step(&nobody, &Pad::IDLE, u64::MAX / 2).1, i.deadline(0)), (Light::Full, None));
    }
}
