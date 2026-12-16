//! I file: ciò che si legge, ciò che si riscrive, e un libro ricco modificato da noi e da Excel allo stesso modo.

use rusty_calc::{Area, Book, Tongue, Value};
use rusty_zip::Archive;

const NOW: f64 = 46_372.5;

fn open(data: &[u8]) -> Book {
    Book::open(data.to_vec(), Tongue::It, NOW).unwrap()
}

/// Tutto ciò che c'è nelle celle, foglio per foglio.
fn tell(b: &Book) -> Vec<String> {
    let mut out = Vec::new();
    for &t in &b.tabs {
        let s = &b.sheets[t as usize];
        out.push(format!("# {} {:?} {:?}", s.name, s.frozen, s.merged));
        for r in &s.rows {
            for c in r.cells.iter().filter(|c| c.value != Value::Empty || c.formula.is_some()) {
                let at = rusty_calc::At::new(r.at, c.col);
                let look = b.styles.get(c.style);
                out.push(format!("{} {} = {:?} {} {} {:?}", rusty_calc::place::name(at), b.text(t, at), c.value, look.code, look.bold, look.fill));
            }
        }
    }
    out.extend(b.names.iter().filter(|n| &*n.name != "perso").map(|n| format!("{}: {:?}", n.name, n.nodes)));
    out.extend(b.tables.iter().map(|t| format!("{} {:?} {:?}", t.name, t.area, t.cols)));
    out
}

fn edited() -> Book {
    let mut b = open(include_bytes!("rich.xlsx"));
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
    b
}

#[test]
fn we_edit_like_excel() {
    // I fogli tolti lasciano buchi nei numeri: si confronta dopo averlo riletto.
    let ours = open(&edited().save());
    let theirs = open(include_bytes!("rich-by-excel.xlsx"));
    for (a, b) in tell(&ours).iter().zip(&tell(&theirs)) {
        assert_eq!(a, b);
    }
    assert_eq!(tell(&ours).len(), tell(&theirs).len());
}

#[test]
fn what_is_around_the_cells_follows_them() {
    let a = Archive::open(edited().save()).unwrap();
    let text = |n: &str| a.text(n, 1 << 20).unwrap().unwrap();
    let chart = text("xl/charts/chart1.xml");
    assert!(chart.contains("<c:f>Dati!$C$2:$C$14</c:f>") && !chart.contains("$B$"), "{chart}");
    let sheet = text("xl/worksheets/sheet1.xml");
    for piece in ["<conditionalFormatting sqref=\"E2:E14\">", "$E2&lt;0", "sqref=\"D2:D14\"", "<formula2>$C$15</formula2>", "<hyperlink ref=\"A19\"", "<f t=\"array\" ref=\"H15:H18\">C8:C11*2</f>", "<mergeCell ref=\"G10:H11\"/>"] {
        assert!(sheet.contains(piece), "manca {piece}");
    }
    assert!(text("xl/comments1.xml").contains("ref=\"A8\""));
    assert!(!a.has("xl/calcChain.xml") && !a.has("xl/worksheets/sheet3.xml"));
}

#[test]
fn an_untouched_book_changes_nothing() {
    let data = include_bytes!("rich.xlsx");
    let mut b = open(data);
    assert!(!b.changed());
    let (old, new) = (Archive::open(data.to_vec()).unwrap(), Archive::open(b.save()).unwrap());
    for n in old.names().filter(|n| !["[Content_Types].xml", "xl/workbook.xml", "xl/_rels/workbook.xml.rels", "xl/calcChain.xml"].contains(n)) {
        assert!(old.read(n, 1 << 20) == new.read(n, 1 << 20), "{n}");
    }
    // Annullata, una modifica non lascia traccia.
    b.lines_at(0, true, 2, 3).unwrap();
    b.undo();
    assert_eq!(tell(&b), tell(&open(data)));
    assert_eq!(tell(&open(&b.save())), tell(&open(data)));
}

#[test]
fn arrays_are_touched_whole() {
    let mut b = open(include_bytes!("rich.xlsx"));
    let area = |t: &str| Area::parse(t).unwrap();
    assert!(b.enter(0, area("G15").from, "1").is_err());
    assert!(b.lines_at(0, true, 14, 1).is_err());
    assert!(b.clear(0, area("G1:G15")).is_err());
    assert!(b.sort(0, area("A14:G20"), 0, false).is_err());
    b.lines_at(0, true, 13, 1).unwrap();
    b.clear(0, area("G10:G30")).unwrap();
    b.enter(0, area("G16").from, "1").unwrap();
}

