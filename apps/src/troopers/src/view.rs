//! Ciò che si vede: lo sfondo e gli sprite li fa la PPU, e sopra ci vanno le cose che girano o si leggono.

use crate::{
    art::{Art, CLOUD_SPLIT, CLOUDS, Cast, Piece},
    game::{BARREL, Fall, GROUND, Game, PIVOT, Phase, W, cos, sin},
};
use alloc::{format, vec::Vec};
use rusty_fx::{Mask, Writer, color::hex};
use rusty_ppu::{MAX_LAYERS, Rgb565, Scene, rgb};
use rusty_sdk::Picture;
use rusty_ui::{
    Painter, Rect,
    theme::{Color, DARK, mix},
};

/// Passi in cui si vede il numero dell'ondata appena cominciata: due secondi.
const BANNER_STEPS: u32 = 120;

/// Quanti sprite ha la PPU.
const SPRITES: usize = 512;
/// Dove si tocca per fermarsi.
pub const PAUSE: Rect = Rect { x: W as i32 - 88, y: 0, w: 88, h: 64 };
/// Il tasto per tornare alla schermata iniziale del tablet: c'è quando il gioco è fermo.
pub const EXIT: Rect = {
    let a = rusty_fx::exit::AREA;
    Rect { x: a.x, y: a.y, w: a.w, h: a.h }
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Title,
    Play,
    Pause,
    Over,
}

/// Le parole, nelle due lingue.
struct Words {
    start: &'static str,
    how: [&'static str; 3],
    wave: &'static str,
    record: &'static str,
    paused: &'static str,
    resume: &'static str,
    over: &'static str,
    best: &'static str,
    again: &'static str,
    exit: &'static str,
}

const ITALIAN: Words = Words {
    start: "Tocca per cominciare",
    how: ["Il dito punta il cannone e spara. Ogni colpo costa un punto.", "Quattro uomini a terra dallo stesso lato lo fanno saltare.", "Col joystick: levetta per girare, A per sparare, Menu per la pausa."],
    wave: "Ondata",
    record: "Record",
    paused: "In pausa",
    resume: "Tocca per riprendere",
    over: "Cannone distrutto",
    best: "Nuovo record",
    again: "Tocca per rigiocare",
    exit: "Esci",
};
const ENGLISH: Words = Words {
    start: "Touch to start",
    how: ["Your finger aims the gun and fires. Each shot costs a point.", "Four men on the ground on one side will blow it up.", "With a gamepad: stick to turn, A to fire, Menu to pause."],
    wave: "Wave",
    record: "Best",
    paused: "Paused",
    resume: "Touch to resume",
    over: "Gun destroyed",
    best: "New best",
    again: "Touch to play again",
    exit: "Exit",
};

/// Le scritte, col carattere da cartone animato dei giochi, già in forma di maschera: quelle fisse una volta sola, i numeri
/// quando cambiano.
pub struct Texts {
    writer: Writer,
    words: &'static Words,
    title: Mask,
    start: Mask,
    how: [Mask; 3],
    paused: Mask,
    resume: Mask,
    over: Mask,
    best: Mask,
    again: Mask,
    score: (u32, Mask),
    /// L'ondata: piccola in alto, grande nei primi due secondi.
    wave: (u32, Mask, Mask),
    record: (u32, Mask),
    /// "+N" per ogni N già visto: sono pochi.
    gains: Vec<(u32, Mask)>,
    /// Il tasto per uscire, uguale in tutti i giochi.
    pub exit: rusty_fx::Exit,
}

impl Texts {
    pub fn new(english: bool) -> Self {
        let words = if english { &ENGLISH } else { &ITALIAN };
        let mut writer = Writer::cartoon();
        let w = &mut writer;
        let small = |w: &mut Writer, s: &str| w.text(22, false, 1, s);
        Self {
            title: w.text(64, true, 2, "Rusty-troopers"),
            start: w.text(32, true, 1, words.start),
            how: [small(w, words.how[0]), small(w, words.how[1]), small(w, words.how[2])],
            paused: w.text(56, true, 2, words.paused),
            resume: small(w, words.resume),
            over: w.text(56, true, 2, words.over),
            best: w.text(32, true, 1, words.best),
            again: small(w, words.again),
            score: (u32::MAX, Mask::default()),
            wave: (u32::MAX, Mask::default(), Mask::default()),
            record: (u32::MAX, Mask::default()),
            gains: Vec::new(),
            exit: rusty_fx::Exit::new(words.exit, w),
            writer,
            words,
        }
    }

