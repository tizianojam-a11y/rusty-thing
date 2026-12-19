//! Ciò che si vede: sette piani e gli sprite li compone la PPU, coi cicli vettoriali del chip; sopra si sommano la luce dei
//! lampioni, poi si dipingono il gatto e i cani a cartone animato con le loro ombre, le scintille e le scritte.
//!
//! Tutto quello che si mette sopra la PPU tocca solo i punti che servono: la luce dei lampioni è già pronta riga per riga,
//! col suo colore, e si somma due punti alla volta; il rosso del colpo sta nei bordi; i disegni hanno il loro riquadro.

use crate::art::{Art, Cast, H, ROAD_LINES, W};
use crate::game::{CAT_X, Event, FLAT_STEPS, GROUND, Game, Kind, Pose};
use crate::toon::{DOG_FRAMES, RUN_FRAMES, SPIN_FRAMES, Toon, Toons};
use alloc::{format, vec::Vec};
use rusty_fx::{Dice, Mask, Spark, Sparks, Writer, color};
use rusty_ppu::{AffineLine, Scene};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Title,
    Play,
    Pause,
    Over,
    /// Il cartello fra un livello e l'altro: il livello nuovo è già pronto, fermo, dietro.
    Clear,
    /// Il gatto è a casa: finiti i tre livelli.
    Won,
}

