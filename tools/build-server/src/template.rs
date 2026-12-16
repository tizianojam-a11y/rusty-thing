//! Un'app appena nata: un riquadro che va dove si tocca. Da qui in poi è tua.
#![no_std]

use rusty_sdk::{App, BAND, Picture, input, log, wait_until};
use rusty_ui::{
    Align, Painter, R20, Rect,
    font::{SMALL, TITLE},
    theme::{Color, DARK},
};

/// Ciò che si vede: si disegna a fasce, anche su due core insieme, quindi qui dentro non cambia niente.
struct View {
    at: (i32, i32),
}

impl Picture for View {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        rows.fill(DARK.color(Color::Screen));
        let mut p = Painter::new(rows, width, y as i32, &DARK);
        p.label(&TITLE, Rect::new(0, 40, width as i32, 60), Align::Center, "App nuova".chars(), Color::Text, Color::Screen);
        p.label(&SMALL, Rect::new(0, 100, width as i32, 40), Align::Center, "Tocca lo schermo".chars(), Color::Dim, Color::Screen);
        p.round(Rect::new(self.at.0 - 40, self.at.1 - 40, 80, 80), R20, Color::Accent, Color::Screen);
    }
}

pub fn main(mut app: App) {
    let (_, height) = app.screen.size();
    let mut view = View { at: (512, 340) };
    let mut changed = true;
    log!("si parte");
    loop {
        if let Some(finger) = input().0.primary() {
            let to = (finger.x as i32, finger.y as i32);
            changed |= to != view.at;
            view.at = to;
        }
        if changed {
            app.screen.draw(&view, 0..height / BAND);
            app.screen.show();
            changed = false;
        } else {
            // Niente di nuovo: si dorme finché non si tocca.
            wait_until(u64::MAX);
        }
    }
}
