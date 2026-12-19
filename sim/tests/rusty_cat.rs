//! Una corsa di Rusty-Cat: titolo, salti col dito, pausa, e la fine.

mod robot;

use robot::{Robot, ready};
use rusty_sdk::{App, pc::Reader};
use std::time::{Duration, Instant};

fn main(app: App) {
    ready();
    rusty_cat::main(app);
}

fn poke(r: &Robot, x: i32, y: i32, ms: u64) {
    r.finger(Some((x, y)), ms);
    r.finger(None, 40);
}

#[test]
fn il_gatto_corre_salta_e_si_stanca() {
    let (r, _app) = Robot::start_live(Reader::blank(64), false, main);
    std::thread::sleep(Duration::from_millis(2500));
    r.save("cat-title");
    poke(&r, 500, 300, 60);
    std::thread::sleep(Duration::from_millis(1200));
    r.save("cat-run1");
    let frames = || r.0.lock().unwrap().frames;
    let (start, before) = (Instant::now(), frames());
    for i in 0..30 {
        poke(&r, 500, 300, 180);
        std::thread::sleep(Duration::from_millis(250));
        if i % 6 == 3 {
            r.save(&format!("cat-run{}", i / 6 + 2));
        }
    }
    let pace = (frames() - before) as f32 / start.elapsed().as_secs_f32();
    println!("{pace} quadri al secondo");
    poke(&r, 990, 30, 60);
    std::thread::sleep(Duration::from_millis(600));
    r.save("cat-pause");
    poke(&r, 500, 300, 60);
    // Senza saltare prima o poi si perde.
    std::thread::sleep(Duration::from_secs(40));
    r.save("cat-over");
}

/// Scene messe a mano, sempre uguali: il salto, il cane che arriva, quello schiacciato che scappa e sbatte, la capriola, il
/// colpo. E un foglio con tutti i disegni dei personaggi, ingranditi, per guardarli bene.
mod scene {
    use rusty_cat::{
        art::Art,
        game::{CAT_X, Event, GROUND, Game, Kind, Thing},
        view::{Frame, Fx, ITALIAN, Mode, Stage, Texts, Who},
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
        fn new(things: &[(Kind, f32)]) -> Self {
            let mut writer = rusty_fx::Writer::cartoon();
            let texts = Texts::new(&ITALIAN, &mut writer);
            let mut game = Game::new(77);
            game.things.clear();
            let x = game.cat_x();
            for &(kind, at) in things {
                game.things.push(Thing::new(kind, x + at, GROUND));
            }
            Self { art: Art::new(), texts, writer, game, fx: Fx::new(9), stage: Stage::new() }
        }

        fn step(&mut self, jump: bool, press: bool) {
            self.game.step(jump, press);
            self.fx.react(&self.game, &ITALIAN, &mut self.writer);
            self.fx.step();
        }

        fn shot(&mut self, name: &str) {
            self.shot_in(name, Mode::Play);
        }

        fn shot_in(&mut self, name: &str, mode: Mode) {
            self.texts.update(&mut self.writer, self.game.score, 1234);
            let shake = self.fx.shake();
            self.stage.set(&self.art, &self.game, shake, false);
            let frame = Frame { art: &self.art, stage: &self.stage, game: &self.game, fx: &self.fx, texts: &self.texts, mode, best: false, since: 30, shake };
            let mut fb = vec![0u16; 1024 * 600];
            for (b, rows) in fb.chunks_mut(1024 * 8).enumerate() {
                frame.paint(rows, 1024, b * 8);
            }
            save(name, &fb, 1024, 600);
        }
    }

