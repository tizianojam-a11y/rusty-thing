//! La prima volta con Progetti: si lega il tablet al PC, si chiede un'app, la si installa e la si apre. L'officina è quella vera, Claude è finto.

mod officina;
mod robot;

use robot::{Robot, ready};
use rusty_sdk::{App, pc::Reader};
use std::{thread, time::Duration};

fn main(app: App) {
    ready();
    projects::main(app);
}

const ENTER: (i32, i32) = (900, 560);

#[test]
fn si_chiede_un_app_e_la_si_apre() {
    let shop = officina::open("officina-sim", |_| {});
    let (r, app) = Robot::resume(Reader::blank(64), false, main, b"", &[".app"]);
    r.save("projects-address");
    r.write(officina::PC);
    r.tap(ENTER.0, ENTER.1);
    r.save("projects-code");

    // Un codice sbagliato: il PC non lo riconosce, e si riscrive.
    r.write("abcdabcdabcdabcd");
    r.tap(ENTER.0, ENTER.1);
    thread::sleep(Duration::from_millis(2500));
    r.still();
    r.save("projects-wrong-code");
    r.erase(19);
    r.write(&shop.code.text().replace(' ', ""));
    r.tap(ENTER.0, ENTER.1);
    thread::sleep(Duration::from_millis(1500));
    r.still();
    r.save("projects-home");
    let kept = String::from_utf8(rusty_sdk::pc::KEPT.lock().unwrap().clone()).unwrap();
    assert_eq!(kept, format!("{}\n{}\n{}", officina::PC, rusty_link::PORT, shop.code.text()), "il PC si ricorda");

    r.tap(512, 146);
    r.write("un riquadro che segue il dito");
    r.save("projects-ask");
    r.tap(898, 48);
    thread::sleep(Duration::from_millis(300));
    r.save("projects-work");
    // La prima volta il compilatore ha tanto da fare.
    shop.wait_for(&shop.root.join("uscita/app1.app/bin/app"), Duration::from_secs(600));
    thread::sleep(Duration::from_millis(3000));
    r.still();
    r.save("projects-page");
    let wish = std::fs::read_to_string(shop.project("app1").join("ultima-richiesta.txt")).unwrap();
    assert!(wish.contains("schermo/prima.png"), "per ultimo Claude guarda com'è venuta: {wish}");

    // Apri: l'app arriva sul tablet, e Progetti passa la mano.
    r.tap(684, 490);
    let start = std::time::Instant::now();
    while r.0.lock().unwrap().handed.is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "l'app non si apre");
        thread::sleep(Duration::from_millis(50));
    }
    let (path, state) = r.0.lock().unwrap().handed.clone().unwrap();
    assert_eq!(path, "1/App/app1.app");
    assert!(state.starts_with(b"app1\nRiquadro\n"), "{}", String::from_utf8_lossy(&state));
    assert_eq!(app.join().unwrap(), 0);
    let card = robot::READER.get().unwrap().insert(None).unwrap();
    for name in ["app.toml", "icon.bin", "bin/app"] {
        let want = std::fs::read(shop.root.join("uscita/app1.app").join(name)).unwrap();
        assert_eq!(officina::read(&card, &format!("App/app1.app/{name}")), Some(want), "{name}");
    }
}