pub struct Words {
    pub start: &'static str,
    pub how: [&'static str; 3],
    pub paused: &'static str,
    pub resume: &'static str,
    pub over: &'static str,
    pub best: &'static str,
    pub again: &'static str,
    pub exit: &'static str,
    pub record: &'static str,
    pub life: &'static str,
    /// Il cane che sbatte.
    pub crash: &'static str,
    /// Il traguardo di un livello, e il cartello del livello dopo.
    pub cleared: &'static str,
    pub level: &'static str,
    pub names: [&'static str; 3],
    pub go_on: &'static str,
    pub won: &'static str,
}

pub const ITALIAN: Words = Words {
    start: "Tocca per giocare",
    how: [
        "Tocca per saltare, tieni premuto per saltare più in alto, tocca ancora in aria per il doppio salto.",
        "Pesci 10, topi 50, cani presi in testa 30. Il pesce d'oro vale una vita.",
        "Attento ai bidoni, ai cani e ai tombini aperti. Col joystick: A per saltare.",
    ],
    paused: "In pausa",
    resume: "Tocca per riprendere",
    over: "Il gatto è stanco",
    best: "Nuovo record!",
    again: "Tocca per rigiocare",
    exit: "Esci",
    record: "Record",
    life: "+1 vita",
    crash: "SBAM!",
    cleared: "Livello superato!",
    level: "Livello",
    names: ["Il vicolo", "I tetti", "Il porto"],
    go_on: "Tocca per continuare",
    won: "Il gatto è a casa!",
};

pub const ENGLISH: Words = Words {
    start: "Touch to play",
    how: [
        "Tap to jump, hold to jump higher, tap again in the air to double jump.",
        "Fish 10, mice 50, dogs stomped 30. The golden fish is an extra life.",
        "Watch out for bins, dogs and open manholes. Gamepad: A to jump.",
    ],
    paused: "Paused",
    resume: "Touch to resume",
    over: "The cat is tired",
    best: "New best!",
    again: "Touch to play again",
    exit: "Exit",
    record: "Best",
    life: "+1 life",
    crash: "CRASH!",
    cleared: "Level cleared!",
    level: "Level",
    names: ["The alley", "The rooftops", "The harbour"],
    go_on: "Touch to continue",
    won: "The cat is home!",
};

pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

pub const PAUSE: Rect = Rect { x: W as i32 - 96, y: 0, w: 96, h: 72 };
pub const EXIT: Rect = {
    let a = rusty_fx::exit::AREA;
    Rect { x: a.x, y: a.y, w: a.w, h: a.h }
};

struct Pop {
    mask: Mask,
    glow: Mask,
    x: f32,
    y: f32,
    left: u16,
    color: u16,
}

/// Il botto del cane contro l'ostacolo, a fumetto: una stella gialla col contorno e la scritta.
struct Boom {
    /// Dove, nel vicolo.
    x: f32,
    y: f32,
    left: u16,
}

/// I disegni del botto, fatti la prima volta che serve.
struct BoomArt {
    rim: Mask,
    burst: Mask,
    shadow: Mask,
    text: Mask,
}

impl BoomArt {
    fn new(writer: &mut Writer, words: &Words) -> Self {
        let text = writer.text(34, true, 1, words.crash);
        let shadow = text.padded(4).blur(1).boost(4.0);
        let (w, h) = (text.w + 64, text.h + 56);
        let star = |grow: f32| {
            Mask::shape(w, h, move |x, y| {
                let (u, v) = ((x - w as f32 / 2.0) / (w as f32 / 2.0), (y - h as f32 / 2.0) / (h as f32 / 2.0));
                let a = libm::atan2f(v, u);
                // Dodici punte, non tutte uguali, come disegnate a mano.
                let spike = rusty_math::fabsf(rusty_fx::math::sinf(a * 6.0)).powf_lite(0.7);
                let r = 0.7 + 0.3 * (1.0 - spike) + 0.05 * rusty_fx::math::sinf(a * 17.0);
                let d = (r - rusty_fx::math::sqrtf(u * u + v * v)) * (w.min(h) as f32 / 2.0) + grow;
                d.clamp(0.0, 1.0)
            })
        };
        Self { rim: star(0.0), burst: star(-4.0), shadow, text }
    }
}

trait Lite {
    fn powf_lite(self, e: f32) -> f32;
}

impl Lite for f32 {
    fn powf_lite(self, e: f32) -> f32 {
        libm::powf(self.max(0.0), e)
    }
}

/// Gli effetti, a passi come il gioco.
pub struct Fx {
    pub sparks: Sparks,
    pops: Vec<Pop>,
    booms: Vec<Boom>,
    boom_art: Option<BoomArt>,
    pub quake: f32,
    /// Il rosso ai bordi dopo un colpo.
    pub sting: u16,
    dice: Dice,
    pub age: u32,
}

impl Fx {
    pub fn new(seed: u32) -> Self {
        Self { sparks: Sparks::new(400), pops: Vec::new(), booms: Vec::new(), boom_art: None, quake: 0.0, sting: 0, dice: Dice(seed | 3), age: 0 }
    }

    pub fn clear(&mut self) {
        self.sparks.all.clear();
        self.pops.clear();
        self.booms.clear();
        (self.quake, self.sting) = (0.0, 0);
    }

    fn burst(&mut self, x: f32, y: f32, color: u16, n: usize, power: f32, up: f32) {
        for _ in 0..n {
            let (a, v) = (self.dice.range(0.0, core::f32::consts::TAU), self.dice.range(0.3, 1.0) * power);
            let life = self.dice.range(20.0, 46.0) as u16;
            let c = if self.dice.below(3) == 0 { 0xFFFF } else { color };
            self.sparks.add(Spark { x, y, vx: rusty_fx::math::cosf(a) * v, vy: rusty_fx::math::sinf(a) * v - up, left: life, life, color: c, size: self.dice.below(3) as u8 });
        }
    }

    fn pop(&mut self, writer: &mut Writer, text: &str, size: u16, (x, y): (f32, f32), color: u16) {
        let mask = writer.text(size, true, 0, text);
        let glow = mask.padded(12).blur(5).boost(1.4);
        self.pops.push(Pop { x: x - mask.w as f32 / 2.0, y: y - mask.h as f32, mask, glow, left: 60, color });
    }

    /// Gli effetti di ciò che è appena successo. Le posizioni del gioco sono nel vicolo: sullo schermo si toglie la telecamera.
    pub fn react(&mut self, g: &Game, words: &Words, writer: &mut Writer) {
        let cam = g.dist;
        let feet = (CAT_X, g.y);
        for &e in &g.events {
            match e {
                Event::Jump { double } => {
                    let n = if double { 14 } else { 8 };
                    for _ in 0..n {
                        let vx = self.dice.range(-2.5, 0.5);
                        let c = if double { color::hex(0xFFD27A) } else { color::hex(0x9AA0B8) };
                        self.sparks.add(Spark { x: feet.0 + self.dice.range(-14.0, 14.0), y: feet.1 - 2.0, vx, vy: self.dice.range(-1.2, 0.2), left: 22, life: 22, color: c, size: 1 });
                    }
                }
                Event::Land => {
                    for _ in 0..12 {
                        let vx = self.dice.range(-3.0, 3.0);
                        self.sparks.add(Spark { x: feet.0 + vx * 4.0, y: feet.1 - 1.0, vx, vy: self.dice.range(-1.6, -0.3), left: 20, life: 20, color: color::hex(0x8A90A8), size: 1 });
                    }
                }
                Event::Bonk => {
                    self.quake = 12.0;
                    self.sting = 40;
                    self.burst(feet.0, feet.1 - 24.0, color::hex(0xFFE066), 20, 4.0, 1.0);
                }
                Event::Fell => self.quake = 8.0,
                Event::Got { kind, x, y, points } => {
                    let (sx, sy) = (x - cam, y);
                    let c = match kind {
                        Kind::Gold => color::hex(0xFFD24A),
                        Kind::Fish => color::hex(0x9FE2FF),
                        Kind::Mouse => color::hex(0xE0E0F0),
                        _ => color::hex(0xFFB27A),
                    };
                    self.burst(sx, sy, c, if kind == Kind::Gold { 40 } else { 14 }, if kind == Kind::Gold { 4.5 } else { 2.6 }, 0.8);
                    self.pop(writer, &format!("+{points}"), if points >= 50 { 30 } else { 24 }, (sx, sy - 10.0), c);
                    if kind == Kind::Dog {
                        self.quake = self.quake.max(4.0);
                    }
                }
                Event::Crash { x, y } => {
                    let sx = x - cam;
                    if sx > -60.0 && sx < W as f32 + 60.0 {
                        self.burst(sx, y, color::hex(0xFFE066), 26, 5.0, 1.2);
                        self.quake = self.quake.max(7.0);
                    }
                    if self.boom_art.is_none() {
                        self.boom_art = Some(BoomArt::new(writer, words));
                    }
                    self.booms.push(Boom { x, y: y - 72.0, left: 42 });
                }
                Event::Life(_) => {
                    self.pop(writer, words.life, 34, (feet.0 + 40.0, feet.1 - 80.0), color::hex(0xFFD24A));
                }
                Event::Over => self.quake = 16.0,
                Event::Cleared { bonus } => {
                    let c = color::hex(0xFFD24A);
                    self.burst(W as f32 / 2.0, 200.0, c, 60, 6.0, 1.0);
                    self.pop(writer, words.cleared, 48, (W as f32 / 2.0, 220.0), c);
                    self.pop(writer, &format!("+{bonus}"), 34, (W as f32 / 2.0, 290.0), color::hex(0xFFB27A));
                }
            }
        }
    }

    /// Un passo.
    pub fn step(&mut self) {
        self.age = self.age.wrapping_add(1);
        self.sparks.step(0.12, 0.97);
        for p in &mut self.pops {
            p.left -= 1;
            p.y -= 0.8;
        }
        self.pops.retain(|p| p.left > 0);
        for b in &mut self.booms {
            b.left -= 1;
        }
        self.booms.retain(|b| b.left > 0);
        self.quake *= 0.85;
        if self.quake < 0.4 {
            self.quake = 0.0;
        }
        self.sting = self.sting.saturating_sub(1);
    }

    pub fn shake(&self) -> (i32, i32) {
        if self.quake == 0.0 {
            return (0, 0);
        }
        let k = self.age as f32;
        ((rusty_fx::math::sinf(k * 2.1) * self.quake) as i32, (rusty_fx::math::sinf(k * 1.3 + 1.0) * self.quake * 0.6) as i32)
    }
}

/// Le scritte che non cambiano, e quelle che cambiano di rado, già in forma di maschera.
pub struct Texts {
    pub logo: Mask,
    pub logo_glow: Mask,
    pub start: Mask,
    pub how: [Mask; 3],
    pub paused: Mask,
    pub resume: Mask,
    pub over: Mask,
    pub best: Mask,
    pub again: Mask,
    pub go_on: Mask,
    pub won: Mask,
    /// Il cartello del livello: "Livello 2", il suo nome, e la riga piccola in alto durante la corsa.
    pub heading: Mask,
    pub name: Mask,
    pub tag: Mask,
    /// Il tasto per uscire, uguale in tutti i giochi.
    pub exit: rusty_fx::Exit,
    score: (u32, Mask, Mask),
    record: (u32, Mask),
    big: (u32, Mask, Mask),
    /// La luce di un lampione: un cono che scende fino in fondo allo schermo.
    pub cone: Light,
    words: &'static Words,
}

impl Texts {
    pub fn new(words: &'static Words, writer: &mut Writer) -> Self {
        let logo = writer.text(104, true, 2, "Rusty-Cat");
        let logo_glow = logo.padded(28).blur(10).boost(1.5);
        let line = |w: &mut Writer, s: &str| w.text(23, false, 1, s);
        // Dal vetro del lampione (in alto al centro) si allarga verso il basso, e sfuma; sotto lo schermo non serve.
        let cone = Light::new(300, (H as i32 - CONE_TOP + 24) as usize, (255.0, 176.0, 96.0), |x, y| {
            let (cx, t) = (150.0, y / 360.0);
            let half = 10.0 + 120.0 * t;
            let side = ((x - cx).abs() / half).min(1.0);
            (1.0 - side * side) * (1.0 - t * 0.55) * 0.55 * 0.75
        });
        Self {
            logo,
            logo_glow,
            start: writer.text(30, true, 0, words.start),
            how: [line(writer, words.how[0]), line(writer, words.how[1]), line(writer, words.how[2])],
            paused: writer.text(56, true, 1, words.paused),
            resume: writer.text(24, false, 0, words.resume),
            over: writer.text(52, true, 1, words.over),
            best: writer.text(30, true, 0, words.best),
            again: writer.text(24, false, 0, words.again),
            go_on: writer.text(24, false, 0, words.go_on),
            won: writer.text(52, true, 1, words.won),
            heading: Mask::default(),
            name: Mask::default(),
            tag: Mask::default(),
            exit: rusty_fx::Exit::new(words.exit, writer),
            score: (u32::MAX, Mask::default(), Mask::default()),
            record: (u32::MAX, Mask::default()),
            big: (u32::MAX, Mask::default(), Mask::default()),
            cone,
            words,
        }
    }

    /// Le scritte del livello `level` (da 0).
    pub fn level(&mut self, writer: &mut Writer, level: u8) {
        let world = crate::game::LEVELS[(level as usize).min(crate::game::LEVELS.len() - 1)].world;
        let (n, name) = (level as usize + 1, self.words.names[world as usize]);
        self.heading = writer.text(64, true, 1, &format!("{} {n}", self.words.level));
        self.name = writer.text(40, true, 0, name);
        self.tag = writer.text(18, false, 0, &format!("{} {n} · {name}", self.words.level));
    }

    pub fn update(&mut self, writer: &mut Writer, score: u32, record: u32) {
        if self.score.0 != score {
            let m = writer.text(40, true, 0, &format!("{score}"));
            let g = m.padded(10).blur(4).boost(1.2);
            self.score = (score, m, g);
        }
        if self.record.0 != record {
            self.record = (record, writer.text(20, true, 1, &format!("{} {record}", self.words.record)));
        }
        if self.big.0 != score {
            let m = writer.text(72, true, 1, &format!("{score}"));
            let g = m.padded(18).blur(8).boost(1.3);
            self.big = (score, m, g);
        }
    }
}

/// Dove comincia la luce di un lampione: il vetro, sopra il marciapiede.
const CONE_TOP: i32 = GROUND as i32 - 176 + 22;

/// Una luce che si somma a ciò che c'è sotto, già del suo colore e retinata: di ogni riga si tiene solo il tratto acceso.
pub struct Light {
    pub w: usize,
    pub h: usize,
    /// Per ogni riga: il primo punto acceso, quanti sono, e dove cominciano in `px`.
    spans: Vec<(u16, u16, u32)>,
    px: Vec<u16>,
}

impl Light {
    /// `f` dà l'intensità in ogni punto, da 0 a 1, di `rgb` (canali da 0 a 255).
    pub fn new(w: usize, h: usize, rgb: (f32, f32, f32), f: impl Fn(f32, f32) -> f32) -> Self {
        let (mut spans, mut px) = (Vec::with_capacity(h), Vec::new());
        let mut line = Vec::with_capacity(w);
        for y in 0..h {
            line.clear();
            line.extend((0..w).map(|x| {
                let k = f(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0);
                rusty_fx::dithered(rgb.0 * k, rgb.1 * k, rgb.2 * k, x, y)
            }));
            let first = line.iter().position(|&c| c != 0).unwrap_or(w);
            let last = line.iter().rposition(|&c| c != 0).map_or(first, |i| i + 1);
            spans.push((first as u16, (last - first) as u16, px.len() as u32));
            px.extend_from_slice(&line[first..last]);
        }
        Self { w, h, spans, px }
    }

    /// La somma con l'angolo in (`x`, `y`), nelle righe della fascia che comincia dalla riga `y0`.
    pub fn paint(&self, rows: &mut [u16], width: usize, y0: usize, x: i32, y: i32) {
        let Some((top, bottom, _, _)) = rusty_fx::clip(rows.len() / width, width, y0, x, y, self.w, self.h) else { return };
        for sy in top..bottom {
            let (first, n, at) = self.spans[(sy - y) as usize];
            let from = x + first as i32;
            let (a, b) = (from.max(0), (from + n as i32).min(width as i32));
            if a < b {
                let line = &mut rows[(sy - y0 as i32) as usize * width..][a as usize..b as usize];
                color::add_row(line, &self.px[at as usize + (a - from) as usize..][..(b - a) as usize]);
            }
        }
    }
}

/// Quale disegno a cartone animato.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Who {
    Run(u8),
    Rise,
    Fall,
    Land,
    Hurt,
    Spin(u8),
    Chase(u8),
    Flee(u8),
    Flat,
    Splat,
    Dazed(u8),
    Star,
    SmallStar,
    Zoom,
}

impl Who {
    pub fn toon(self, t: &Toons) -> &Toon {
        match self {
            Who::Run(i) => &t.run[i as usize],
            Who::Rise => &t.rise,
            Who::Fall => &t.fall,
            Who::Land => &t.land,
            Who::Hurt => &t.hurt,
            Who::Spin(i) => &t.spin[i as usize],
            Who::Chase(i) => &t.foe.chase[i as usize],
            Who::Flee(i) => &t.foe.flee[i as usize],
            Who::Flat => &t.foe.flat,
            Who::Splat => &t.foe.splat,
            Who::Dazed(i) => &t.foe.dazed[i as usize],
            Who::Star => &t.star,
            Who::SmallStar => &t.small_star,
            Who::Zoom => &t.zoom,
        }
    }
}

/// Un disegno da dipingere sopra la PPU: col suo punto in (`x`, `y`), e niente dalla riga `clip` in giù.
#[derive(Clone, Copy, Debug)]
pub struct Actor {
    pub who: Who,
    pub x: i32,
    pub y: i32,
    pub clip: i32,
}

/// Un'ombra sul pavimento: quale (0..4 del gatto, 4 del cane), il centro e quanto scurisce, in trentaduesimi.
#[derive(Clone, Copy, Debug)]
pub struct Shade {
    pub mask: u8,
    pub x: i32,
    pub y: i32,
    pub depth: u32,
}

/// Passi in cui il cane resta spiaccicato contro l'ostacolo, prima di sedersi stordito.
const SPLAT_STEPS: u32 = 16;

/// Gli sprite e le righe della strada di un quadro, rifatti ogni volta nella stessa memoria.
pub struct Stage {
    pub cast: Cast,
    pub road: [AffineLine; ROAD_LINES],
    /// I lampioni sullo schermo: l'ascissa del vetro.
    pub lamps: Vec<i32>,
    /// I personaggi, nell'ordine in cui si dipingono, e le loro ombre.
    pub actors: Vec<Actor>,
    pub shades: Vec<Shade>,
    /// Dove guarda la telecamera in questo quadro: fra il passo prima e l'ultimo.
    pub cam: f32,
}

impl Default for Stage {
    fn default() -> Self {
        Self::new()
    }
}

impl Stage {
    pub fn new() -> Self {
        Self {
            cast: Cast(Vec::with_capacity(rusty_ppu::MAX_SPRITES)),
            road: [AffineLine::default(); ROAD_LINES],
            lamps: Vec::with_capacity(4),
            actors: Vec::with_capacity(24),
            shades: Vec::with_capacity(8),
            cam: 0.0,
        }
    }

