//! Le scene della PPU, quelle di `fw/demo`, come app: si danno il cambio finché non la si chiude. Ogni volta dice quanto
//! sono costate.
#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use rusty_demo::{Demo, SceneKind};
use rusty_ppu::Scene;
use rusty_sdk::{App, BAND, Picture, input, log, now};

struct Frame<'a>(Scene<'a>);

impl Picture for Frame<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        rusty_ppu::render_band(&self.0, rows, width, y);
    }
}

pub fn main(mut app: App) {
    const FRAMES: u32 = 600;
    let (w, h) = app.screen.size();
    let mut demo = Box::new(Demo::new(w, h));
    for kind in SceneKind::ALL.into_iter().cycle() {
        let (mut sum, mut worst, start) = (0, 0, now());
        for frame in 0..FRAMES {
            demo.update(kind, frame, input().0.primary());
            let t = now();
            app.screen.draw(&Frame(demo.scene()), 0..h / BAND);
            let took = now() - t;
            (sum, worst) = (sum + took, worst.max(took));
            app.screen.show();
        }
        let pace = (now() - start) / FRAMES as u64;
        log!("{}: composizione {} us in media, {worst} al massimo, un quadro ogni {pace} us", kind.name(), sum / FRAMES as u64);
    }
}
