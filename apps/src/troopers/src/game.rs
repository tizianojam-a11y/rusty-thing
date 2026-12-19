//! Le regole, senza schermo: si avanza a passi di [`STEP`] e si guarda che cosa c'è.
//!
//! Un cannone al centro, elicotteri che lasciano paracadutisti, jet che sganciano bombe. Quattro uomini a terra dallo stesso
//! lato si arrampicano sul cannone e lo fanno saltare. Ogni colpo costa un punto: sparare a caso non conviene.

use alloc::vec::Vec;

pub const W: f32 = 1024.0;
/// Dove comincia il terreno.
pub const GROUND: f32 = 544.0;
/// Il perno della canna.
pub const PIVOT: (f32, f32) = (W / 2.0, 478.0);
pub const BARREL: f32 = 46.0;
/// Metà larghezza della base del cannone, e quanto è alta.
pub const BASE: (f32, f32) = (44.0, 44.0);
/// Di quanto si piega la canna da ogni lato: 90 gradi sono a terra.
pub const TILT: f32 = 1.45;
/// Un passo, in secondi e in microsecondi.
pub const STEP: f32 = 1.0 / 60.0;
pub const STEP_US: u64 = 16_667;
/// Quanti a terra dallo stesso lato bastano.
pub const SQUAD: usize = 4;

const TURN: f32 = 3.4;
const BULLET: f32 = 640.0;
/// Passi fra un colpo e l'altro.
const RELOAD: u32 = 9;
const BULLETS: usize = 12;
const PUFFS: usize = 90;
/// Lontano dal cannone almeno così: nessuno gli cade in testa.
const CLEAR: f32 = 100.0;

pub const HELI: (f32, f32) = (64.0, 28.0);
pub const JET: (f32, f32) = (64.0, 22.0);
pub const MAN: (f32, f32) = (16.0, 24.0);
pub const CHUTE: (f32, f32) = (32.0, 22.0);
pub const BOMB: (f32, f32) = (10.0, 22.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Shot,
    Blast,
    Scream,
    Landed,
    Wave,
    Over,
}

#[derive(Clone, Copy, Debug)]
pub struct Bullet {
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
}

impl Bullet {
    /// Gli ultimi `long` pixel di strada.
    pub fn tail(&self, long: f32) -> (f32, f32) {
        (self.vx * long / BULLET, self.vy * long / BULLET)
    }
}

/// Un elicottero, o un jet. `x` e `y` sono il centro.
#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub jet: bool,
    /// Dove lascia ciò che porta; negativo quando non ha più niente.
    drop: [f32; 2],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fall {
    /// Appena uscito, il paracadute è ancora chiuso.
    Free,
    Open,
    /// Gliel'hanno bucato.
    Torn,
    Landed,
    /// Corre al cannone: quale punto della strada, e quanto aspetta prima di partire.
    Storm { leg: u8, wait: u16 },
}

/// Un uomo. `x` è il centro, `y` i piedi.
#[derive(Clone, Copy, Debug)]
pub struct Man {
    pub x: f32,
    pub y: f32,
    pub vy: f32,
    pub fall: Fall,
    opens: f32,
    /// Il posto nella squadra, quando corre.
    place: u8,
}

