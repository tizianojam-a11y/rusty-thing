//! Un'orbita: i corpi girano attorno a un punto fuori dallo schermo, dove sta la radice del pollice.
//!
//! Tutto è in numeri interi. Le posizioni lungo l'orbita sono in 65536esimi di corpo: 0 porta il primo
//! corpo nel fuoco, cioè all'altezza del pollice, 65536 il secondo. I pixel sono in sedicesimi.

use crate::Circle;
use rusty_hal::SCREEN_W;

/// Un corpo intero, nell'unità delle posizioni.
pub const ONE: i32 = 1 << 16;

/// Perno dell'orbita sinistra, in pixel; quello destro è lo specchio.
pub const PIVOT: (i32, i32) = (-64, 300);
pub const RADIUS: i32 = 300;
/// Angolo tra un corpo e il successivo: 4096 sono un giro.
const STEP: i32 = 360;
/// Pixel che il pollice percorre per passare al corpo successivo.
const PITCH: i32 = 150;

/// Raggio dei corpi, tutti uguali.
pub const BODY: i32 = 44;
/// Fin dove un tocco prende un corpo, dal suo centro: quasi metà della strada fino al vicino, che è a 165 pixel.
/// Con 56 un pollice un po' storto andava a vuoto.
pub const REACH: i32 = 78;
const _: () = assert!(2 * REACH < RADIUS * STEP * 6283 / 4096 / 1000);

/// La costante di tempo con cui un'orbita lasciata libera si ferma.
const SETTLE_US: i64 = 85_000;

/// Seno da 0 a 90 gradi, in 32768esimi.
static SINE: [i32; 1025] = {
    let mut t = [0; 1025];
    let mut i = 0;
    while i < 1025 {
        let x = i as f64 * core::f64::consts::FRAC_PI_2 / 1024.0;
        // Serie di Taylor: a 90 gradi l'errore è sotto un centomillesimo.
        let (mut term, mut sum, mut n) = (x, x, 1.0);
        while n < 9.0 {
            term *= -x * x / ((n + 1.0) * (n + 2.0));
            sum += term;
            n += 2.0;
        }
        t[i] = (sum * 32768.0 + 0.5) as i32;
        i += 1;
    }
    t
};

