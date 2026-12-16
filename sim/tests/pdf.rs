//! Rusty-PDF aperto per un documento: si scorre, si ingrandisce, si va a una pagina, e da fermo non consuma niente.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::{KEPT, Reader},
};
use std::time::Duration;

/// Un documento di testo, senza comprimere niente: venti pagine, ognuna col suo numero in grande.
fn book() -> Vec<u8> {
    let pages = 20;
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        format!("<</Type/Pages/Count {pages}/Kids[{}]>>", (0..pages).map(|n| format!("{} 0 R ", 4 + 2 * n)).collect::<String>()),
        "<</Type/Font/Subtype/Type1/BaseFont/Times-Roman/Encoding/WinAnsiEncoding>>".into(),
    ];
    for n in 0..pages {
        objects.push(format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents {} 0 R/Resources<</Font<</F 3 0 R>>>>>>", 5 + 2 * n));
        let mut text = format!("BT /F 64 Tf 72 740 Td (Pagina {}) Tj ET BT /F 12 Tf 14 TL 72 700 Td ", n + 1);
        for l in 0..44 {
            text += &format!("(Riga {l}: il gatto salta sul muro, guarda la luna e torna a dormire accanto al fuoco spento.) Tj T* ");
        }
        text += "ET 0.8 0.3 0.1 RG 4 w 72 60 m 523 60 l S";
        objects.push(format!("<</Length {}>>stream\n{text}\nendstream", text.len()));
    }
    let (mut out, mut at) = ("%PDF-1.4\n".to_string(), vec![]);
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
    }
    let start = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1);
    at.iter().for_each(|a| out += &format!("{a:010} 00000 n \n"));
    (out + &format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n", at.len() + 1)).into_bytes()
}

const BOOK: &str = "1/Libri/Il gatto e la luna.pdf";

async fn fill() -> Result<(), Error> {
    files::make_folder("1/Libri").await?;
    put(BOOK, &book()).await?;
    put("1/Libri/rotto.pdf", b"%PDF-1.7 e poi niente").await
}

fn main(app: App) {
    files::wait(fill()).unwrap();
    ready();
    ::pdf::main(app);
}

#[test]
fn a_document_is_read_from_start_to_end() {
    let (r, app) = Robot::open(Reader::blank(64), main, BOOK);
    r.save("pdf");
    let white = |r: &Robot| r.0.lock().unwrap().frame.iter().filter(|p| **p == 0xFFFF).count();
    assert!(white(&r) > 300_000, "la pagina è bianca");
    // Scorre.
    r.drag(500, 560, 60);
    r.save("pdf-scrolled");
    r.assert_idle("una pagina ferma");
    // Più grande, e poi tutta intera.
    r.tap(48, 164);
    r.tap(48, 164);
    r.save("pdf-bigger");
    r.tap(48, 332);
    r.tap(48, 332);
    r.save("pdf-whole");
    r.tap(48, 332);
    // Alla fine del documento, dalla striscia.
    r.tap(48, 540);
    r.save("pdf-strip");
    for x in [300, 600, 900, 985] {
        r.finger(Some((x, 560)), 40);
    }
    r.finger(None, 60);
    r.still();
    r.save("pdf-last");
    // Chiusa la striscia, il tocco non fa altro.
    r.tap(500, 200);
    std::thread::sleep(Duration::from_millis(4500));
    let kept = String::from_utf8(KEPT.lock().unwrap().clone()).unwrap();
    assert!(kept.starts_with("19 ") && kept.ends_with(&format!(" 20 {BOOK}\n")), "{kept}");
    r.finger(Some((48, 48)), 60);
    r.finger(None, 60);
    assert_eq!(app.join().unwrap(), 0, "aperta per un documento, indietro la chiude");
}