    /// Il quadro all'ultimo passo.
    pub fn set(&mut self, art: &Art, g: &Game, shake: (i32, i32), blink: bool) {
        self.set_at(art, g, shake, blink, 1.0);
    }

    /// Il quadro a `alpha` (da 0 a 1) fra il passo prima e l'ultimo. Il gioco va a passi fissi e lo schermo no: senza,
    /// quando un quadro arriva tardi la strada salta avanti di due passi, e alle velocità alte si vede.
    pub fn set_at(&mut self, art: &Art, g: &Game, shake: (i32, i32), blink: bool, alpha: f32) {
        let late = 1.0 - alpha.clamp(0.0, 1.0);
        let cam = g.dist - (g.dist - g.before) * late;
        let cat_y = g.y - (g.y - g.y_before) * late;
        self.cam = cam;
        let cast = &mut self.cast;
        cast.0.clear();
        self.lamps.clear();
        self.actors.clear();
        self.shades.clear();
        let (dx, dy) = shake;
        let ground = GROUND as i32 + dy;
        // I premi davanti, poi gli ostacoli; i lampioni in fondo.
        for pass in 0..3 {
            for t in &g.things {
                let order = match t.kind {
                    Kind::Fish | Kind::Gold | Kind::Mouse => 0,
                    Kind::Lamp => 2,
                    _ => 1,
                };
                if order != pass || t.done && matches!(t.kind, Kind::Fish | Kind::Gold | Kind::Mouse) {
                    continue;
                }
                let Some(piece) = art.thing(t.kind, t.age) else { continue };
                let x = (t.x - t.vx * late - cam) as i32 + dx;
                if x < -200 || x > W as i32 + 40 {
                    continue;
                }
                let tall = piece.rows as i32 * 16;
                let y = match t.kind {
                    Kind::Ledge => t.top() as i32,
                    Kind::Hole => GROUND as i32 - 2,
                    Kind::Fish | Kind::Gold => t.y as i32 - 16 + (rusty_fx::math::sinf(t.age as f32 * 0.08 + t.x) * 3.0) as i32,
                    _ => t.y as i32 - tall,
                } + dy;
                cast.put(piece, x, y, false, false);
                if t.kind == Kind::Lamp {
                    self.lamps.push(x + 15);
                }
            }
        }
        Art::road_lines(cam, &mut self.road);

        // I cani: inseguono, schiacciati, scappano, sbattono, stanno lì storditi con le stelline.
        let toons = &art.toons;
        for t in g.things.iter().filter(|t| t.kind == Kind::Dog) {
            let w = Kind::Dog.size().0 as i32;
            let left = (t.x - t.vx * late - cam) as i32 + dx;
            if left < -260 || left > W as i32 + 200 {
                continue;
            }
            let mid = left + w / 2;
            let mut put = |who: Who, x: i32, y: i32| self.actors.push(Actor { who, x, y, clip: H as i32 });
            let wall = |who: Who, gap: i32| {
                let tn = who.toon(toons);
                left + w - (tn.pic.w as i32 - tn.ax) + gap
            };
            if t.crash > 0 && t.crash < SPLAT_STEPS {
                // Contro il muro, tremando.
                let shiver = if t.crash < 8 { (t.crash as i32 % 2) * 2 - 1 } else { 0 };
                put(Who::Splat, wall(Who::Splat, 3) + shiver, ground);
                self.shades.push(Shade { mask: 4, x: left + w - 24, y: ground, depth: 12 });
            } else if t.crash > 0 {
                let who = Who::Dazed((t.crash / 16 % 2) as u8);
                let x = wall(who, -2);
                put(who, x, ground);
                self.shades.push(Shade { mask: 4, x: x + 4, y: ground, depth: 14 });
                // Tre stelline girano attorno alla testa: quelle dietro più piccole.
                let head = (x + toons.foe.head.0, ground + toons.foe.head.1);
                for k in 0..3 {
                    let a = t.crash as f32 * 0.13 + k as f32 * core::f32::consts::TAU / 3.0;
                    let (c, s) = (rusty_fx::math::cosf(a), rusty_fx::math::sinf(a));
                    put(if s > 0.0 { Who::Star } else { Who::SmallStar }, head.0 + (c * 28.0) as i32, head.1 + (s * 8.0) as i32);
                }
            } else if t.flee > 0 && t.flee < FLAT_STEPS {
                put(Who::Flat, mid, ground);
                self.shades.push(Shade { mask: 4, x: mid, y: ground, depth: 14 });
            } else if t.flee > 0 {
                put(Who::Zoom, mid - 40, ground - toons.foe.lift);
                put(Who::Flee((t.flee / 2 % DOG_FRAMES as u32) as u8), mid, ground);
                self.shades.push(Shade { mask: 4, x: mid, y: ground, depth: 14 });
            } else {
                put(Who::Chase((t.age / 4 % DOG_FRAMES as u32) as u8), mid, ground);
                self.shades.push(Shade { mask: 4, x: mid, y: ground, depth: 14 });
            }
        }

        // Davanti a tutti il gatto, con l'ombra sul pavimento che ha sotto: più piccola e chiara quanto più è in alto.
        if let Some(floor) = g.floor() {
            let high = (floor - cat_y).max(0.0);
            let size = ((high / 34.0) as u8).min(3);
            let depth = (15.0 - high / 14.0).max(4.0) as u32;
            self.shades.push(Shade { mask: size, x: CAT_X as i32 + 2 + dx, y: floor as i32 + dy, depth });
        }
        if !blink {
            let who = match g.pose() {
                Pose::Hurt => Who::Hurt,
                _ if !g.ground && g.flip < 3 * SPIN_FRAMES as u32 => Who::Spin((g.flip / 3) as u8),
                Pose::Run if g.landed < 6 => Who::Land,
                Pose::Run => Who::Run(((cam / 10.0) as usize % RUN_FRAMES) as u8),
                Pose::Rise => Who::Rise,
                Pose::Fall => Who::Fall,
            };
            // Nel tombino il gatto sparisce sotto il bordo del marciapiede.
            self.actors.push(Actor { who, x: CAT_X as i32 + dx, y: cat_y as i32 + dy, clip: GROUND as i32 + 3 + dy });
        }
    }
}

/// Un quadro pronto da comporre.
pub struct Frame<'a> {
    pub art: &'a Art,
    pub stage: &'a Stage,
    pub game: &'a Game,
    pub fx: &'a Fx,
    pub texts: &'a Texts,
    pub mode: Mode,
    pub best: bool,
    pub since: u32,
    pub shake: (i32, i32),
}

