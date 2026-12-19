//! Ciò che si vede: lo sfondo è già pronto, sopra ci vanno i blocchi, le luci e le scritte. Gli effetti ([`Fx`]) nascono
//! dagli eventi delle regole e vivono a passi, come il gioco.

use crate::art::{Art, BAR, BOARD_H, BOARD_W, BOARD_X, BOARD_Y, CELL, EXIT, HOLD, KEY_R, KEYS, MID, NEXT, SMALL, STATS, W};
use crate::game::{CLEAR_STEPS, COLS, Event, Game, HIDDEN, Kind, Phase, Piece, ROWS};
use alloc::{format, string::String, vec::Vec};
use rusty_fx::{Dice, Mask, Picture, Spark, Sparks, Writer, color};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Title,
    Play,
    Pause,
    Over,
}

/// Le parole, nelle due lingue.
pub struct Words {
    pub start: &'static str,
    pub how: [&'static str; 3],
    pub paused: &'static str,
    pub resume: &'static str,
    pub over: &'static str,
    pub best: &'static str,
    pub again: &'static str,
    pub exit: &'static str,
    pub lines: [&'static str; 5],
    pub level: &'static str,
    pub combo: &'static str,
    pub chain: &'static str,
}

pub const ITALIAN: Words = Words {
    start: "Tocca per giocare",
    how: [
        "Tasti ai lati: sposta, gira, giù veloce. Oppure trascina il pezzo col dito.",
        "Tocca il pozzo per girare, scorri in basso per farlo cadere, in alto per metterlo da parte.",
        "Col joystick: frecce per spostare, A e B per girare, su per farlo cadere, X per metterlo da parte.",
    ],
    paused: "In pausa",
    resume: "Tocca per riprendere",
    over: "Partita finita",
    best: "Nuovo record!",
    again: "Tocca per rigiocare",
    exit: "Esci",
    lines: ["", "Singola", "Doppia", "Tripla", "RUSTIS!"],
    level: "Livello",
    combo: "Combo",
    chain: "Di fila!",
};

pub const ENGLISH: Words = Words {
    start: "Touch to play",
    how: [
        "Side keys: move, rotate, fast drop. Or drag the piece with your finger.",
        "Tap the well to rotate, swipe down to drop it, swipe up to hold it.",
        "With a gamepad: arrows to move, A and B to rotate, up to drop, X to hold.",
    ],
    paused: "Paused",
    resume: "Touch to resume",
    over: "Game over",
    best: "New best!",
    again: "Touch to play again",
    exit: "Exit",
    lines: ["", "Single", "Double", "Triple", "RUSTIS!"],
    level: "Level",
    combo: "Combo",
    chain: "Back to back!",
};

/// Il punto dello schermo di una cella del pozzo.
pub fn cell(x: i32, y: i32) -> (i32, i32) {
    (BOARD_X + x * CELL, BOARD_Y + (y - HIDDEN as i32) * CELL)
}

/// Una scia della caduta veloce: una colonna di luce che si spegne.
pub struct Trail {
    x: i32,
    top: i32,
    bottom: i32,
    color: u16,
    left: u16,
}
const TRAIL_STEPS: u16 = 16;

/// Una scritta che sale e si spegne.
pub struct Pop {
    mask: Mask,
    glow: Mask,
    x: f32,
    y: f32,
    left: u16,
    life: u16,
    color: u16,
}

/// Un blocco che piove dietro il titolo.
struct Drop {
    kind: Kind,
    x: f32,
    y: f32,
    speed: f32,
    turn: u8,
}

/// Gli effetti, che vivono a passi come il gioco.
pub struct Fx {
    pub sparks: Sparks,
    trails: Vec<Trail>,
    pops: Vec<Pop>,
    /// Blocchi appena fermati, che lampeggiano: colonna, riga, passi che restano.
    flashes: Vec<(i8, i8, u16)>,
    pub quake: f32,
    dice: Dice,
    rain: Vec<Drop>,
    pub age: u32,
}

impl Fx {
    pub fn new(seed: u32) -> Self {
        let mut dice = Dice(seed | 1);
        let rain = (0..16)
            .map(|i| Drop {
                kind: crate::game::KINDS[i % 7],
                x: dice.range(0.0, W as f32 - 60.0),
                y: dice.range(-600.0, 600.0),
                speed: dice.range(0.6, 2.2),
                turn: dice.below(4) as u8,
            })
            .collect();
        Self { sparks: Sparks::new(700), trails: Vec::new(), pops: Vec::new(), flashes: Vec::new(), quake: 0.0, dice, rain, age: 0 }
    }

    pub fn clear(&mut self) {
        self.sparks.all.clear();
        (self.trails.clear(), self.pops.clear(), self.flashes.clear());
        self.quake = 0.0;
    }

    fn burst(&mut self, x: f32, y: f32, color: u16, n: usize, power: f32) {
        for _ in 0..n {
            let (a, v) = (self.dice.range(0.0, core::f32::consts::TAU), self.dice.range(0.3, 1.0) * power);
            let life = self.dice.range(28.0, 60.0) as u16;
            let size = self.dice.below(4) as u8;
            let c = if self.dice.below(3) == 0 { 0xFFFF } else { color };
            self.sparks.add(Spark { x, y, vx: rusty_fx::math::cosf(a) * v, vy: rusty_fx::math::sinf(a) * v - power * 0.5, left: life, life, color: c, size });
        }
    }

    fn pop(&mut self, writer: &mut Writer, text: &str, size: u16, (x, y): (f32, f32), color: u16) {
        let mask = writer.text(size, true, 1, text);
        let glow = mask.padded(14).blur(6).boost(1.4);
        self.pops.push(Pop { x: x - mask.w as f32 / 2.0, y: y - mask.h as f32 / 2.0, mask, glow, left: 80, life: 80, color });
    }

    /// Gli effetti degli eventi dell'ultimo passo.
    pub fn react(&mut self, g: &Game, art: &Art, words: &Words, writer: &mut Writer) {
        for &e in &g.events {
            match e {
                Event::Drop { from, to, piece } => {
                    let c = art.tints[piece.kind.index()];
                    let mut seen = 0u16;
                    let blocks: Vec<_> = piece.blocks().collect();
                    for &(x, _) in &blocks {
                        if seen & 1 << x != 0 {
                            continue;
                        }
                        seen |= 1 << x;
                        let low = blocks.iter().filter(|b| b.0 == x).map(|b| b.1).max().unwrap_or(0);
                        let high = blocks.iter().filter(|b| b.0 == x).map(|b| b.1).min().unwrap_or(0);
                        let top = cell(x as i32, (high - (to - from)) as i32).1.max(BOARD_Y);
                        let (sx, bottom) = cell(x as i32, low as i32 + 1);
                        self.trails.push(Trail { x: sx, top, bottom: bottom - (low - high) as i32 * CELL - CELL / 2, color: c, left: TRAIL_STEPS });
                        for _ in 0..4 {
                            let (vx, vy) = (self.dice.range(-1.6, 1.6), self.dice.range(-2.2, -0.6));
                            self.sparks.add(Spark { x: sx as f32 + self.dice.range(2.0, CELL as f32 - 2.0), y: bottom as f32 - 2.0, vx, vy, left: 26, life: 26, color: c, size: 1 });
                        }
                    }
                    self.quake = (self.quake + 2.5).min(10.0);
                }
                Event::Lock(p) => {
                    for (x, y) in p.blocks() {
                        self.flashes.push((x, y, 9));
                    }
                }
                Event::Clear { rows, count, combo, back_to_back, points } => {
                    for y in 0..ROWS {
                        if rows & 1 << y == 0 {
                            continue;
                        }
                        for x in 0..COLS {
                            let (sx, sy) = cell(x as i32, y as i32);
                            let k = g.well[y][x].max(1) as usize - 1;
                            self.burst((sx + CELL / 2) as f32, (sy + CELL / 2) as f32, art.tints[k], 4 + count as usize, 2.2 + count as f32 * 0.5);
                        }
                    }
                    self.quake = (self.quake + count as f32 * 2.5).min(14.0);
                    let ys: Vec<i32> = (0..ROWS).filter(|y| rows & 1 << y != 0).map(|y| cell(0, y as i32).1).collect();
                    let mid = ys.iter().sum::<i32>() as f32 / ys.len().max(1) as f32 + CELL as f32 / 2.0;
                    let cx = (BOARD_X + BOARD_W / 2) as f32;
                    let big = count == 4;
                    let c = if big { color::hex(0xFFB347) } else { 0xFFFF };
                    self.pop(writer, words.lines[count as usize], if big { 46 } else { 32 }, (cx, mid - 22.0), c);
                    self.pop(writer, &format!("+{points}"), 24, (cx, mid + 18.0), color::hex(0xFFE2B8));
                    if combo > 0 {
                        self.pop(writer, &format!("{} ×{}", words.combo, combo + 1), 22, (cx, mid + 50.0), color::hex(0x9FE8FF));
                    }
                    if back_to_back {
                        self.pop(writer, words.chain, 22, (cx, mid - 60.0), color::hex(0xFFD27A));
                    }
                }
                Event::Level(n) => {
                    let cx = (BOARD_X + BOARD_W / 2) as f32;
                    self.pop(writer, &format!("{} {n}", words.level), 44, (cx, 200.0), color::hex(0x8FF0FF));
                    for i in 0..40 {
                        let t = i as f32 / 40.0;
                        let (x, y) = if i % 2 == 0 { (BOARD_X as f32 + t * BOARD_W as f32, BOARD_Y as f32) } else { (BOARD_X as f32 + (i % 4 / 2 * BOARD_W) as f32, BOARD_Y as f32 + t * BOARD_H as f32) };
                        self.burst(x, y, color::hex(0x8FF0FF), 2, 2.0);
                    }
                }
                Event::Over => self.quake = 16.0,
                _ => {}
            }
        }
    }

    /// Un passo degli effetti.
    pub fn step(&mut self, title: bool) {
        self.age = self.age.wrapping_add(1);
        self.sparks.step(0.09, 0.985);
        self.trails.retain_mut(|t| {
            t.left -= 1;
            t.left > 0
        });
        self.pops.retain_mut(|p| {
            p.left -= 1;
            p.y -= 0.55;
            p.left > 0
        });
        self.flashes.retain_mut(|f| {
            f.2 -= 1;
            f.2 > 0
        });
        self.quake *= 0.86;
        if self.quake < 0.4 {
            self.quake = 0.0;
        }
        if title {
            for d in &mut self.rain {
                d.y += d.speed;
                if d.y > 620.0 {
                    d.y = -80.0;
                    d.x = self.dice.range(0.0, W as f32 - 60.0);
                }
            }
        }
    }

    /// La scossa di questo passo, in punti.
    pub fn shake(&self) -> (i32, i32) {
        if self.quake == 0.0 {
            return (0, 0);
        }
        let k = self.age as f32;
        ((rusty_fx::math::sinf(k * 2.3) * self.quake) as i32, (rusty_fx::math::sinf(k * 1.7 + 1.0) * self.quake * 0.7) as i32)
    }

    /// Le righe che gli effetti toccano, per rifare solo quelle fasce.
    pub fn spans(&self, out: &mut Vec<(i32, i32)>) {
        if let Some(s) = self.sparks.rows() {
            out.push(s);
        }
        for t in &self.trails {
            out.push((t.top - 4, t.bottom + 4));
        }
        for p in &self.pops {
            out.push((p.y as i32 - 16, p.y as i32 + p.glow.h as i32));
        }
        for &(_, y, _) in &self.flashes {
            let sy = cell(0, y as i32).1;
            out.push((sy - 2, sy + CELL + 2));
        }
        if self.quake > 0.0 {
            out.push((BOARD_Y - 30, BOARD_Y + BOARD_H + 30));
        }
    }
}

/// I numeri e le scritte fisse, già in forma di maschera: si rifanno solo quando cambiano.
pub struct Texts {
    values: [(u32, Mask); 4],
    pub title: [Mask; 6],
    pub paused: Mask,
    pub resume: Mask,
    pub over: Mask,
    pub best: Mask,
    pub again: Mask,
    over_score: (u32, Mask),
    big: Mask,
}

impl Texts {
    pub fn new(words: &Words, writer: &mut Writer) -> Self {
        let line = |w: &mut Writer, s: &str| w.text(23, false, 1, s);
        let title = [
            writer.text(30, true, 0, words.start),
            line(writer, words.how[0]),
            line(writer, words.how[1]),
            line(writer, words.how[2]),
            Mask::default(),
            Mask::default(),
        ];
        Self {
            values: core::array::from_fn(|_| (u32::MAX, Mask::default())),
            title,
            paused: writer.text(56, true, 1, words.paused),
            resume: writer.text(24, false, 0, words.resume),
            over: writer.text(56, true, 1, words.over),
            best: writer.text(30, true, 0, words.best),
            again: writer.text(24, false, 0, words.again),
            over_score: (u32::MAX, Mask::default()),
            big: Mask::default(),
        }
    }

    /// Aggiorna i numeri; `true` se uno è cambiato.
    pub fn update(&mut self, writer: &mut Writer, g: &Game, record: u32) -> bool {
        let now = [g.score, g.level, g.lines, record];
        let mut changed = false;
        for (i, v) in now.into_iter().enumerate() {
            if self.values[i].0 != v {
                let size = if i == 0 { 40 } else { 30 };
                self.values[i] = (v, writer.text(size, true, 0, &group(v)));
                changed = true;
            }
        }
        if self.over_score.0 != g.score {
            self.over_score = (g.score, writer.text(64, true, 1, &group(g.score)));
            self.big = self.over_score.1.padded(16).blur(7).boost(1.3);
        }
        changed
    }
}

/// Un numero con il punto delle migliaia.
fn group(v: u32) -> String {
    let digits = format!("{v}");
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Un quadro pronto da comporre: tutto in prestito, letto da due core insieme.
pub struct Frame<'a> {
    pub art: &'a Art,
    pub game: &'a Game,
    pub fx: &'a Fx,
    pub texts: &'a Texts,
    pub mode: Mode,
    /// Tasti a schermo sotto un dito.
    pub pressed: u16,
    /// Il record è di questa partita.
    pub best: bool,
    /// Passi dall'ultimo cambio di schermata: le scritte entrano piano.
    pub since: u32,
}

const WHITE: u16 = 0xFFFF;

impl Frame<'_> {
    fn piece(&self, rows: &mut [u16], y0: usize, p: &Piece, pics: &[Picture], shift: (i32, i32)) {
        for (x, y) in p.blocks() {
            if (y as usize) < HIDDEN {
                continue;
            }
            let (sx, sy) = cell(x as i32, y as i32);
            pics[p.kind.index()].paint(rows, W, y0, sx + shift.0, sy + shift.1);
        }
    }

    /// Un pezzo piccolo, centrato in un riquadro: quello da parte e i prossimi.
    fn preview(&self, rows: &mut [u16], y0: usize, kind: Kind, center: (i32, i32), side: i32, pics: &[Picture], dim: bool) {
        let cells = kind.cells(0);
        let (minx, maxx) = (cells.iter().map(|c| c.0).min().unwrap_or(0), cells.iter().map(|c| c.0).max().unwrap_or(0));
        let (miny, maxy) = (cells.iter().map(|c| c.1).min().unwrap_or(0), cells.iter().map(|c| c.1).max().unwrap_or(0));
        let (w, h) = ((maxx - minx + 1) as i32 * side, (maxy - miny + 1) as i32 * side);
        for (x, y) in cells {
            let (sx, sy) = (center.0 - w / 2 + (x - minx) as i32 * side, center.1 - h / 2 + (y - miny) as i32 * side);
            let pic = &pics[if dim { 7 } else { kind.index() }];
            pic.paint(rows, W, y0, sx, sy);
        }
    }

    fn center(&self, rows: &mut [u16], y0: usize, m: &Mask, y: i32, c: u16) {
        m.paint(rows, W, y0, (W as i32 - m.w as i32) / 2, y, |_| c);
    }
}

impl rusty_sdk::Picture for Frame<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y0: usize) {
        let (art, g, fx) = (self.art, self.game, self.fx);
        rows.copy_from_slice(&art.back[y0 * width..][..rows.len()]);
        let band = (y0 as i32, (y0 + rows.len() / width) as i32);
        let touches = |a: i32, b: i32| a < band.1 && b > band.0;
        let shift = fx.shake();

