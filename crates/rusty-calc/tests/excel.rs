//! Le stesse formule che ha calcolato Excel 2010 (in italiano), una per una.

use rusty_calc::{
    Area, At, Book, Cell, Fault, Tongue, Value,
    book::Name,
    eval::Eval,
    formula::{parse, write},
};

/// Il foglio `Dati` su cui lavorano le prove, uguale a quello che ha avuto Excel.
fn data() -> Book {
    let mut b = Book::new(Tongue::It);
    b.sheets[0].name = "Dati".into();
    b.add_sheet();
    let mut put = |a: &str, v: Value| {
        let at = Area::parse(a).unwrap().from;
        b.place(0, at, Cell { value: v, ..Cell::default() });
    };
    for i in 0..10 {
        put(&format!("A{}", i + 1), [3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0, 5.0, 3.0][i].into());
        if i != 7 {
            put(&format!("B{}", i + 1), ["mele", "pere", "mele", "uva", "Pere", "kiwi", "", "", "12", "mele rosse"][i].into());
        }
        put(&format!("C{}", i + 1), (45_322.0 + i as f64 * 30.0).into());
        put(&format!("E{}", i + 1), ((i + 1) as f64 * 10.0).into());
        put(&format!("F{}", i + 1), String::from((b'a' + i as u8) as char).into());
    }
    for (a, v) in [("D1", 1.0.into()), ("D2", true.into()), ("D3", "x".into()), ("D5", Fault::Missing.into()), ("D6", 2.5.into()), ("D7", "3".into()), ("D8", false.into()), ("D9", 0.0.into()), ("D10", Value::from(-2.0))] {
        put(a, v);
    }
    for (i, n) in [-1000.0, 300.0, 400.0, 500.0, 200.0].into_iter().enumerate() {
        put(&format!("G{}", i + 1), n.into());
    }
    let name = |n: &str, f: &str| Name { name: n.into(), sheet: None, nodes: Some(parse(f, Tongue::File, &b).unwrap().into()) };
    b.names = vec![name("tasso", "22/100"), name("tutti", "Dati!$A$1:$A$10")];
    b.recalc_all();
    b
}

#[test]
fn we_agree_with_excel() {
    let b = data();
    let (mut bad, mut names) = (Vec::new(), Vec::new());
    let mut all = 0;
    for (i, line) in include_str!("excel.tsv").lines().enumerate() {
        let f: Vec<&str> = line.split('\t').collect();
        let (file, local) = (f[0], &f[3][1..]);
        // Dove si è scelto di non fare come lui: i suoi errori dell'ultima cifra, e il 1900 che crede bisestile.
        let his = file.starts_with("MOD(") && (file.ends_with(",0.05)") || file.ends_with(",0.1)")) || file.contains("1900") || ["YEARFRAC(0,", "YEARFRAC(59,", "YEARFRAC(60,", "YEARFRAC(61,", "DAYS360(59,", "DAYS360(60,", "WEEKNUM(0,", "123456789012345678"].iter().any(|s| file.starts_with(s)) || ["MROUND(2.675,0.05)", "TEXT(0,\"##0,0E+0\")"].contains(&file) || file.starts_with("MODE(1,\"2\"") || file.starts_with("_xlfn.MODE.SNGL(1,\"2\"");
        if his {
            continue;
        }
        all += 1;
        let nodes = match parse(file, Tongue::File, &b) {
            Ok(n) => n,
            Err(e) => {
                bad.push(format!("{file}: non si legge {e:?}"));
                continue;
            }
        };
        let got = Eval::new(&b, 1, At::new(i as u32 + 1, 1), false).result(&nodes);
        let same = match (&got, f[1]) {
            (Value::Number(n), "N") => {
                let want: f64 = f[2].parse().unwrap();
                (n - want).abs() <= want.abs() * 1e-9 + 1e-12
            }
            (Value::Text(s), "S") => **s == *f[2],
            (Value::Bool(x), "B") => x.to_string().eq_ignore_ascii_case(f[2]),
            (Value::Error(e), "X") => e.name(Tongue::File) == f[2],
            _ => false,
        };
        if !same {
            bad.push(format!("{file}: {got:?}, per Excel {} {:?}", f[1], f[2]));
        }
        // E in italiano la si scrive come lui.
        let ours = write(&nodes, Tongue::It, &b);
        if ours != local && parse(local, Tongue::It, &b).as_ref() != Ok(&nodes) {
            names.push(format!("{ours} — {local}"));
        }
    }
    std::fs::write(std::env::temp_dir().join("rusty-calc.txt"), bad.join("\n") + "\n\n" + &names.join("\n")).ok();
    let few = |v: &[String]| v.iter().take(60).cloned().collect::<Vec<_>>().join("\n");
    assert!(bad.is_empty() && names.is_empty(), "{} su {all} diversi, {} nomi\n{}\n\n{}", bad.len(), names.len(), few(&bad), few(&names));
}