/// Seno di `a` (4096 a giro), in 32768esimi.
fn sin(a: i32) -> i32 {
    let a = a & 4095;
    let q = (a & 1023) as usize;
    match a >> 10 {
        0 => SINE[q],
        1 => SINE[1024 - q],
        2 => -SINE[q],
        _ => -SINE[1024 - q],
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}

/// Dove sta un corpo, e quanto è nel fuoco: 0 lontano, 256 al centro.
#[derive(Clone, Copy)]
pub struct Body {
    pub circle: Circle,
    pub focus: i32,
}

pub struct Orbit {
    side: Side,
    count: i32,
    at: i32,
    /// Dove si fermerà.
    target: i32,
    /// Il pollice la tiene: dov'era l'orbita, e il pollice, quando l'ha presa.
    grip: Option<(i32, i32)>,
    /// Velocità del pollice in pixel al secondo, e ultimo istante e altezza visti.
    speed: i32,
    last: (u64, i32),
    /// Strada fatta prima dei corpi di adesso: cambiarli non la fa saltare.
    before: i32,
    tick: u64,
}

impl Orbit {
    pub const fn new(side: Side) -> Self {
        Self { side, count: 0, at: 0, target: 0, grip: None, speed: 0, last: (0, 0), before: 0, tick: 0 }
    }

    /// Cambia i corpi, e ne porta uno nel fuoco.
    pub fn load(&mut self, count: usize, focus: usize) {
        self.count = count as i32;
        self.target = focus as i32 * ONE;
        self.before = self.travel().wrapping_sub(self.target);
        self.at = self.target;
        self.grip = None;
    }

    /// Il corpo nel fuoco, o che ci sta arrivando.
    pub fn focus(&self) -> usize {
        self.nearest(if self.grip.is_some() { self.at } else { self.target })
    }

    fn nearest(&self, at: i32) -> usize {
        ((at + ONE / 2) >> 16).clamp(0, (self.count - 1).max(0)) as usize
    }

    /// Posizione lungo l'orbita: serve a chi vuole muoversi con lei.
    pub fn position(&self) -> i32 {
        self.at
    }

    /// Strada fatta in tutto, per lo sfondo: cambia solo quando un pollice la gira.
    pub fn travel(&self) -> i32 {
        self.before.wrapping_add(self.at)
    }

    pub fn moving(&self) -> bool {
        self.grip.is_some() || self.at != self.target
    }

    /// Gira davvero, non si sta solo posando sul corpo dove si ferma: un tocco adesso la fermerebbe a metà.
    pub fn spinning(&self) -> bool {
        self.grip.is_some() || (self.at - self.target).abs() > ONE / 2
    }

    /// Un corpo più in là (`1`, giù) o più in qua (`-1`, su), senza uscire dai capi.
    pub fn step(&mut self, by: i8) {
        let to = (self.nearest(self.target) as i32 + by as i32).clamp(0, (self.count - 1).max(0));
        (self.grip, self.target) = (None, to * ONE);
    }

    pub fn turn_to(&mut self, i: usize) {
        self.target = i as i32 * ONE;
    }

    /// Ci arriva subito.
    pub fn settle(&mut self) {
        (self.grip, self.at) = (None, self.target);
    }

    pub fn grab(&mut self, y: i32, now: u64) {
        self.grip = Some((self.at, y));
        (self.speed, self.last) = (0, (now, y));
    }

    pub fn drag(&mut self, y: i32, now: u64) {
        let Some((at, from)) = self.grip else { return };
        let dt = now.saturating_sub(self.last.0).clamp(1_000, 100_000) as i64;
        let speed = ((y - self.last.1) as i64 * 1_000_000 / dt) as i32;
        // Media col passato: una lettura sola del touch può ballare.
        self.speed = (self.speed + speed) / 2;
        self.last = (now, y);
        let to = at - (y - from) * (ONE / PITCH);
        // Oltre i capi l'orbita resiste.
        let end = (self.count - 1).max(0) * ONE;
        self.at = if to < 0 {
            to / 3
        } else if to > end {
            end + (to - end) / 3
        } else {
            to
        };
    }

    /// Il pollice la lascia: prosegue per inerzia e si ferma su un corpo.
    pub fn release(&mut self, now: u64) {
        if self.grip.take().is_some() {
            let still = now.saturating_sub(self.last.0) > 60_000;
            let speed = if still { 0 } else { self.speed.clamp(-4_000, 4_000) };
            let ahead = speed * 16 / PITCH * (ONE / 16) / 1000 * 140;
            self.target = self.nearest(self.at.saturating_sub(ahead)) as i32 * ONE;
        }
    }

    /// Porta l'orbita all'istante `now`. `true` se si è mossa.
    pub fn advance(&mut self, now: u64) -> bool {
        let dt = (now.saturating_sub(core::mem::replace(&mut self.tick, now)) as i64).min(40_000);
        let before = self.at;
        if self.grip.is_none() {
            self.at = ease(self.at, self.target, dt, 24);
        }
        before != self.at
    }

    /// Dove sta il corpo `i`.
    pub fn body(&self, i: usize) -> Body {
        let off = i as i32 * ONE - self.at;
        let near = (ONE - off.abs()).max(0) >> 8;
        // Parte e arriva con dolcezza: 3n² - 2n³.
        let focus = (near * near * (3 * 256 - 2 * near)) >> 16;
        let (x, y) = self.point(off, RADIUS);
        Body { circle: Circle { x, y, r: BODY * 16 }, focus }
    }

    /// Il punto dell'orbita di raggio `r` pixel che sta a `off` dal fuoco.
    pub fn point(&self, off: i32, r: i32) -> (i32, i32) {
        let angle = (((off >> 4) * STEP) >> 12).clamp(-1023, 1023);
        let (cos, sin) = (sin(angle + 1024), sin(angle));
        let x = PIVOT.0 * 16 + ((r * 16 * (cos >> 3)) >> 12);
        let x = if self.side == Side::Left { x } else { SCREEN_W as i32 * 16 - x };
        (x, PIVOT.1 * 16 + ((r * 16 * (sin >> 3)) >> 12))
    }

    /// Il corpo sotto il dito: il più vicino, fino a [`REACH`] pixel dal suo centro.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.count as usize)
            .map(|i| {
                let c = self.body(i).circle;
                let (dx, dy) = ((x * 16 - c.x) as i64, (y * 16 - c.y) as i64);
                (dx * dx + dy * dy, i)
            })
            .filter(|&(d, _)| d < (REACH as i64 * 16).pow(2))
            .min()
            .map(|(_, i)| i)
    }
}

