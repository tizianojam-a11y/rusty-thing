//! Le regole di Rustis, a passi fissi di 1/60 di secondo: un pozzo di 10 × 20, sette pezzi da quattro blocchi che cadono,
//! righe piene che spariscono. Rotazione con i calci contro i muri, pezzo da parte, anteprima di cinque, sacchetto da sette.
//!
//! Niente qui sa di schermi: la vista legge [`Game`] e gli [`Event`] dell'ultimo passo.

use alloc::vec::Vec;
use rusty_fx::Dice;

pub const COLS: usize = 10;
/// Due righe nascoste in cima, dove nascono i pezzi.
pub const ROWS: usize = 22;
pub const HIDDEN: usize = 2;
pub const STEP_US: u64 = 16_667;
/// Passi a terra prima che il pezzo si fermi, e quante volte muovendolo si ricomincia a contare.
const LOCK_STEPS: u16 = 30;
const LOCK_RESETS: u8 = 15;
/// Passi che durano la luce e lo scioglimento delle righe piene.
pub const CLEAR_STEPS: u16 = 22;
/// Passi fra un pezzo fermo e il prossimo.
const SPAWN_STEPS: u16 = 4;
pub const QUEUE: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    I,
    O,
    T,
    S,
    Z,
    J,
    L,
}

pub const KINDS: [Kind; 7] = [Kind::I, Kind::O, Kind::T, Kind::S, Kind::Z, Kind::J, Kind::L];

impl Kind {
    /// I quattro blocchi nella posizione `turn`, dentro al loro riquadro, con y verso il basso.
    pub fn cells(self, turn: u8) -> [(i8, i8); 4] {
        let (base, n): ([(i8, i8); 4], i8) = match self {
            Kind::I => ([(0, 1), (1, 1), (2, 1), (3, 1)], 4),
            Kind::O => return [(1, 0), (2, 0), (1, 1), (2, 1)],
            Kind::T => ([(1, 0), (0, 1), (1, 1), (2, 1)], 3),
            Kind::S => ([(1, 0), (2, 0), (0, 1), (1, 1)], 3),
            Kind::Z => ([(0, 0), (1, 0), (1, 1), (2, 1)], 3),
            Kind::J => ([(0, 0), (0, 1), (1, 1), (2, 1)], 3),
            Kind::L => ([(2, 0), (0, 1), (1, 1), (2, 1)], 3),
        };
        base.map(|(mut x, mut y)| {
            for _ in 0..turn % 4 {
                (x, y) = (n - 1 - y, x);
            }
            (x, y)
        })
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// I calci, con y verso l'alto come nelle tabelle di tutti: si prova il primo che lascia il pezzo libero.
type Kicks = [(i8, i8); 5];
const KA: Kicks = [(0, 0), (-1, 0), (-1, 1), (0, -2), (-1, -2)];
const KB: Kicks = [(0, 0), (1, 0), (1, -1), (0, 2), (1, 2)];
const KC: Kicks = [(0, 0), (1, 0), (1, 1), (0, -2), (1, -2)];
const KD: Kicks = [(0, 0), (-1, 0), (-1, -1), (0, 2), (-1, 2)];
const IA: Kicks = [(0, 0), (-2, 0), (1, 0), (-2, -1), (1, 2)];
const IB: Kicks = [(0, 0), (-1, 0), (2, 0), (-1, 2), (2, -1)];
const IC: Kicks = [(0, 0), (2, 0), (-1, 0), (2, 1), (-1, -2)];
const ID: Kicks = [(0, 0), (1, 0), (-2, 0), (1, -2), (-2, 1)];

fn kicks(kind: Kind, from: u8, clockwise: bool) -> &'static Kicks {
    let i = from as usize % 4;
    match (kind == Kind::I, clockwise) {
        (false, true) => [&KA, &KB, &KC, &KD][i],
        (false, false) => [&KC, &KB, &KA, &KD][i],
        (true, true) => [&IA, &IB, &IC, &ID][i],
        (true, false) => [&IB, &IC, &ID, &IA][i],
    }
}

/// Il pezzo che cade: dove sta il suo riquadro e come è girato.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Piece {
    pub kind: Kind,
    pub x: i8,
    pub y: i8,
    pub turn: u8,
}