impl Man {
    pub fn left(&self) -> bool {
        self.x < W / 2.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Bomb {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
}

/// Punti presi: si vedono salire da dove sono stati presi.
#[derive(Clone, Copy, Debug)]
pub struct Gain {
    pub x: f32,
    pub y: f32,
    pub points: u32,
    /// Passi da quando sono stati presi.
    pub age: u16,
}

/// Passi in cui si vedono i punti presi: poco meno di un secondo.
pub const GAIN_STEPS: u16 = 50;

/// Una scintilla, un pezzo di lamiera, uno sbuffo.
#[derive(Clone, Copy, Debug)]
pub struct Puff {
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    /// Passi che le restano, e quanti ne aveva.
    pub left: u16,
    pub whole: u16,
    pub heavy: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Play,
    /// La squadra è completa: il cannone non può più fare niente.
    Storm,
    /// Saltato in aria.
    Over,
}

/// Che cosa vuole chi gioca.
#[derive(Clone, Copy, Default, Debug)]
pub struct Wish {
    /// Dove punta il dito. Vince sulla levetta.
    pub aim: Option<(f32, f32)>,
    /// Da -1 (sinistra) a 1 (destra).
    pub turn: f32,
    pub fire: bool,
}

pub struct Game {
    pub angle: f32,
    pub score: u32,
    pub wave: u32,
    /// Passi da quando è cominciata l'ondata.
    pub wave_age: u32,
    pub phase: Phase,
    /// Passi da quando la fase è cominciata.
    pub age: u32,
    pub bullets: Vec<Bullet>,
    pub planes: Vec<Plane>,
    pub men: Vec<Man>,
    pub bombs: Vec<Bomb>,
    pub puffs: Vec<Puff>,
    pub gains: Vec<Gain>,
    pub events: Vec<Event>,
    reload: u32,
    /// Quanti elicotteri, poi quanti jet, devono ancora arrivare.
    waiting: (u32, u32),
    /// Passi al prossimo.
    next: u32,
    dice: u32,
}

/// Seno con errore sotto 0,0002, in singola precisione: in doppia il chip la deve imitare.
pub fn sin(x: f32) -> f32 {
    use core::f32::consts::{FRAC_PI_2, PI, TAU};
    let turns = x / TAU;
    let mut a = (turns - (turns + if turns < 0.0 { -0.5 } else { 0.5 }) as i32 as f32) * TAU;
    if a > FRAC_PI_2 {
        a = PI - a;
    } else if a < -FRAC_PI_2 {
        a = -PI - a;
    }
    let a2 = a * a;
    a * (1.0 - a2 / 6.0 * (1.0 - a2 / 20.0 * (1.0 - a2 / 42.0)))
}

pub fn cos(x: f32) -> f32 {
    sin(x + core::f32::consts::FRAC_PI_2)
}

fn near(a: f32, b: f32, reach: f32) -> bool {
    (a - b).abs() < reach
}

impl Game {
    pub fn new(seed: u32) -> Self {
        let mut g = Self {
            angle: 0.0,
            score: 0,
            wave: 0,
            wave_age: 0,
            phase: Phase::Play,
            age: 0,
            bullets: Vec::with_capacity(BULLETS),
            planes: Vec::with_capacity(16),
            men: Vec::with_capacity(64),
            bombs: Vec::with_capacity(16),
            gains: Vec::with_capacity(16),
            puffs: Vec::with_capacity(PUFFS),
            events: Vec::with_capacity(16),
            reload: 0,
            waiting: (0, 0),
            next: 60,
            dice: seed | 1,
        };
        g.new_wave();
        g
    }

    /// Ha appena sparato.
    pub fn flash(&self) -> bool {
        self.reload + 3 > RELOAD
    }

    fn roll(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        (self.dice >> 8) as f32 / (1 << 24) as f32
    }

    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.roll()
    }

    fn new_wave(&mut self) {
        (self.wave, self.wave_age) = (self.wave + 1, 0);
        self.waiting = (6 + 2 * self.wave.min(10), if self.wave == 1 { 0 } else { 1 + self.wave.min(6) });
        self.next = 90;
        self.events.push(Event::Wave);
    }

    /// Quanti sono a terra, a sinistra e a destra.
    pub fn landed(&self) -> (usize, usize) {
        let there = self.men.iter().filter(|m| m.fall == Fall::Landed);
        let left = there.clone().filter(|m| m.left()).count();
        (left, there.count() - left)
    }

    /// Un passo. Gli eventi sono quelli di questo passo.
    pub fn step(&mut self, wish: Wish) {
        self.events.clear();
        self.age += 1;
        self.wave_age += 1;
        if self.phase == Phase::Play {
            self.gun(wish);
            self.arrivals();
        }
        self.fly();
        self.drop();
        if self.phase != Phase::Over {
            self.hits();
        }
        for p in &mut self.puffs {
            p.vy += if p.heavy { 420.0 } else { 30.0 } * STEP;
            (p.x, p.y, p.left) = (p.x + p.vx * STEP, p.y + p.vy * STEP, p.left - 1);
        }
        self.puffs.retain(|p| p.left > 0 && p.y < GROUND + 4.0);
        for g in &mut self.gains {
            (g.age, g.y) = (g.age + 1, g.y - 0.6);
        }
        self.gains.retain(|g| g.age < GAIN_STEPS);
    }

    fn gain(&mut self, x: f32, y: f32, points: u32) {
        self.score += points;
        if points > 0 && self.gains.len() < self.gains.capacity() {
            self.gains.push(Gain { x, y, points, age: 0 });
        }
    }

    fn gun(&mut self, wish: Wish) {
        let most = TURN * STEP;
        let turn = match wish.aim {
            Some((x, y)) => {
                // Sotto il perno si tiene il lato, con la canna bassa.
                let (dx, up) = (x - PIVOT.0, (PIVOT.1 - y).max(1.0));
                (libm::atan2f(dx, up) - self.angle).clamp(-most, most)
            }
            None => wish.turn.clamp(-1.0, 1.0) * most * 0.8,
        };
        self.angle = (self.angle + turn).clamp(-TILT, TILT);
        self.reload = self.reload.saturating_sub(1);
        if wish.fire && self.reload == 0 && self.bullets.len() < BULLETS {
            let (s, c) = (sin(self.angle), cos(self.angle));
            self.bullets.push(Bullet { x: PIVOT.0 + s * BARREL, y: PIVOT.1 - c * BARREL, vx: s * BULLET, vy: -c * BULLET });
            self.reload = RELOAD;
            self.score = self.score.saturating_sub(1);
            self.events.push(Event::Shot);
        }
    }

    fn arrivals(&mut self) {
        if self.waiting == (0, 0) {
            // L'ondata finisce quando il cielo è vuoto.
            if self.planes.is_empty() && self.bombs.is_empty() && self.men.iter().all(|m| m.fall == Fall::Landed) {
                self.new_wave();
            }
            return;
        }
        self.next = self.next.saturating_sub(1);
        if self.next > 0 {
            return;
        }
        let hard = self.wave.min(12) as f32;
        let right = self.roll() < 0.5;
        let way = if right { 1.0 } else { -1.0 };
        let x = if right { -40.0 } else { W + 40.0 };
        if self.waiting.0 > 0 {
            self.waiting.0 -= 1;
            // Due quote, una per verso: non si scontrano mai.
            let y = if right { 84.0 } else { 126.0 };
            let speed = self.between(105.0, 125.0) + hard * 9.0;
            let mut drop = [-1.0; 2];
            let load = if self.roll() < 0.25 + hard * 0.05 { 2 } else { 1 };
            for d in &mut drop[..load] {
                let side = self.between(CLEAR, W / 2.0 - 30.0);
                *d = W / 2.0 + if self.roll() < 0.5 { -side } else { side };
            }
            self.planes.push(Plane { x, y, vx: way * speed, jet: false, drop });
            let pause = self.between(70.0, 130.0) - hard * 5.0;
            self.next = if self.waiting.0 == 0 { 260 } else { pause.max(26.0) as u32 };
        } else {
            self.waiting.1 -= 1;
            let speed = 250.0 + hard * 12.0;
            let before = self.between(190.0, 330.0);
            self.planes.push(Plane { x, y: 70.0, vx: way * speed, jet: true, drop: [W / 2.0 - way * before, -1.0] });
            self.next = (110.0 - hard * 5.0) as u32;
        }
    }

    fn fly(&mut self) {
        for b in &mut self.bullets {
            (b.x, b.y) = (b.x + b.vx * STEP, b.y + b.vy * STEP);
        }
        self.bullets.retain(|b| b.x > -8.0 && b.x < W + 8.0 && b.y > 30.0 && b.y < GROUND);
        let calm = self.phase != Phase::Play;
        let (men, bombs) = (&mut self.men, &mut self.bombs);
        for p in &mut self.planes {
            let from = p.x;
            p.x += p.vx * STEP;
            for d in &mut p.drop {
                if *d >= 0.0 && (from - *d) * (p.x - *d) <= 0.0 {
                    if !calm && p.jet {
                        // Cade dritta sul cannone, e ci mette sempre lo stesso tempo.
                        let time = 2.1;
                        bombs.push(Bomb { x: p.x, y: p.y + 14.0, vx: (W / 2.0 - p.x) / time, vy: (PIVOT.1 - p.y) / time - 60.0 * time });
                    } else if !calm {
                        men.push(Man { x: *d, y: p.y + 30.0, vy: 40.0, fall: Fall::Free, opens: p.y + 85.0, place: 0 });
                    }
                    *d = -1.0;
                }
            }
        }
        self.planes.retain(|p| p.x > -60.0 && p.x < W + 60.0);
    }

    fn drop(&mut self) {
        let slow = 52.0 + self.wave.min(12) as f32 * 4.0;
        let mut crushed = Vec::new();
        for m in &mut self.men {
            match m.fall {
                Fall::Free => {
                    m.vy += 260.0 * STEP;
                    if m.y >= m.opens {
                        (m.fall, m.vy) = (Fall::Open, slow);
                    }
                }
                Fall::Torn => m.vy += 520.0 * STEP,
                _ => {}
            }
            if matches!(m.fall, Fall::Free | Fall::Open | Fall::Torn) {
                m.y += m.vy * STEP;
                if m.y >= GROUND {
                    m.y = GROUND;
                    if m.fall == Fall::Open {
                        (m.fall, m.vy) = (Fall::Landed, 0.0);
                        self.events.push(Event::Landed);
                    } else {
                        crushed.push(m.x);
                    }
                }
            }
        }
        for x in crushed {
            // Chi cade senza paracadute si porta via anche chi gli sta sotto.
            let mut gone = 0;
            self.men.retain(|m| {
                let hit = m.y == GROUND && !matches!(m.fall, Fall::Open | Fall::Storm { .. }) && near(m.x, x, if m.fall == Fall::Landed { 18.0 } else { 0.5 });
                gone += hit as u32;
                !hit
            });
            self.gain(x, GROUND - 40.0, 5 * gone.saturating_sub(1));
            self.burst(x, GROUND - 6.0, 8, 70.0, false);
        }
        let mut blown = None;
        for b in &mut self.bombs {
            b.vy += 120.0 * STEP;
            (b.x, b.y) = (b.x + b.vx * STEP, b.y + b.vy * STEP);
            if near(b.x, W / 2.0, BASE.0) && b.y > PIVOT.1 - 8.0 || b.y > GROUND {
                blown = Some((b.x, b.y));
            }
        }
        if let Some((x, y)) = blown {
            self.bombs.retain(|b| b.y < y);
            self.blast(x, y);
            if self.phase != Phase::Over && near(x, W / 2.0, BASE.0) {
                self.lose();
            }
        }
        if self.phase == Phase::Play {
            let (left, right) = self.landed();
            if left >= SQUAD || right >= SQUAD {
                self.storm(left >= SQUAD);
            }
        } else if self.phase == Phase::Storm {
            self.climb();
        }
    }

    /// I quattro più vicini si mettono in fila e partono.
    fn storm(&mut self, left: bool) {
        (self.phase, self.age) = (Phase::Storm, 0);
        let mut squad: Vec<usize> = (0..self.men.len()).filter(|&i| self.men[i].fall == Fall::Landed && self.men[i].left() == left).collect();
        let far = |m: &Man| (m.x - W / 2.0).abs();
        squad.sort_by(|&a, &b| far(&self.men[a]).total_cmp(&far(&self.men[b])));
        for (place, i) in squad.into_iter().take(SQUAD).enumerate() {
            self.men[i].place = place as u8;
            self.men[i].fall = Fall::Storm { leg: 0, wait: place as u16 * 70 };
        }
    }

    /// Dove passa chi ha quel posto: distanza dal centro del cannone, e altezza. Due fanno da scala, uno ci sale sopra, e
    /// l'ultimo arriva in cima.
    fn road(place: u8) -> &'static [(f32, f32)] {
        const A: f32 = BASE.0 + 10.0;
        const B: f32 = A + 18.0;
        const H: f32 = MAN.1;
        match place {
            0 => &[(A, 0.0)],
            1 => &[(B, 0.0)],
            2 => &[(B + 16.0, 0.0), (B, H), (A, H)],
            _ => &[(B + 16.0, 0.0), (B, H), (A, 2.0 * H), (BASE.0 - 12.0, 2.0 * H - 2.0), (14.0, 2.0 * H - 2.0)],
        }
    }

