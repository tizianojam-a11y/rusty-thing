//! Le regole di Rusty-Cat, a passi fissi di 1/60 di secondo. Il gatto corre da solo verso destra lungo un vicolo senza
//! fine; si salta (tenendo premuto si salta più in alto) e in aria si può saltare una seconda volta. Bidoni, casse e
//! steccati si scavalcano o ci si sale sopra; i balconi si prendono da sotto; i cani fanno male, ma saltandoci in testa
//! scappano in avanti a gambe levate e vanno a sbattere contro il primo ostacolo; nei tombini aperti si cade. Pesci e topi danno punti, il pesce d'oro una vita.
//!
//! Tre livelli, ognuno più difficile: la velocità sale fino al massimo del livello e lì resta, poi c'è un tratto vuoto e il
//! traguardo. Dopo il terzo il gatto è a casa.
//!
//! Le coordinate sono quelle del vicolo: x cresce verso destra senza fine, y verso il basso come sullo schermo.

use alloc::vec::Vec;
use rusty_fx::Dice;

pub const STEP_US: u64 = 16_667;
/// Il marciapiede: ci stanno i piedi del gatto.
pub const GROUND: f32 = 508.0;
/// Dove sta il gatto sullo schermo, sempre.
pub const CAT_X: f32 = 210.0;
/// Il corpo del gatto, per gli urti: mezza larghezza e altezza. Un po' meno del disegno, perché sia giusto.
pub const CAT_HALF: f32 = 22.0;
pub const CAT_H: f32 = 44.0;
pub const MOST_LIVES: u8 = 9;
const GRAVITY: f32 = 0.62;
/// Finché si tiene premuto, salendo, la gravità è più leggera: il salto è più alto.
const FLOAT: f32 = 0.30;
const FLOAT_STEPS: u16 = 18;
const JUMP: f32 = -11.6;
const DOUBLE: f32 = -10.2;
const BOUNCE: f32 = -10.5;
/// Passi in cui, dopo un colpo, niente fa male.
const SAFE_STEPS: u16 = 110;
/// Il cane si prende in testa se, cadendo, i piedi sono al più tanto sotto la sua cima.
const STOMP: f32 = 24.0;
/// Passi in cui il cane resta schiacciato, prima di scappare.
pub const FLAT_STEPS: u32 = 10;
/// Quanto il cane che scappa va più veloce del vicolo.
const DASH: f32 = 7.0;

/// Un livello: quanto è lungo, la velocità all'inizio e quella massima, quanto è difficile all'inizio e alla fine (da 0 a
/// 1), e quanto spazio resta fra un gruppo di ostacoli e l'altro (1 come nel primo).
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub length: f32,
    pub start: f32,
    pub top: f32,
    pub hard: (f32, f32),
    pub room: f32,
    /// Lo scenario: 0 il vicolo, 1 i tetti, 2 il porto.
    pub world: u8,
}

/// Gli scenari, che si alternano a ogni livello.
pub const WORLDS: usize = 3;

/// Il livello `i` (da 0): ogni livello è un poco più difficile di quello prima, e cambia scenario.
const fn level(i: usize) -> Level {
    let k = i as f32;
    Level { length: 24_000.0 + 1_500.0 * k, start: 5.2 + 0.15 * k, top: 6.8 + 0.175 * k, hard: (0.1 * k, 0.3 + 0.0875 * k), room: 1.0 - 0.025 * k, world: (i % WORLDS) as u8 }
}

/// La velocità non passa mai 8,2 punti a passo: oltre, lo scorrimento diventa troppo da seguire con gli occhi. La
/// difficoltà sale con ostacoli più fitti e più cattivi.
/// Nove livelli, tre giri dei tre scenari: vicolo, tetti, porto, poi di nuovo, più in fretta.
pub const LEVELS: [Level; 9] = [level(0), level(1), level(2), level(3), level(4), level(5), level(6), level(7), level(8)];
/// La velocità massima arriva qui, in frazione del livello; il resto si corre a tutta.
const RAMP: f32 = 0.8;
/// Prima del traguardo la strada resta libera per tanto: si arriva in pace.
const CLEAR_RUN: f32 = 900.0;
/// Punti per livello superato, per il numero del livello.
const BONUS: u32 = 250;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Bin,
    Crate,
    Stack,
    Fence,
    /// Un balcone: ci si sale da sotto, ci si ferma sopra.
    Ledge,
    Dog,
    Hole,
    Fish,
    Gold,
    Mouse,
    Lamp,
}