const WHITE: u16 = 0xFFFF;
/// Quanto è larga la cornice rossa del colpo.
const STING: usize = 48;

/// La cornice rossa, forte `k` trentaduesimi: sale verso i bordi. Le righe in alto e in basso prendono tutte lo stesso
/// rosso, due punti alla volta; ai lati si aggiunge, punto per punto, quanto manca.
fn sting(rows: &mut [u16], y0: usize, k: u32) {
    let ramp: [u16; STING] = core::array::from_fn(|e| ((STING - e) as u32 * k * 16 / (STING as u32 * 32)) as u16);
    for (i, row) in rows.chunks_mut(W).enumerate() {
        let y = y0 + i;
        let ey = y.min(H - 1 - y);
        let base = if ey < STING { ramp[ey] } else { 0 };
        if base > 0 {
            color::add_all(row, base << 11);
        }
        for (x, &r) in ramp.iter().enumerate().take_while(|(_, r)| **r > base) {
            let more = (r - base) << 11;
            row[x] = color::add(row[x], more);
            row[W - 1 - x] = color::add(row[W - 1 - x], more);
        }
    }
}

/// Il velo sotto le scritte: metà della luce sul titolo, tre ottavi a fine partita. Due punti alla volta.
fn dim(rows: &mut [u16], half: bool) {
    // SAFETY: due u16 qualsiasi formano un u32 valido, e viceversa.
    let (before, words, after) = unsafe { rows.align_to_mut::<u32>() };
    let one = |p: u16| if half { p >> 1 & 0x7BEF } else { (p >> 1 & 0x7BEF) - (p >> 3 & 0x18E3) };
    for p in before.iter_mut().chain(after.iter_mut()) {
        *p = one(*p);
    }
    for w in words {
        *w = if half { *w >> 1 & 0x7BEF_7BEF } else { (*w >> 1 & 0x7BEF_7BEF) - (*w >> 3 & 0x18E3_18E3) };
    }
}

