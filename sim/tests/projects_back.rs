//! Di ritorno da una prova andata male: Progetti lo dice, e Claude riceve ciò che il sistema ha raccontato.

mod officina;
mod robot;

use robot::{Robot, ready};
use rusty_sdk::{App, pc::Reader};
use std::{thread, time::Duration};

fn main(app: App) {
    ready();
    projects::main(app);
}

#[test]
fn si_fa_sistemare_un_app_caduta() {
    let shop = officina::open("officina-sim-back", |w| drop(w.create("app1", "Riquadro").unwrap()));
    *rusty_sdk::pc::KEPT.lock().unwrap() = format!("{}\n{}\n{}", officina::PC, rusty_link::PORT, shop.code.text()).into_bytes();
    let tale = "fell\npanicked at src/lib.rs:12:5: index out of bounds\nLoad access fault\n";
    let (r, _app) = Robot::after(Reader::blank(64), main, b"app1\nRiquadro\nUn riquadro che segue il dito.", tale, &[".app"]);
    thread::sleep(Duration::from_millis(1500));
    r.still();
    r.save("projects-fell");
    r.tap(684, 490);
    thread::sleep(Duration::from_millis(300));
    r.save("projects-fixing");
    shop.wait_for(&shop.root.join("uscita/app1.app/bin/app"), Duration::from_secs(600));
    thread::sleep(Duration::from_millis(3000));
    r.still();
    r.save("projects-fixed");
    // Il primo messaggio di questo giro è quello con il registro del tablet: lo si ritrova nel discorso di Claude.
    let first = std::fs::read_to_string(shop.project("app1").join("ultima-richiesta.txt")).unwrap();
    assert!(first.contains("schermo/prima.png"), "{first}");
    let log = std::fs::read_to_string(shop.project("app1").join("richieste.log")).unwrap_or_default();
    assert!(log.contains("è caduta") && log.contains("index out of bounds"), "{log}");
}
