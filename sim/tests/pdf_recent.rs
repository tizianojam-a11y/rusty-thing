//! Rusty-PDF aperto da solo: gli ultimi documenti, una password, un file rotto.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::{KEPT, Reader},
};

async fn fill() -> Result<(), Error> {
    put("1/grafici.pdf", include_bytes!("papers/plot.pdf")).await?;
    put("1/segreto.pdf", include_bytes!("papers/locked.pdf")).await?;
    put("1/rotto.pdf", b"%PDF-1.7 e poi niente").await
}

fn main(app: App) {
    files::wait(fill()).unwrap();
    ready();
    ::pdf::main(app);
}

#[test]
fn recent_documents_open_again() {
    *KEPT.lock().unwrap() = b"0 0 300 1500 1 1/grafici.pdf\n0 0 0 1000 1 1/segreto.pdf\n2 0 0 1000 9 1/rotto.pdf\n4 0 0 1000 9 1/sparito.pdf\n".to_vec();
    let (r, app) = Robot::start(Reader::blank(64), false, main);
    r.save("pdf-recent");
    r.tap(500, 138);
    r.save("pdf-plot");
    r.tap(48, 48);
    r.tap(500, 222);
    r.save("pdf-locked");
    r.write("gatto");
    r.tap(930, 560);
    r.save("pdf-wrong-password");
    r.write("rusty");
    r.tap(930, 560);
    r.save("pdf-unlocked");
    r.tap(48, 48);
    // Adesso in cima c'è quello segreto; quello rotto è il terzo, e dopo la prova sparisce.
    r.tap(500, 306);
    r.save("pdf-broken");
    r.tap(48, 48);
    r.tap(500, 306);
    r.save("pdf-gone");
    r.tap(48, 48);
    r.save("pdf-recent-after");
    let kept = String::from_utf8(KEPT.lock().unwrap().clone()).unwrap();
    let names: Vec<_> = kept.lines().map(|l| l.rsplit('/').next().unwrap()).collect();
    assert_eq!(names, ["segreto.pdf", "grafici.pdf"]);
    r.assert_idle("l'elenco");
    r.finger(Some((48, 48)), 60);
    r.finger(None, 60);
    assert_eq!(app.join().unwrap(), 0);
}
