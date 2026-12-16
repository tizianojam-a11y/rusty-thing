//! I PDF sulla scheda: quanto ci vuole ad aprirne uno, a disegnare ogni tessera di una pagina larga quanto lo schermo, e
//! quanta pila serve.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::vec;
use core::sync::atomic::AtomicBool;
use rusty_pdf::{Area, Book, open, wrap};
use rusty_sdk::{App, log, now, wait_until};

rusty_sdk::app!(main);

const PAPERS: [(&str, &[u8]); 2] =
    [("grafici", include_bytes!("../../../../../sim/tests/papers/plot.pdf")), ("scansione", include_bytes!("../../../../../sim/tests/papers/scan.pdf"))];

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

fn main(_: App) {
    rusty_pdf::photos_by(rusty_sdk::jpeg::decode);
    let low = mark();
    let go = AtomicBool::new(false);
    for (name, bytes) in PAPERS {
        let t = now();
        let data = wrap(bytes.to_vec());
        let pdf = match open(&data, "") {
            Ok(p) => p,
            Err(e) => return log!("pages: {name} {e:?}"),
        };
        let mut book = Book::new(&pdf);
        let (w, h) = book.size(0);
        log!("pages: {name}, {} KB, {} pagine, aperto in {} us, pila {}", bytes.len() / 1024, book.pages(), now() - t, used(low));
        for zoom in [912.0, 1824.0] {
            let scale = zoom / w;
            let (wide, high) = ((zoom as i32).min(1024), (h * scale) as i32);
            let mut dots = vec![0u16; wide as usize * 320];
            for round in 0..if zoom < 1000.0 { 2 } else { 1 } {
                let mut sum = 0;
                for y in (0..high - 320).step_by(320) {
                    let t = now();
                    book.draw(0, scale, Area::new(0, y, wide, y + 320), &mut dots, &go);
                    let us = now() - t;
                    sum += us;
                    log!("pages: {name} {zoom} giro {round} riga {y}: {us} us, pila {}", used(low));
                    wait_until(now() + 15_000);
                }
                log!("pages: {name} {zoom} giro {round}: {sum} us in tutto");
            }
        }
    }
}
