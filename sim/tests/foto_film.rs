//! Un film della microSD sul PC: aperto da un'altra app, parte da solo; i comandi compaiono sopra al quadro, si ferma, si salta
//! con la barra, finisce, si rivede. Il film l'ha fatto ffmpeg (`testsrc2` e `sine`), H.264 High a 320 × 180, 5 secondi, una
//! chiave al secondo. Le immagini restano in `target/sim/`.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{App, files, pc::Reader};
use std::{thread, time::Duration};

const PATH: &str = "1/Film/prova.mp4";

fn main(app: App) {
    files::wait(async {
        files::make_folder("1/Film").await.unwrap();
        put(PATH, include_bytes!("films/prova.mp4")).await.unwrap();
    });
    ready();
    foto::video(app);
}

fn sleep(ms: u64) {
    thread::sleep(Duration::from_millis(ms));
}

/// Un punto dello schermo, rosso, verde e blu su 8 bit.
fn at(r: &Robot, x: usize, y: usize) -> [i32; 3] {
    let p = r.0.lock().unwrap().frame[y * 1024 + x] as i32;
    [(p >> 11) << 3, (p >> 5 & 63) << 2, (p & 31) << 3]
}

/// Quanti campioni non muti ci sono sul nastro.
fn heard() -> usize {
    rusty_sdk::pc::TAPE.lock().unwrap().iter().filter(|s| s.unsigned_abs() > 500).count()
}

#[test]
fn film() {
    let (robot, app) = Robot::open_live(Reader::blank(64), main, PATH);
    let r = &robot;
    // Va da solo, e dopo due secondi e mezzo i comandi se ne vanno.
    sleep(900);
    r.save("film-va");
    assert!(heard() > 5_000, "si deve sentire: {}", heard());
    let frames = r.0.lock().unwrap().frames;
    sleep(1_000);
    let shown = r.0.lock().unwrap().frames - frames;
    assert!((20..=32).contains(&shown), "{shown} quadri in un secondo");
    sleep(1_200);
    r.save("film-senza-comandi");
    // Attorno al quadro resta nero, anche dove c'erano i comandi: 320 × 180 ingrandito 3,1875 volte lascia due righe.
    for y in [2, 597] {
        assert_eq!(at(r, 512, y), [0; 3], "riga {y}");
    }
    // Un tocco li mostra, un altro al centro ferma.
    r.finger(Some((700, 200)), 60);
    r.finger(None, 100);
    r.finger(Some((512, 300)), 60);
    r.finger(None, 60);
    r.still();
    r.save("film-fermo");
    assert!(at(r, 512, 300).iter().all(|&v| v > 200), "il triangolo del tasto: {:?}", at(r, 512, 300));
    let quiet = heard();
    sleep(300);
    assert_eq!(heard(), quiet, "fermo non si sente");
    // La barra: verso l'inizio. Il quadro è quello della chiave più vicina.
    for x in (250..=420).rev().step_by(10) {
        r.finger(Some((x, 559)), 12);
    }
    r.finger(None, 60);
    r.still();
    r.save("film-saltato");
    // Riparte e finisce, coi comandi e il tasto per rivederlo.
    r.finger(Some((512, 300)), 60);
    r.finger(None, 60);
    sleep(800);
    assert!(heard() > quiet, "ripartito si sente");
    sleep(4_500);
    r.still();
    r.save("film-finito");
    r.finger(Some((512, 300)), 60);
    r.finger(None, 60);
    sleep(700);
    r.save("film-rivisto");
    r.finger(Some((52, 52)), 60);
    r.finger(None, 60);
    assert_eq!(app.join().unwrap(), 0);
}