        if self.mode == Mode::Title {
            for d in &fx.rain {
                let p = Piece { kind: d.kind, x: 0, y: 0, turn: d.turn };
                if touches(d.y as i32 - 10, d.y as i32 + 100) {
                    for (x, y) in p.blocks() {
                        art.mid[d.kind.index()].paint(rows, W, y0, d.x as i32 + x as i32 * MID, d.y as i32 + y as i32 * MID);
                    }
                }
            }
        }

        // Il pozzo.
        if touches(BOARD_Y - 20, BOARD_Y + BOARD_H + 20) {
            let clear = match g.phase {
                Phase::Clear(left) => 1.0 - left as f32 / CLEAR_STEPS as f32,
                _ => -1.0,
            };
            for y in HIDDEN..ROWS {
                let sy = cell(0, y as i32).1 + shift.1;
                if !touches(sy, sy + CELL) {
                    continue;
                }
                let melting = g.clearing & 1 << y != 0 && clear >= 0.0;
                for x in 0..COLS {
                    let c = g.well[y][x];
                    if c == 0 {
                        continue;
                    }
                    let sx = cell(x as i32, 0).0 + shift.0;
                    if melting {
                        // Prima si accende di bianco, poi si scioglie dal centro verso i lati.
                        let from_mid = (x as f32 - 4.5).abs() / 5.0;
                        if clear > 0.35 + from_mid * 0.5 {
                            continue;
                        }
                        let pic = &art.big[c as usize - 1];
                        pic.paint(rows, W, y0, sx, sy);
                        let white = ((clear / 0.35).min(1.0) * 30.0) as u32;
                        let line_top = (sy.max(band.0) - y0 as i32) as usize;
                        let line_end = ((sy + CELL).min(band.1) - y0 as i32) as usize;
                        for row in line_top..line_end {
                            for p in &mut rows[row * W + (sx.max(0) as usize)..][..CELL as usize] {
                                *p = color::mix(*p, WHITE, white);
                            }
                        }
                    } else {
                        art.big[c as usize - 1].paint(rows, W, y0, sx, sy);
                    }
                }
                if melting {
                    // Una lama di luce lungo la riga.
                    let k = (1.0 - (clear * 2.0 - 0.6).abs()).clamp(0.0, 1.0);
                    let half = (k * 18.0) as i32;
                    art.halo.glow(rows, W, y0, BOARD_X - 12 + shift.0, sy + CELL / 2 - art.halo.h as i32 / 2, (k * 32.0) as u32, |_| WHITE);
                    for row in (sy + CELL / 2 - half).max(band.0)..(sy + CELL / 2 + half).min(band.1) {
                        let fade = 32 - ((row - sy - CELL / 2).unsigned_abs() * 32 / half.max(1) as u32).min(32);
                        let line = &mut rows[(row - y0 as i32) as usize * W..][(BOARD_X + shift.0).max(0) as usize..][..BOARD_W as usize];
                        let c = color::scale(color::hex(0xFFE8C8), fade * (k * 32.0) as u32 / 32);
                        for p in line {
                            *p = color::add(*p, c);
                        }
                    }
                }
            }
            if g.phase == Phase::Fall && matches!(self.mode, Mode::Play | Mode::Pause) {
                let ghost = g.ghost();
                if ghost.y != g.piece.y {
                    self.piece(rows, y0, &ghost, &art.ghost, shift);
                }
                let tint = art.tints[g.piece.kind.index()];
                for (x, y) in g.piece.blocks() {
                    if (y as usize) >= HIDDEN {
                        let (sx, sy) = cell(x as i32, y as i32);
                        art.halo.glow(rows, W, y0, sx - 12 + shift.0, sy - 12 + shift.1, 11, |_| tint);
                    }
                }
                self.piece(rows, y0, &g.piece, &art.big, shift);
            }
            for t in &fx.trails {
                if !touches(t.top, t.bottom) {
                    continue;
                }
                let life = t.left as u32 * 32 / TRAIL_STEPS as u32;
                let h = (t.bottom - t.top).max(1);
                for row in t.top.max(band.0)..t.bottom.min(band.1) {
                    // Più forte vicino al pezzo, più debole in alto.
                    let k = ((row - t.top) * 32 / h) as u32 * life / 32;
                    let c = color::scale(t.color, k * 3 / 4);
                    let line = &mut rows[(row - y0 as i32) as usize * W..][(t.x + 5 + shift.0).max(0) as usize..][..CELL as usize - 10];
                    for p in line {
                        *p = color::add(*p, c);
                    }
                }
            }
            for &(x, y, left) in &fx.flashes {
                if (y as usize) < HIDDEN {
                    continue;
                }
                let (sx, sy) = cell(x as i32, y as i32);
                art.halo.glow(rows, W, y0, sx - 12 + shift.0, sy - 12 + shift.1, left as u32 * 3, |_| WHITE);
            }
        }

