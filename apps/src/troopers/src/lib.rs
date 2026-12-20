//! Rusty-troopers: un cannone contro elicotteri e paracadutisti, con regole, disegni, colori e nome nostri.
//!
//! [`game`] sono le regole, [`art`] i disegni, [`view`] il quadro; qui si leggono dito e gamepad e si tiene il tempo. Il gioco
//! avanza a passi fissi, quindi va alla stessa velocità anche se un quadro salta. Fuori dalla partita lo schermo sta fermo.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod art;
pub mod game;
pub mod sound;
pub mod view;

use alloc::boxed::Box;
use art::Art;
use game::{Event, Game, Phase, STEP_US, Wish};
use rusty_sdk::{App, BAND, Pad, TouchPoint, button, input, keep, kept, log, now, random, wait_until};
use view::{EXIT, Frame, Mode, PAUSE, Stage, Texts};

/// Quanto si aspetta prima di credere a un tocco su una schermata appena comparsa: chi stava sparando ha ancora il dito giù.
const SETTLE_US: u64 = 700_000;
/// Ogni quanto si guarda il gamepad da fermi: il dito sveglia da solo.
const LOOK_US: u64 = 50_000;
/// Oltre questi passi per quadro si rallenta, invece di saltare avanti.
const MOST_STEPS: u64 = 4;

const MARK: [u8; 2] = *b"P1";
/// Punti di nuvola per passo: le più vicine fanno 6 punti al secondo, coi passi da 60 al secondo.
const CLOUD_SPEED: f32 = 0.1;
/// Quanto resta della scossa dopo ogni passo: in mezzo secondo è quasi finita.
const QUAKE_FADE: f32 = 0.9;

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

fn wish(finger: Option<TouchPoint>, pad: &Pad) -> Wish {
    let stick = pad.left.0 as f32 / 32767.0;
    let held = |b| (pad.buttons & b != 0) as i32 as f32;
    let turn = if stick.abs() > 0.15 { stick } else { held(button::RIGHT) - held(button::LEFT) };
    Wish { aim: finger.map(|f| (f.x as f32, f.y as f32)), turn, fire: finger.is_some() || pad.buttons & button::A != 0 || pad.triggers.1 > 300 }
}

/// Quanto è costata la partita: si dice alla fine.
#[derive(Default)]
struct Meter {
    frames: u32,
    sum: u64,
    worst: u64,
    /// Passi recuperati perché un quadro è arrivato tardi.
    late: u64,
}

pub fn main(mut app: App) {
    let start = now();
    let art = Box::new(Art::new());
    let mut texts = Box::new(Texts::new(app.english));
    let mut stage = Stage::new();
    log!("disegni pronti in {} ms, sfondo di {} tile", (now() - start) / 1000, art.count());

    let mut seed = [0; 4];
    random(&mut seed);
    let mut seed = u32::from_le_bytes(seed);
    let mut game = Box::new(Game::new(seed));
    let mut score = sound::Score::new();
    let (mut mode, mut since, mut record, mut best) = (Mode::Title, 0, best_so_far(), false);
    let (mut pressed, mut stale, mut meter, mut clock) = (true, true, Meter::default(), 0);
    // Quanto si sono mosse le nuvole, in passi, e quanto trema ancora lo schermo, in punti.
    let (mut drift, mut quake) = (0u64, 0.0f32);
    loop {
        let (touch, pad) = input();
        let finger = touch.primary();
        let keys = pad.buttons & (button::A | button::B | button::MENU);
        let down = finger.is_some() || keys != 0;
        let tap = down && !pressed;
        pressed = down;

        let (was, t) = (mode, now());
        // A gioco fermo si torna al tablet: col tasto, o con B.
        let on_exit = finger.is_some_and(|f| EXIT.contains(f.x as i32, f.y as i32));
        if mode != Mode::Play && tap && (on_exit || keys & button::B != 0) {
            return;
        }
        match mode {
            Mode::Play => {
                let on_pause = finger.is_some_and(|f| f.x as i32 >= PAUSE.x && (f.y as i32) < PAUSE.h);
                if tap && (on_pause || keys & button::MENU != 0) {
                    mode = Mode::Pause;
                }
            }
            Mode::Pause if tap => mode = Mode::Play,
            Mode::Title | Mode::Over if tap && t - since > SETTLE_US => {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (*game, mode, best, meter) = (Game::new(seed), Mode::Play, false, Meter::default());
            }
            _ => {}
        }
        if mode == Mode::Play && was != Mode::Play {
            clock = t;
        }

        // Dopo la fine i pezzi finiscono di cadere; poi è tutto fermo.
        let alive = mode == Mode::Play || mode == Mode::Over && !(game.puffs.is_empty() && game.planes.is_empty());
        if alive {
            let due = (t - clock) / STEP_US;
            let steps = due.min(MOST_STEPS);
            clock = if due > MOST_STEPS { t } else { clock + steps * STEP_US };
            meter.late += steps.saturating_sub(1);
            for _ in 0..steps {
                game.step(wish(finger, &pad));
                if mode == Mode::Play {
                    sound::hear(&game);
                }
                drift += 1;
                quake *= QUAKE_FADE;
                for e in &game.events {
                    quake = match e {
                        Event::Blast => (quake + 3.0).min(7.0),
                        Event::Over => 14.0,
                        _ => quake,
                    };
                }
                if game.events.contains(&Event::Over) {
                    (mode, since) = (Mode::Over, t);
                    best = game.score > record;
                    if best {
                        record = game.score;
                        remember(record);
                    }
                    let mean = meter.sum / meter.frames.max(1) as u64;
                    log!("partita finita all'ondata {}: {} quadri, {mean} us in media, {} al massimo, {} passi recuperati", game.wave, meter.frames, meter.worst, meter.late);
                }
            }
        }
        score.set(match mode {
            Mode::Play => sound::Tune::March(sound::Score::layers(&game)),
            Mode::Over => sound::Tune::Lost,
            _ => sound::Tune::March(0),
        });
        let shake = if quake < 0.5 || mode == Mode::Pause {
            (0, 0)
        } else {
            // Ogni passo un verso diverso, ma sempre lo stesso per lo stesso passo: niente numeri a caso nel disegno.
            let k = drift as f32;
            ((game::sin(k * 2.1) * quake) as i32, (game::sin(k * 1.3 + 1.0) * quake * 0.6) as i32)
        };
        if !alive && mode == was && !stale {
            wait_until(now() + LOOK_US);
            continue;
        }
        // L'ultimo quadro di una scena che si ferma va rifatto senza fuochi.
        stale = alive;
        stage.set(&art, &game, shake);
        texts.update(&game, record);
        let begun = now();
        let (_, h) = app.screen.size();
        app.screen.draw(&Frame::new(&art, &texts, &stage, &game, mode, best, drift as f32 * CLOUD_SPEED, shake), 0..h / BAND);
        let took = now() - begun;
        if mode == Mode::Play && game.phase != Phase::Over {
            (meter.frames, meter.sum, meter.worst) = (meter.frames + 1, meter.sum + took, meter.worst.max(took));
        }
        app.screen.show();
    }
}
