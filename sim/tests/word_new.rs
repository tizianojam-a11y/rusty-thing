//! Rusty-W0rd senza un documento: se ne comincia uno, gli si dà un nome, e poi lo si ritrova.

mod robot;

use robot::{Robot, ready};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::Reader,
};
use rusty_word::{Doc, Kind};
use std::sync::OnceLock;

static LEFT: OnceLock<Vec<u8>> = OnceLock::new();

fn main(app: App) {
    ready();
    ::word::main(app);
    let left = files::wait(async {
        let f = files::open("1/Documenti/prova.docx").await?;
        let (mut all, mut room) = (Vec::new(), files::Buffer::new(files::Buffer::MOST));
        while (all.len() as u64) < f.size {
            let n;
            (room, n) = f.read(all.len() as u64, room).await?;
            all.extend_from_slice(&room[..n]);
        }
        Ok::<_, Error>(all)
    });
    LEFT.set(left.unwrap()).unwrap();
}

#[test]
fn a_document_is_born() {
    let (r, app) = Robot::start(Reader::blank(64), false, main);
    r.save("word-empty");
    r.tap(840, 50);
    r.save("word-new");
    r.write("la lista");
    // Titolo, poi a capo e un elenco con i punti.
    r.tap(48, 124);
    r.tap(260, 288);
    r.tap(48, 124);
    r.tap(910, 570);
    r.tap(48, 124);
    r.tap(48, 456);
    r.tap(48, 124);
    r.write("pane");
    r.tap(910, 570);
    r.write("latte, e miele");
    r.save("word-list");
    // Una parola evidenziata, poi si torna indietro e di nuovo avanti.
    r.hold(160, 130);
    r.tap(48, 124);
    r.tap(500, 540);
    r.save("word-marked");
    r.tap(976, 124);
    r.save("word-undone");
    r.tap(976, 200);
    // Si cerca.
    r.tap(48, 200);
    r.tap(48, 200);
    r.tap(48, 276);
    r.write("miele");
    r.save("word-find");
    r.tap(48, 276);
    // Salva: vuole un nome. Quello proposto si cancella e se ne scrive un altro.
    r.tap(976, 48);
    r.save("word-name");
    r.erase(8);
    r.write("prova");
    r.tap(880, 190);
    r.save("word-saved");
    // Indietro: è salvato, quindi si torna all'inizio, dove adesso c'è.
    r.tap(48, 48);
    r.save("word-recent");
    r.tap(500, 140);
    r.save("word-again");
    let lit = r.0.lock().unwrap().frame.iter().filter(|p| **p == 0xFF5A).count();
    assert!(lit > 1500, "il documento riaperto si vede subito: {lit}");
    r.tap(48, 48);
    r.tap(48, 48);
    assert_eq!(app.join().unwrap(), 0);
    let doc = Doc::open(LEFT.get().unwrap().clone()).unwrap();
    let seen: Vec<_> = doc.paras.iter().map(|p| (p.text.as_str(), doc.ordered(p))).collect();
    assert_eq!(seen, [("la lista", None), ("pane", Some(false)), ("latte, e miele", Some(false))]);
    assert_eq!(doc.kind(&doc.paras[0]), Some(Kind::Title));
    let marked = doc.paras.iter().any(|p| p.stretches().any(|(_, r)| doc.face(doc.base(p), r.kind).mark.is_some()));
    assert!(marked, "la parola evidenziata lo è ancora");
}
