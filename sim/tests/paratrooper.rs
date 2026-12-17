//! Una partita intera di Paratrooper, col dito: si comincia, si spara, ci si ferma, si perde.

mod robot;

use robot::{Robot, ready};
use rusty_sdk::{App, pc::Reader};
use std::time::{Duration, Instant};

fn main(app: App) {
    ready();
    paratrooper::main(app);
}

#[test]
fn si_gioca_ci_si_ferma_e_si_perde() {
    let (r, _app) = Robot::start(Reader::blank(64), false, main);
    r.assert_idle("titolo");
    r.save("para-title");
    let frames = || r.0.lock().unwrap().frames;
    // Il dito spazza il cielo e tiene premuto.
    let (start, before) = (Instant::now(), frames());
    let (mut shot, mut banner) = (0, false);
    while start.elapsed() < Duration::from_secs(16) {
        let t = start.elapsed().as_secs_f32();
        r.finger(Some((512 + (420.0 * (t * 1.3).sin()) as i32, 120)), 16);
        // Nel primo secondo c'è ancora la scritta dell'ondata.
        if t > 0.8 && !banner {
            banner = true;
            r.save("para-wave");
        }
        if t as usize / 4 > shot {
            shot += 1;
            r.save(&format!("para-play{shot}"));
        }
    }
    let pace = (frames() - before) as f32 / start.elapsed().as_secs_f32();
    assert!(pace > 30.0, "{pace} quadri al secondo");
    r.finger(None, 100);
    r.tap(980, 30);
    r.assert_idle("pausa");
    r.save("para-pause");
    r.finger(Some((300, 300)), 60);
    r.finger(None, 100);
    // Nessuno spara più: prima o poi salta.
    let (before, mut shot) = (Instant::now(), 0);
    while r.0.lock().unwrap().shown.elapsed() < Duration::from_millis(600) {
        assert!(before.elapsed() < Duration::from_secs(90), "non si perde mai");
        std::thread::sleep(Duration::from_millis(50));
        if before.elapsed().as_secs() as usize / 3 > shot {
            shot += 1;
            r.save(&format!("para-late{shot}"));
        }
    }
    r.save("para-over");
    r.assert_idle("fine");
}