impl Piece {
    pub fn blocks(&self) -> impl Iterator<Item = (i8, i8)> + '_ {
        self.kind.cells(self.turn).into_iter().map(|(x, y)| (self.x + x, self.y + y))
    }
}

/// Ciò che il giocatore chiede in un passo.
#[derive(Clone, Copy, Default, Debug)]
pub struct Wish {
    /// Spostamenti di una colonna: negativi a sinistra.
    pub shift: i8,
    /// +1 in senso orario, -1 al contrario.
    pub spin: i8,
    pub soft: bool,
    pub hard: bool,
    pub hold: bool,
}

/// Ciò che è successo nell'ultimo passo, per la vista.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Move,
    Spin,
    /// Il pezzo è sceso di colpo da `from` a `to` (righe del riquadro).
    Drop { from: i8, to: i8, piece: Piece },
    /// Si è fermato: le sue righe.
    Lock(Piece),
    /// Righe piene, una maschera di bit.
    Clear { rows: u32, count: u8, combo: u8, back_to_back: bool, points: u32 },
    Level(u32),
    Hold,
    Over,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Fall,
    /// Le righe piene si sciolgono: quanti passi restano.
    Clear(u16),
    /// Pausa breve prima del prossimo pezzo.
    Spawn(u16),
    Over,
}

pub struct Game {
    /// Le celle ferme: 0 vuota, altrimenti 1 + il tipo, 8 per i blocchi grigi della fine.
    pub well: [[u8; COLS]; ROWS],
    pub piece: Piece,
    pub held: Option<Kind>,
    can_hold: bool,
    pub queue: Vec<Kind>,
    bag: Vec<Kind>,
    dice: Dice,
    pub phase: Phase,
    /// Le righe piene che si stanno sciogliendo.
    pub clearing: u32,
    pub score: u32,
    pub lines: u32,
    pub level: u32,
    pub combo: i32,
    back_to_back: bool,
    /// Frazione di riga accumulata dalla gravità, in 1/65536.
    fall: u32,
    rest: u16,
    resets: u8,
    pub age: u32,
    pub events: Vec<Event>,
}

impl Game {
    pub fn new(seed: u32) -> Self {
        let mut g = Self {
            well: [[0; COLS]; ROWS],
            piece: Piece { kind: Kind::T, x: 3, y: 0, turn: 0 },
            held: None,
            can_hold: true,
            queue: Vec::with_capacity(QUEUE + 1),
            bag: Vec::with_capacity(7),
            dice: Dice(seed | 1),
            phase: Phase::Spawn(1),
            clearing: 0,
            score: 0,
            lines: 0,
            level: 1,
            combo: -1,
            back_to_back: false,
            fall: 0,
            rest: 0,
            resets: 0,
            age: 0,
            events: Vec::with_capacity(8),
        };
        while g.queue.len() < QUEUE {
            let k = g.draw();
            g.queue.push(k);
        }
        g
    }

    fn draw(&mut self) -> Kind {
        if self.bag.is_empty() {
            self.bag.extend_from_slice(&KINDS);
            for i in (1..7).rev() {
                let j = self.dice.below(i as u32 + 1) as usize;
                self.bag.swap(i, j);
            }
        }
        self.bag.pop().unwrap_or(Kind::T)
    }

    /// Righe al passo della gravità, in 1/65536: dalla curva solita, un secondo a riga al primo livello.
    fn gravity(&self) -> u32 {
        let l = (self.level.min(20) - 1) as f32;
        let seconds = libm::powf(0.8 - l * 0.007, l);
        ((65536.0 / 60.0) / seconds.max(0.0005)).min(20.0 * 65536.0) as u32
    }

    /// Il pezzo da parte si può ancora scambiare.
    pub fn can_hold(&self) -> bool {
        self.can_hold
    }

    pub fn free(&self, p: &Piece) -> bool {
        p.blocks().all(|(x, y)| x >= 0 && (x as usize) < COLS && y >= 0 && (y as usize) < ROWS && self.well[y as usize][x as usize] == 0)
    }

    /// Dove arriverebbe il pezzo lasciandolo cadere.
    pub fn ghost(&self) -> Piece {
        let mut g = self.piece;
        while self.free(&Piece { y: g.y + 1, ..g }) {
            g.y += 1;
        }
        g
    }

    fn grounded(&self) -> bool {
        !self.free(&Piece { y: self.piece.y + 1, ..self.piece })
    }

