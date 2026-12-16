//! Un piano che si trascina col dito e continua per inerzia, in su e in giù e di lato.

use rusty_ui::{Rect, input::Gesture, widgets::SLOP};

/// Dopo questo tempo la velocità è scesa a circa un terzo; le velocità sono in pixel al millisecondo. Come gli elenchi.
const GLIDE_MS: f32 = 350.0;
const STILL: f32 = 0.02;
const FASTEST: f32 = 4.7;
/// Un dito fermo da tanto, quando si stacca, non lancia niente.
const FLING_US: u64 = 60_000;
/// Un dito fermo per questo tempo sta tenendo premuto.
const HOLD_US: u64 = 450_000;
const DOUBLE_US: u64 = 320_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Felt {
    Nothing,
    Moved,
    /// Un tocco, e se è il secondo di fila nello stesso posto.
    Tap { x: i32, y: i32, twice: bool },
}

struct Finger {
    x: i32,
    y: i32,
    down_at: u64,
    /// Per quali versi trascina, quando trascina.
    drag: Option<(bool, bool)>,
    /// Ha fermato una corsa, o ha già tenuto premuto: non è un tocco.
    spent: bool,
}

#[derive(Default)]
pub struct Slide {
    pub x: i32,
    pub y: i32,
    /// Fin dove si può andare.
    most: (i32, i32),
    speed: (f32, f32),
    rest: (f32, f32),
    finger: Option<Finger>,
    moved_at: u64,
    tapped: Option<(u64, i32, i32)>,
}

impl Slide {
    /// Quanto è grande ciò che non ci sta. Se ora si è oltre, si torna dentro.
    pub fn limit(&mut self, x: i32, y: i32) -> bool {
        self.most = (x.max(0), y.max(0));
        self.go(self.x, self.y)
    }

    /// Va a un punto, o al più vicino che esiste. `true` se si è mosso.
    pub fn go(&mut self, x: i32, y: i32) -> bool {
        let to = (x.clamp(0, self.most.0), y.clamp(0, self.most.1));
        if to.0 != x {
            self.speed.0 = 0.0;
        }
        if to.1 != y {
            self.speed.1 = 0.0;
        }
        let moved = to != (self.x, self.y);
        (self.x, self.y) = to;
        moved
    }

    /// Ciò che c'è sopra è cresciuto di `dy`: si resta sulle stesse cose, anche in corsa.
    pub fn shift(&mut self, dy: i32) {
        self.y += dy;
    }

    pub fn stop(&mut self) {
        (self.speed, self.finger, self.tapped) = ((0.0, 0.0), None, None);
    }

    /// I gesti che cominciano in `view`.
    pub fn touch(&mut self, g: Gesture, view: Rect, now: u64) -> Felt {
        match g {
            Gesture::Down { x, y } => {
                if view.contains(x, y) {
                    let spent = core::mem::take(&mut self.speed) != (0.0, 0.0);
                    (self.finger, self.moved_at) = (Some(Finger { x, y, down_at: now, drag: None, spent }), now);
                }
            }
            Gesture::Move { x, y } => {
                let Some(f) = &mut self.finger else { return Felt::Nothing };
                let (dx, dy) = (f.x - x, f.y - y);
                let fresh = f.drag.is_none();
                if fresh && dx.abs().max(dy.abs()) < SLOP {
                    return Felt::Nothing;
                }
                // Chi scorre in giù non vuole scivolare di lato, e il contrario.
                let (ax, ay) = *f.drag.get_or_insert((dy.abs() < 2 * dx.abs(), dx.abs() < 2 * dy.abs()));
                (f.x, f.y) = (x, y);
                let (dx, dy) = (if ax { dx } else { 0 }, if ay { dy } else { 0 });
                let ms = now.saturating_sub(self.moved_at).clamp(1_000, 100_000) as f32 / 1_000.0;
                self.moved_at = now;
                // La soglia iniziale non è velocità: si entra nel trascinamento da fermi.
                let blend = |old: f32, d: i32| if fresh { 0.0 } else { (old * 0.25 + d as f32 / ms * 0.75).clamp(-FASTEST, FASTEST) };
                self.speed = (blend(self.speed.0, dx), blend(self.speed.1, dy));
                if self.go(self.x + dx, self.y + dy) {
                    return Felt::Moved;
                }
            }
            Gesture::Up => {
                let Some(f) = self.finger.take() else { return Felt::Nothing };
                if f.drag.is_some() {
                    if now.saturating_sub(self.moved_at) > FLING_US {
                        self.speed = (0.0, 0.0);
                    }
                    (self.moved_at, self.rest, self.tapped) = (now, (0.0, 0.0), None);
                } else if !f.spent {
                    let twice = self.tapped.take().is_some_and(|(at, x, y)| now < at + DOUBLE_US && (x - f.x).abs().max((y - f.y).abs()) < 40);
                    if !twice {
                        self.tapped = Some((now, f.x, f.y));
                    }
                    return Felt::Tap { x: f.x, y: f.y, twice };
                }
            }
        }
        Felt::Nothing
    }

