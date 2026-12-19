//! Il porto di Rusty-Cat, in fotografia: corse a distanze diverse con ogni ostacolo in vista, ogni ostacolo da vicino, e
//! quanto costa disegnare lo scenario.

use rusty_cat::{
    art::Art,
    game::{GROUND, Game, Kind, Thing},
    toon::Toons,
    view::{Frame, Fx, ITALIAN, Mode, Stage, Texts},
};
use rusty_sdk::Picture;
use std::path::PathBuf;

const PORT: u8 = 2;

struct Play {
    art: Art,
    texts: Texts,
    writer: rusty_fx::Writer,
    game: Game,
    fx: Fx,
    stage: Stage,
}

impl Play {
    /// Le cose a `at` punti dal gatto; `dist` è quanto ha già corso.
    fn new(dist: f32, things: &[(Kind, f32, f32)]) -> Self {
        let mut writer = rusty_fx::Writer::cartoon();
        let texts = Texts::new(&ITALIAN, &mut writer);
        let mut game = Game::new(77);
        (game.dist, game.before) = (dist, dist);
        game.things.clear();
        let x = game.cat_x();
        for &(kind, at, y) in things {
            game.things.push(Thing::new(kind, x + at, y));
        }
        Self { art: Art::with(PORT, Toons::new), texts, writer, game, fx: Fx::new(9), stage: Stage::new() }
    }

    fn step(&mut self, jump: bool, press: bool) {
        self.game.step(jump, press);
        self.fx.react(&self.game, &ITALIAN, &mut self.writer);
        self.fx.step();
    }

    fn frame(&mut self) -> Vec<u16> {
        self.texts.update(&mut self.writer, self.game.score, 1234);
        let shake = self.fx.shake();
        self.stage.set(&self.art, &self.game, shake, false);
        let frame = Frame { art: &self.art, stage: &self.stage, game: &self.game, fx: &self.fx, texts: &self.texts, mode: Mode::Play, best: false, since: 30, shake };
        let mut fb = vec![0u16; 1024 * 600];
        for (b, rows) in fb.chunks_mut(1024 * 8).enumerate() {
            frame.paint(rows, 1024, b * 8);
        }
        fb
    }

    fn shot(&mut self, name: &str) -> Vec<u16> {
        let fb = self.frame();
        save(name, &fb, 1024, 600);
        fb
    }

    /// Dove sta sullo schermo la prima cosa di tipo `kind`.
    fn screen_x(&self, kind: Kind) -> i32 {
        let t = self.game.things.iter().find(|t| t.kind == kind).unwrap();
        (t.x - self.stage.cam) as i32
    }
}

fn save(name: &str, fb: &[u16], w: usize, h: usize) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sim");
    std::fs::create_dir_all(&dir).unwrap();
    let rgb: Vec<u8> = fb.iter().flat_map(|p| [(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]).collect();
    let file = std::fs::File::create(dir.join(format!("porto-{name}.png"))).unwrap();
    let mut e = png::Encoder::new(file, w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&rgb).unwrap();
}

/// Un pezzo del quadro, ingrandito `k` volte.
fn zoom(name: &str, fb: &[u16], (x0, y0): (i32, i32), (w, h): (usize, usize), k: usize) {
    let mut big = vec![0u16; w * h * k * k];
    for y in 0..h * k {
        for x in 0..w * k {
            let (sx, sy) = ((x0 + (x / k) as i32).clamp(0, 1023) as usize, (y0 + (y / k) as i32).clamp(0, 599) as usize);
            big[y * w * k + x] = fb[sy * 1024 + sx];
        }
    }
    save(name, &big, w * k, h * k);
}

#[test]
fn il_porto_in_corsa() {
    // Botte, lampione e cassa: il gatto corre.
    let mut p = Play::new(0.0, &[(Kind::Bin, 190.0, GROUND), (Kind::Lamp, 330.0, GROUND), (Kind::Crate, 560.0, GROUND), (Kind::Fish, 420.0, GROUND - 90.0)]);
    for _ in 0..6 {
        p.step(false, false);
    }
    p.shot("corsa");
    // Più avanti: le casse una sull'altra, il palo con la cima, la passerella in alto; il gatto salta.
    let mut p = Play::new(2600.0, &[(Kind::Stack, 200.0, GROUND), (Kind::Fence, 470.0, GROUND), (Kind::Ledge, 560.0, GROUND - 130.0), (Kind::Lamp, 380.0, GROUND), (Kind::Gold, 620.0, GROUND - 160.0)]);
    p.step(true, true);
    for _ in 0..8 {
        p.step(true, false);
    }
    p.shot("salto");
    // Il varco d'acqua, e un cane che arriva.
    let mut p = Play::new(5400.0, &[(Kind::Hole, 150.0, GROUND + 6.0), (Kind::Dog, 620.0, GROUND), (Kind::Mouse, 420.0, GROUND)]);
    for _ in 0..4 {
        p.step(false, false);
    }
    p.shot("varco");
    // Lontano dall'inizio, per vedere altri magazzini e altre barche.
    let mut p = Play::new(9100.0, &[(Kind::Bin, 300.0, GROUND), (Kind::Bin, 420.0, GROUND), (Kind::Lamp, 600.0, GROUND)]);
    p.step(false, false);
    p.shot("lontano");
    let mut p = Play::new(14_300.0, &[(Kind::Crate, 300.0, GROUND), (Kind::Stack, 352.0, GROUND)]);
    p.step(false, false);
    p.shot("lontano2");
}

#[test]
fn gli_ostacoli_da_vicino() {
    let mut p = Play::new(
        1200.0,
        &[(Kind::Bin, 90.0, GROUND), (Kind::Crate, 170.0, GROUND), (Kind::Stack, 260.0, GROUND), (Kind::Fence, 360.0, GROUND), (Kind::Hole, 420.0, GROUND + 6.0), (Kind::Lamp, 540.0, GROUND), (Kind::Ledge, 600.0, GROUND - 120.0)],
    );
    // Senza passi: il gioco non aggiunge niente di suo.
    let fb = p.shot("tutti");
    for (kind, name, w, h) in [(Kind::Bin, "botte", 64, 80), (Kind::Crate, "cassa", 72, 72), (Kind::Stack, "casse", 72, 120), (Kind::Fence, "palo", 48, 112), (Kind::Hole, "varco-vicino", 96, 64), (Kind::Lamp, "lampione", 48, 192), (Kind::Ledge, "passerella", 176, 48)] {
        let x = p.screen_x(kind) - 8;
        let y = match kind {
            Kind::Ledge => GROUND as i32 - 120 - 12 - 8,
            Kind::Hole => GROUND as i32 - 12,
            _ => GROUND as i32 - h as i32 + 12,
        };
        zoom(name, &fb, (x, y), (w, h), 4);
    }
}

#[test]
fn quanto_costa_il_porto() {
    for world in [0u8, PORT] {
        let mut best = u128::MAX;
        let mut counts = [0; 8];
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let s = rusty_cat::world::scene(world);
            best = best.min(t.elapsed().as_micros());
            counts = s.counts();
        }
        println!("mondo {world}: scenario in {} ms, tile per piano (cielo, lontano, medio, vicino, molo, sotto, davanti, sprite): {counts:?}", best as f32 / 1000.0);
        assert!(counts[..7].iter().all(|&n| n < 4096));
    }
}
