//! Sfoglia che riparte dopo un'altra app, e che le passa la mano.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::Reader,
};

async fn fill() -> Result<(), Error> {
    for f in ["Documenti", "Documenti/Casa"] {
        files::make_folder(&format!("1/{f}")).await?;
    }
    for n in 0..30 {
        put(&format!("1/Documenti/Casa/bolletta {n}.pdf"), b"%PDF-1.7").await?;
    }
    put("1/Documenti/Casa/un contratto col nome troppo lungo per stare in una riga sola.pdf", b"%PDF-1.7").await?;
    put("1/Documenti/Casa/zeta.xyz", &[0; 900]).await
}

fn main(app: App) {
    files::wait(fill()).unwrap();
    ready();
    ::files::main(app);
}

#[test]
fn a_file_goes_to_its_app_and_the_place_is_found_again() {
    let state = "1200\n1/Documenti/Casa\nbolletta 23.pdf";
    let (r, app) = Robot::resume(Reader::blank(64), false, main, state.as_bytes(), &[".pdf"]);
    r.save("resumed");
    r.drag(820, 560, 40);
    // Le ultime due righe.
    r.tap(820, 570);
    r.save("no-app");
    r.tap(820, 510);
    r.save("open-with");
    assert!(r.0.lock().unwrap().handed.is_none(), "il primo tocco sceglie soltanto");
    r.finger(Some((432, 552)), 60);
    r.finger(None, 60);
    assert_eq!(app.join().unwrap(), 0);
    let (path, left) = r.0.lock().unwrap().handed.take().unwrap();
    assert_eq!(path, "1/Documenti/Casa/un contratto col nome troppo lungo per stare in una riga sola.pdf");
    let left = String::from_utf8(left).unwrap();
    assert!(left.ends_with("\n1/Documenti/Casa\nun contratto col nome troppo lungo per stare in una riga sola.pdf"), "{left}");
    assert!(left.split('\n').next().unwrap().parse::<i32>().unwrap() > 1000);
}