    /// Quando il dito risulterà tenuto premuto, se nessuno si muove.
    pub fn hold_at(&self) -> Option<u64> {
        self.finger.as_ref().filter(|f| f.drag.is_none() && !f.spent).map(|f| f.down_at + HOLD_US)
    }

    /// Dove il dito sta tenendo premuto. Lo dice una volta, e poi quel dito non conta più.
    pub fn held(&mut self, now: u64) -> Option<(i32, i32)> {
        self.hold_at().filter(|at| now >= *at)?;
        let f = self.finger.take()?;
        self.tapped = None;
        Some((f.x, f.y))
    }

    pub fn gliding(&self) -> bool {
        self.finger.is_none() && self.speed != (0.0, 0.0)
    }

    /// Fa avanzare l'inerzia. `true` se si è mosso.
    pub fn tick(&mut self, now: u64) -> bool {
        let ms = now.saturating_sub(self.moved_at).min(50_000) as f32 / 1_000.0;
        if !self.gliding() || ms < 1.0 {
            return false;
        }
        self.moved_at = now;
        let (fx, fy) = (self.speed.0 * ms + self.rest.0, self.speed.1 * ms + self.rest.1);
        let (dx, dy) = (fx as i32, fy as i32);
        self.rest = (fx - dx as f32, fy - dy as f32);
        let slow = |v: f32| {
            let v = v * (1.0 - ms / GLIDE_MS);
            if v < STILL && v > -STILL { 0.0 } else { v }
        };
        self.speed = (slow(self.speed.0), slow(self.speed.1));
        self.go(self.x + dx, self.y + dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Rect = Rect::new(0, 0, 500, 500);

    #[test]
    fn a_throw_goes_on_and_stops() {
        let mut s = Slide::default();
        s.limit(0, 5000);
        s.touch(Gesture::Down { x: 200, y: 400 }, VIEW, 0);
        for n in 1..=10 {
            s.touch(Gesture::Move { x: 200, y: 400 - 20 * n }, VIEW, n as u64 * 10_000);
        }
        s.touch(Gesture::Up, VIEW, 105_000);
        assert!((180..=200).contains(&s.y) && s.gliding());
        let (mut t, mut last) = (105_000, s.y);
        while s.gliding() {
            t += 16_000;
            s.tick(t);
            assert!(s.y >= last && t < 5_000_000);
            last = s.y;
        }
        assert!(s.y > 500 && s.x == 0);
        // Il tocco che ferma una corsa non sceglie niente.
        s.speed.1 = 1.0;
        s.touch(Gesture::Down { x: 10, y: 10 }, VIEW, t);
        assert_eq!(s.touch(Gesture::Up, VIEW, t), Felt::Nothing);
    }

    #[test]
    fn taps_holds_and_limits() {
        let mut s = Slide::default();
        let mut tap = |t| {
            s.touch(Gesture::Down { x: 10, y: 10 }, VIEW, t);
            s.touch(Gesture::Up, VIEW, t + 50_000)
        };
        assert_eq!((tap(0), tap(150_000), tap(300_000)), (Felt::Tap { x: 10, y: 10, twice: false }, Felt::Tap { x: 10, y: 10, twice: true }, Felt::Tap { x: 10, y: 10, twice: false }));
        s.touch(Gesture::Down { x: 30, y: 10 }, VIEW, 0);
        assert_eq!((s.held(100_000), s.held(500_000), s.held(600_000), s.touch(Gesture::Up, VIEW, 700_000)), (None, Some((30, 10)), None, Felt::Nothing));
        s.limit(10, 10);
        assert!(s.go(99, 99) && !s.go(99, 99) && (s.x, s.y) == (10, 10));
        assert!(s.limit(0, 5) && (s.x, s.y) == (0, 5));
    }
}