    fn climb(&mut self) {
        let mut top = false;
        for m in &mut self.men {
            let Fall::Storm { leg, wait } = &mut m.fall else { continue };
            if *wait > 0 {
                *wait -= 1;
                continue;
            }
            let road = Self::road(m.place);
            let Some(&(far, high)) = road.get(*leg as usize) else {
                top |= m.place as usize == SQUAD - 1;
                continue;
            };
            let side = if m.x < W / 2.0 { -1.0 } else { 1.0 };
            let (dx, dy) = (W / 2.0 + side * far - m.x, GROUND - high - m.y);
            let pace = 130.0 * STEP;
            if dx.abs() <= pace && dy.abs() <= pace {
                (m.x, m.y, *leg) = (m.x + dx, m.y + dy, *leg + 1);
            } else {
                // Prima ci si arrampica, poi si cammina.
                m.y += dy.clamp(-pace, pace) * 0.7;
                m.x += dx.clamp(-pace, pace) * if dy.abs() > pace { 0.35 } else { 1.0 };
            }
        }
        if top {
            self.lose();
        }
    }

    fn lose(&mut self) {
        (self.phase, self.age) = (Phase::Over, 0);
        self.events.push(Event::Over);
        self.burst(W / 2.0, PIVOT.1, 34, 330.0, true);
        self.burst(W / 2.0, PIVOT.1, 22, 160.0, false);
        // Chi gli stava addosso salta con lui.
        self.men.retain(|m| !near(m.x, W / 2.0, BASE.0 + 40.0));
    }

