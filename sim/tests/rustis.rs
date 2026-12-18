//! Una partita di Rustis: titolo, tasti a schermo, gesti nel pozzo, pausa, e la fine.

mod robot;

use robot::{Robot, ready};
use rusty_sdk::{App, pc::Reader};
use std::time::{Duration, Instant};

fn main(app: App) {
    ready();
    rustis::main(app);
}

#[test]
fn si_gioca_coi_tasti_e_col_dito() {
    let (r, _app) = Robot::start_live(Reader::blank(64), false, main);
    std::thread::sleep(Duration::from_millis(1500));
    r.save("rustis-title");
    poke(&r, 512, 420);
    std::thread::sleep(Duration::from_millis(900));
    r.save("rustis-start");
    let frames = || r.0.lock().unwrap().frames;
    let (start, before) = (Instant::now(), frames());
    // Un po' di tutto: sposta, gira, trascina, lascia cadere.
    let keys = [(106, 512), (191, 490), (276, 512), (748, 512), (833, 490), (918, 512)];
    for i in 0..26 {
        let (x, y) = keys[[0, 1, 5, 4, 2, 0, 0, 3, 5, 5, 1, 2][i % 12]];
        r.finger(Some((x, y)), 60);
        r.finger(None, 90);
        if i == 6 {
            r.save("rustis-play1");
        }
        if i % 5 == 4 {
            for y in (200..400).step_by(20) {
                r.finger(Some((500, y)), 16);
            }
            r.finger(None, 30);
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    r.save("rustis-play2");
    let pace = (frames() - before) as f32 / start.elapsed().as_secs_f32();
    println!("{pace} quadri al secondo");
    poke(&r, 900, 43);
    std::thread::sleep(Duration::from_millis(700));
    r.save("rustis-pause");
    poke(&r, 500, 300);
    // Solo cadute veloci: prima o poi si perde.
    let begun = Instant::now();
    for i in 0..400 {
        r.finger(Some((276, 512)), 30);
        r.finger(None, 40);
        if i == 30 {
            r.save("rustis-stack");
        }
        if begun.elapsed() > Duration::from_secs(60) {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(2500));
    r.save("rustis-over");
}

/// Un tocco breve, senza aspettare che lo schermo si fermi: qui si muove sempre.
fn poke(r: &Robot, x: i32, y: i32) {
    r.finger(Some((x, y)), 60);
    r.finger(None, 60);
}