impl Kind {
    /// Larghezza e altezza.
    pub fn size(self) -> (f32, f32) {
        match self {
            Kind::Bin => (44.0, 60.0),
            Kind::Crate => (52.0, 52.0),
            Kind::Stack => (52.0, 104.0),
            Kind::Fence => (28.0, 96.0),
            Kind::Ledge => (160.0, 12.0),
            Kind::Dog => (70.0, 48.0),
            Kind::Hole => (76.0, 10.0),
            Kind::Fish | Kind::Gold => (28.0, 16.0),
            Kind::Mouse => (30.0, 14.0),
            Kind::Lamp => (32.0, 176.0),
        }
    }

    /// Ci si può stare sopra.
    pub fn floor(self) -> bool {
        matches!(self, Kind::Bin | Kind::Crate | Kind::Stack | Kind::Fence | Kind::Ledge)
    }

    /// Urtandolo di lato si perde una vita.
    pub fn solid(self) -> bool {
        matches!(self, Kind::Bin | Kind::Crate | Kind::Stack | Kind::Fence)
    }
}

/// Una cosa del vicolo. `x` è il bordo sinistro, `y` quello in basso.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    pub kind: Kind,
    pub x: f32,
    pub y: f32,
    /// Velocità propria (cani e topi).
    pub vx: f32,
    /// Il cane è scappato, il pesce è preso: non conta più per gli urti.
    pub done: bool,
    pub age: u32,
    /// Il cane: passi da quando gli si è saltati in testa, e da quando ha sbattuto (0 se non ancora).
    pub flee: u32,
    pub crash: u32,
}

impl Thing {
    pub fn new(kind: Kind, x: f32, y: f32) -> Self {
        let vx = match kind {
            Kind::Dog => -2.4,
            Kind::Mouse => 2.6,
            _ => 0.0,
        };
        Self { kind, x, y, vx, done: false, age: 0, flee: 0, crash: 0 }
    }

    pub fn top(&self) -> f32 {
        self.y - self.kind.size().1
    }

    pub fn right(&self) -> f32 {
        self.x + self.kind.size().0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pose {
    Run,
    Rise,
    Fall,
    Hurt,
}

/// Ciò che è successo nell'ultimo passo, per la vista.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Jump { double: bool },
    Land,
    Bonk,
    /// Un pesce, un topo o un cane: dove, e quanti punti.
    Got { kind: Kind, x: f32, y: f32, points: u32 },
    /// Un cane in fuga ha sbattuto contro un ostacolo: dove, nel vicolo.
    Crash { x: f32, y: f32 },
    Life(u8),
    Fell,
    Over,
    /// Il gatto ha passato il traguardo del livello: i punti in più.
    Cleared { bonus: u32 },
}

pub struct Game {
    /// Il livello, da 0.
    pub level: u8,
    /// Quanta strada ha fatto il gatto: è anche dove guarda la telecamera.
    pub dist: f32,
    /// La strada e i piedi al passo prima: il quadro sta fra i due, secondo l'ora in cui si disegna.
    pub before: f32,
    pub y_before: f32,
    /// Ha passato il traguardo.
    pub cleared: bool,
    pub speed: f32,
    /// I piedi del gatto.
    pub y: f32,
    pub vy: f32,
    pub ground: bool,
    jumps: u8,
    float: u16,
    pub lives: u8,
    pub safe: u16,
    pub score: u32,
    pub things: Vec<Thing>,
    next: f32,
    next_lamp: f32,
    dice: Dice,
    pub over: bool,
    pub age: u32,
    /// Passi da quando ha toccato terra: per le orecchie e la coda.
    pub air: u32,
    /// Passi da quando è atterrato, e dal doppio salto: per schiacciarsi e per la capriola.
    pub landed: u32,
    pub flip: u32,
    pub events: Vec<Event>,
    /// Il gatto è caduto in un tombino e sta per risalire.
    sinking: bool,
}

impl Game {
    pub fn new(seed: u32) -> Self {
        Self::start(seed, 0, 3, 0)
    }

