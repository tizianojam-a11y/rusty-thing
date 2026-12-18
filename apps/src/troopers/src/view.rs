//! Ciò che si vede: lo sfondo e gli sprite li fa la PPU, e sopra ci vanno le cose che girano o si leggono.

use crate::{
    art::{Art, CLOUD_SPLIT, CLOUDS, Cast, Piece},
    game::{BARREL, Fall, GROUND, Game, PIVOT, Phase, W, cos, sin},
};
use alloc::vec::Vec;
use core::fmt::Write;
use rusty_ppu::{MAX_LAYERS, Rgb565, Scene, rgb};
use rusty_sdk::Picture;
use rusty_ui::{
    Align, Painter, Rect,
    font::{BODY, SMALL, TITLE},
    theme::{Color, DARK, mix},
};

/// Passi in cui si vede il numero dell'ondata appena cominciata: due secondi.
const BANNER_STEPS: u32 = 120;

/// Quanti sprite ha la PPU.
const SPRITES: usize = 512;
/// Dove si tocca per fermarsi.
pub const PAUSE: Rect = Rect { x: W as i32 - 88, y: 0, w: 88, h: 64 };
/// Il tasto per tornare alla schermata iniziale del tablet: c'è quando il gioco è fermo.
/// La parola del tasto per uscire.
pub fn exit_word(english: bool) -> &'static str {
    if english { ENGLISH.exit } else { ITALIAN.exit }
}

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

/// Una riga corta, scritta senza chiedere memoria.
struct Line([u8; 40], usize);

impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let to = self.0.get_mut(self.1..self.1 + s.len()).ok_or(core::fmt::Error)?;
        to.copy_from_slice(s.as_bytes());
        self.1 += s.len();
        Ok(())
    }
}

impl Line {
    fn new(args: core::fmt::Arguments) -> Self {
        let mut l = Self([0; 40], 0);
        let _ = l.write_fmt(args);
        l
    }
    fn text(&self) -> &str {
        core::str::from_utf8(&self.0[..self.1]).unwrap_or("")
    }
}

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
    /// «Ondata 3», nei primi due secondi dell'ondata.
    banner: Option<Line>,
    mode: Mode,
    words: &'static Words,
    score: Line,
    wave: Line,
    record: Line,
    best: bool,
    /// Il tasto per uscire, uguale in tutti i giochi.
    exit: &'a rusty_fx::Exit,
}

impl<'a> Frame<'a> {
    /// `best`: questa partita ha fatto il record. `drift`: quanto si sono spostate le nuvole, in punti.
    pub fn new(art: &'a Art, exit: &'a rusty_fx::Exit, stage: &'a Stage, g: &Game, mode: Mode, (record, best): (u32, bool), english: bool, drift: f32, (dx, dy): (i32, i32)) -> Self {
        let words = if english { &ENGLISH } else { &ITALIAN };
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
            banner: (mode == Mode::Play && g.wave_age < BANNER_STEPS).then(|| Line::new(format_args!("{} {}", words.wave, g.wave))),
            mode,
            words,
            score: Line::new(format_args!("{}", g.score)),
            wave: Line::new(format_args!("{} {}", words.wave, g.wave)),
            record: Line::new(format_args!("{} {record}", words.record)),
            best,
            exit,
        }
    }
}

impl Picture for Frame<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        rusty_ppu::render_band(&self.scene, rows, width, y);
        for r in self.rods {
            r.paint(rows, width, y);
        }
        let mut p = Painter::new(rows, width, y as i32, &DARK);
        let w = self.words;
        for &(x, y, points) in self.gains {
            let text = Line::new(format_args!("+{points}"));
            p.label(&BODY, Rect::new(x - 40, y - 20, 80, 40), Align::Center, text.text().chars(), Color::Text, Color::Screen);
        }
        if let Some(b) = &self.banner {
            p.label(&TITLE, Rect::new(0, 200, width as i32, 44), Align::Center, b.text().chars(), Color::Text, Color::Screen);
        }
        if self.mode != Mode::Title {
            p.label(&TITLE, Rect::new(24, 0, 300, 64), Align::Left, self.score.text().chars(), Color::Text, Color::Screen);
            p.label(&SMALL, Rect::new(362, 0, 300, 64), Align::Center, self.wave.text().chars(), Color::Dim, Color::Screen);
            p.label(&SMALL, Rect::new(640, 0, 280, 64), Align::Right, self.record.text().chars(), Color::Dim, Color::Screen);
        }
        if self.mode != Mode::Play {
            drop(p);
            self.exit.paint(rows, width, y);
            p = Painter::new(rows, width, y as i32, &DARK);
        }
        let mut line = |font, y, text: &str, ink| p.label(font, Rect::new(0, y, width as i32, 44), Align::Center, text.chars(), ink, Color::Screen);
        match self.mode {
            Mode::Play => {
                for x in [PAUSE.x + 34, PAUSE.x + 48] {
                    p.fill(Rect::new(x, 22, 6, 20), Color::Dim);
                }
            }
            Mode::Title => {
                line(&TITLE, 152, "Rusty-troopers", Color::Text);
                line(&BODY, 202, w.start, Color::AccentPressed);
                line(&SMALL, 256, w.how[0], Color::Dim);
                line(&SMALL, 284, w.how[1], Color::Dim);
                line(&SMALL, 312, w.how[2], Color::Dim);
                line(&SMALL, 552, self.record.text(), Color::Dim);
            }
            Mode::Pause => {
                line(&TITLE, 200, w.paused, Color::Text);
                line(&SMALL, 250, w.resume, Color::Dim);
            }
            Mode::Over => {
                line(&TITLE, 200, w.over, Color::Text);
                if self.best {
                    line(&BODY, 250, w.best, Color::AccentPressed);
                }
                line(&SMALL, 300, w.again, Color::Dim);
            }
        }
    }
}
