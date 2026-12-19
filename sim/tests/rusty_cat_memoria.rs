//! Quanta memoria serve davvero, al massimo: è il numero da scrivere in `memory` nella scheda dell'app.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static TOP: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let n = NOW.fetch_add(l.size(), Relaxed) + l.size();
        TOP.fetch_max(n, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn la_memoria_sta_nella_scheda() {
    use rusty_cat::{art::Art, game::Game, view::{Fx, ITALIAN, Stage, Texts}};
    let base = NOW.load(Relaxed);
    TOP.store(base, Relaxed);
    let mut writer = rusty_fx::Writer::cartoon();
    let mut art = Art::new();
    let mut texts = Texts::new(&ITALIAN, &mut writer);
    let (mut game, mut fx, mut stage) = (Game::new(7), Fx::new(7), Stage::new());
    for i in 0..20000u32 {
        // Due volte si cambia mondo, come al cartello del livello: per un momento ci sono due scenari e due inseguitori.
        if i == 7000 || i == 14000 {
            let world = (i / 7000) as u8;
            let next = Box::new((rusty_cat::world::scene(world), Some(rusty_cat::toon::Critter::of(world))));
            let (scene, foe) = *next;
            art.scene = scene;
            art.toons.foe = foe.unwrap();
        }
        game.step(i % 40 < 10, i % 40 == 0);
        fx.react(&game, &ITALIAN, &mut writer);
        fx.step();
        texts.update(&mut writer, game.score, 999);
        stage.set(&art, &game, (0, 0), false);
        if game.over {
            game = Game::new(i);
        }
    }
    let top = (TOP.load(Relaxed) - base) / 1024;
    println!("picco: {top} KB");
    let card = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/games.suite/rusty-cat.app/app.toml")).unwrap();
    let asked: usize = card.lines().find_map(|l| l.strip_prefix("memory = ")).expect("la scheda dice quanta memoria").trim().parse().unwrap();
    assert!(top * 3 / 2 <= asked, "servono {top} KB, la scheda ne chiede {asked}: ci vuole metà di margine, per i pezzi in cui la memoria si divide");
}
