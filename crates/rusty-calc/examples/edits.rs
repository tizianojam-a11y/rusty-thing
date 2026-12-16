//! Fa a un libro le stesse modifiche che gli ha fatto Excel: `edits <da> <a>`.

use rusty_calc::{Area, Book, Tongue};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut b = Book::open(std::fs::read(&args[1]).unwrap(), Tongue::It, 46_372.5).unwrap();
    let at = |t: &str| Area::parse(t).unwrap().from;
    b.lines_at(0, true, 3, 2).unwrap();
    b.lines_at(0, true, 11, -1).unwrap();
    b.lines_at(0, false, 1, 1).unwrap();
    b.lines_at(1, true, 0, 1).unwrap();
    b.rename_sheet(1, "Altri conti").unwrap();
    assert!(b.drop_sheet(2));
    b.enter(0, at("C4"), "1234").unwrap();
    let n = b.add_sheet();
    b.rename_sheet(n, "Nuovo").unwrap();
    b.enter(n, at("A1"), "='Altri conti'!B2").unwrap();
    b.enter(n, at("A2"), "ciao").unwrap();
    std::fs::write(&args[2], b.save()).unwrap();
}
