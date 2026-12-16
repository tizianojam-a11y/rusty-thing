//! Apre dei libri veri, li tocca dappertutto e li riscrive: `rewrite <da> <a> [riga]`. Con `riga` ne mette anche due nuove in ogni foglio; con `D5=1000 D6=5%` scrive nel primo. Accanto lascia un elenco di ciò che c'è nelle celle.

use rusty_calc::{Area, At, Book, Tongue, Value};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (from, to) = (&args[1], &args[2]);
    std::fs::create_dir_all(to).unwrap();
    let mut dump = String::new();
    for f in std::fs::read_dir(from).unwrap().flatten() {
        let name = f.file_name().into_string().unwrap().replace(".xltx", ".xlsx");
        let bytes = std::fs::read(f.path()).unwrap();
        let start = std::time::Instant::now();
        let mut b = match Book::open(bytes, Tongue::It, 46_372.5) {
            Ok(b) => b,
            Err(e) => {
                println!("{name}: {e:?}");
                continue;
            }
        };
        let open = start.elapsed();
        let cells: usize = b.sheets.iter().map(|s| s.rows.iter().map(|r| r.cells.len()).sum::<usize>()).sum();
        let formulas: Vec<_> = b.sheets.iter().flat_map(|s| s.rows.iter().flat_map(move |r| r.cells.iter().filter_map(move |c| c.formula.as_ref().map(|f| (s.name.clone(), At::new(r.at, c.col), f.clone(), c.value.clone()))))).collect();
        let frozen = formulas.iter().filter(|f| f.2.frozen).count();
        // Rifatti tutti i conti, devono tornare quelli che aveva fatto Excel.
        b.recalc_all();
        let mut off = 0;
        for (s, at, f, was) in &formulas {
            let now = b.value(b.sheets.iter().position(|x| x.name == *s).unwrap() as u16, *at);
            let same = match (now, was) {
                (Value::Number(a), Value::Number(b)) => (a - b).abs() <= b.abs() * 1e-9 + 1e-9,
                (a, b) => a == b,
            };
            if !same && !f.restless {
                off += 1;
                if off < 6 {
                    println!("   {s}!{}: {was:?} -> {now:?}", rusty_calc::place::name(*at));
                }
            }
        }
        for s in b.tabs.clone() {
            if b.sheets[s as usize].part.is_none() {
                continue;
            }
            b.restyle(s, Area::parse("A1").unwrap(), &|l| l.strike = !l.strike).unwrap();
            if args.iter().any(|a| a == "riga") {
                println!("   righe: {:?}", b.lines_at(s, true, 2, 2));
            }
        }
        for a in args.iter().skip(3) {
            if let Some((at, text)) = a.split_once('=') {
                let start = std::time::Instant::now();
                let r = b.enter(b.tabs[0], Area::parse(at).unwrap().from, text);
                println!("   {a}: {r:?} in {:?}", start.elapsed());
            }
        }
        for t in &b.tabs {
            let s = &b.sheets[*t as usize];
            for r in &s.rows {
                for c in r.cells.iter().filter(|c| c.formula.is_some() || c.value != Value::Empty) {
                    let v = match &c.value {
                        Value::Number(n) => format!("{n}"),
                        Value::Text(t) => t.to_string(),
                        Value::Bool(b) => format!("{b}"),
                        Value::Error(e) => format!("!{}", e.name(Tongue::File)),
                        Value::Empty => String::new(),
                    };
                    dump += &format!("{name}|{}|{},{}|{v}\n", s.name, r.at + 1, c.col + 1);
                }
            }
        }
        let start = std::time::Instant::now();
        let out = b.save();
        println!("{name}: {} fogli, {cells} celle, {} formule, {frozen} ferme, {off} diverse; {open:?}, salva {:?}", b.tabs.len(), formulas.len(), start.elapsed());
        std::fs::write(format!("{to}/{name}"), out).unwrap();
    }
    std::fs::write(format!("{to}.noi"), dump).unwrap();
}