    /// Rifà le scritte dei numeri che sono cambiati.
    pub fn update(&mut self, g: &Game, record: u32) {
        let w = &mut self.writer;
        if self.score.0 != g.score {
            self.score = (g.score, w.text(48, true, 1, &format!("{}", g.score)));
        }
        if self.wave.0 != g.wave {
            let line = format!("{} {}", self.words.wave, g.wave);
            self.wave = (g.wave, w.text(26, false, 1, &line), w.text(60, true, 2, &line));
        }
        if self.record.0 != record {
            self.record = (record, w.text(26, false, 1, &format!("{} {record}", self.words.record)));
        }
        for p in &g.gains {
            if !self.gains.iter().any(|(n, _)| *n == p.points) {
                self.gains.push((p.points, w.text(30, true, 1, &format!("+{}", p.points))));
            }
        }
    }

    fn gain(&self, points: u32) -> Option<&Mask> {
        self.gains.iter().find(|(n, _)| *n == points).map(|(_, m)| m)
    }
}

/// Una scritta con la sua ombra scura sotto, che la stacca dal cielo.
fn put(rows: &mut [u16], width: usize, y0: usize, m: &Mask, (x, y): (i32, i32), ink: u16) {
    m.paint(rows, width, y0, x + 2, y + 3, |_| hex(0x0C0A16));
    m.paint(rows, width, y0, x, y, |_| ink);
}

const TEXT: u16 = 0xFFFF;
const DIM: u16 = 0xC65C; // #C3C8E6
const ACCENT: u16 = 0xFD8F; // #FFB27A

/// Un segmento dai capi tondi, coi bordi sfumati.
#[derive(Clone, Copy)]
struct Rod {
    a: (f32, f32),
    b: (f32, f32),
    r: f32,
    color: Rgb565,
}

impl Rod {
    fn paint(&self, rows: &mut [u16], width: usize, y0: usize) {
        let ((ax, ay), (bx, by), r) = (self.a, self.b, self.r);
        let height = rows.len() / width;
        let range = |a: f32, b: f32, from: usize, len: usize| {
            let (low, high) = (a.min(b) - r - 1.0 - from as f32, a.max(b) + r + 2.0 - from as f32);
            (low.max(0.0) as usize).min(len)..(high.max(0.0) as usize).min(len)
        };
        let (dx, dy) = (bx - ax, by - ay);
        let scale = 1.0 / (dx * dx + dy * dy).max(0.01);
        for j in range(ay, by, y0, height) {
            let py = (y0 + j) as f32 + 0.5 - ay;
            for i in range(ax, bx, 0, width) {
                let px = i as f32 + 0.5 - ax;
                let t = ((px * dx + py * dy) * scale).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * dx, py - t * dy);
                // La distanza dal bordo, senza radici: vicino al bordo è la stessa.
                let cover = ((r * r - ex * ex - ey * ey) / (2.0 * r) + 0.5).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let p = &mut rows[j * width + i];
                    *p = mix(*p, self.color, (cover * 15.0) as u16);
                }
            }
        }
    }
}

/// Gli sprite e i segmenti di un quadro, rifatti ogni volta nella stessa memoria.
pub struct Stage {
    cast: Cast,
    rods: Vec<Rod>,
    /// Punti presi da poco: dove, e quanti.
    gains: Vec<(i32, i32, u32)>,
}

impl Default for Stage {
    fn default() -> Self {
        Self::new()
    }
}

impl Stage {
    pub fn new() -> Self {
        Self { cast: Cast(Vec::with_capacity(SPRITES)), rods: Vec::with_capacity(32), gains: Vec::with_capacity(16) }
    }

