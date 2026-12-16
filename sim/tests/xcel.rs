//! Rusty-Xc3l: si apre una cartella di lavoro, si scrivono numeri e formule, si cambia aspetto, si salva, e il file resta un
//! foglio di calcolo.

mod robot;

use robot::{Robot, put, ready};
use rusty_calc::{Across, Area, At, Book, Look, Side, Tongue, Value};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::Reader,
};
use std::sync::OnceLock;

const HOME: &str = "1/Documenti/Spese di casa.xlsx";

fn area(s: &str) -> Area {
    Area::parse(s).unwrap()
}

fn at(s: &str) -> At {
    area(s).from
}

/// Un anno di spese, con un po' di tutto.
fn house() -> Vec<u8> {
    let mut b = Book::blank(Tongue::It, 46_000.0);
    let put = |b: &mut Book, c: &str, s: &str| b.enter(0, at(c), s).unwrap();
    put(&mut b, "A1", "Spese di casa, un anno intero");
    let heads = ["Mese", "Affitto", "Luce e gas", "Spesa", "Altro", "Totale", "Parte"];
    for (i, h) in heads.iter().enumerate() {
        b.enter(0, At::new(2, i as u16), h).unwrap();
    }
    let months = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
    for (i, m) in months.iter().enumerate() {
        let r = i + 4;
        put(&mut b, &format!("A{r}"), m);
        put(&mut b, &format!("B{r}"), "650");
        put(&mut b, &format!("C{r}"), &format!("{},{:02}", 60 + (i * 37) % 80, (i * 29) % 100));
        put(&mut b, &format!("D{r}"), &format!("{},{:02}", 310 + (i * 53) % 90, (i * 41) % 100));
        if i % 3 != 1 {
            put(&mut b, &format!("E{r}"), &format!("{}", 20 + (i * 71) % 130));
        }
        put(&mut b, &format!("F{r}"), &format!("=SOMMA(B{r}:E{r})"));
        put(&mut b, &format!("G{r}"), &format!("=F{r}/F$16"));
    }
    put(&mut b, "A16", "Totale");
    for c in ["B", "C", "D", "E", "F"] {
        put(&mut b, &format!("{c}16"), &format!("=SOMMA({c}4:{c}15)"));
    }
    put(&mut b, "A18", "Il mese più caro");
    put(&mut b, "C18", "=INDICE(A4:A15;CONFRONTA(MAX(F4:F15);F4:F15;0))");
    put(&mut b, "A19", "Questa nota è lunga e continua sulle celle vuote accanto, come in ogni foglio di calcolo");
    put(&mut b, "A20", "Rifatta il");
    put(&mut b, "C20", "14/08/2026");
    put(&mut b, "A21", "Prova di un numero largo");
    put(&mut b, "C21", "1234567890123");
    put(&mut b, "E21", "=1/0");
    let money = |l: &mut Look| l.code = "#,##0.00\\ \"€\"".into();
    b.restyle(0, area("B4:F16"), &money).unwrap();
    b.restyle(0, area("G4:G15"), &|l| l.code = "0.0%".into()).unwrap();
    b.restyle(0, area("A1"), &|l| (l.size, l.bold) = (180, true)).unwrap();
    b.restyle(0, area("A3:G3"), &|l| (l.bold, l.fill, l.color, l.across) = (true, Some(0x1F4E78), Some(0xFFFFFF), Across::Center)).unwrap();
    b.restyle(0, area("A16:G16"), &|l| (l.bold, l.fill, l.sides[2]) = (true, Some(0xDDEBF7), Side { weight: 2, color: None })).unwrap();
    b.restyle(0, area("E4:E15"), &|l| l.color = Some(0xC00000)).unwrap();
    b.restyle(0, area("A18"), &|l| l.italic = true).unwrap();
    b.restyle(0, area("C18"), &|l| l.fill = Some(0xFFFF00)).unwrap();
    b.resize(0, false, 0, 0, &|l| l.size = 13.0).unwrap();
    b.resize(0, false, 1, 5, &|l| l.size = 12.0).unwrap();
    b.freeze(0, 3, 1);
    b.rename_sheet(0, "Spese").unwrap();
    let n = b.add_sheet();
    b.rename_sheet(n, "Vacanze").unwrap();
    b.enter(n, at("A1"), "Albergo").unwrap();
    b.enter(n, at("B1"), "=Spese!F16*10%").unwrap();
    b.add_sheet();
    b.save()
}

