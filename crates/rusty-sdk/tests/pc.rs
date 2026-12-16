//! Un'app intera sul sistema finto: parte, disegna coi due fili, sente le dita e finisce.

use rusty_sdk::{App, Picture, abi::Input, pc};
use std::sync::{Arc, Mutex};

struct Count(u16);
impl Picture for Count {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        for (i, px) in rows.iter_mut().enumerate() {
            *px = self.0.wrapping_mul(31).wrapping_add((y * width + i) as u16);
        }
    }
}

fn main(mut app: App) {
    assert_eq!(app.screen.size(), (1024, 600));
    app.fast[0] = 1;
    for n in 0.. {
        let all = app.screen.bands();
        app.screen.draw(&Count(n), 0..all);
        app.screen.show();
        let (touch, pad) = rusty_sdk::input();
        if let Some(p) = touch.primary() {
            rusty_sdk::log!("dito a {} {}, tasti {}", p.x, p.y, pad.buttons);
            rusty_sdk::exit(p.x as u32);
        }
        rusty_sdk::wait_until(rusty_sdk::now() + 100);
    }
}

struct Fake(Arc<Mutex<Vec<bool>>>);
impl pc::Board for Fake {
    fn show(&mut self, frame: &[u16]) -> bool {
        let mut seen = self.0.lock().unwrap();
        let n = seen.len() as u16;
        seen.push(frame.iter().enumerate().all(|(i, px)| *px == n.wrapping_mul(31).wrapping_add(i as u16)));
        true
    }
    fn input(&mut self) -> Input {
        let mut i = Input::default();
        if self.0.lock().unwrap().len() == 50 {
            (i.count, i.fingers[0].x, i.fingers[0].y) = (1, 42, 7);
        }
        i
    }
}

#[test]
fn an_app_runs_and_ends() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    assert_eq!(pc::run(main, false, Box::new(Fake(seen.clone()))), 42);
    let seen = seen.lock().unwrap();
    assert!(seen.len() == 50 && seen.iter().all(|good| *good));
}
