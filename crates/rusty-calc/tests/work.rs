//! Scrivere, spostare, ordinare e tornare indietro.

use rusty_calc::{Area, At, Book, Fault, No, Tongue, Value, formula::Sheets, place::name};

fn at(s: &str) -> At {
    Area::parse(s).unwrap().from
}
fn area(s: &str) -> Area {
    Area::parse(s).unwrap()
}
fn fill(b: &mut Book, cells: &[(&str, &str)]) {
    for (a, t) in cells {
        b.enter(0, at(a), t).unwrap_or_else(|e| panic!("{a} {t}: {e:?}"));
    }
}
fn shown(b: &Book, a: &str) -> String {
    b.shown(0, at(a)).0
}

/// Tutto ciò che si vede di un libro.
fn dump(b: &Book) -> String {
    let mut out = String::new();
    for &s in &b.tabs {
        let sheet = &b.sheets[s as usize];
        out += &format!("[{}] {:?} {:?} {:?}\n", sheet.name, sheet.merged, sheet.cols, sheet.frozen);
        for r in &sheet.rows {
            out += &format!("{} {:?}", r.at, r.look);
            for c in &r.cells {
                out += &format!(" {}:{}={:?}/{}", c.col, b.text(s, At::new(r.at, c.col)), c.value, c.style);
            }
            out += "\n";
        }
    }
    out + &format!("{:?} {:?}", b.names, b.tables)
}

#[test]
fn a_budget_adds_up() {
    let mut b = Book::new(Tongue::It);
    b.now = 46_372.5;
    fill(&mut b, &[("A1", "Voce"), ("B1", "Costo"), ("A2", "Pane"), ("B2", "€ 2,50"), ("A3", "Latte"), ("B3", "1,20"), ("A4", "Totale"), ("B4", "=somma(b2:b3)"), ("C4", "=B4*10%"), ("D1", "=oggi()"), ("D2", "=D1-data(2026;12;1)")]);
    assert_eq!((shown(&b, "B2"), shown(&b, "B4"), shown(&b, "C4")), ("2,50 €".into(), "3,70 €".into(), "0,37 €".into()));
    assert_eq!((shown(&b, "D1"), shown(&b, "D2")), ("16/12/2026".into(), "15".into()));
    assert_eq!(b.text(0, at("B4")), "=SOMMA(B2:B3)");
    fill(&mut b, &[("B3", "1,30")]);
    assert_eq!(shown(&b, "B4"), "3,80 €");
    b.undo();
    assert_eq!(shown(&b, "B4"), "3,70 €");
    b.redo();
    assert_eq!(shown(&b, "B4"), "3,80 €");
    assert_eq!(b.enter(0, at("E1"), "=SOMMA(B2"), Err(No::Formula(rusty_calc::formula::Wrong(9))));
    assert_eq!(b.enter(0, at("E1"), "=CHE(B2)"), Ok(()));
    assert_eq!(shown(&b, "E1"), "#NOME?");
}

#[test]
fn circles_are_found_and_undone() {
    let mut b = Book::new(Tongue::It);
    fill(&mut b, &[("A1", "=B1+1"), ("B1", "=C1+1"), ("C1", "5"), ("D1", "=A1")]);
    assert_eq!(*b.value(0, at("D1")), 7.0.into());
    fill(&mut b, &[("C1", "=A1")]);
    for c in ["A1", "B1", "C1", "D1"] {
        assert_eq!(*b.value(0, at(c)), Value::Error(Fault::Cycle), "{c}");
    }
    fill(&mut b, &[("C1", "1"), ("E5", "=SOMMA(E1:E9)")]);
    assert_eq!((b.value(0, at("D1")).clone(), shown(&b, "E5")), (3.0.into(), "#CICLO!".into()));
}