    /// Una partita che comincia dal livello `level`, con le vite e i punti portati dal livello prima.
    pub fn start(seed: u32, level: u8, lives: u8, score: u32) -> Self {
        let level = level.min(LEVELS.len() as u8 - 1);
        let mut g = Self {
            level,
            dist: 0.0,
            before: 0.0,
            y_before: GROUND,
            cleared: false,
            speed: LEVELS[level as usize].start,
            y: GROUND,
            vy: 0.0,
            ground: true,
            jumps: 0,
            float: 0,
            lives,
            safe: 0,
            score,
            things: Vec::with_capacity(64),
            next: 900.0,
            next_lamp: 520.0,
            dice: Dice(seed | 1),
            over: false,
            age: 0,
            air: 0,
            landed: 99,
            flip: 99,
            events: Vec::with_capacity(8),
            sinking: false,
        };
        g.fill();
        g
    }

    /// Le regole del livello in corso.
    pub fn rules(&self) -> Level {
        LEVELS[self.level as usize]
    }

    /// Quanta parte del livello è fatta, da 0 a 1.
    pub fn progress(&self) -> f32 {
        (self.dist / self.rules().length).clamp(0.0, 1.0)
    }

    /// Dove sta il gatto nel vicolo.
    pub fn cat_x(&self) -> f32 {
        self.dist + CAT_X
    }

    pub fn pose(&self) -> Pose {
        if self.safe > SAFE_STEPS - 24 {
            Pose::Hurt
        } else if self.ground {
            Pose::Run
        } else if self.vy < 0.0 {
            Pose::Rise
        } else {
            Pose::Fall
        }
    }

    /// Il pavimento sotto il gatto: la cima più alta sotto i piedi, o il marciapiede. Nessuno sopra un tombino.
    pub fn floor(&self) -> Option<f32> {
        let (x, half) = (self.cat_x(), CAT_HALF * 0.6);
        let mut top = GROUND;
        for t in self.things.iter().filter(|t| t.kind.floor() && x + half > t.x && x - half < t.right() && t.top() >= self.y - 1.0) {
            top = top.min(t.top());
        }
        let hole = self.things.iter().any(|t| t.kind == Kind::Hole && x > t.x + 6.0 && x < t.right() - 6.0);
        (top < GROUND || !hole).then_some(top)
    }

    /// Mette cose nuove davanti, finché lo schermo e un po' più in là sono pieni.
    fn fill(&mut self) {
        let horizon = self.dist + 1024.0 + 300.0;
        while self.next_lamp < horizon {
            self.things.push(Thing::new(Kind::Lamp, self.next_lamp, GROUND));
            self.next_lamp += 640.0 + self.dice.range(0.0, 260.0);
        }
        let rules = self.rules();
        let end = rules.length - CLEAR_RUN;
        while self.next < horizon && self.next < end {
            let x = self.next;
            let hard = rules.hard.0 + (rules.hard.1 - rules.hard.0) * (x / rules.length).clamp(0.0, 1.0);
            let width = self.pattern(x, hard);
            let gap = self.dice.range(240.0, 440.0) * (0.8 + self.speed / 18.0) * rules.room;
            self.next = x + width + gap;
        }
    }

    fn put(&mut self, kind: Kind, x: f32, y: f32) {
        self.things.push(Thing::new(kind, x, y));
    }

    /// Pesci lungo un arco da `x` a `x + w`, alti `lift` sopra `y`.
    fn arc(&mut self, x: f32, w: f32, y: f32, lift: f32, n: usize) {
        for i in 0..n {
            let t = (i as f32 + 0.5) / n as f32;
            let k = 1.0 - (2.0 * t - 1.0) * (2.0 * t - 1.0);
            let kind = if self.dice.below(40) == 0 { Kind::Gold } else { Kind::Fish };
            self.put(kind, x + w * t - 14.0, y - lift * k);
        }
    }

