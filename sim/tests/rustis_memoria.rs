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
    let base = NOW.load(Relaxed);
    TOP.store(base, Relaxed);
    let mut writer = rusty_fx::Writer::cartoon();
    for english in [false, true] {
        let art = rustis::art::Art::new(english, &mut writer);
        let words = if english { &rustis::view::ENGLISH } else { &rustis::view::ITALIAN };
        let mut texts = rustis::view::Texts::new(words, &mut writer);
        let mut game = rustis::game::Game::new(7);
        let mut fx = rustis::view::Fx::new(7);
        for i in 0..4000 {
            game.step(rustis::game::Wish { hard: i % 30 == 0, shift: if i % 7 == 0 { 1 } else { 0 }, ..Default::default() });
            fx.react(&game, &art, words, &mut writer);
            fx.step(false);
            texts.update(&mut writer, &game, 1234);
        }
    }
    let top = (TOP.load(Relaxed) - base) / 1024;
    println!("picco: {top} KB");
    let card = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/games.suite/rustis.app/app.toml")).unwrap();
    let asked: usize = card.lines().find_map(|l| l.strip_prefix("memory = ")).expect("la scheda dice quanta memoria").trim().parse().unwrap();
    assert!(top * 3 / 2 <= asked, "servono {top} KB, la scheda ne chiede {asked}: ci vuole metà di margine, per i pezzi in cui la memoria si divide");
}