#[test]
fn a_new_book_is_a_file() {
    let mut b = Book::blank(Tongue::It, NOW);
    let at = |t: &str| Area::parse(t).unwrap().from;
    for (a, t) in [("A1", "Pane & <latte>"), ("A2", " spazi "), ("B1", "12,5%"), ("B2", "=B1*2"), ("C1", "16/12/2026"), ("C2", "=SE(B1>0;\"sì\";\"no\")"), ("D1", "VERO"), ("D2", "=1/0")] {
        b.enter(0, at(a), t).unwrap();
    }
    b.restyle(0, Area::parse("A1:B2").unwrap(), &|l| (l.bold, l.fill, l.size) = (true, Some(0x123456), 140)).unwrap();
    b.resize(0, false, 0, 0, &|w| w.size = 30.0).unwrap();
    b.resize(0, true, 4, 4, &|h| h.size = 40.0).unwrap();
    b.freeze(0, 1, 2);
    b.merge(0, Area::parse("F1:G3").unwrap()).unwrap();
    let again = open(&b.save());
    assert_eq!(tell(&b), tell(&again));
    assert_eq!((again.sheets[0].col(0).size, again.sheets[0].row(4).unwrap().look.size), (30.0, 40.0));
    assert_eq!(b.value(0, at("D2")), &Value::Error(rusty_calc::Fault::Div));
}

#[test]
fn broken_files_do_not_break_us() {
    let data = include_bytes!("rich.xlsx");
    let mut seed = 7u32;
    for _ in 0..400 {
        let mut d = data.to_vec();
        for _ in 0..6 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let i = (seed >> 8) as usize % d.len();
            d[i] ^= 1 << (seed & 7);
        }
        _ = Book::open(d, Tongue::It, NOW);
    }
    assert!(Book::open(b"PK".to_vec(), Tongue::It, NOW).is_err());
}

/// Anche quando l'XML dentro è storpiato, e non solo il guscio.
#[test]
fn crooked_sheets_do_not_break_us() {
    let a = Archive::open(include_bytes!("rich.xlsx").to_vec()).unwrap();
    let mut seed = 99u32;
    let mut dice = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    for _ in 0..300 {
        let mut p = rusty_zip::Packer::new();
        for n in a.names() {
            let mut d = a.read(n, 1 << 20).unwrap().unwrap();
            if n.ends_with(".xml") && dice(3) == 0 {
                for _ in 0..4 {
                    let (i, j) = (dice(d.len()), dice(40));
                    match dice(3) {
                        0 => d[i] = b"<>\"0A/&9"[dice(8)],
                        1 => _ = d.drain(i..(i + j).min(d.len())),
                        _ => {
                            let piece = d[i..(i + j).min(d.len())].to_vec();
                            d.splice(i..i, piece);
                        }
                    }
                }
            }
            p.add(n, &d);
        }
        if let Ok(mut b) = Book::open(p.finish(), Tongue::It, NOW) {
            _ = b.lines_at(0, true, 1, 2);
            _ = b.save();
        }
    }
}

#[test]
fn csv_comes_and_goes() {
    let tell = |s: &str| {
        let b = Book::from_csv(s.as_bytes(), Tongue::It, NOW).unwrap();
        b.sheets[0].rows.iter().flat_map(|r| r.cells.iter().map(|c| format!("{},{}={:?}", r.at, c.col, c.value)).collect::<Vec<_>>()).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(tell("a;1,5;\"x;\"\"y\"\"\"\r\n\r\n;00123;=1+1"), "0,0=Text(\"a\") 0,1=Number(1.5) 0,2=Text(\"x;\\\"y\\\"\") 2,1=Text(\"00123\") 2,2=Text(\"=1+1\")");
    assert_eq!(tell("a,1.5,16/12/2026\nb,2e3,-4\n"), "0,0=Text(\"a\") 0,1=Number(1.5) 0,2=Number(46372.0) 1,0=Text(\"b\") 1,1=Number(2000.0) 1,2=Number(-4.0)");
    assert_eq!(tell("solo\ntre\nrighe"), "0,0=Text(\"solo\") 1,0=Text(\"tre\") 2,0=Text(\"righe\")");
    let latin = Book::from_csv(b"citt\xE0;\x80 5", Tongue::It, NOW).unwrap();
    assert_eq!(latin.value(0, rusty_calc::At::new(0, 0)), &Value::from("città"));
    let mut b = Book::from_csv("uno;16/12/2026;\"due\nrighe\"\n;3,25".as_bytes(), Tongue::It, NOW).unwrap();
    assert_eq!(String::from_utf8(b.to_csv(0)).unwrap(), "\u{FEFF}uno;16/12/2026;\"due\nrighe\"\r\n;3,25\r\n");
    open(&b.save());
}