    /// Un gruppo di cose a partire da `x`: quanto è largo.
    fn pattern(&mut self, x: f32, hard: f32) -> f32 {
        // Più è difficile, più spesso escono i gruppi peggiori: tombino e cane, cassa e steccato sotto il balcone.
        let pick = if hard > 0.75 && self.dice.below(3) == 0 { 9 + self.dice.below(2) } else { self.dice.below(if hard > 0.35 { 11 } else { 9 }) };
        match pick {
            0 => {
                self.put(Kind::Bin, x, GROUND);
                self.arc(x - 60.0, 170.0, GROUND - 70.0, 70.0, 3);
                44.0
            }
            1 => {
                self.put(Kind::Bin, x, GROUND);
                self.put(Kind::Bin, x + 120.0, GROUND);
                self.put(Kind::Fish, x + 8.0, GROUND - 84.0);
                self.put(Kind::Fish, x + 128.0, GROUND - 84.0);
                164.0
            }
            2 => {
                self.put(Kind::Crate, x, GROUND);
                self.put(Kind::Stack, x + 52.0, GROUND);
                self.arc(x + 40.0, 160.0, GROUND - 120.0, 60.0, 4);
                104.0
            }
            3 => {
                self.put(Kind::Fence, x, GROUND);
                self.arc(x - 70.0, 170.0, GROUND - 110.0, 60.0, 4);
                28.0
            }
            4 => {
                // Il cane corre incontro: lo si mette più lontano, così arriva insieme al resto.
                self.put(Kind::Dog, x + 140.0, GROUND);
                self.arc(x + 40.0, 160.0, GROUND - 70.0, 90.0, 3);
                120.0
            }
            5 => {
                self.put(Kind::Hole, x, GROUND + 6.0);
                self.arc(x - 40.0, 156.0, GROUND - 40.0, 80.0, 4);
                76.0
            }
            6 => {
                let low = GROUND - self.dice.range(100.0, 140.0);
                let high = low - self.dice.range(90.0, 120.0);
                self.put(Kind::Ledge, x, low);
                self.put(Kind::Ledge, x + 230.0, high);
                for i in 0..4 {
                    self.put(Kind::Fish, x + 20.0 + i as f32 * 34.0, low - 22.0);
                }
                let top = if self.dice.below(5) == 0 { Kind::Gold } else { Kind::Fish };
                self.put(top, x + 300.0, high - 26.0);
                390.0
            }
            7 => {
                self.put(Kind::Mouse, x, GROUND);
                self.put(Kind::Fish, x + 200.0, GROUND - 60.0);
                60.0
            }
            8 => {
                self.put(Kind::Bin, x, GROUND);
                self.put(Kind::Ledge, x + 110.0, GROUND - 150.0);
                self.arc(x + 120.0, 140.0, GROUND - 170.0, 40.0, 4);
                270.0
            }
            9 => {
                self.put(Kind::Hole, x, GROUND + 6.0);
                self.put(Kind::Dog, x + 360.0, GROUND);
                self.arc(x - 30.0, 140.0, GROUND - 40.0, 90.0, 3);
                220.0
            }
            _ => {
                self.put(Kind::Crate, x, GROUND);
                self.put(Kind::Fence, x + 190.0, GROUND);
                self.put(Kind::Ledge, x + 40.0, GROUND - 170.0);
                self.arc(x + 50.0, 150.0, GROUND - 192.0, 30.0, 4);
                230.0
            }
        }
    }

