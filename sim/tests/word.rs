//! Rusty-W0rd: si apre un documento, si scrive, si cambia aspetto, si torna indietro, si salva, e il file resta un documento.

mod robot;

use robot::{Robot, put, ready};
use rusty_sdk::{
    App,
    files::{self, Error},
    pc::Reader,
};
use rusty_word::{Doc, Kind, Sign, docx};
use rusty_zip::{Archive, Packer};
use std::sync::OnceLock;

const TRIP: &str = "1/Documenti/La gita al mare.docx";

fn photo() -> Vec<u8> {
    let (w, h) = (640u16, 360u16);
    let dot = |x: u16, y: u16| if y < 200 { [40 + (y / 4) as u8, 120 + (y / 3) as u8, 210] } else { [200 - (y / 8) as u8, 170, 90 + (x / 16) as u8] };
    let rgb: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| dot(x, y))).collect();
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

/// Un documento come lo fa Word, con un po' di tutto: il nostro vuoto, con dentro altro.
fn trip() -> Vec<u8> {
    let blank = Archive::open(docx::blank()).unwrap();
    let p = |style: &str, text: &str| format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>");
    let r = |look: &str, text: &str| format!("<w:r><w:rPr>{look}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>");
    let cell = |w: u32, text: &str| format!("<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr>{text}</w:tc>");
    let row = |a: &str, b: &str, c: &str| format!("<w:tr>{}{}{}</w:tr>", cell(3000, a), cell(4000, b), cell(2000, c));
    let plain = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
    let bold = |t: &str| format!("<w:p>{}</w:p>", r("<w:b/>", t));
    let image = "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:drawing><wp:inline xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"><wp:extent cx=\"3600000\" cy=\"2025000\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:blipFill><a:blip r:embed=\"rId77\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>";
    let long = "Si parte presto, quando il sole è ancora dietro alle colline e la strada è tutta per noi. Il mare si vede dopo l’ultima curva, e chi lo vede per primo sceglie il posto in spiaggia.";
    let mut body = p("Title", "La gita al mare") + &p("Heading1", "Che cosa portare");
    body += &format!("<w:p>{}{}{}{}{}{}</w:p>", r("", "Le cose "), r("<w:b/>", "importanti"), r("", " vanno nello zaino piccolo; "), r("<w:i/>", "le altre"), r("", " dove c’è posto. Da non dimenticare: "), r("<w:highlight w:val=\"yellow\"/>", "la crema, i cappelli e l’acqua."));
    body += &format!("<w:p><w:pPr><w:jc w:val=\"both\"/></w:pPr>{}</w:p>", r("", &format!("{long} {long}")));
    body += "<w:tbl><w:tblPr><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\"/><w:insideH w:val=\"single\" w:sz=\"4\"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"4000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>";
    body += &row(&bold("Chi"), &bold("Che cosa"), &bold("Quanto"));
    body += &row(&plain("Nina"), &plain("Panini con il formaggio, e qualcuno senza per chi non lo mangia"), &plain("12"));
    body += &row(&plain("Gatto"), &plain("Niente, come sempre"), &plain("0"));
    body += "</w:tbl>";
    body += &p("Heading1", "La strada");
    body += image;
    body += &format!("<w:p>{}{}{}</w:p>", r("<w:color w:val=\"000080\"/>", "Blu scuro, che sulla carta si legge. "), r("<w:strike/>", "Partenza alle sei."), r("<w:u w:val=\"single\"/>", " Partenza alle sette."));
    for n in 1..=40 {
        body += &plain(&format!("{n}. {long}"));
    }
    let xml = blank.text("word/document.xml", 1 << 20).unwrap().unwrap();
    let start = xml.find("<w:body>").unwrap() + 8;
    let end = xml.find("<w:sectPr").unwrap_or_else(|| xml.find("</w:body>").unwrap());
    let xml = format!("{}{body}{}", &xml[..start], &xml[end..]);
    let mut out = Packer::new();
    for n in blank.names() {
        match n {
            "word/document.xml" => out.add(n, xml.as_bytes()),
            "word/_rels/document.xml.rels" => {
                let rels = blank.text(n, 1 << 20).unwrap().unwrap();
                out.add(n, rels.replace("</Relationships>", "<Relationship Id=\"rId77\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/mare.jpg\"/></Relationships>").as_bytes());
            }
            _ => out.copy(&blank, n),
        }
    }
    out.add("word/media/mare.jpg", &photo());
    out.finish()
}

static LEFT: OnceLock<Vec<u8>> = OnceLock::new();

async fn fill() -> Result<(), Error> {
    files::make_folder("1/Documenti").await?;
    put(TRIP, &trip()).await
}

fn main(app: App) {
    files::wait(fill()).unwrap();
    ready();
    ::word::main(app);
    // Com'è rimasto il file, letto dalla scheda.
    let left = files::wait(async {
        let f = files::open(TRIP).await?;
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
fn a_document_is_read_written_and_saved() {
    let (r, app) = Robot::open(Reader::blank(64), main, TRIP);
    r.save("word");
    r.assert_idle("un documento fermo");
    r.drag(500, 560, 100);
    r.save("word-scrolled");
    r.drag(500, 100, 590);
    r.drag(500, 100, 590);
    // Si tocca in fondo al titolo e si scrive.
    r.tap(700, 60);
    r.save("word-caret");
    r.write(" con nina");
    r.save("word-typed");
    r.assert_idle("il cursore fermo");
    // Una parola scelta, e il pannello.
    r.hold(250, 60);
    r.save("word-chosen");
    r.tap(48, 124);
    r.save("word-panel");
    r.tap(48, 12 + 36);
    // Esce: chiede se salvare.
    r.save("word-ask");
    r.tap(387, 358);
    let code = app.join().unwrap();
    assert_eq!(code, 0);
    let doc = Doc::open(LEFT.get().unwrap().clone()).unwrap();
    assert_eq!(doc.paras[0].text, "La gita al mare con nina");
    assert_eq!(doc.kind(&doc.paras[0]), Some(Kind::Title));
    assert!(doc.paras.iter().any(|p| p.pins.iter().any(|x| matches!(x.sign, Sign::Picture(_)))));
}
