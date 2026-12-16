//! I fogli di calcolo sulla scheda: riempirne uno grande, salvarlo, riaprirlo, mostrarne uno schermo, cambiare una cella da
//! cui dipendono tutte; e quanta pila serve, anche a una formula annidata quanto si può.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use rusty_calc::{Area, At, Book, Tongue};
use rusty_sdk::{App, log, now, wait_until};
use rusty_type::Type;
use rusty_ui::Rect;
use xcel::grid::Grid;

rusty_sdk::app!(main);

/// Quanti byte di pila si segnano per vedere fin dove si arriva.
const MARKED: usize = 56 * 1024;

#[inline(never)]
fn mark() -> usize {
    let mut room = [0xA5u8; MARKED];
    core::hint::black_box(&mut room).as_ptr() as usize
}

fn used(low: usize) -> usize {
    // SAFETY: i byte da `low` in su sono pila di questo filo, segnata da `mark` e mappata; si leggono soltanto.
    let free = (0..MARKED).take_while(|i| unsafe { ((low + i) as *const u8).read_volatile() } == 0xA5).count();
    MARKED - free
}

const ROWS: u32 = 2500;

fn main(_: App) {
    let low = mark();
    let t = now();
    let mut b = Book::blank(Tongue::It, 46_000.0);
    log!("sheets: vuoto in {} us", now() - t);
    let t = now();
    b.enter(0, At::new(0, 9), "1,22").unwrap_or(());
    for n in 1..=2 {
        let cells = [format!("voce {n}"), format!("{n}"), format!("{},25", n * 3), format!("=B{n}*C{n}"), format!("=D{n}*$J$1"), format!("=SE(E{n}>1000;\"molto\";\"poco\")")];
        for (c, text) in cells.iter().enumerate() {
            _ = b.enter(0, At::new(n - 1, c as u16), text);
        }
    }
    _ = b.enter(0, At::new(0, 10), "=SOMMA(E1:E2500)");
    log!("sheets: 14 celle scritte in {} us, pila {}", now() - t, used(low));
    let t = now();
    let area = |r: u32| Area { from: At::new(0, 0), to: At::new(r, 5) };
    _ = b.fill(0, area(1), area(ROWS - 1));
    log!("sheets: riempite {ROWS} righe in {} us, pila {}", now() - t, used(low));
    wait_until(now() + 50_000);
    let t = now();
    let bytes = b.save();
    log!("sheets: salvato, {} KB in {} us, pila {}", bytes.len() / 1024, now() - t, used(low));
    drop(b);
    wait_until(now() + 50_000);
    let t = now();
    let Ok(mut b) = Book::open(bytes, Tongue::It, 46_000.0) else { return log!("sheets: non si riapre") };
    log!("sheets: aperto in {} us, pila {}", now() - t, used(low));
    wait_until(now() + 50_000);
    // La prima modifica ordina anche i conti; le altre no.
    for round in 0..3 {
        let t = now();
        _ = b.enter(0, At::new(0, 9), if round % 2 == 0 { "1,1" } else { "1,22" });
        log!("sheets: cambiata la cella di 7500 conti, giro {round}, in {} us", now() - t);
        wait_until(now() + 20_000);
    }
    let t = now();
    _ = b.enter(0, At::new(40, 1), "77");
    log!("sheets: cambiata una cella qualunque in {} us", now() - t);
    for round in 0..2 {
        let t = now();
        _ = b.enter(0, At::new(40 + round, 7), "=B40*2");
        log!("sheets: scritta una formula, giro {round}, in {} us", now() - t);
        wait_until(now() + 20_000);
    }
    let (mut g, mut letters) = (Grid::default(), Type::new());
    g.resize(&b, 0, Rect::new(0, 88, 1024, 464));
    let t = now();
    g.measure(&b, 0, &mut letters, None);
    log!("sheets: misurato il foglio in {} us", now() - t);
    for round in 0..3 {
        let t = now();
        g.forget();
        g.settle(&b, 0, &mut letters);
        log!("sheets: uno schermo, giro {round}, in {} us, pila {}", now() - t, used(low));
    }
    let (mut most, mut sum) = (0, 0);
    for step in 1..=200 {
        let t = now();
        g.slide.go(0, step * 20);
        g.settle(&b, 0, &mut letters);
        let us = now() - t;
        (most, sum) = (most.max(us), sum + us);
        wait_until(now() + 1_000);
    }
    log!("sheets: scorrere di 20 pixel in {} us, al più {most}", sum / 200);
    let t = now();
    let w = g.fit(&b, 0, &mut letters, 3);
    log!("sheets: colonna adattata ({}) in {} us", w as i32, now() - t);
    let t = now();
    _ = b.sort(0, Area { from: At::new(0, 0), to: At::new(ROWS - 1, 5) }, 2, true);
    log!("sheets: ordinate {ROWS} righe in {} us, pila {}", now() - t, used(low));
    wait_until(now() + 20_000);
    let before = used(low);
    for (name, open, close, deep) in [("parentesi", "(", ")", 60), ("SE", "SE(1;", ")", 60), ("somme", "SOMMA(1;", ")", 60)] {
        let text = format!("={}1{}", open.repeat(deep), close.repeat(deep));
        let done = b.enter(0, At::new(0, 12), &text).is_ok();
        log!("sheets: {deep} {name} annidate, {done}, pila {} (prima {before})", used(low));
    }
}
