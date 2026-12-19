//! Il secondo mondo di Rusty-Cat, i tetti: quadri interi a distanze diverse col gatto che corre e ogni ostacolo, ognuno
//! anche da vicino, ingrandito; e quanto costa disegnare lo scenario sul PC.

use rusty_cat::{
    art::Art,
    game::{GROUND, Game, Kind, Thing},
    toon::Toons,
    view::{Frame, Fx, ITALIAN, Mode, Stage, Texts},
};
use rusty_sdk::Picture;
use std::path::PathBuf;

struct Play {
    art: Art,
    texts: Texts,
    writer: rusty_fx::Writer,
    game: Game,
    fx: Fx,
    stage: Stage,
}

impl Play {
    fn new() -> Self {
        let mut writer = rusty_fx::Writer::cartoon();
        let texts = Texts::new(&ITALIAN, &mut writer);
        let game = Game::start(77, 1, 3, 0);
        Self { art: Art::with(1, Toons::new), texts, writer, game, fx: Fx::new(9), stage: Stage::new() }
    }

    /// Toglie tutto e mette le cose `things` (tipo, distanza dal gatto, altezza dei piedi) con la telecamera a `dist`.
    fn place(&mut self, dist: f32, things: &[(Kind, f32, f32)]) {
        self.game = Game::start(77, 1, 3, 0);
        (self.game.dist, self.game.before) = (dist, dist);
        self.game.things.clear();
        let x = self.game.cat_x();
        for &(kind, at, y) in things {
            self.game.things.push(Thing::new(kind, x + at, y));
        }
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
}

fn save(name: &str, fb: &[u16], w: usize, h: usize) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sim");
    std::fs::create_dir_all(&dir).unwrap();
    let rgb: Vec<u8> = fb.iter().flat_map(|p| [(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]).collect();
    let file = std::fs::File::create(dir.join(format!("roofs-{name}.png"))).unwrap();
    let mut e = png::Encoder::new(file, w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&rgb).unwrap();
}

/// Un pezzo del quadro, ingrandito `k` volte.
fn zoom(name: &str, fb: &[u16], (x0, y0, w, h): (usize, usize, usize, usize), k: usize) {
    let (w, h) = (w.min(1024 - x0), h.min(600 - y0));
    let big: Vec<u16> = (0..w * k * h * k).map(|i| fb[(y0 + i / (w * k) / k) * 1024 + x0 + i % (w * k) / k]).collect();
    save(name, &big, w * k, h * k);
}

#[test]
fn i_tetti_in_corsa() {
    let mut p = Play::new();
    let cat = rusty_cat::game::CAT_X as usize;
    // Il comignolo che fuma, il lampione, la cassetta, l'antenna.
    p.place(0.0, &[(Kind::Bin, 150.0, GROUND), (Kind::Lamp, 330.0, GROUND), (Kind::Crate, 480.0, GROUND), (Kind::Fence, 680.0, GROUND), (Kind::Fish, 230.0, GROUND - 90.0)]);
    p.step(false, false);
    let fb = p.shot("run1");
    let at = |d: f32| (cat as f32 + d) as usize;
    zoom("bin", &fb, (at(150.0) - 20, 400, 90, 120), 4);
    zoom("lamp", &fb, (at(330.0) - 20, 320, 80, 200), 3);
    zoom("crate", &fb, (at(480.0) - 20, 430, 100, 90), 4);
    zoom("fence", &fb, (at(680.0) - 20, 400, 80, 120), 4);
    // La cisterna, il bucato, il vuoto fra i tetti.
    p.place(3000.0, &[(Kind::Stack, 120.0, GROUND), (Kind::Ledge, 260.0, GROUND - 110.0), (Kind::Ledge, 490.0, GROUND - 210.0), (Kind::Hole, 620.0, GROUND + 6.0), (Kind::Mouse, 420.0, GROUND)]);
    p.step(false, false);
    let fb = p.shot("run2");
    zoom("stack", &fb, (at(120.0) - 20, 380, 100, 140), 4);
    zoom("ledge", &fb, (at(260.0) - 20, 380, 200, 60), 4);
    zoom("hole", &fb, (at(620.0) - 20, 480, 120, 120), 4);
    // Il gatto sopra il vuoto, in salto; e un cane.
    p.place(9000.0, &[(Kind::Hole, 30.0, GROUND + 6.0), (Kind::Dog, 520.0, GROUND), (Kind::Bin, 760.0, GROUND), (Kind::Lamp, 640.0, GROUND)]);
    p.step(true, true);
    for _ in 0..8 {
        p.step(true, false);
    }
    p.shot("run3");
    // Il gatto sul bucato.
    p.place(15000.0, &[(Kind::Ledge, -60.0, GROUND - 100.0), (Kind::Crate, 300.0, GROUND), (Kind::Stack, 352.0, GROUND), (Kind::Fence, 640.0, GROUND)]);
    (p.game.y, p.game.vy, p.game.ground) = (GROUND - 140.0, 2.0, false);
    for _ in 0..12 {
        p.step(false, false);
    }
    p.shot("run4");
    // Una corsa vera, con le cose che mette il gioco.
    p.game = Game::start(5, 1, 3, 0);
    for i in 0..900u32 {
        p.step(i % 40 < 10, i % 40 == 0);
        if p.game.over {
            p.game = Game::start(i, 1, 3, 0);
        }
        if i % 300 == 299 {
            p.shot(&format!("play{}", i / 300 + 1));
        }
    }
}

#[test]
fn quanto_costa_lo_scenario() {
    for world in [0u8, 1] {
        let _ = rusty_cat::world::scene(world);
        let mut best = u128::MAX;
        let mut counts = [0; 8];
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let s = rusty_cat::world::scene(world);
            best = best.min(t.elapsed().as_micros());
            counts = s.counts();
        }
        println!("mondo {world}: scenario in {:.1} ms, tile per piano {:?}", best as f32 / 1000.0, counts);
        assert!(counts[..7].iter().all(|&n| n < 4096));
    }
}