impl Frame<'_> {
    fn center(rows: &mut [u16], y0: usize, m: &Mask, y: i32, c: u16) {
        m.paint(rows, W, y0, (W as i32 - m.w as i32) / 2, y, |_| c);
    }
}

impl rusty_sdk::Picture for Frame<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y0: usize) {
        let (art, fx, t) = (self.art, self.fx, self.texts);
        let scene = Scene {
            palette: art.palette(),
            backdrop: 0,
            layers: art.layers(self.stage.cam, self.shake, &self.stage.road),
            sprites: &self.stage.cast.0,
            sprite_tiles: art.sprites(),
        };
        rusty_ppu::render_band(&scene, rows, width, y0);
        let band = (y0 as i32, (y0 + rows.len() / width) as i32);

        // La luce calda dei lampioni.
        let top = CONE_TOP + self.shake.1;
        if band.1 > top {
            for &x in &self.stage.lamps {
                t.cone.paint(rows, W, y0, x - t.cone.w as i32 / 2, top);
            }
        }
        // Le ombre, poi i personaggi.
        let toons = &art.toons;
        for s in &self.stage.shades {
            let m = if s.mask == 4 { &toons.foe.shadow } else { &toons.shadow[s.mask as usize] };
            let y = s.y - m.h as i32 / 2;
            if band.1 > y && band.0 < y + m.h as i32 {
                m.shade(rows, W, y0, s.x - m.w as i32 / 2, y, s.depth);
            }
        }
        for a in &self.stage.actors {
            let toon = a.who.toon(toons);
            let (from, to) = toon.rows(a.y);
            let to = to.min(a.clip);
            if band.1 <= from || band.0 >= to {
                continue;
            }
            // Sotto `clip` non si dipinge: si passa solo la parte di fascia che sta sopra.
            let keep = ((to - band.0).clamp(0, band.1 - band.0)) as usize * W;
            toon.paint(&mut rows[..keep], W, y0, a.x, a.y);
        }
        fx.sparks.paint(rows, W, y0, (0, 0));
        for p in &fx.pops {
            let fade = (p.left as u32 * 32 / 20).min(32);
            p.glow.glow(rows, W, y0, p.x as i32 - 12, p.y as i32 - 12, fade, |_| p.color);
            p.mask.paint(rows, W, y0, p.x as i32, p.y as i32, |_| color::mix(0, p.color, fade.max(1)));
        }
        if let Some(b) = &fx.boom_art {
            for boom in &fx.booms {
                let fade = (boom.left as u32 * 32 / 12).min(32);
                let jolt = if boom.left > 34 { (boom.left as i32 % 2) * 4 - 2 } else { 0 };
                let (x, y) = ((boom.x - self.stage.cam) as i32 + self.shake.0 + jolt, boom.y as i32 + self.shake.1 - (42 - boom.left as i32) / 3);
                let (bx, by) = (x - b.rim.w as i32 / 2, y - b.rim.h as i32 / 2);
                if band.1 <= by || band.0 >= by + b.rim.h as i32 {
                    continue;
                }
                b.rim.paint(rows, W, y0, bx, by, |_| color::mix(0, color::hex(0x1C1018), fade));
                b.burst.paint(rows, W, y0, bx, by, |my| color::mix(0, color::mix(color::hex(0xFFF2A0), color::hex(0xFFB020), (my as u32 * 32 / b.burst.h as u32).min(32)), fade));
                let (tx, ty) = (x - b.text.w as i32 / 2, y - b.text.h as i32 / 2);
                b.shadow.paint(rows, W, y0, tx - 4 + 2, ty - 4 + 3, |_| color::mix(0, color::hex(0x1C1018), fade));
                b.text.paint(rows, W, y0, tx, ty, |my| color::mix(0, color::mix(color::hex(0xFF5A3A), color::hex(0xC81828), (my as u32 * 32 / b.text.h as u32).min(32)), fade));
            }
        }
        // Il rosso ai bordi dopo un colpo: si tocca solo la cornice.
        if fx.sting > 0 {
            sting(rows, y0, fx.sting as u32 * 32 / 40);
        }