/// Un passo verso `to`, di una frazione che dipende dal tempo. Sotto `least` ci arriva e si ferma.
fn ease(from: i32, to: i32, dt: i64, least: i32) -> i32 {
    let left = (to - from) as i64;
    let step = left * dt / (SETTLE_US + dt / 2);
    if left.abs() <= least as i64 || step == 0 && dt > 0 { to } else { from + step as i32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: u64 = 16_934;

    fn settle(o: &mut Orbit, now: &mut u64) -> usize {
        let mut frames = 0;
        while o.moving() {
            *now += FRAME;
            o.advance(*now);
            frames += 1;
            assert!(frames < 120, "non si ferma");
        }
        frames
    }

    #[test]
    fn sines_are_right() {
        for a in -5000..5000 {
            let want = (a as f64 * std::f64::consts::PI / 2048.0).sin() * 32768.0;
            assert!((sin(a) as f64 - want).abs() <= 1.5, "{a}");
        }
    }

    #[test]
    fn it_always_stops_on_a_body() {
        let mut now = 1_000_000;
        let mut o = Orbit::new(Side::Left);
        for count in [1usize, 2, 6, 12] {
            for (speed, hold) in [(0, 0), (5, 0), (40, 0), (-40, 0), (-200, 0), (200, 0), (30, 100_000)] {
                o.load(count, count / 2);
                let mut y = 300;
                o.grab(y, now);
                for _ in 0..8 {
                    now += FRAME;
                    y += speed;
                    o.drag(y, now);
                    o.advance(now);
                }
                now += hold;
                o.release(now);
                settle(&mut o, &mut now);
                assert_eq!(o.position() % ONE, 0);
                assert!(o.position() >= 0 && o.position() <= (count as i32 - 1) * ONE);
            }
        }
    }

    #[test]
    fn a_flick_goes_further_than_a_slow_drag_of_the_same_length() {
        let travel = |frames: i32| {
            let (mut o, mut now) = (Orbit::new(Side::Left), 0);
            o.load(12, 6);
            o.grab(400, now);
            for i in 1..=frames {
                now += FRAME;
                o.drag(400 - 160 * i / frames, now);
            }
            o.release(now + 1000);
            settle(&mut o, &mut now);
            o.focus()
        };
        assert_eq!(travel(40), 7);
        assert!(travel(4) > 7);
    }

    #[test]
    fn the_two_sides_mirror_and_the_focus_is_under_the_thumb() {
        let (mut l, mut r) = (Orbit::new(Side::Left), Orbit::new(Side::Right));
        l.load(5, 2);
        r.load(5, 2);
        for i in 0..5 {
            let (a, b) = (l.body(i).circle, r.body(i).circle);
            assert_eq!((a.x + b.x, a.y, a.r), (1024 * 16, b.y, b.r));
        }
        let c = l.body(2).circle;
        assert!((c.x / 16 - 236).abs() <= 1 && c.y / 16 == PIVOT.1 && c.r == BODY * 16);
        assert_eq!(l.hit(236, 300), Some(2));
        assert_eq!(l.hit(512, 260), None);
        // I vicini non si toccano tra loro, in nessun momento della rotazione.
        for at in (0..4 * ONE).step_by(997) {
            l.at = at;
            for i in 0..4 {
                let (a, b) = (l.body(i).circle, l.body(i + 1).circle);
                let d = (((a.x - b.x) as f64).powi(2) + ((a.y - b.y) as f64).powi(2)).sqrt();
                // Oltre i due vicini stanno fuori dallo schermo.
                if a.x + a.r > 0 && b.x + b.r > 0 {
                    assert!(d > (a.r + b.r) as f64 + 16.0, "a {at}: {i} tocca il vicino");
                }
            }
        }
    }
}