    fn blast(&mut self, x: f32, y: f32) {
        self.events.push(Event::Blast);
        self.burst(x, y, 12, 190.0, true);
        self.burst(x, y, 8, 80.0, false);
    }

    fn burst(&mut self, x: f32, y: f32, n: usize, speed: f32, heavy: bool) {
        for _ in 0..n.min(PUFFS - self.puffs.len()) {
            let (a, v) = (self.between(0.0, core::f32::consts::TAU), self.between(0.2, 1.0) * speed);
            let left = self.between(18.0, 52.0) as u16;
            self.puffs.push(Puff { x, y, vx: sin(a) * v, vy: cos(a) * v - speed * 0.3, left, whole: left, heavy });
        }
    }

    fn hits(&mut self) {
        let mut i = 0;
        while i < self.bullets.len() {
            let Bullet { x, y, .. } = self.bullets[i];
            if self.hit(x, y) {
                self.bullets.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// Un colpo è arrivato qui. Dice se ha preso qualcosa.
    fn hit(&mut self, x: f32, y: f32) -> bool {
        // Un colpo fa undici pixel a passo: il margine copre lo spazio fra due passi.
        const M: f32 = 4.0;
        if let Some(i) = self.planes.iter().position(|p| {
            let size = if p.jet { JET } else { HELI };
            near(p.x, x, size.0 / 2.0 + M) && near(p.y, y, size.1 / 2.0 + M)
        }) {
            let p = self.planes.swap_remove(i);
            self.gain(p.x, p.y, if p.jet { 15 } else { 10 });
            self.blast(p.x, p.y);
            return true;
        }
        if let Some(i) = self.bombs.iter().position(|b| near(b.x, x, BOMB.0 / 2.0 + M + 3.0) && near(b.y, y, BOMB.1 / 2.0 + M)) {
            let b = self.bombs.swap_remove(i);
            self.gain(b.x, b.y, 30);
            self.blast(b.x, b.y);
            return true;
        }
        for i in 0..self.men.len() {
            let m = self.men[i];
            if !matches!(m.fall, Fall::Free | Fall::Open | Fall::Torn) {
                continue;
            }
            if near(m.x, x, MAN.0 / 2.0 + M) && near(m.y - MAN.1 / 2.0, y, MAN.1 / 2.0 + M) {
                self.men.swap_remove(i);
                self.gain(m.x, m.y - MAN.1, 5);
                self.burst(m.x, m.y - 12.0, 8, 90.0, false);
                self.events.push(Event::Scream);
                return true;
            }
            if m.fall == Fall::Open && near(m.x, x, CHUTE.0 / 2.0 + M) && near(m.y - MAN.1 - CHUTE.1 / 2.0, y, CHUTE.1 / 2.0 + M) {
                (self.men[i].fall, self.men[i].vy) = (Fall::Torn, 120.0);
                self.gain(m.x, m.y - MAN.1 - CHUTE.1, 5);
                self.events.push(Event::Scream);
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDLE: Wish = Wish { aim: None, turn: 0.0, fire: false };

    fn quiet() -> Game {
        let mut g = Game::new(1);
        g.waiting = (1, 0);
        g.next = u32::MAX;
        g
    }

    fn man(x: f32, y: f32, fall: Fall) -> Man {
        Man { x, y, vy: 60.0, fall, opens: 0.0, place: 0 }
    }

    #[test]
    fn i_punti_presi_si_vedono_e_poi_spariscono() {
        let mut g = quiet();
        g.planes.push(Plane { x: 300.0, y: 120.0, vx: 0.0, jet: false, drop: [-1.0; 2] });
        assert!(g.hit(300.0, 120.0));
        assert_eq!((g.score, g.gains.len(), g.gains[0].points), (10, 1, 10));
        for _ in 0..GAIN_STEPS {
            g.step(IDLE);
        }
        assert!(g.gains.is_empty(), "dopo un po' spariscono");
    }

    #[test]
    fn l_ondata_nuova_riparte_da_zero() {
        let mut g = quiet();
        g.step(IDLE);
        assert_eq!((g.wave, g.wave_age), (1, 1));
        g.new_wave();
        assert_eq!((g.wave, g.wave_age), (2, 0));
    }

    #[test]
    fn i_colpi_vanno_dove_si_punta() {
        for (x, y) in [(512.0, 100.0), (100.0, 120.0), (900.0, 300.0), (40.0, 590.0)] {
            let mut g = quiet();
            for _ in 0..60 {
                g.step(Wish { aim: Some((x, y)), ..IDLE });
            }
            let (dx, dy) = (x - PIVOT.0, PIVOT.1 - y);
            let want = libm::atan2f(dx, dy.max(1.0)).clamp(-TILT, TILT);
            assert!((g.angle - want).abs() < 0.01, "{x} {y}: {} invece di {want}", g.angle);
        }
        let mut g = quiet();
        g.score = 10;
        g.step(Wish { fire: true, ..IDLE });
        assert_eq!((g.bullets.len(), g.score), (1, 9));
        for _ in 0..60 {
            g.step(IDLE);
        }
        assert!(g.bullets.is_empty() || g.bullets[0].x == 512.0);
    }

    #[test]
    fn quattro_da_un_lato_fanno_saltare_il_cannone() {
        let mut g = quiet();
        g.men = (0..3).map(|i| man(200.0 + 60.0 * i as f32, GROUND, Fall::Landed)).collect();
        g.men.extend((0..3).map(|i| man(700.0 + 60.0 * i as f32, GROUND, Fall::Landed)));
        g.step(IDLE);
        assert_eq!((g.phase, g.landed()), (Phase::Play, (3, 3)));
        g.men.push(man(40.0, GROUND - 1.0, Fall::Open));
        g.step(IDLE);
        assert_eq!(g.phase, Phase::Storm);
        let angle = g.angle;
        let mut steps = 0;
        while g.phase == Phase::Storm {
            g.step(Wish { aim: Some((0.0, 0.0)), turn: 1.0, fire: true });
            steps += 1;
            assert!(steps < 1500, "non arrivano mai");
        }
        assert!(g.angle == angle && g.bullets.is_empty(), "con la squadra addosso non si spara");
        assert_eq!((g.phase, g.landed().1), (Phase::Over, 3));
        assert!(steps > 200, "troppo in fretta per vederli: {steps}");
    }

    #[test]
    fn chi_perde_il_paracadute_cade_sugli_altri() {
        let mut g = quiet();
        g.men = alloc::vec![man(300.0, 300.0, Fall::Open), man(310.0, GROUND, Fall::Landed), man(400.0, GROUND, Fall::Landed)];
        assert!(g.hit(300.0, 300.0 - MAN.1 - 10.0));
        assert_eq!((g.men[0].fall, g.score), (Fall::Torn, 5));
        for _ in 0..200 {
            g.step(IDLE);
        }
        assert_eq!((g.men.len(), g.men[0].x, g.score), (1, 400.0, 10));
    }

    #[test]
    fn la_bomba_colpisce_se_non_la_si_ferma() {
        let drop = |g: &mut Game| {
            g.planes.push(Plane { x: 200.0, y: 70.0, vx: 260.0, jet: true, drop: [260.0, -1.0] });
            while g.bombs.is_empty() {
                g.step(IDLE);
            }
        };
        let mut g = quiet();
        drop(&mut g);
        for _ in 0..200 {
            g.step(IDLE);
        }
        assert_eq!(g.phase, Phase::Over);
        let mut g = quiet();
        drop(&mut g);
        let b = g.bombs[0];
        assert!(g.hit(b.x, b.y));
        for _ in 0..200 {
            g.step(IDLE);
        }
        assert_eq!((g.phase, g.score), (Phase::Play, 30));
    }

    /// Chi mira bene dura; chi non fa niente perde. E la memoria non cresce.
    #[test]
    fn una_partita_intera() {
        let play = |seed, skill: bool| {
            let mut g = Game::new(seed);
            let mut steps = 0u32;
            while g.phase != Phase::Over && steps < 60 * 60 * 5 {
                let mark = g
                    .bombs
                    .iter()
                    .map(|b| (b.x, b.y, b.vx, b.vy))
                    .chain(g.men.iter().filter(|m| matches!(m.fall, Fall::Open)).map(|m| (m.x, m.y - 12.0, 0.0, m.vy)))
                    .chain(g.planes.iter().map(|p| (p.x, p.y, p.vx, 0.0)))
                    .next();
                let wish = match mark.filter(|_| skill) {
                    Some((x, y, vx, vy)) => {
                        let time = rusty_math::hypotf(x - PIVOT.0, y - PIVOT.1) / BULLET;
                        Wish { aim: Some((x + vx * time, y + vy * time)), turn: 0.0, fire: true }
                    }
                    None => IDLE,
                };
                g.step(wish);
                steps += 1;
                assert!(g.bullets.len() <= BULLETS && g.puffs.len() <= PUFFS && g.men.len() < 64 && g.planes.len() < 16);
                assert!(g.men.iter().all(|m| m.y <= GROUND && m.x > 0.0 && m.x < W));
            }
            (steps / 60, g.wave, g.score)
        };
        for seed in 1..8 {
            let (lazy, good) = (play(seed * 7919, false), play(seed * 7919, true));
            std::println!("seme {seed}: fermo {lazy:?}, bravo {good:?} (secondi, ondata, punti)");
            assert!(lazy.0 < 120 && lazy.2 == 0, "fermo si perde");
            assert!(good.0 > lazy.0 && good.2 > 50, "{good:?}");
        }
    }
}
