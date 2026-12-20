//! Rustis: blocchi che cadono in un pozzo, righe piene che si sciolgono. Regole del genere, disegni e nome nostri.
//!
//! [`game`] sono le regole, [`art`] i disegni fatti all'avvio, [`view`] il quadro e gli effetti; qui si leggono dita, tasti
//! a schermo e gamepad, e si tiene il tempo a passi fissi. Si ridisegnano solo le fasce che cambiano: a gioco fermo lo
//! schermo non costa niente.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod art;
pub mod game;
pub mod sound;
pub mod view;

use alloc::{boxed::Box, vec::Vec};
use art::{Art, EXIT, HOLD, KEY_COUNT, Key, PAUSE, key_at, key_of};
use game::{Event, Game, Phase, STEP_US, Wish};
use rusty_fx::{Dirty, Writer};
use rusty_sdk::{App, BAND, Pad, TouchPoint, button, input, keep, kept, log, now, random, wait_until};
use view::{ENGLISH, Frame, Fx, ITALIAN, Mode, Texts};

/// Quanto si aspetta prima di credere a un tocco su una schermata appena comparsa.
const SETTLE_US: u64 = 600_000;
/// Ogni quanto si guarda il gamepad a schermo fermo: il dito sveglia da solo.
const LOOK_US: u64 = 40_000;
const MOST_STEPS: u64 = 4;
/// Spostamento che si ripete tenendo premuto: prima l'attesa, poi un passo ogni tanti.
const DAS: u16 = 10;
const ARR: u16 = 2;
/// Quanti punti di dito fanno una colonna, trascinando.
const DRAG_COL: i32 = 30;
const MARK: [u8; 2] = *b"R1";

fn best_so_far() -> u32 {
    let mut b = [0; 6];
    match kept(&mut b) {
        Some(6) if b[..2] == MARK => u32::from_le_bytes([b[2], b[3], b[4], b[5]]),
        _ => 0,
    }
}

fn remember(score: u32) {
    let s = score.to_le_bytes();
    if keep(&[MARK[0], MARK[1], s[0], s[1], s[2], s[3]]).is_err() {
        log!("il record non si è salvato");
    }
}

/// Un dito che trascina il pezzo nel pozzo.
struct Drag {
    id: u8,
    from: (i32, i32),
    at: (i32, i32),
    since: u64,
    cols: i32,
    moved: bool,
    /// Partito sul pezzo da parte o sulla pausa: non trascina e non gira.
    inert: bool,
}

/// Ciò che si chiede da dita, tasti e gamepad, un passo dopo l'altro.
#[derive(Default)]
struct Hands {
    drag: Option<Drag>,
    /// Tasti a schermo tenuti, un bit per tasto, nel passo prima.
    keys: u16,
    pad: u32,
    /// Da quanti passi si tiene uno spostamento, e in che verso.
    held: (i8, u16),
    /// Ciò che è arrivato tra un passo e l'altro, da dare al primo.
    once: Wish,
    armed: bool,
}

impl Hands {
    /// Legge l'istante: ciò che succede una volta (tocchi, pressioni) va in `once`, ciò che si tiene resta per [`Hands::wish`].
    /// Dà i tasti a schermo sotto un dito, un bit per tasto.
    fn read(&mut self, fingers: &[TouchPoint], pad: &Pad, t: u64) -> u16 {
        // Il dito che ha fatto partire la partita non conta finché non si stacca.
        if !self.armed {
            self.armed = fingers.is_empty();
            self.pad = pad.buttons;
            return 0;
        }
        let mut keys = 0u16;
        let mut board = None;
        for f in fingers {
            let (x, y) = (f.x as i32, f.y as i32);
            match key_at(x, y) {
                Some(k) => keys |= 1 << k,
                None => board = board.or(Some((f.id, x, y))),
            }
        }
        let fresh = keys & !self.keys;
        self.keys = keys;
        for i in 0..KEY_COUNT {
            if fresh & 1 << i == 0 {
                continue;
            }
            match key_of(i) {
                Key::SpinLeft => self.once.spin = -1,
                Key::SpinRight => self.once.spin = 1,
                Key::Drop => self.once.hard = true,
                Key::Left | Key::Right | Key::Down => {}
            }
        }
        // Il gamepad: le pressioni nuove.
        let new = pad.buttons & !self.pad;
        self.pad = pad.buttons;
        if new & button::A != 0 {
            self.once.spin = 1;
        }
        if new & button::B != 0 {
            self.once.spin = -1;
        }
        if new & button::UP != 0 {
            self.once.hard = true;
        }
        if new & (button::X | button::Y | button::LB | button::RB) != 0 {
            self.once.hold = true;
        }
        // Il dito fuori dai tasti: nel pozzo trascina, sul pezzo da parte lo scambia.
        match (&mut self.drag, board) {
            (None, Some((id, x, y))) => {
                let inert = HOLD.contains(x, y) || PAUSE.contains(x, y);
                if HOLD.contains(x, y) {
                    self.once.hold = true;
                }
                self.drag = Some(Drag { id, from: (x, y), at: (x, y), since: t, cols: 0, moved: false, inert });
            }
            (Some(d), Some((id, x, y))) if d.id == id => {
                d.at = (x, y);
                let (dx, dy) = (x - d.from.0, y - d.from.1);
                if dx.abs() > 14 || dy.abs() > 14 {
                    d.moved = true;
                }
                // Si trascina in orizzontale solo finché il gesto non è chiaramente verso il basso.
                if !d.inert && (dy < 40 || dx.abs() * 2 > dy) {
                    let target = dx / DRAG_COL;
                    self.once.shift += (target - d.cols) as i8;
                    d.cols = target;
                }
            }
            (Some(d), _) => {
                let (dx, dy) = (d.at.0 - d.from.0, d.at.1 - d.from.1);
                let quick = t - d.since < 350_000;
                if d.inert {
                } else if !d.moved && quick {
                    self.once.spin = if d.from.0 >= art::W as i32 / 2 { 1 } else { -1 };
                } else if quick && dy > 60 && dy > dx.abs() * 3 / 2 {
                    self.once.hard = true;
                } else if dy < -60 && -dy > dx.abs() {
                    self.once.hold = true;
                }
                self.drag = None;
            }
            _ => {}
        }
        keys
    }

