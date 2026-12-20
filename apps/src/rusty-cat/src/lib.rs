//! Rusty-Cat: un gatto rosso corre di notte per i vicoli, disegnato come un cartone animato. Gioco, disegni e nome nostri.
//!
//! [`game`] sono le regole, [`art`] i disegni fatti all'avvio, [`view`] il quadro; qui si leggono dito e gamepad e si tiene il
//! tempo a passi fissi. Sul titolo corre da solo, guidato dal programma, e il vicolo scorre dietro le scritte. Ogni quadro
//! si disegna fra gli ultimi due passi, secondo l'ora: lo scorrimento resta liscio anche quando un quadro arriva tardi.
//!
//! Tre livelli: passato il traguardo, il cartello del livello dopo; dopo il terzo, il gatto è a casa.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod art;
pub mod game;
pub mod sound;
pub mod toon;
pub mod view;
pub mod world;

use alloc::boxed::Box;
use art::{Art, Scene};
use game::{Event, Game, Kind, LEVELS, STEP_US};
use rusty_fx::Writer;
use rusty_sdk::{App, BAND, aside, button, input, keep, kept, log, now, random, wait_until};
use toon::{Critter, Toons};
use view::{ENGLISH, EXIT, Frame, Fx, ITALIAN, Mode, PAUSE, Stage, Texts};

const SETTLE_US: u64 = 600_000;
/// I personaggi, quando l'altro core li ha finiti.
static DRAWN: aside::Shared<Option<Box<Toons>>> = aside::Shared::new(None);
/// Lo scenario del livello dopo, disegnato dall'altro core mentre si guarda il cartello.
static NEXT: aside::Shared<Option<Box<(Scene, Option<Critter>)>>> = aside::Shared::new(None);
const MOST_STEPS: u64 = 4;
const MARK: [u8; 2] = *b"C1";
/// Passi di corsa dopo il traguardo, con la scritta, prima del cartello.
const CHEER_STEPS: u32 = 100;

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

/// Il gatto del titolo: salta quando qualcosa è vicino davanti. Dà (tasto giù, appena premuto).
fn pilot(g: &Game, was: bool) -> (bool, bool) {
    let x = g.cat_x();
    let danger = g.things.iter().any(|t| {
        matches!(t.kind, Kind::Bin | Kind::Crate | Kind::Stack | Kind::Fence | Kind::Dog | Kind::Hole) && !t.done && t.x - x > 0.0 && t.x - x < 40.0 + g.speed * 6.0
    });
    let press = danger && g.ground && !was;
    (danger, press)
}

/// Le misure di un livello, per il registro: quanto costa disegnare un quadro, ogni quanto se ne mostra uno, quanti passi
/// si sono dovuti recuperare perché un quadro era in ritardo.
#[derive(Default)]
struct Meter {
    frames: u32,
    sum: u64,
    worst: u64,
    late: u64,
    shown: Option<u64>,
    gaps: u64,
    worst_gap: u64,
    /// I pezzi di un quadro, in us, somma e massimo: passi del gioco, scritte, scena, attesa dello schermo.
    parts: [(u64, u64); 4],
}

impl Meter {
    fn part(&mut self, i: usize, us: u64) {
        let p = &mut self.parts[i];
        *p = (p.0 + us, p.1.max(us));
    }
}

impl Meter {
    fn report(&self, what: &str, g: &Game) {
        let n = self.frames.max(1) as u64;
        log!(
            "{what}, livello {} a {} m, velocità {:.1}: {} punti; {} quadri, disegno {} us in media e {} al massimo; un quadro ogni {} us, il più lento dopo {}; {} passi recuperati",
            g.level + 1,
            g.dist as u32 / 50,
            g.speed,
            g.score,
            self.frames,
            self.sum / n,
            self.worst,
            self.gaps / n,
            self.worst_gap,
            self.late
        );
        let p = self.parts.map(|(s, w)| (s / n, w));
        log!("  passi {:?}, scritte {:?}, scena {:?}, attesa dello schermo {:?} (media, massimo in us)", p[0], p[1], p[2], p[3]);
    }
}

