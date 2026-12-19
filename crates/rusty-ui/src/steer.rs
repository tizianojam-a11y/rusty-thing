//! Dal gamepad ai passi: una levetta spinta, o una freccia, è un passo; tenuta, dopo un attimo ne ripete, come una
//! tastiera. I tasti valgono quando si premono, non finché restano giù.

use rusty_hal::{Pad, button};

/// Che cosa ha chiesto il gamepad.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Levetta sinistra o frecce: `-1` su, `1` giù.
    Left(i8),
    /// Levetta destra: `-1` su, `1` giù.
    Right(i8),
    /// Levetta sinistra di lato, o frecce destra e sinistra: `-1` a sinistra, `1` a destra.
    Across(i8),
    /// Un tasto appena premuto: uno dei bit di [`button`].
    Press(u32),
}

/// Oltre si spinge, sotto si lascia: in mezzo resta com'era, così una levetta al limite non balla.
const PUSH: i16 = 16_000;
const LET_GO: i16 = 9_000;
/// Il primo passo ripetuto, e poi gli altri.
const FIRST: u64 = 400_000;
const AGAIN: u64 = 130_000;

/// Le direzioni tenute: le due levette in verticale, e la sinistra di lato.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Held {
    dir: i8,
    /// Quando fa il prossimo passo da sola.
    next: u64,
}

#[derive(Default)]
pub struct Steer {
    buttons: u32,
    sides: [Held; 3],
}

impl Steer {
    pub const fn new() -> Self {
        Self { buttons: 0, sides: [Held { dir: 0, next: 0 }; 3] }
    }

    /// Una direzione è tenuta: va chiamata [`Steer::update`] a ogni quadro anche se il gamepad tace.
    pub fn holding(&self) -> bool {
        self.sides.iter().any(|s| s.dir != 0)
    }

    /// Come [`Steer::holding`], ma solo su e giù: per le schermate in cui di lato non si va, e dove una levetta spinta di
    /// lato non deve far ridisegnare niente.
    pub fn holding_up_down(&self) -> bool {
        self.sides[..2].iter().any(|s| s.dir != 0)
    }

    /// Ciò che il gamepad chiede in questo istante, al più un passo per levetta e i tasti appena premuti.
    pub fn update(&mut self, pad: &Pad, now: u64, mut out: impl FnMut(Step)) {
        let arrows = (pad.buttons & button::DOWN != 0) as i8 - (pad.buttons & button::UP != 0) as i8;
        let sideways = (pad.buttons & button::RIGHT != 0) as i8 - (pad.buttons & button::LEFT != 0) as i8;
        for (i, (y, arrows)) in [(pad.left.1, arrows), (pad.right.1, 0), (pad.left.0, sideways)].into_iter().enumerate() {
            let held = &mut self.sides[i];
            let stick = match y {
                y if y >= PUSH => 1,
                y if y <= -PUSH => -1,
                y if y.unsigned_abs() < LET_GO as u16 => 0,
                _ => held.dir,
            };
            let dir = if arrows != 0 { arrows } else { stick };
            let step = if dir == 0 {
                false
            } else if dir != held.dir {
                held.next = now + FIRST;
                true
            } else if now >= held.next {
                held.next = now + AGAIN;
                true
            } else {
                false
            };
            held.dir = dir;
            if step {
                out([Step::Left, Step::Right, Step::Across][i](dir));
            }
        }
        let pressed = pad.buttons & !self.buttons & !(button::UP | button::DOWN | button::LEFT | button::RIGHT);
        self.buttons = pad.buttons;
        for bit in 0..32 {
            if pressed & 1 << bit != 0 {
                out(Step::Press(1 << bit));
            }
        }
    }

    /// Si arriva da un'altra schermata: i tasti già giù non contano finché non si alzano.
    pub fn ignore(&mut self, pad: &Pad) {
        self.buttons = pad.buttons;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(s: &mut Steer, pad: Pad, now: u64) -> std::vec::Vec<Step> {
        let mut out = std::vec::Vec::new();
        s.update(&pad, now, |st| out.push(st));
        out
    }

    #[test]
    fn a_held_stick_steps_then_repeats() {
        let mut s = Steer::new();
        let down = Pad { left: (0, 30_000), ..Pad::IDLE };
        assert_eq!(steps(&mut s, down, 0), [Step::Left(1)]);
        assert!(s.holding());
        assert_eq!(steps(&mut s, down, FIRST - 1), []);
        assert_eq!(steps(&mut s, down, FIRST), [Step::Left(1)]);
        assert_eq!(steps(&mut s, down, FIRST + AGAIN - 1), []);
        assert_eq!(steps(&mut s, down, FIRST + AGAIN), [Step::Left(1)]);
        // Fra i due limiti resta spinta; sotto si lascia.
        assert_eq!(steps(&mut s, Pad { left: (0, 12_000), ..Pad::IDLE }, FIRST + AGAIN + 1), []);
        assert!(s.holding());
        assert_eq!(steps(&mut s, Pad::IDLE, FIRST + AGAIN + 2), []);
        assert!(!s.holding());
        // Su, con l'altra levetta.
        assert_eq!(steps(&mut s, Pad { right: (0, -20_000), ..Pad::IDLE }, 10_000_000), [Step::Right(-1)]);
        // Di lato, con la levetta sinistra o con le frecce; e anche questo si ripete.
        let left = Pad { left: (-30_000, 0), ..Pad::IDLE };
        assert_eq!(steps(&mut s, left, 20_000_000), [Step::Across(-1)]);
        assert_eq!(steps(&mut s, left, 20_000_000 + FIRST), [Step::Across(-1)]);
        assert_eq!(steps(&mut s, Pad { buttons: button::RIGHT, ..Pad::IDLE }, 30_000_000), [Step::Across(1)]);
        // In diagonale: un passo per asse.
        let both = Pad { left: (30_000, 30_000), ..Pad::IDLE };
        assert_eq!(steps(&mut s, Pad::IDLE, 40_000_000), []);
        assert_eq!(steps(&mut s, both, 40_000_001), [Step::Left(1), Step::Across(1)]);
    }

    #[test]
    fn arrows_steer_the_left_side_and_buttons_count_once() {
        let mut s = Steer::new();
        let up_a = Pad { buttons: button::UP | button::A, ..Pad::IDLE };
        assert_eq!(steps(&mut s, up_a, 0), [Step::Left(-1), Step::Press(button::A)]);
        assert_eq!(steps(&mut s, up_a, 1_000), []);
        assert_eq!(steps(&mut s, Pad::IDLE, 2_000), []);
        assert_eq!(steps(&mut s, Pad { buttons: button::A, ..Pad::IDLE }, 3_000), [Step::Press(button::A)]);
        // Un tasto già giù entrando in una schermata non conta.
        let mut s = Steer::new();
        s.ignore(&Pad { buttons: button::B, ..Pad::IDLE });
        assert_eq!(steps(&mut s, Pad { buttons: button::B, ..Pad::IDLE }, 0), []);
    }
}
