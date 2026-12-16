//! `make <uscita.docx>` scrive un documento con un po' di tutto, da far controllare ad altri programmi.
//! `make <uscita> <entrata>` apre un documento, tocca ogni paragrafo, e lo salva.

use rusty_word::{Change, Doc, Kind, Spot, look::Align};
use std::{env, fs, time::Instant};

fn main() {
    let names: Vec<String> = env::args().skip(1).collect();
    let mut d = match names.get(1) {
        Some(file) => Doc::open(fs::read(file).unwrap()).expect("si legge"),
        None => Doc::new(),
    };
    if names.len() > 1 {
        let t = Instant::now();
        let whole = d.save();
        println!("{} paragrafi, {} tabelle, {} immagini, {} caratteri, salvato in {:?}", d.paras.len(), d.tables.len(), d.pictures.len(), d.count().0, t.elapsed());
        assert!(Doc::open(whole).is_ok());
        for i in 0..d.paras.len() {
            let end = d.paras[i].text.len();
            d.write(Spot::new(i, end), "x", None);
        }
        return fs::write(&names[0], d.save()).unwrap();
    }
    let mut s = Spot::default();
    let mut line = |d: &mut Doc, text: &str, what: &[Change]| {
        what.iter().for_each(|w| d.change((s, s), *w));
        let e = d.write(s, text, None);
        s = d.enter(e);
        (Spot::new(e.para, 0), e)
    };
    line(&mut d, "La gita al mare", &[Change::Kind(Kind::Title)]);
    line(&mut d, "Che cosa portare", &[Change::Kind(Kind::Head1)]);
    let (a, b) = line(&mut d, "Una riga con del grasso, del corsivo e un po' di colore.", &[]);
    for (i, what) in [Change::Bold(true), Change::Italic(true), Change::Under(true), Change::Strike(true), Change::Size(40), Change::Color(Some(0x2266AA)), Change::Mark(Some(0xFFFF00))].into_iter().enumerate() {
        d.change((Spot::new(a.para, 4 * i), Spot::new(b.para, 4 * i + 9)), what);
    }
    line(&mut d, "Acqua & <panini>", &[Change::List(Some(false))]);
    line(&mut d, "Con il\tformaggio", &[Change::Indent(true)]);
    line(&mut d, "", &[]);
    line(&mut d, "", &[]);
    line(&mut d, "Primo", &[Change::List(Some(true))]);
    line(&mut d, "Secondo", &[]);
    line(&mut d, "", &[]);
    line(&mut d, "Disse il mare", &[Change::Kind(Kind::Quote), Change::Align(Align::Right)]);
    line(&mut d, "Più a destra", &[Change::Kind(Kind::Text), Change::Align(Align::Both), Change::Indent(true)]);
    fs::write(&names[0], d.save()).unwrap();
}