        // Il pannello di sinistra: il pezzo da parte e i numeri.
        if let Some(k) = g.held {
            self.preview(rows, y0, k, (HOLD.x + HOLD.w / 2, HOLD.y + HOLD.h / 2), MID, &art.mid, !g.can_hold());
        }
        for (i, (_, m)) in self.texts.values.iter().enumerate() {
            let (x, y) = STATS[i];
            m.paint(rows, W, y0, x - 2, y + 16, |_| if i == 0 { WHITE } else { color::hex(0xDCE0F5) });
        }
        // Il pannello di destra: i prossimi, il primo più grande.
        let mut y = NEXT.y + 34;
        for (i, &k) in g.queue.iter().enumerate() {
            let (side, pics, step) = if i == 0 { (MID, &art.mid, 66) } else { (SMALL, &art.small, 48) };
            self.preview(rows, y0, k, (NEXT.x + NEXT.w / 2, y), side, pics, false);
            y += step;
        }
        // I tasti sotto il dito si accendono.
        for (i, &(kx, ky, _)) in KEYS.iter().enumerate() {
            if self.pressed & 1 << i != 0 && touches(ky - KEY_R - 20, ky + KEY_R + 20) {
                let m = &art.key_glow;
                m.glow(rows, W, y0, kx - m.w as i32 / 2, ky - m.h as i32 / 2, 30, |_| color::hex(0xFF9A4A));
            }
        }
        if self.pressed & 1 << KEYS.len() != 0 && touches(BAR.y - 20, BAR.y + BAR.h + 20) {
            art.bar_glow.glow(rows, W, y0, BAR.x - 16, BAR.y - 16, 30, |_| color::hex(0xFF9A4A));
        }