    /// Il desiderio di un passo; `first` è il primo passo dopo la lettura.
    fn wish(&mut self, pad: &Pad, first: bool) -> Wish {
        let mut w = if first { core::mem::take(&mut self.once) } else { Wish::default() };
        let key = |k: Key| (0..KEY_COUNT).any(|i| key_of(i) == k && self.keys & 1 << i != 0);
        let stick = pad.left.0 as i32;
        let left = key(Key::Left) || pad.buttons & button::LEFT != 0 || stick < -16000;
        let right = key(Key::Right) || pad.buttons & button::RIGHT != 0 || stick > 16000;
        let dir = right as i8 - left as i8;
        if dir == 0 {
            self.held = (0, 0);
        } else if dir != self.held.0 {
            self.held = (dir, 0);
            w.shift += dir;
        } else {
            self.held.1 += 1;
            if self.held.1 >= DAS && (self.held.1 - DAS) % ARR == 0 {
                w.shift += dir;
            }
        }
        let drag_down = self.drag.as_ref().is_some_and(|d| !d.inert && d.at.1 - d.from.1 > 40 && d.at.1 - d.from.1 > (d.at.0 - d.from.0).abs() * 2);
        w.soft = key(Key::Down) || pad.buttons & button::DOWN != 0 || pad.left.1 > 16000 || drag_down;
        w
    }
}

#[derive(Default)]
struct Meter {
    frames: u32,
    sum: u64,
    worst: u64,
    bands: u64,
}