#[test]
fn rows_come_and_go() {
    let mut b = Book::new(Tongue::It);
    fill(&mut b, &[("A1", "1"), ("A2", "2"), ("A3", "3"), ("B5", "=SOMMA(A1:A3)"), ("C5", "=A2"), ("D1", "=B5*2")]);
    let before = dump(&b);
    b.lines_at(0, true, 1, 2).unwrap();
    assert_eq!((b.text(0, at("B7")), b.text(0, at("C7")), b.text(0, at("D1"))), ("=SOMMA(A1:A5)".into(), "=A4".into(), "=B7*2".into()));
    b.lines_at(0, true, 3, -1).unwrap();
    assert_eq!((b.text(0, at("C6")), shown(&b, "B6"), shown(&b, "D1")), ("=#RIF!".into(), "4".into(), "8".into()));
    let after = dump(&b);
    b.undo();
    b.undo();
    assert_eq!(dump(&b), before);
    b.redo();
    b.redo();
    assert_eq!(dump(&b), after);
    b.lines_at(0, false, 0, -1).unwrap();
    assert_eq!(b.text(0, at("A6")), "=SOMMA(#RIF!)");
}

#[test]
fn copies_series_and_order() {
    let mut b = Book::new(Tongue::It);
    b.now = 46_372.5;
    fill(&mut b, &[("A1", "1"), ("A2", "3"), ("B1", "=A1*2"), ("C1", "1/1/2026"), ("D1", "Rata 01"), ("E1", "10")]);
    b.fill(0, area("A1:A2"), area("A1:A5")).unwrap();
    b.fill(0, area("B1:E1"), area("B1:E5")).unwrap();
    assert_eq!((shown(&b, "A5"), b.text(0, at("B5")), shown(&b, "C5"), shown(&b, "D5"), shown(&b, "E5")), ("9".into(), "=A5*2".into(), "05/01/2026".into(), "Rata 05".into(), "10".into()));
    b.sort(0, area("A1:E5"), 0, true).unwrap();
    assert_eq!((shown(&b, "A1"), shown(&b, "B1"), b.text(0, at("B1")), shown(&b, "D1")), ("9".into(), "18".into(), "=A1*2".into(), "Rata 05".into()));
    // Copiare sposta i riferimenti, tagliare no, e chi guardava le celle tagliate le segue.
    let c = b.copy(0, area("B1:B2"), false).unwrap();
    b.paste(&c, 0, area("G1")).unwrap();
    assert_eq!(b.text(0, at("G2")), "=F2*2");
    let c = b.copy(0, area("A1:A5"), true).unwrap();
    b.paste(&c, 0, area("H1")).unwrap();
    assert_eq!((b.text(0, at("B1")), shown(&b, "B1"), shown(&b, "A1")), ("=H1*2".into(), "18".into(), "".into()));
    b.undo();
    assert_eq!((b.text(0, at("B1")), shown(&b, "A1")), ("=A1*2".into(), "9".into()));
}

#[test]
fn many_changes_undo_as_one() {
    let mut b = Book::new(Tongue::It);
    fill(&mut b, &[("A1", "1"), ("A2", "=A1+1")]);
    let (before, since) = (dump(&b), b.edits());
    fill(&mut b, &[("A1", "5"), ("A1", "7"), ("B1", "=A2*2")]);
    b.join(since);
    let after = dump(&b);
    b.undo();
    assert_eq!(dump(&b), before);
    b.redo();
    assert_eq!((dump(&b), shown(&b, "B1")), (after, "16".into()));
    b.undo();
    b.undo();
    assert_eq!(shown(&b, "A1"), "1");
}

#[test]
fn sheets_have_names() {
    let mut b = Book::new(Tongue::It);
    let two = b.add_sheet();
    assert_eq!(b.name(two), "Foglio2");
    b.enter(two, at("A1"), "7").unwrap();
    fill(&mut b, &[("A1", "=Foglio2!A1+1")]);
    b.rename_sheet(two, "Anno 2026").unwrap();
    assert_eq!((b.text(0, at("A1")), shown(&b, "A1")), ("='Anno 2026'!A1+1".into(), "8".into()));
    assert_eq!((b.rename_sheet(0, "anno 2026"), b.rename_sheet(0, "a/b")), (Err(No::Name), Err(No::Name)));
    assert!(b.drop_sheet(two) && !b.drop_sheet(0));
    assert_eq!(shown(&b, "A1"), "#RIF!");
    b.undo();
    assert_eq!(shown(&b, "A1"), "8");
}