    fn spawn(&mut self, kind: Kind) {
        self.piece = Piece { kind, x: 3, y: 0, turn: 0 };
        (self.fall, self.rest, self.resets) = (0, 0, 0);
        if !self.free(&self.piece) {
            self.end();
            return;
        }
        // Nasce nelle righe nascoste e scende subito finché si vede tutto, se può.
        for y in 1..=HIDDEN as i8 {
            if !self.free(&Piece { y, ..self.piece }) {
                break;
            }
            self.piece.y = y;
        }
        self.phase = Phase::Fall;
    }

    fn next(&mut self) {
        let k = self.queue.remove(0);
        let d = self.draw();
        self.queue.push(d);
        self.can_hold = true;
        self.spawn(k);
    }

    fn end(&mut self) {
        self.phase = Phase::Over;
        self.events.push(Event::Over);
    }

    /// Un movimento riuscito a terra ridà tempo, ma non all'infinito.
    fn moved(&mut self) {
        if self.grounded() && self.resets < LOCK_RESETS {
            self.rest = 0;
            self.resets += 1;
        }
    }

    fn rotate(&mut self, clockwise: bool) -> bool {
        let p = self.piece;
        if p.kind == Kind::O {
            return false;
        }
        let turn = if clockwise { (p.turn + 1) % 4 } else { (p.turn + 3) % 4 };
        for &(dx, dy) in kicks(p.kind, p.turn, clockwise) {
            let q = Piece { x: p.x + dx, y: p.y - dy, turn, ..p };
            if self.free(&q) {
                self.piece = q;
                return true;
            }
        }
        false
    }

    fn lock(&mut self) {
        let p = self.piece;
        for (x, y) in p.blocks() {
            self.well[y as usize][x as usize] = 1 + p.kind.index() as u8;
        }
        self.events.push(Event::Lock(p));
        if p.blocks().all(|(_, y)| (y as usize) < HIDDEN) {
            self.end();
            return;
        }
        let mut rows = 0u32;
        for (y, row) in self.well.iter().enumerate() {
            if row.iter().all(|&c| c != 0) {
                rows |= 1 << y;
            }
        }
        let count = rows.count_ones();
        if count == 0 {
            self.combo = -1;
            self.phase = Phase::Spawn(SPAWN_STEPS);
            return;
        }
        self.combo += 1;
        let base = [0, 100, 300, 500, 800][count as usize];
        let hard = count == 4;
        let bonus = hard && self.back_to_back;
        let mut points = base * self.level;
        if bonus {
            points += points / 2;
        }
        points += 50 * self.combo.max(0) as u32 * self.level;
        self.back_to_back = hard;
        self.score += points;
        self.events.push(Event::Clear { rows, count: count as u8, combo: self.combo.max(0) as u8, back_to_back: bonus, points });
        self.clearing = rows;
        self.phase = Phase::Clear(CLEAR_STEPS);
    }

    /// Toglie le righe sciolte e fa scendere quelle sopra.
    fn collapse(&mut self) {
        let mut to = ROWS;
        for from in (0..ROWS).rev() {
            if self.clearing & 1 << from == 0 {
                to -= 1;
                self.well[to] = self.well[from];
            }
        }
        for row in &mut self.well[..to] {
            *row = [0; COLS];
        }
        let count = self.clearing.count_ones();
        self.clearing = 0;
        self.lines += count;
        let level = self.lines / 10 + 1;
        if level > self.level {
            self.level = level;
            self.events.push(Event::Level(level));
        }
    }

