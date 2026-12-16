//! Il filo che aiuta a comporre scrive dove non può, a metà di un quadro.
#![no_std]
#![no_main]
use rusty_sdk::{App, Picture};

rusty_sdk::app!(main);

struct Bad;
impl Picture for Bad {
    fn paint(&self, rows: &mut [u16], _: usize, y: usize) {
        rows.fill(0x2104);
        if y > 300 {
            // Un indirizzo della RAM del kernel.
            // SAFETY: nessuna: è la prova.
            unsafe { (0x4FF0_0000 as *mut u32).write_volatile(y as u32) };
        }
    }
}

fn main(mut app: App) {
    let all = app.screen.bands();
    app.screen.draw(&Bad, 0..all);
    app.screen.show();
}