    /// Mette in scena la partita, tutta spostata di `shake` punti: la scossa di un'esplosione.
    pub fn set(&mut self, art: &Art, g: &Game, shake: (i32, i32)) {
        let (cast, rods) = (&mut self.cast, &mut self.rods);
        cast.0.clear();
        rods.clear();
        self.gains.clear();
        self.gains.extend(g.gains.iter().map(|p| (p.x as i32 + shake.0, p.y as i32 + shake.1, p.points)));
        let t = g.age as usize;
        let middle = |cast: &mut Cast, p: Piece, (x, y): (f32, f32), (w, h): (f32, f32), flip| cast.put(p, x - w / 2.0, y - h / 2.0, flip);
        // Davanti il fuoco, poi le bombe, gli uomini, il cannone, e gli aerei in fondo.
        for p in &g.puffs {
            let age = (p.whole - p.left) as usize;
            let piece = if p.heavy { art.shard[age / 5 % 4] } else { art.puff[age * 6 / p.whole as usize] };
            middle(cast, piece, (p.x, p.y), (16.0, 16.0), false);
        }
        let gone = g.phase == Phase::Over;
        let (s, c) = (sin(g.angle), cos(g.angle));
        if g.flash() && !gone {
            let far = BARREL + 6.0;
            middle(cast, art.puff[1], (PIVOT.0 + s * far, PIVOT.1 - c * far), (16.0, 16.0), false);
        }
        for b in &g.bombs {
            middle(cast, art.bomb, (b.x, b.y), (16.0, 32.0), false);
        }
        for m in &g.men {
            let pose = match m.fall {
                Fall::Landed => art.stand,
                Fall::Storm { wait: 0, .. } => art.run[t / 7 % 2],
                Fall::Storm { .. } => art.stand,
                _ => art.hang,
            };
            // Guardano tutti il cannone.
            cast.put(pose, m.x - 8.0, m.y - 32.0, !m.left());
            match m.fall {
                Fall::Open => cast.put(art.chute, m.x - 16.0, m.y - 48.0, false),
                Fall::Torn => cast.put(art.torn, m.x - 8.0, m.y - 52.0, (t / 4).is_multiple_of(2)),
                _ => {}
            }
        }
        cast.put(if gone { art.ruin } else { art.bunker }, W / 2.0 - 48.0, GROUND - 64.0, false);
        for p in &g.planes {
            let frames = if p.jet { &art.jet } else { &art.heli };
            middle(cast, frames[t / 3 % 2], (p.x, p.y), (64.0, 32.0), p.vx < 0.0);
        }
        for b in &g.bullets {
            let (dx, dy) = b.tail(9.0);
            rods.push(Rod { a: (b.x - dx, b.y - dy), b: (b.x, b.y), r: 2.6, color: rgb(232, 80, 26) });
            rods.push(Rod { a: (b.x - dx * 0.4, b.y - dy * 0.4), b: (b.x, b.y), r: 1.5, color: rgb(255, 244, 200) });
        }
        if !gone {
            let at = |d: f32, side: f32| (PIVOT.0 + s * d + c * side, PIVOT.1 - c * d + s * side);
            for (from, to, r, side, color) in [
                (0.0, BARREL, 7.0, 0.0, rgb(12, 12, 18)),
                (0.0, BARREL, 5.6, 0.0, rgb(74, 86, 108)),
                (4.0, BARREL - 2.0, 1.6, -2.0, rgb(160, 176, 202)),
                (BARREL - 9.0, BARREL - 2.0, 6.4, 0.0, rgb(232, 80, 26)),
                (0.0, 0.1, 11.0, 0.0, rgb(12, 12, 18)),
                (0.0, 0.1, 9.6, 0.0, rgb(104, 120, 146)),
                (0.0, 0.1, 4.0, 0.0, rgb(249, 160, 63)),
            ] {
                rods.push(Rod { a: at(from, side), b: at(to, side), r, color });
            }
        }
        if shake != (0, 0) {
            let (dx, dy) = shake;
            for p in &mut cast.0 {
                (p.x, p.y) = (p.x + dx as i16, p.y + dy as i16);
            }
            for r in rods.iter_mut() {
                let (fx, fy) = (dx as f32, dy as f32);
                (r.a, r.b) = ((r.a.0 + fx, r.a.1 + fy), (r.b.0 + fx, r.b.1 + fy));
            }
        }
    }
}