static LEFT: OnceLock<Vec<u8>> = OnceLock::new();

async fn fill() -> Result<(), Error> {
    files::make_folder("1/Documenti").await?;
    put(HOME, &house()).await
}

fn main(app: App) {
    files::wait(fill()).unwrap();
    ready();
    ::xcel::main(app);
    // Com'è rimasto il file, letto dalla scheda.
    let left = files::wait(async {
        let f = files::open(HOME).await?;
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

/// Un tasto del tastierino, per colonna e riga.
fn pad(r: &Robot, keys: &[(i32, i32)]) {
    for (x, y) in keys {
        r.tap(62 + 100 * x, 420 + 72 * y);
    }
}

#[test]
fn a_workbook_is_read_written_and_saved() {
    let (r, app) = Robot::open(Reader::blank(64), main, HOME);
    r.save("xcel");
    r.assert_idle("un foglio fermo");
    r.drag(500, 500, 250);
    r.save("xcel-scrolled");
    r.drag(500, 200, 540);
    // Un pezzo, dalla cella al pomello in fondo.
    r.tap(260, 270);
    r.save("xcel-cell");
    r.finger(Some((330, 284)), 60);
    for n in 0..=20 {
        r.finger(Some((330 + 10 * n, 284 + 9 * n)), 15);
    }
    r.finger(None, 60);
    r.still();
    r.save("xcel-strip");
    r.tap(260, 270);
    // Si scrive qualcosa, si lascia perdere, e si rifà come formula: un uguale e le celle toccate.
    r.tap(672, 48);
    pad(&r, &[(0, 0), (1, 0), (5, 0)]);
    r.save("xcel-typed");
    r.tap(824, 48);
    pad(&r, &[(8, 1)]);
    r.tap(390, 270);
    pad(&r, &[(3, 0)]);
    r.tap(530, 270);
    r.save("xcel-formula");
    pad(&r, &[(9, 2)]);
    r.save("xcel-done");
    // Una funzione, con le lettere.
    r.tap(1000, 150);
    pad(&r, &[(8, 1), (9, 1)]);
    r.write("som");
    r.save("xcel-guess");
    r.tap(400, 208);
    r.tap(260, 150);
    r.write(";a1");
    r.save("xcel-hint");
    r.tap(824, 48);
    r.tap(672, 48);
    pad(&r, &[(6, 2)]);
    r.save("xcel-functions");
    r.tap(672, 48);
    r.tap(672, 48);
    // I fogli.
    r.tap(40, 576);
    r.save("xcel-tab");
    r.tap(150, 576);
    r.save("xcel-second");
    r.tap(120, 102);
    r.save("xcel-column");
    r.tap(40, 576);
    // Il pannello.
    r.tap(748, 48);
    r.save("xcel-panel");
    r.tap(48, 12 + 36);
    r.save("xcel-ask");
    r.tap(387, 358);
    assert_eq!(app.join().unwrap(), 0);
    let b = Book::open(LEFT.get().unwrap().clone(), Tongue::It, 46_000.0).unwrap();
    let sheet = &b.sheets[0];
    assert_eq!(&*sheet.name, "Spese");
    let written: Vec<_> = sheet.each(area("B4:B8")).map(|(a, _)| b.text(0, a)).filter(|t| t.starts_with('=')).collect();
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(matches!(sheet.value(at("F16")), Value::Number(v) if *v > 5000.0));
}