pub fn main(mut app: App) {
    let start = now();
    // I personaggi li disegna l'altro core, mentre questo fa sfondi e scritte: sono le due metà lunghe dell'avvio.
    aside::start(|side| {
        let toons = side.work(|| Box::new(Toons::new()));
        DRAWN.with(|d| *d = Some(toons));
        side.ring();
    });
    let mut writer = Writer::cartoon();
    let words = if app.english { &ENGLISH } else { &ITALIAN };
    let mut texts = Box::new(Texts::new(words, &mut writer));
    texts.level(&mut writer, 0);
    let mut art = Box::new(Art::with(0, || loop {
        if let Some(t) = DRAWN.with(Option::take) {
            break *t;
        }
        wait_until(now() + 1_000);
    }));
    log!("disegni pronti in {} ms, tile per piano {:?}", (now() - start) / 1000, art.counts());

    let mut seed = [0; 4];
    random(&mut seed);
    let mut seed = u32::from_le_bytes(seed);
    let mut game = Box::new(Game::new(seed));
    let mut fx = Box::new(Fx::new(seed));
    let mut stage = Box::new(Stage::new());
    let mut score = sound::Score::new();
    let (mut mode, mut since, mut record, mut best) = (Mode::Title, now(), best_so_far(), false);
    let (mut pressed, mut clock, mut steps_in_mode, mut meter) = (true, now(), 0u32, Meter::default());
    // Il tasto del salto: giù adesso, e giù al passo prima.
    let (mut held, mut auto) = (false, false);
    let mut armed = false;
    // Passi corsi dopo il traguardo.
    let mut cheer = 0u32;
    // Il mondo dello scenario che c'è, e quello che l'altro core sta disegnando.
    let (mut world, mut building) = (0u8, None::<u8>);
    // Lo scenario è appena cambiato: a gioco fermo va ridisegnato una volta.
    let mut fresh = false;
    let (_, h) = app.screen.size();
    loop {
        let (touch, pad) = input();
        let finger = touch.primary();
        let keys = pad.buttons & (button::A | button::B | button::MENU);
        let down = finger.is_some() || keys != 0;
        let tap = down && !pressed;
        pressed = down;
        let t = now();
        let was = mode;
        let on = |r: &view::Rect| finger.is_some_and(|f| r.contains(f.x as i32, f.y as i32));
        if mode != Mode::Play && tap && t - since > SETTLE_US && (on(&EXIT) || pad.buttons & button::B != 0) {
            return;
        }
        match mode {
            Mode::Play if tap && (on(&PAUSE) || keys & button::MENU != 0) => mode = Mode::Pause,
            Mode::Pause if tap && t - since > SETTLE_US / 2 => mode = Mode::Play,
            Mode::Clear if tap && t - since > SETTLE_US && building.is_none() => (mode, meter, armed) = (Mode::Play, Meter::default(), false),
            Mode::Title | Mode::Over | Mode::Won if tap && t - since > SETTLE_US && building.is_none() => {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *game = Game::new(seed);
                fx.clear();
                texts.level(&mut writer, 0);
                (mode, best, meter, armed, cheer) = (Mode::Play, false, Meter::default(), false, 0);
            }
            _ => {}
        }
        // Lo scenario nuovo, quando è pronto; e quello che serve, se non c'è.
        if let Some(next) = building.and_then(|_| NEXT.with(Option::take)) {
            let (scene, foe) = *next;
            art.scene = scene;
            if let Some(foe) = foe {
                art.toons.foe = foe;
            }
            world = building.take().unwrap_or(0);
            fresh = true;
        }
        let want = if matches!(mode, Mode::Over | Mode::Won) { 0 } else { LEVELS[game.level as usize].world };
        if want != world && building.is_none() {
            building = Some(want);
            // Il corvo sta solo sui tetti: chi insegue si rifà quando cambia.
            let new_foe = (want == 1) != art.toons.foe.flies();
            aside::start(move |side| {
                let next = side.work(|| Box::new((world::scene(want), new_foe.then(|| Critter::of(want)))));
                NEXT.with(|n| *n = Some(next));
                side.ring();
            });
        }
        if mode != was {
            (since, steps_in_mode) = (t, 0);
            if mode == Mode::Play {
                clock = t;
            }
        }
        // Il dito che ha fatto partire la partita non salta finché non si stacca.
        armed |= !down;
        let jump_now = mode == Mode::Play && armed && (finger.is_some_and(|f| !PAUSE.contains(f.x as i32, f.y as i32)) || pad.buttons & button::A != 0);

        let moving = !matches!(mode, Mode::Pause | Mode::Clear);
        let due = (t - clock) / STEP_US;
        let steps = if moving { due.min(MOST_STEPS) } else { 0 };
        clock = if due > MOST_STEPS || !moving { t } else { clock + steps * STEP_US };
        meter.late += steps.saturating_sub(1);
        for _ in 0..steps {
            steps_in_mode = steps_in_mode.saturating_add(1);
            match mode {
                Mode::Title => {
                    let (j, p) = pilot(&game, auto);
                    auto = p;
                    game.step(j, p);
                    if game.over || game.cleared {
                        *game = Game::new(seed ^ steps_in_mode);
                    }
                }
                Mode::Play | Mode::Over | Mode::Won => {
                    let press = jump_now && !held;
                    held = jump_now;
                    game.step(jump_now, press);
                    if mode == Mode::Play {
                        sound::hear(&game);
                    }
                    fx.react(&game, words, &mut writer);
                    if game.events.contains(&Event::Over) {
                        meter.report("partita finita", &game);
                    }
                    if game.events.iter().any(|e| matches!(e, Event::Cleared { .. })) {
                        meter.report("traguardo", &game);
                    }
                    if game.cleared && mode == Mode::Play {
                        cheer += 1;
                        if cheer > CHEER_STEPS {
                            cheer = 0;
                            let next = game.level + 1;
                            if (next as usize) < LEVELS.len() {
                                // Il livello dopo, con le vite e i punti di questo.
                                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                                *game = Game::start(seed, next, game.lives, game.score);
                                fx.clear();
                                texts.level(&mut writer, next);
                                mode = Mode::Clear;
                            } else {
                                mode = Mode::Won;
                                best = game.score > record;
                                if best {
                                    record = game.score;
                                    remember(record);
                                }
                            }
                            (since, steps_in_mode) = (t, 0);
                            break;
                        }
                    }
                    if game.over && mode == Mode::Play && game.ground && fx.quake == 0.0 {
                        mode = Mode::Over;
                        (since, steps_in_mode) = (t, 0);
                        best = game.score > record;
                        if best {
                            record = game.score;
                            remember(record);
                        }
                    }
                }
                Mode::Pause | Mode::Clear => {}
            }
            fx.step();
        }
        let here = LEVELS[game.level as usize].world;
        score.set(match mode {
            Mode::Title => sound::Tune::World(0, 0),
            Mode::Play => sound::Tune::World(here, sound::Score::layers(&game)),
            Mode::Pause => sound::Tune::World(here, 0),
            Mode::Clear => sound::Tune::Cleared,
            Mode::Over => sound::Tune::Lost,
            Mode::Won => sound::Tune::Home,
        });
        let before_text = now();
        let logic = before_text - t;
        texts.update(&mut writer, game.score, record);
        let written = now();
        let still = matches!(mode, Mode::Pause | Mode::Clear);
        if steps == 0 && still && steps_in_mode > 24 && !core::mem::take(&mut fresh) {
            wait_until(now() + 30_000);
            continue;
        }
        if still {
            steps_in_mode = steps_in_mode.saturating_add(1);
        }
        let shake = fx.shake();
        let blink = game.safe > 0 && !game.over && (game.safe / 4) % 2 == 1;
        // Quanto del prossimo passo è già passato: il quadro sta lì in mezzo.
        let alpha = if moving { ((now() - clock) as f32 / STEP_US as f32).clamp(0.0, 1.0) } else { 1.0 };
        stage.set_at(&art, &game, shake, blink, alpha);
        let staged = now();
        let frame = Frame { art: &art, stage: &stage, game: &game, fx: &fx, texts: &texts, mode, best, since: steps_in_mode, shake };
        let begun = now();
        app.screen.draw(&frame, 0..h / BAND);
        let took = now() - begun;
        if mode == Mode::Play && !game.over {
            (meter.frames, meter.sum, meter.worst) = (meter.frames + 1, meter.sum + took, meter.worst.max(took));
        }
        let waited = now();
        app.screen.show();
        if mode == Mode::Play && !game.over {
            let shown = now();
            meter.part(0, logic);
            meter.part(1, written - before_text);
            meter.part(2, staged - written);
            meter.part(3, shown - waited);
            if let Some(last) = meter.shown.replace(shown) {
                (meter.gaps, meter.worst_gap) = (meter.gaps + (shown - last), meter.worst_gap.max(shown - last));
            }
        } else {
            meter.shown = None;
        }
    }
}
