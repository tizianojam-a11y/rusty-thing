//! Parte, usa un po' di tutto e finisce: il sistema la apre e la chiude cento volte.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::{string::String, vec, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};
use rusty_sdk::App;
use trials::Flat;

rusty_sdk::app!(main);

/// Ogni apertura deve trovarlo com'è scritto qui.
static FRESH: AtomicU32 = AtomicU32::new(1234);

fn main(mut app: App) {
    assert_eq!(FRESH.fetch_add(1, Ordering::Relaxed), 1234, "dati di un'altra apertura");
    assert!(app.fast.iter().all(|b| *b == 0), "RAM interna sporca");
    app.fast.fill(0x55);
    let big = vec![0u8; 3 << 20];
    assert!(big.iter().all(|b| *b == 0), "PSRAM sporca");
    drop(big);
    let dirty = vec![0xA5u8; 3 << 20];
    assert_eq!(core::hint::black_box(&dirty)[12345], 0xA5);
    let words: Vec<String> = (0..50).map(|n| alloc::format!("{n}:{:.2}", n as f32 * 0.5)).collect();
    assert_eq!(words[7], "7:3.50");
    let all = app.screen.bands();
    app.screen.draw(&Flat(0x0841), 0..all);
    app.screen.show();
}