    /// I cani presi in testa: restano schiacciati un momento, poi scappano avanti più veloci del gatto finché non
    /// sbattono contro il primo ostacolo; lì restano storditi, fermi, e il vicolo li porta via.
    fn dogs(&mut self) {
        for i in 0..self.things.len() {
            let d = self.things[i];
            if d.kind != Kind::Dog || d.flee == 0 {
                continue;
            }
            let t = &mut self.things[i];
            t.flee = t.flee.saturating_add(1);
            if d.crash > 0 {
                (t.crash, t.vx) = (t.crash.saturating_add(1), 0.0);
                continue;
            }
            if d.flee < FLAT_STEPS {
                t.vx = 0.0;
                continue;
            }
            // Parte di scatto, e in pochi passi è a tutta.
            let run = ((d.flee - FLAT_STEPS) as f32 / 8.0).min(1.0);
            let vx = self.speed + DASH * run + 1.0;
            let front = d.right();
            let wall = self.things.iter().filter(|o| o.kind.solid() && o.x >= front - 2.0).map(|o| o.x).reduce(f32::min);
            let t = &mut self.things[i];
            match wall {
                Some(x) if front + vx >= x => {
                    (t.vx, t.crash) = (x - front, 1);
                    self.events.push(Event::Crash { x, y: d.y - d.kind.size().1 * 0.6 });
                }
                _ => t.vx = vx,
            }
        }
    }

    fn hurt(&mut self) {
        if self.safe > 0 {
            return;
        }
        self.lives = self.lives.saturating_sub(1);
        self.safe = SAFE_STEPS;
        self.events.push(Event::Bonk);
        if self.lives == 0 {
            self.over = true;
            self.events.push(Event::Over);
        }
    }