#[test]
fn looks_stay_with_whole_columns() {
    let mut b = Book::new(Tongue::It);
    b.restyle(0, area("B:C"), &|l| l.bold = true).unwrap();
    b.restyle(0, area("C2"), &|l| l.italic = true).unwrap();
    assert!(b.look(0, at("B9")).bold && b.look(0, at("C2")).italic && b.look(0, at("C2")).bold && !b.look(0, at("D1")).bold);
    b.resize(0, false, 1, 1, &|l| l.size = 20.0).unwrap();
    assert!((b.sheets[0].col(1).size, b.sheets[0].col(2).size) == (20.0, 0.0) && b.look(0, at("B9")).bold);
    b.enter(0, at("B1"), "x").unwrap();
    assert!(b.look(0, at("B1")).bold);
    b.restyle(0, area("B1"), &|l| l.code = "0%".into()).unwrap();
    b.enter(0, at("B1"), "15").unwrap();
    assert_eq!((shown(&b, "B1"), b.text(0, at("B1"))), ("15%".into(), "15%".into()));
    while b.undo().is_some() {}
    assert!(!b.look(0, at("B9")).bold && b.sheets[0].cols.is_empty());
}

/// Migliaia di modifiche a caso: i conti rifatti a pezzi valgono quelli rifatti da capo, e ogni passo si disfa.
#[test]
fn a_thousand_random_changes_undo() {
    let mut seed = 12_345u32;
    let mut dice = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    for _ in 0..12 {
        let mut b = Book::new(Tongue::It);
        b.now = 46_372.5;
        b.add_sheet();
        b.undo();
        let mut states = vec![dump(&b)];
        for _ in 0..150 {
            let spot = |dice: &mut dyn FnMut(u32) -> u32| At::new(dice(12), dice(6) as u16);
            let a = spot(&mut dice);
            let z = spot(&mut dice);
            let r = Area::new(a, z);
            let before = b.edits();
            match dice(14) {
                0..=3 => {
                    let (p, q) = (name(spot(&mut dice)), Area::new(spot(&mut dice), spot(&mut dice)).name());
                    let f = ["=P+1", "=SOMMA(Q)", "=SE(P>3;P;CONTA.VALORI(Q))", "=MEDIA(Q)", "=SCARTO(M1;1;0)", "=P&\"x\"", "=SOMMA(A:A)", "=INDIRETTO(\"M3\")"][dice(8) as usize];
                    b.enter(0, a, &f.replace('P', &p).replace('Q', &q)).unwrap();
                }
                4..=6 => b.enter(0, a, ["1", "2,5", "ciao", "12/3/2026", "", "50%", "-7"][dice(7) as usize]).unwrap(),
                7 => drop(b.lines_at(0, dice(2) == 0, dice(6), [1, 2, -1, -2][dice(4) as usize])),
                8 => b.clear(0, r).unwrap(),
                9 => drop(b.copy(0, r, dice(2) == 0).and_then(|c| b.paste(&c, 0, Area::one(z)))),
                10 => drop(b.sort(0, r, r.from.col, dice(2) == 0)),
                11 => drop(b.fill(0, Area::one(r.from), Area::new(r.from, At::new(r.to.row, r.from.col)))),
                12 => b.restyle(0, r, &|l| l.bold = !l.bold).unwrap(),
                _ => {
                    if dice(3) == 0 {
                        b.merge(0, r).unwrap();
                    }
                }
            }
            if b.edits() != before {
                let now = dump(&b);
                b.recalc_all();
                assert_eq!(dump(&b), now, "i conti a pezzi non tornano");
                states.push(now);
            }
        }
        let last = states.len() - 1;
        for s in states[..last].iter().rev() {
            assert!(b.undo().is_some());
            b.recalc_all();
            assert_eq!(dump(&b), *s);
        }
        for s in &states[1..] {
            assert!(b.redo().is_some());
            assert_eq!(dump(&b), *s);
        }
    }
}