/// Un quadro pronto da comporre.
pub struct Frame<'a> {
    scene: Scene<'a>,
    rods: &'a [Rod],
    gains: &'a [(i32, i32, u32)],
    /// «Ondata 3» grande, nei primi due secondi dell'ondata.
    banner: bool,
    mode: Mode,
    texts: &'a Texts,
    best: bool,
}

impl<'a> Frame<'a> {
    /// `best`: questa partita ha fatto il record. `drift`: quanto si sono spostate le nuvole, in punti.
    pub fn new(art: &'a Art, texts: &'a Texts, stage: &'a Stage, g: &Game, mode: Mode, best: bool, drift: f32, (dx, dy): (i32, i32)) -> Self {
        let mut layers = [None; MAX_LAYERS];
        let mut back = art.layer();
        (back.scroll_x, back.scroll_y) = (-dx, -dy);
        // Il primo layer sta davanti: prima le nuvole, poi il cielo pieno.
        layers[2] = Some(back);
        // Due strisce di nuvole: quella in alto è più lontana, e va più piano.
        let middle = CLOUD_SPLIT;
        for (i, (rows, speed)) in [((CLOUDS.0, middle), 0.55), ((middle, CLOUDS.1), 1.0)].into_iter().enumerate() {
            let mut l = art.clouds((rows.0 + dy, rows.1 + dy), (drift * speed) as i32);
            (l.scroll_x, l.scroll_y) = (l.scroll_x - dx, l.scroll_y - dy);
            layers[i] = Some(l);
        }
        Self {
            scene: Scene { palette: &art.palette, backdrop: 0, layers, sprites: &stage.cast.0, sprite_tiles: art.sprites() },
            rods: &stage.rods,
            gains: &stage.gains,
            banner: mode == Mode::Play && g.wave_age < BANNER_STEPS,
            mode,
            texts,
            best,
        }
    }
}

impl Picture for Frame<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        rusty_ppu::render_band(&self.scene, rows, width, y);
        for r in self.rods {
            r.paint(rows, width, y);
        }
        let t = self.texts;
        let wide = width as i32;
        for &(x, gy, points) in self.gains {
            if let Some(m) = t.gain(points) {
                put(rows, width, y, m, (x - m.w as i32 / 2, gy - m.h as i32 / 2), ACCENT);
            }
        }
        let center = |rows: &mut [u16], m: &Mask, at: i32, ink: u16| put(rows, width, y, m, ((wide - m.w as i32) / 2, at), ink);
        if self.banner {
            center(rows, &t.wave.2, 190, TEXT);
        }
        if self.mode != Mode::Title {
            put(rows, width, y, &t.score.1, (24, 6), TEXT);
            center(rows, &t.wave.1, 18, DIM);
            put(rows, width, y, &t.record.1, (920 - t.record.1.w as i32, 18), DIM);
        }
        if self.mode != Mode::Play {
            t.exit.paint(rows, width, y);
        }
        match self.mode {
            Mode::Play => {
                let mut p = Painter::new(rows, width, y as i32, &DARK);
                for x in [PAUSE.x + 34, PAUSE.x + 48] {
                    p.fill(Rect::new(x, 22, 6, 20), Color::Dim);
                }
            }
            Mode::Title => {
                center(rows, &t.title, 120, TEXT);
                center(rows, &t.start, 206, ACCENT);
                for (i, m) in t.how.iter().enumerate() {
                    center(rows, m, 262 + i as i32 * 32, DIM);
                }
                center(rows, &t.record.1, 540, DIM);
            }
            Mode::Pause => {
                center(rows, &t.paused, 180, TEXT);
                center(rows, &t.resume, 254, DIM);
            }
            Mode::Over => {
                center(rows, &t.over, 180, TEXT);
                if self.best {
                    center(rows, &t.best, 252, ACCENT);
                }
                center(rows, &t.again, 304, DIM);
            }
        }
    }
}