    fn save(name: &str, fb: &[u16], w: usize, h: usize) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sim");
        std::fs::create_dir_all(&dir).unwrap();
        let rgb: Vec<u8> = fb.iter().flat_map(|p| [(p >> 11 << 3) as u8, (p >> 5 << 2) as u8, (p << 3) as u8]).collect();
        let file = std::fs::File::create(dir.join(format!("files-{name}.png"))).unwrap();
        let mut e = png::Encoder::new(file, w as u32, h as u32);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(&rgb).unwrap();
    }

    #[test]
    fn i_personaggi_a_cartone() {
        // Il cane arriva; il gatto salta il bidone.
        let mut p = Play::new(&[(Kind::Dog, 520.0), (Kind::Bin, 150.0), (Kind::Lamp, 380.0)]);
        for _ in 0..8 {
            p.step(false, false);
        }
        p.shot("cat-dog");
        p.step(true, true);
        for _ in 0..9 {
            p.step(true, false);
        }
        p.shot("cat-jump");
        // Il gatto cade sulla testa del cane.
        let mut p = Play::new(&[(Kind::Dog, -30.0), (Kind::Bin, 640.0)]);
        (p.game.y, p.game.vy, p.game.ground) = (GROUND - 66.0, 4.0, false);
        for _ in 0..10 {
            p.step(false, false);
            if p.game.events.iter().any(|e| matches!(e, Event::Got { kind: Kind::Dog, .. })) {
                break;
            }
        }
        let dog = |p: &Play| *p.game.things.iter().find(|t| t.kind == Kind::Dog).unwrap();
        assert!(dog(&p).done, "il gatto non ha preso il cane in testa");
        p.step(false, false);
        p.step(false, false);
        p.shot("cat-stomp");
        let mut crashed = false;
        for i in 0..200 {
            p.step(false, false);
            if dog(&p).flee == 18 {
                p.shot("cat-flee");
            }
            crashed |= p.game.events.iter().any(|e| matches!(e, Event::Crash { .. }));
            if dog(&p).crash == 3 {
                p.shot("cat-crash");
            }
            if dog(&p).crash == 40 {
                p.shot("cat-dazed");
                break;
            }
            assert!(i < 199, "il cane non ha sbattuto");
        }
        assert!(crashed);
        let (d, bin) = (dog(&p), p.game.things.iter().find(|t| t.kind == Kind::Bin).unwrap().x);
        assert!((d.right() - bin).abs() < 1.0, "il cane si è fermato al bidone: {} {}", d.right(), bin);

        // Il doppio salto, con la capriola.
        let mut p = Play::new(&[]);
        p.step(true, true);
        for _ in 0..14 {
            p.step(true, false);
        }
        p.step(true, true);
        for _ in 0..7 {
            p.step(true, false);
        }
        p.shot("cat-spin");
        // Il colpo contro una cassa.
        let mut p = Play::new(&[(Kind::Crate, 60.0)]);
        for _ in 0..40 {
            p.step(false, false);
            if p.game.events.contains(&Event::Bonk) {
                break;
            }
        }
        for _ in 0..4 {
            p.step(false, false);
        }
        p.shot("cat-hurt");

        let _ = CAT_X;
    }

    /// Quanto costa un quadro sul PC, la PPU da sola e tutto: il tablet è più lento, ma le proporzioni restano.
    /// Il traguardo del primo livello, il cartello del secondo e la fine del terzo.
    #[test]
    fn i_livelli() {
        let mut p = Play::new(&[(Kind::Lamp, 300.0)]);
        p.texts.level(&mut p.writer, 0);
        let end = p.game.rules().length;
        p.game.dist = end - rusty_cat::game::CAT_X - 3.0;
        p.game.before = p.game.dist;
        p.step(false, false);
        assert!(p.game.cleared);
        for _ in 0..20 {
            p.step(false, false);
        }
        p.shot("cat-cleared");
        p.game = Game::start(5, 1, p.game.lives, p.game.score);
        p.fx.clear();
        p.texts.level(&mut p.writer, 1);
        p.shot_in("cat-level2", Mode::Clear);
        p.shot("cat-level2-run");
        p.game = Game::start(5, 2, 2, 9876);
        p.shot_in("cat-won", Mode::Won);
    }

    #[test]
    fn quanto_costa_un_quadro() {
        let mut p = Play::new(&[]);
        let mut fb = vec![0u16; 1024 * 600];
        let (mut all, mut ppu, mut n) = (0u128, 0u128, 0u128);
        for i in 0..900u32 {
            // Un giocatore distratto: salta a caso, così ci sono colpi, cani e scintille.
            p.step(i % 40 < 10, i % 40 == 0);
            if p.game.over {
                p.game = Game::new(i);
            }
            let shake = p.fx.shake();
            p.stage.set(&p.art, &p.game, shake, false);
            let frame = Frame { art: &p.art, stage: &p.stage, game: &p.game, fx: &p.fx, texts: &p.texts, mode: Mode::Play, best: false, since: 0, shake };
            let (mut a, mut b) = (u128::MAX, u128::MAX);
            for _ in 0..3 {
                let t = std::time::Instant::now();
                for (k, rows) in fb.chunks_mut(1024 * 8).enumerate() {
                    frame.paint(rows, 1024, k * 8);
                }
                a = a.min(t.elapsed().as_micros());
                let t = std::time::Instant::now();
                for (k, rows) in fb.chunks_mut(1024 * 8).enumerate() {
                    let layers = p.art.layers(p.game.dist, shake, &p.stage.road);
                    let scene = rusty_ppu::Scene { palette: p.art.palette(), backdrop: 0, layers, sprites: &p.stage.cast.0, sprite_tiles: p.art.sprites() };
                    rusty_ppu::render_band(&scene, rows, 1024, k * 8);
                }
                b = b.min(t.elapsed().as_micros());
            }
            (all, ppu, n) = (all + a, ppu + b, n + 1);
        }
        println!("un quadro sul PC: {} us, di cui PPU {} us e il resto sopra {} us", all / n, ppu / n, (all - ppu.min(all)) / n);
    }

    #[test]
    fn i_disegni() {
        disegni(Art::new(), "cat-toons");
    }

    #[test]
    fn il_corvo() {
        let mut art = Art::new();
        art.toons.foe = rusty_cat::toon::Critter::crow();
        disegni(art, "cat-crow");
    }

    fn disegni(art: Art, name: &str) {
        // Tutti i disegni, ingranditi due volte, su uno sfondo di notte.
        let mut who: Vec<Who> = (0..8).map(Who::Run).collect();
        who.extend([Who::Rise, Who::Fall, Who::Land, Who::Hurt]);
        who.extend((0..6).map(Who::Spin));
        who.extend((0..6).map(Who::Chase));
        who.extend((0..6).map(Who::Flee));
        who.extend([Who::Flat, Who::Splat, Who::Dazed(0), Who::Dazed(1), Who::Star, Who::SmallStar, Who::Zoom]);
        let (cell, cols) = (130usize, 8usize);
        let rows = who.len().div_ceil(cols);
        let (w, h) = (cell * cols, cell * rows);
        let mut fb: Vec<u16> = (0..w * h).map(|i| if (i / w / cell + i % w / cell) % 2 == 0 { 0x2128 } else { 0x18E6 }).collect();
        for (i, &k) in who.iter().enumerate() {
            let t = k.toon(&art.toons);
            let (x, y) = ((i % cols * cell + cell / 2) as i32, ((i / cols) * cell + cell - 22) as i32);
            for yy in 0..h {
                let row = &mut fb[yy * w..(yy + 1) * w];
                t.paint(row, w, yy, x, y);
            }
        }
        let mut big = vec![0u16; w * h * 4];
        for y in 0..h * 2 {
            for x in 0..w * 2 {
                big[y * w * 2 + x] = fb[y / 2 * w + x / 2];
            }
        }
        save(name, &big, w * 2, h * 2);
    }
}