        fx.sparks.paint(rows, W, y0, shift);
        for p in &fx.pops {
            let fade = (p.left as u32 * 32 / (p.life as u32 / 3).max(1)).min(32);
            let grow = (p.life - p.left).min(8) as u32 * 4;
            let (x, y) = (p.x as i32, p.y as i32);
            p.glow.glow(rows, W, y0, x - 14, y - 14, fade * grow / 32, |_| p.color);
            p.mask.paint(rows, W, y0, x, y, |_| color::mix(0, p.color, fade.max(1)));
        }

        // Le schermate sopra il gioco.
        if self.mode != Mode::Play {
            for row in rows.chunks_mut(W) {
                color::dim(row, 13);
            }
            let t = self.texts;
            let enter = (self.since.min(20) * 32 / 20).max(1);
            match self.mode {
                Mode::Title => {
                    let (lx, ly) = ((W as i32 - art.logo.w as i32) / 2, 70);
                    let pulse = 22 + (rusty_fx::math::sinf(fx.age as f32 * 0.05) * 8.0) as u32;
                    art.logo_glow.glow(rows, W, y0, lx - 28, ly - 28, pulse, |_| color::hex(ACCENT_GLOW));
                    let h = art.logo.h.max(1);
                    // Il logo è di metallo caldo: chiaro in alto, ruggine in basso, e un lampo che lo attraversa.
                    let shine = (fx.age % 240) as i32 * 6 - 300;
                    art.logo.paint(rows, W, y0, lx, ly, |my| color::mix(color::hex(0xFFE3A3), color::hex(0xD9481A), my as u32 * 32 / h as u32));
                    shine_band(rows, y0, &art.logo, lx, ly, shine);
                    let blink = 20 + (rusty_fx::math::sinf(fx.age as f32 * 0.08) * 12.0) as u32;
                    t.title[0].paint(rows, W, y0, (W as i32 - t.title[0].w as i32) / 2, 250, |_| color::mix(0, color::hex(0xFFB27A), blink.min(32)));
                    for i in 1..4 {
                        self.center(rows, y0, &t.title[i], 300 + (i as i32 - 1) * 34, color::hex(0xC3C8E6));
                    }
                }
                Mode::Pause => {
                    self.center(rows, y0, &t.paused, 190, color::mix(0, WHITE, enter));
                    self.center(rows, y0, &t.resume, 270, color::hex(0xC3C8E6));
                }
                Mode::Over => {
                    self.center(rows, y0, &t.over, 120, color::mix(0, WHITE, enter));
                    let s = &t.over_score.1;
                    t.big.glow(rows, W, y0, (W as i32 - s.w as i32) / 2 - 16, 200 - 16, 20, |_| color::hex(ACCENT_GLOW));
                    self.center(rows, y0, s, 200, color::hex(0xFFE3A3));
                    if self.best {
                        self.center(rows, y0, &t.best, 300, color::hex(0x8FF0FF));
                    }
                    self.center(rows, y0, &t.again, 360, color::hex(0xC3C8E6));
                }
                Mode::Play => {}
            }
            if touches(EXIT.y, EXIT.y + EXIT.h) {
                art.exit.paint(rows, W, y0);
            }
        }
    }
}

const ACCENT_GLOW: u32 = 0xFF6A1A;

/// Un lampo obliquo che attraversa la forma, all'ascissa `at`.
fn shine_band(rows: &mut [u16], y0: usize, m: &Mask, x: i32, y: i32, at: i32) {
    let height = rows.len() / W;
    for sy in (y0 as i32).max(y)..(y0 as i32 + height as i32).min(y + m.h as i32) {
        let my = (sy - y) as usize;
        let center = at + (m.h as i32 - my as i32) / 2;
        for mx in (center - 26).max(0)..(center + 26).min(m.w as i32) {
            let a = m.a[my * m.w + mx as usize] as u32;
            let sx = x + mx;
            if a == 0 || sx < 0 || sx >= W as i32 {
                continue;
            }
            let k = 26 - (mx - center).unsigned_abs().min(26);
            let p = &mut rows[(sy - y0 as i32) as usize * W + sx as usize];
            *p = color::add(*p, color::scale(WHITE, a * k / 26 * 3 / 4));
        }
    }
}