    /// Un passo. `jump`: il tasto è giù adesso; `press`: è appena stato premuto.
    pub fn step(&mut self, jump: bool, press: bool) {
        self.events.clear();
        (self.before, self.y_before) = (self.dist, self.y);
        self.age = self.age.wrapping_add(1);
        if self.over {
            // Il gatto finisce di cadere, poi è fermo.
            if !self.ground {
                self.vy += GRAVITY;
                self.y = (self.y + self.vy).min(GROUND);
                self.ground = self.y >= GROUND;
            }
            return;
        }
        let rules = self.rules();
        self.speed = rules.start + (rules.top - rules.start) * (self.progress() / RAMP).min(1.0);
        let before = self.dist;
        self.dist += self.speed;
        self.safe = self.safe.saturating_sub(1);

        // Il salto.
        if press && !self.sinking {
            if self.ground {
                (self.vy, self.ground, self.jumps, self.float) = (JUMP, false, 1, FLOAT_STEPS);
                self.events.push(Event::Jump { double: false });
            } else if self.jumps < 2 {
                (self.vy, self.jumps, self.float, self.flip) = (DOUBLE, 2, FLOAT_STEPS / 2, 0);
                self.events.push(Event::Jump { double: true });
            }
        }
        self.landed = self.landed.saturating_add(1);
        self.flip = self.flip.saturating_add(1);
        let light = jump && self.vy < 0.0 && self.float > 0;
        self.float = if light { self.float - 1 } else { 0 };
        self.vy = (self.vy + if light { FLOAT } else { GRAVITY }).min(16.0);
        let feet = self.y;
        self.y += self.vy;
        self.air = if self.ground { 0 } else { self.air + 1 };

        let (left, right) = (self.cat_x() - CAT_HALF, self.cat_x() + CAT_HALF);
        let prev_right = before + CAT_X + CAT_HALF;
        let was_ground = self.ground;
        self.ground = false;

        // Ci si posa sopra le cose, cadendo.
        let mut floor = None::<f32>;
        let over_hole = self.things.iter().any(|t| t.kind == Kind::Hole && self.cat_x() > t.x + 10.0 && self.cat_x() < t.right() - 10.0);
        if self.vy >= 0.0 {
            for t in self.things.iter().filter(|t| t.kind.floor() && right > t.x + 3.0 && left < t.right() - 3.0) {
                let top = t.top();
                if feet <= top + 1.0 && self.y >= top {
                    floor = Some(floor.map_or(top, |f: f32| f.min(top)));
                }
            }
            if floor.is_none() && self.y >= GROUND && feet <= GROUND + 1.0 && (!over_hole || self.safe > 0) {
                floor = Some(GROUND);
            }
        }
        if self.sinking {
            floor = None;
        }
        if let Some(top) = floor {
            self.y = top;
            self.vy = 0.0;
            self.ground = true;
            self.jumps = 0;
            if !was_ground {
                self.events.push(Event::Land);
                self.landed = 0;
            }
        }
        // Nel tombino: si scende sotto la strada, si perde una vita e si risale con un balzo. Solo cadendo, e sopra il
        // tombino: il balzo parte da sotto la strada, e salendo non deve sembrare un'altra caduta.
        if self.y > GROUND + 4.0 && !self.ground && self.vy > 0.0 && over_hole {
            self.sinking = true;
        }
        if self.sinking && self.y > GROUND + 90.0 {
            self.sinking = false;
            self.events.push(Event::Fell);
            self.safe = 0;
            self.hurt();
            if !self.over {
                (self.y, self.vy, self.jumps) = (GROUND + 20.0, -15.5, 2);
            }
        }

        self.dogs();
        // Urti e prese.
        let body = (self.y - CAT_H, self.y);
        let mut hit = false;
        let mut got = Vec::new();
        for t in &mut self.things {
            t.age += 1;
            t.x += t.vx;
            if t.done {
                continue;
            }
            let (w, h) = t.kind.size();
            let overlap = right > t.x && left < t.x + w && body.1 > t.y - h && body.0 < t.y;
            match t.kind {
                k if k.solid() => {
                    // Di lato: i piedi sono sotto la cima.
                    if overlap && self.y > t.top() + 6.0 && prev_right <= t.x + 12.0 + self.speed {
                        hit = true;
                    }
                }
                Kind::Dog => {
                    if overlap {
                        if self.vy > 0.0 && feet <= t.top() + STOMP {
                            (t.done, t.flee, t.vx) = (true, 1, 0.0);
                            got.push((Kind::Dog, t.x + w / 2.0, t.top(), 30));
                        } else {
                            hit = true;
                        }
                    }
                }
                Kind::Fish | Kind::Gold | Kind::Mouse => {
                    // Si prende con un po' di margine: è un premio, non una trappola.
                    let near = right + 8.0 > t.x && left - 8.0 < t.x + w && body.1 + 8.0 > t.y - h && body.0 - 12.0 < t.y;
                    if near {
                        t.done = true;
                        let points = match t.kind {
                            Kind::Fish => 10,
                            Kind::Mouse => 50,
                            _ => 100,
                        };
                        got.push((t.kind, t.x + w / 2.0, t.y - h / 2.0, points));
                    }
                }
                _ => {}
            }
        }
        if hit {
            self.hurt();
        }
        for (kind, x, y, points) in got {
            self.score += points;
            self.events.push(Event::Got { kind, x, y, points });
            if kind == Kind::Dog {
                (self.vy, self.jumps) = (BOUNCE, 1);
                self.ground = false;
            }
            if kind == Kind::Gold && self.lives < MOST_LIVES {
                self.lives += 1;
                self.events.push(Event::Life(self.lives));
            }
        }
        if !self.cleared && self.cat_x() >= rules.length {
            let bonus = BONUS * (self.level as u32 + 1);
            (self.cleared, self.score) = (true, self.score + bonus);
            self.events.push(Event::Cleared { bonus });
        }
        // La strada fatta vale un punto ogni 50.
        if (self.dist / 50.0) as u32 > (before / 50.0) as u32 {
            self.score += 1;
        }
        // Via ciò che è rimasto indietro, e cose nuove davanti.
        let (gone, far) = (self.dist - 300.0, self.dist + 2400.0);
        self.things.retain(|t| t.right() > gone && !(t.done && matches!(t.kind, Kind::Fish | Kind::Gold | Kind::Mouse)) && t.x < far);
        self.fill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senza_saltare_si_perde() {
        let mut g = Game::new(5);
        let mut steps = 0;
        while !g.over {
            g.step(false, false);
            steps += 1;
            assert!(steps < 60 * 120, "il gatto non si fa mai male");
        }
        assert_eq!(g.lives, 0);
    }

    #[test]
    fn saltando_bene_si_va_lontano() {
        // Un giocatore semplice: salta quando qualcosa è vicino davanti.
        let mut g = Game::new(11);
        let mut press = false;
        for _ in 0..60 * 60 {
            let x = g.cat_x();
            let danger = g.things.iter().any(|t| matches!(t.kind, Kind::Bin | Kind::Crate | Kind::Stack | Kind::Fence | Kind::Dog | Kind::Hole) && !t.done && t.x - x > 10.0 && t.x - x < 30.0 + g.speed * 6.0);
            let jump = danger && g.ground && !press;
            g.step(danger, jump);
            press = jump;
            if g.over {
                break;
            }
        }
        assert!(g.score > 60, "{}", g.score);
        assert!(g.dist > 10_000.0);
    }

    /// Un giocatore semplice, con vite senza fine: il livello finisce, e la velocità non passa mai il massimo.
    #[test]
    fn ogni_livello_finisce_senza_superare_la_sua_velocita() {
        for level in 0..LEVELS.len() as u8 {
            let mut g = Game::start(21 + level as u32, level, 3, 0);
            let mut press = false;
            let mut steps = 0;
            while !g.cleared {
                g.lives = 3;
                let x = g.cat_x();
                let danger = g.things.iter().any(|t| matches!(t.kind, Kind::Bin | Kind::Crate | Kind::Stack | Kind::Fence | Kind::Dog | Kind::Hole) && !t.done && t.x - x > 10.0 && t.x - x < 30.0 + g.speed * 6.0);
                let jump = danger && g.ground && !press;
                g.step(danger, jump);
                press = jump;
                assert!(g.speed <= LEVELS[level as usize].top + 1e-3, "livello {level}: {}", g.speed);
                steps += 1;
                assert!(steps < 60 * 300, "livello {level}: il traguardo non arriva");
            }
            assert!(g.events.iter().any(|e| matches!(e, Event::Cleared { .. })));
            // Dopo il traguardo niente più ostacoli davanti.
            assert!(!g.things.iter().any(|t| t.kind.solid() && t.x > g.cat_x()));
            std::println!("livello {}: {:.0} s, {} punti", level + 1, steps as f32 / 60.0, g.score);
        }
    }

    #[test]
    fn i_livelli_dopo_sono_piu_difficili() {
        for w in LEVELS.windows(2) {
            assert!(w[1].top > w[0].top && w[1].start > w[0].start && w[1].hard.0 > w[0].hard.0 && w[1].hard.1 > w[0].hard.1 && w[1].room < w[0].room);
            assert_eq!(w[1].world, (w[0].world + 1) % WORLDS as u8, "lo scenario cambia a ogni livello");
        }
        let last = LEVELS[LEVELS.len() - 1];
        assert!(last.top <= 8.2 + 1e-4 && last.hard.1 <= 1.0 + 1e-4, "{last:?}");
    }

    /// Dal tombino si esce con una vita in meno, e poi la strada regge di nuovo: non si ricade dove il tombino non c'è.
    #[test]
    fn dal_tombino_si_esce_con_una_vita_sola_in_meno() {
        let mut g = Game::new(3);
        g.things.clear();
        g.next = 1e9;
        g.next_lamp = 1e9;
        g.things.push(Thing::new(Kind::Hole, g.cat_x() - 20.0, GROUND + 6.0));
        let mut fell = 0;
        for _ in 0..60 * 6 {
            g.step(false, false);
            fell += g.events.iter().filter(|e| matches!(e, Event::Fell)).count();
        }
        assert_eq!((fell, g.lives), (1, 2));
        assert!(g.ground && g.y == GROUND);
    }

    #[test]
    fn sul_balcone_ci_si_ferma() {
        let mut g = Game::new(3);
        g.things.clear();
        g.next = 1e9;
        g.next_lamp = 1e9;
        g.things.push(Thing::new(Kind::Ledge, g.cat_x() - 20.0, GROUND - 100.0));
        g.y = GROUND - 124.0;
        g.ground = false;
        for _ in 0..30 {
            g.step(false, false);
            if g.ground {
                break;
            }
        }
        assert!(g.ground);
        assert_eq!(g.y, GROUND - 112.0);
    }
}
