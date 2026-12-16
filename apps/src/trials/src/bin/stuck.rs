//! Tutti e due i fili in un giro senza fine: deve chiuderla il sistema.
#![no_std]
#![no_main]
use rusty_sdk::{App, Picture};

rusty_sdk::app!(main);

struct Never;
impl Picture for Never {
    fn paint(&self, _: &mut [u16], _: usize, _: usize) {
        loop {
            core::hint::spin_loop();
        }
    }
}

fn main(mut app: App) {
    let all = app.screen.bands();
    app.screen.draw(&Never, 0..all);
}