    pub fn step(&mut self, w: Wish) {
        self.events.clear();
        self.age = self.age.wrapping_add(1);
        match self.phase {
            Phase::Over => return,
            Phase::Clear(0) => {
                self.collapse();
                self.phase = Phase::Spawn(SPAWN_STEPS);
                return;
            }
            Phase::Clear(n) => {
                self.phase = Phase::Clear(n - 1);
                return;
            }
            Phase::Spawn(n) if n > 1 => {
                self.phase = Phase::Spawn(n - 1);
                return;
            }
            Phase::Spawn(_) => {
                self.next();
                return;
            }
            Phase::Fall => {}
        }
        if w.hold && self.can_hold {
            let now = self.piece.kind;
            self.can_hold = false;
            self.events.push(Event::Hold);
            match self.held.replace(now) {
                Some(k) => self.spawn(k),
                None => {
                    let k = self.queue.remove(0);
                    let d = self.draw();
                    self.queue.push(d);
                    self.spawn(k);
                }
            }
            return;
        }
        if w.spin != 0 && self.rotate(w.spin > 0) {
            self.events.push(Event::Spin);
            self.moved();
        }
        for _ in 0..w.shift.unsigned_abs() {
            let q = Piece { x: self.piece.x + w.shift.signum(), ..self.piece };
            if !self.free(&q) {
                break;
            }
            self.piece = q;
            self.events.push(Event::Move);
            self.moved();
        }
        if w.hard {
            let (from, g) = (self.piece.y, self.ghost());
            self.score += 2 * (g.y - from) as u32;
            self.piece = g;
            self.events.push(Event::Drop { from, to: g.y, piece: g });
            self.lock();
            return;
        }
        let pull = if w.soft { self.gravity().max(65536 / 3) } else { self.gravity() };
        self.fall += pull;
        while self.fall >= 65536 {
            self.fall -= 65536;
            if self.grounded() {
                self.fall = 0;
                break;
            }
            self.piece.y += 1;
            if w.soft {
                self.score += 1;
            }
        }
        if self.grounded() {
            self.rest += 1;
            if self.rest >= LOCK_STEPS || w.soft && self.rest >= LOCK_STEPS / 2 {
                self.lock();
            }
        } else {
            self.rest = 0;
        }
    }

    /// Alla fine il pozzo diventa grigio dal basso: quante righe sono già grigie.
    pub fn grey(&mut self, rows: usize) {
        for row in self.well.iter_mut().rev().take(rows) {
            for c in row.iter_mut().filter(|c| **c != 0) {
                *c = 8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(g: &mut Game, w: Wish, steps: usize) {
        for _ in 0..steps {
            g.step(w);
        }
    }

    #[test]
    fn quattro_rotazioni_tornano_al_punto_di_partenza() {
        for k in KINDS {
            assert_eq!(k.cells(4), k.cells(0));
            let mut c = k.cells(1);
            c.sort();
            assert_eq!(c.len(), 4);
        }
        // La T ruotata in senso orario punta a destra.
        let mut t = Kind::T.cells(1);
        t.sort();
        assert_eq!(t, [(1, 0), (1, 1), (1, 2), (2, 1)]);
    }

    #[test]
    fn il_sacchetto_da_tutti_e_sette_i_pezzi() {
        let mut g = Game::new(42);
        g.bag.clear();
        let mut seen = [0; 7];
        for _ in 0..14 {
            seen[g.draw().index()] += 1;
        }
        assert!(seen.iter().all(|&n| n == 2), "{seen:?}");
    }

    #[test]
    fn una_riga_piena_sparisce_e_da_punti() {
        let mut g = Game::new(1);
        go(&mut g, Wish::default(), 2);
        assert_eq!(g.phase, Phase::Fall);
        for x in 0..COLS - 4 {
            g.well[ROWS - 1][x] = 2;
        }
        g.piece = Piece { kind: Kind::I, x: 6, y: 5, turn: 0 };
        g.step(Wish { hard: true, ..Wish::default() });
        assert!(g.events.iter().any(|e| matches!(e, Event::Clear { count: 1, .. })));
        go(&mut g, Wish::default(), CLEAR_STEPS as usize + 2);
        assert!(g.well[ROWS - 1].iter().all(|&c| c == 0));
        assert_eq!(g.lines, 1);
        assert!(g.score >= 100);
    }

    #[test]
    fn senza_giocare_si_perde() {
        let mut g = Game::new(9);
        let mut steps = 0;
        while g.phase != Phase::Over {
            g.step(Wish { hard: true, ..Wish::default() });
            steps += 1;
            assert!(steps < 5000);
        }
    }

    #[test]
    fn il_pezzo_contro_il_muro_ruota_coi_calci() {
        let mut g = Game::new(3);
        go(&mut g, Wish::default(), 2);
        g.piece = Piece { kind: Kind::I, x: 0, y: 5, turn: 1 };
        // Verticale contro il muro di sinistra: girandolo non entrerebbe senza spostarsi.
        g.piece.x = -2;
        assert!(g.free(&g.piece));
        g.step(Wish { spin: 1, ..Wish::default() });
        assert_eq!(g.piece.turn, 2);
        assert!(g.free(&g.piece));
    }
}