pub fn main(mut app: App) {
    let start = now();
    let mut writer = Writer::cartoon();
    let art = Box::new(Art::new(app.english, &mut writer));
    let words = if app.english { &ENGLISH } else { &ITALIAN };
    let mut texts = Box::new(Texts::new(words, &mut writer));
    log!("disegni pronti in {} ms", (now() - start) / 1000);

    let mut seed = [0; 4];
    random(&mut seed);
    let mut seed = u32::from_le_bytes(seed);
    let mut game = Box::new(Game::new(seed));
    let mut fx = Box::new(Fx::new(seed));
    let mut score = sound::Score::new();
    let (_, h) = app.screen.size();
    let mut dirty = Dirty::new(h / BAND, BAND);
    let (mut mode, mut since, mut record, mut best) = (Mode::Title, now(), best_so_far(), false);
    let mut hands = Hands::default();
    let (mut pressed, mut clock, mut steps_in_mode, mut meter) = (true, now(), 0u32, Meter::default());
    // Dopo la fine il pozzo diventa grigio dal basso: quanti passi sono passati.
    let mut fading: Option<u32> = None;
    let mut spans: Vec<(i32, i32)> = Vec::with_capacity(32);
    let mut last_spans: Vec<(i32, i32)> = Vec::with_capacity(32);
    let mut lit = 0u16;
    texts.update(&mut writer, &game, record);
    loop {
        let (touch, pad) = input();
        let t = now();
        let fingers = touch.active();
        let finger = touch.primary();
        let menu_keys = pad.buttons & (button::A | button::B | button::MENU | button::VIEW);
        let down = finger.is_some() || menu_keys != 0;
        let tap = down && !pressed;
        pressed = down;
        let was = mode;
        let lit_now = if mode == Mode::Play { hands.read(fingers, &pad, t) } else { 0 };

        let on = |r: &art::Rect| finger.is_some_and(|f| r.contains(f.x as i32, f.y as i32));
        if mode != Mode::Play && tap && t - since > SETTLE_US && (on(&EXIT) || pad.buttons & button::B != 0) {
            return;
        }
        match mode {
            Mode::Play => {
                if fading.is_none() && (on(&PAUSE) && tap || pad.buttons & button::MENU != 0 && tap) {
                    mode = Mode::Pause;
                }
            }
            Mode::Pause if tap && t - since > SETTLE_US / 2 => mode = Mode::Play,
            Mode::Title | Mode::Over if tap && t - since > SETTLE_US => {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *game = Game::new(seed);
                fx.clear();
                (mode, best, meter, fading) = (Mode::Play, false, Meter::default(), None);
                hands = Hands::default();
            }
            _ => {}
        }
        if mode != was {
            (since, steps_in_mode) = (t, 0);
            dirty.all();
            if mode == Mode::Play {
                clock = t;
            }
        }

        // I passi del gioco, a tempo fisso.
        let running = mode == Mode::Play;
        let animated = running || mode == Mode::Title || !fx.sparks.is_empty() || steps_in_mode < 24;
        let mut full = mode == Mode::Title;
        let due = (t - clock) / STEP_US;
        let steps = if animated { due.min(MOST_STEPS) } else { 0 };
        clock = if due > MOST_STEPS || !animated { t } else { clock + steps * STEP_US };
        for i in 0..steps {
            steps_in_mode = steps_in_mode.saturating_add(1);
            if running {
                let w = hands.wish(&pad, i == 0);
                if fading.is_none() {
                    game.step(w);
                    sound::hear(&game);
                } else {
                    game.events.clear();
                }
                fx.react(&game, &art, words, &mut writer);
                if game.events.iter().any(|e| !matches!(e, Event::Move | Event::Spin)) {
                    full = true;
                }
                if game.events.contains(&Event::Over) {
                    fading = Some(0);
                    let mean = meter.sum / meter.frames.max(1) as u64;
                    log!("partita finita al livello {}: {} punti, {} quadri, {mean} us in media, {} al massimo, {} fasce a quadro", game.level, game.score, meter.frames, meter.worst, meter.bands / meter.frames.max(1) as u64);
                }
                if let Some(f) = &mut fading {
                    *f += 1;
                    if *f % 3 == 0 {
                        game.grey(*f as usize / 3);
                        full = true;
                    }
                    if *f > 90 {
                        mode = Mode::Over;
                        (since, steps_in_mode) = (t, 0);
                        best = game.score > record;
                        if best {
                            record = game.score;
                            remember(record);
                        }
                        dirty.all();
                    }
                }
                if matches!(game.phase, Phase::Clear(_)) {
                    full = true;
                }
            }
            fx.step(mode == Mode::Title);
        }
        score.set(match mode {
            Mode::Play if fading.is_some() => sound::Tune::Over,
            Mode::Play => sound::Tune::Theme(sound::Score::layers(&game)),
            Mode::Over => sound::Tune::Over,
            _ => sound::Tune::Theme(0),
        });
        if texts.update(&mut writer, &game, record) {
            full = true;
        }
        if mode != Mode::Play && steps_in_mode < 24 {
            full = true;
        }

        // Quali fasce rifare: ciò che si muove ora e ciò che si muoveva prima.
        spans.clear();
        if running && game.phase == Phase::Fall {
            let top = game.piece.blocks().map(|b| b.1).min().unwrap_or(0) as i32;
            let bottom = game.ghost().blocks().map(|b| b.1).max().unwrap_or(0) as i32 + 1;
            let (_, a) = view::cell(0, top);
            let (_, b) = view::cell(0, bottom);
            spans.push((a - 14, b + 14));
        }
        fx.spans(&mut spans);
        if lit_now != lit {
            // Dalla riga alta dei tasti fino in fondo, barra compresa.
            spans.push((art::KEYS[3].1 - art::KEY_R - 20, art::H as i32));
            lit = lit_now;
        }
        if full {
            dirty.all();
        }
        for &(a, b) in spans.iter().chain(&last_spans) {
            dirty.rows(a, b);
        }
        core::mem::swap(&mut spans, &mut last_spans);

        let back = app.screen.back_index();
        if dirty.clean(back) {
            wait_until(now() + if animated { STEP_US / 2 } else { LOOK_US });
            continue;
        }
        let frame = Frame { art: &art, game: &game, fx: &fx, texts: &texts, mode, pressed: lit, best, since: steps_in_mode };
        let begun = now();
        let bands: Vec<usize> = dirty.take(back).collect();
        let n = bands.len();
        app.screen.draw(&frame, bands.into_iter());
        let took = now() - begun;
        if mode == Mode::Play && fading.is_none() {
            (meter.frames, meter.sum, meter.worst, meter.bands) = (meter.frames + 1, meter.sum + took, meter.worst.max(took), meter.bands + n as u64);
        }
        app.screen.show();
    }
}