        // In alto: i punti, le vite, il record, la pausa.
        if self.mode == Mode::Play || self.mode == Mode::Pause {
            let (_, m, g) = &t.score;
            g.glow(rows, W, y0, 24 - 10, 0, 14, |_| color::hex(0xFF8A3A));
            m.paint(rows, W, y0, 24, 10, |my| color::mix(WHITE, color::hex(0xFFC98A), (my as u32 * 32 / m.h.max(1) as u32).min(32)));
            for i in 0..self.game.lives as i32 {
                toons.head.pic.paint(rows, W, y0, 22 + i * 34, 58);
            }
            t.record.1.paint(rows, W, y0, (W as i32 - t.record.1.w as i32) / 2, 18, |_| color::hex(0xC3C8E6));
            t.tag.paint(rows, W, y0, (W as i32 - t.tag.w as i32) / 2, 46, |_| color::hex(0x9AA0C0));
            if self.mode == Mode::Play {
                for x in [PAUSE.x + 38, PAUSE.x + 52] {
                    for y in 24.max(band.0)..44.min(band.1) {
                        for p in &mut rows[(y - y0 as i32) as usize * W + x as usize..][..6] {
                            *p = color::mix(*p, WHITE, 26);
                        }
                    }
                }
            }
        }

        if self.mode != Mode::Play {
            dim(rows, self.mode == Mode::Title);
            let enter = (self.since.min(20) * 32 / 20).max(1);
            match self.mode {
                Mode::Title => {
                    let (lx, ly) = ((W as i32 - t.logo.w as i32) / 2, 60);
                    let pulse = 22 + (rusty_fx::math::sinf(fx.age as f32 * 0.05) * 8.0) as u32;
                    t.logo_glow.glow(rows, W, y0, lx - 28, ly - 28, pulse, |_| color::hex(0xFF6A1A));
                    let h = t.logo.h.max(1) as u32;
                    t.logo.paint(rows, W, y0, lx, ly, |my| color::mix(color::hex(0xFFE3A3), color::hex(0xD9481A), my as u32 * 32 / h));
                    let blink = 20 + (rusty_fx::math::sinf(fx.age as f32 * 0.08) * 12.0) as u32;
                    t.start.paint(rows, W, y0, (W as i32 - t.start.w as i32) / 2, 230, |_| color::mix(0, color::hex(0xFFB27A), blink.min(32)));
                    for (i, m) in t.how.iter().enumerate() {
                        Self::center(rows, y0, m, 290 + i as i32 * 34, color::hex(0xD3D8F0));
                    }
                    Self::center(rows, y0, &t.record.1, 410, color::hex(0xC3C8E6));
                }
                Mode::Pause => {
                    Self::center(rows, y0, &t.paused, 190, color::mix(0, WHITE, enter));
                    Self::center(rows, y0, &t.resume, 270, color::hex(0xC3C8E6));
                }
                Mode::Over => {
                    Self::center(rows, y0, &t.over, 110, color::mix(0, WHITE, enter));
                    let (_, m, g) = &t.big;
                    g.glow(rows, W, y0, (W as i32 - m.w as i32) / 2 - 18, 190 - 18, 20, |_| color::hex(0xFF6A1A));
                    Self::center(rows, y0, m, 190, color::hex(0xFFE3A3));
                    if self.best {
                        Self::center(rows, y0, &t.best, 300, color::hex(0x8FF0FF));
                    }
                    Self::center(rows, y0, &t.again, 360, color::hex(0xC3C8E6));
                }
                Mode::Clear => {
                    let (_, m, _) = &t.score;
                    Self::center(rows, y0, &t.heading, 130, color::mix(0, color::hex(0xFFE3A3), enter));
                    Self::center(rows, y0, &t.name, 220, color::mix(0, color::hex(0xFFB27A), enter));
                    Self::center(rows, y0, m, 290, WHITE);
                    // Il cartello è fermo: dopo l'entrata non si ridisegna più, come la pausa.
                    Self::center(rows, y0, &t.go_on, 380, color::mix(0, color::hex(0xC3C8E6), enter));
                }
                Mode::Won => {
                    Self::center(rows, y0, &t.won, 110, color::mix(0, WHITE, enter));
                    let (_, m, g) = &t.big;
                    g.glow(rows, W, y0, (W as i32 - m.w as i32) / 2 - 18, 190 - 18, 20, |_| color::hex(0xFF6A1A));
                    Self::center(rows, y0, m, 190, color::hex(0xFFE3A3));
                    if self.best {
                        Self::center(rows, y0, &t.best, 300, color::hex(0x8FF0FF));
                    }
                    Self::center(rows, y0, &t.again, 360, color::hex(0xC3C8E6));
                }
                Mode::Play => {}
            }
            t.exit.paint(rows, W, y0);
        }
    }
}
