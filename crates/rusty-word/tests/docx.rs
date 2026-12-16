//! I `.docx`: si leggono, si cambiano, e ciò che non si tocca torna identico.

use rusty_word::{Change, Doc, Kind, Sign, Spot, Trouble, look::Align};
use rusty_zip::{Archive, Packer};

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";

const STYLES: &str = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="24"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="character" w:styleId="Forte"><w:name w:val="Strong"/><w:rPr><w:b/></w:rPr></w:style>
<w:style w:type="paragraph" w:default="1" w:styleId="Normale"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="Titolo1"><w:name w:val="heading 1"/><w:basedOn w:val="Normale"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="40"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Elenco"><w:name w:val="List Number"/><w:basedOn w:val="Normale"/><w:pPr><w:numPr><w:numId w:val="3"/></w:numPr></w:pPr></w:style>"#;

const NUMBERS: &str = r#"<w:abstractNum w:abstractNumId="5"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1)"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
<w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1.%2"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="3"><w:abstractNumId w:val="5"/></w:num>"#;

const BODY: &str = r#"<w:p w:rsidR="00A1"><w:pPr><w:pStyle w:val="Titolo1"/></w:pPr><w:r><w:t>Il  molo</w:t></w:r></w:p>
<w:bookmarkStart w:id="0" w:name="qui"/><w:p><w:bookmarkEnd w:id="0"/><w:r w:rsidRPr="77"><w:t xml:space="preserve">Prima </w:t></w:r><w:r><w:rPr><w:rFonts w:ascii="Strano"/><w:b/></w:rPr><w:t>grasso</w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:t xml:space="preserve"> e &lt;poi&gt;</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Forte"/></w:rPr><w:tab/><w:t>forte</w:t></w:r><w:hyperlink r:id="rId9" w:history="1"><w:r><w:t>sito</w:t></w:r></w:hyperlink><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:t>7</w:t></w:r></w:p>
<w:tbl><w:tblPr><w:tblStyle w:val="Griglia"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="2000"/></w:tcPr><w:p><w:r><w:t>a1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>b1</w:t></w:r></w:p><w:p/></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>largo</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:pPr><w:pStyle w:val="Elenco"/></w:pPr><w:r><w:t>uno</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Elenco"/><w:numPr><w:ilvl w:val="1"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>dentro</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Elenco"/></w:pPr><w:r><w:t>due</w:t></w:r></w:p>
<w:p><w:r><w:drawing><wp:inline xmlns:wp="wp"><wp:extent cx="6350000" cy="3175000"/><a:blip xmlns:a="a" r:embed="rId5"/></wp:inline></w:drawing></w:r></w:p><w:sectPr><w:pgSz w:w="11906"/></w:sectPr>"#;

fn build(body: &str, parts: &[(&str, String)]) -> Vec<u8> {
    let mut p = Packer::new();
    let rel = |id: &str, kind: &str, to: &str, more: &str| format!("<Relationship Id=\"{id}\" Type=\"http://x/{kind}\" Target=\"{to}\"{more}/>");
    p.add("[Content_Types].xml", b"<Types></Types>");
    p.add("_rels/.rels", format!("<Relationships>{}</Relationships>", rel("a", "officeDocument", "/word/documento.xml", "")).as_bytes());
    p.add("word/documento.xml", format!("<?xml version=\"1.0\"?>\n<w:document {W}><w:body>{body}</w:body></w:document>").as_bytes());
    let mut rels = rel("rId5", "image", "media/mare.jpg", "") + &rel("rId9", "hyperlink", "https://esempio.it/?a=1&amp;b=2", " TargetMode=\"External\"");
    for (kind, _) in parts {
        rels += &rel(kind, kind, &format!("{kind}.xml"), "");
    }
    p.add("word/_rels/documento.xml.rels", format!("<Relationships>{rels}</Relationships>").as_bytes());
    for (kind, inner) in parts {
        p.add(&format!("word/{kind}.xml"), format!("<w:{kind} {W}>{inner}</w:{kind}>").as_bytes());
    }
    p.add("word/media/mare.jpg", b"finta");
    p.finish()
}

fn sample() -> Vec<u8> {
    build(BODY, &[("styles", STYLES.into()), ("numbering", NUMBERS.into())])
}

fn part(file: &[u8], name: &str) -> String {
    Archive::open(file.to_vec()).unwrap().text(name, 1 << 20).unwrap().unwrap()
}

fn texts(d: &Doc) -> Vec<&str> {
    d.paras.iter().map(|p| p.text.as_str()).collect()
}

/// Ciò che si vede di un documento: serve a confrontarne due.
fn seen(d: &Doc) -> Vec<String> {
    let one = |p: &rusty_word::Para| {
        let runs: Vec<_> = p.stretches().map(|(r, x)| (p.text[r].to_string(), d.face(d.base(p), x.kind), d.link(x.link))).collect();
        format!("{:?} {:?} {runs:?} {:?} {:?}", p.label, d.form(p), p.cell, p.pins.iter().filter(|x| x.sign != Sign::Quiet).count())
    };
    d.paras.iter().map(one).collect()
}

#[test]
fn a_document_is_read() {
    let d = Doc::open(sample()).unwrap();
    assert_eq!(texts(&d), ["Il  molo", "Prima grasso e <poi>\tfortesito7", "a1", "b1", "", "largo", "uno", "dentro", "due", ""]);
    let p = &d.paras[1];
    let faces: Vec<_> = p.stretches().map(|(r, x)| (&p.text[r], d.face(d.base(p), x.kind).bold)).collect();
    assert_eq!(faces, [("Prima ", false), ("grasso", true), (" e <poi>", false), ("\tforte", true), ("sito", false), ("7", false)]);
    assert_eq!((d.base(p).half, d.base(&d.paras[0]).half, d.base(&d.paras[0]).bold), (24, 40, true));
    assert_eq!((d.kind(&d.paras[0]), d.form(&d.paras[0]).level, d.form(p).after), (Some(Kind::Head1), 1, 160));
    assert_eq!(d.link(p.runs[4].link).unwrap(), "https://esempio.it/?a=1&b=2");
    let cells: Vec<_> = d.paras.iter().filter_map(|p| p.cell).map(|c| (c.row, c.column, c.span)).collect();
    assert_eq!((cells, &d.tables[0].columns[..], d.tables[0].lines), (vec![(0, 0, 1), (0, 1, 1), (0, 1, 1), (1, 0, 2)], &[2000, 3000][..], true));
    let labels: Vec<_> = d.paras[6..9].iter().map(|p| p.label.as_str()).collect();
    assert_eq!((labels, d.form(&d.paras[7]).left, d.form(&d.paras[6]).left), (vec!["1)", "1.a", "2)"], 1440, 720));
    assert_eq!((d.pictures[0].width, d.pictures[0].height, d.picture(0, 99).unwrap()), (10000, 5000, b"finta".to_vec()));
}

#[test]
fn saving_without_changes_gives_the_same_bytes() {
    let file = sample();
    let saved = Doc::open(file.clone()).unwrap().save();
    for n in Archive::open(file.clone()).unwrap().names() {
        assert_eq!(part(&file, n), part(&saved, n), "{n}");
    }
}

#[test]
fn only_the_changed_paragraph_is_rewritten() {
    let file = sample();
    let mut d = Doc::open(file.clone()).unwrap();
    d.write(Spot::new(1, 8), "&", None);
    let (old, new) = (part(&file, "word/documento.xml"), part(&d.save(), "word/documento.xml"));
    let (a, b) = (old.find("<w:bookmarkStart").unwrap(), old.find("<w:tbl>").unwrap());
    assert!(new.starts_with(&old[..a - 1]) && new.ends_with(&old[b..]), "il resto è identico");
    // I pezzi che non conosciamo ci sono ancora, e al loro posto.
    let mine = &new[a..];
    let order = ["bookmarkStart", "bookmarkEnd", "Prima ", "Strano", "gr&amp;asso", "&lt;poi&gt;", "Forte", "w:tab/", "<w:hyperlink r:id=\"rId9\" w:history=\"1\">", "sito", "</w:hyperlink>", "fldChar", "PAGE", ">7<"];
    order.iter().fold(0, |at, what| at + mine[at..].find(what).unwrap_or_else(|| panic!("{what} non c'è, o non è al suo posto: {mine}")));
    let again = Doc::open(d.save()).unwrap();
    assert_eq!(seen(&again), seen(&d));
}

#[test]
fn undo_goes_back_to_the_first_byte() {
    let file = sample();
    let mut d = Doc::open(file.clone()).unwrap();
    let mut s = Spot::new(0, 2);
    for c in "va bene".chars() {
        s = d.write(s, c.encode_utf8(&mut [0; 4]), None);
    }
    s = d.enter(s);
    s = d.backspace(s);
    d.change((Spot::new(0, 0), Spot::new(3, 1)), Change::Bold(false));
    d.change((Spot::new(6, 0), Spot::new(8, 1)), Change::List(Some(false)));
    d.change((Spot::new(1, 0), Spot::new(1, 0)), Change::Kind(Kind::Quote));
    let last = seen(&d);
    let mut steps = 0;
    while d.undo().is_some() {
        steps += 1;
    }
    // Due parole, a capo, cancella, e tre cambiamenti.
    assert_eq!((steps, s.para), (7, 0));
    let saved = d.save();
    assert_eq!(part(&file, "word/documento.xml"), part(&saved, "word/documento.xml"));
    while d.redo().is_some() {}
    assert_eq!(seen(&d), last);
    assert_eq!(seen(&Doc::open(d.save()).unwrap()), last);
}

#[test]
fn lists_and_styles_are_added_when_missing() {
    // Un documento che non ha né stili né elenchi.
    let file = build("<w:p><w:r><w:t>uno</w:t></w:r></w:p><w:p><w:r><w:t>due</w:t></w:r></w:p><w:p/>", &[]);
    for file in [file, sample()] {
        let mut d = Doc::open(file).unwrap();
        d.change((Spot::new(0, 0), Spot::new(1, 3)), Change::List(Some(true)));
        d.change((Spot::new(1, 0), Spot::new(1, 0)), Change::Indent(true));
        d.change((Spot::new(2, 0), Spot::new(2, 0)), Change::Kind(Kind::Head2));
        assert_eq!((d.paras[0].label.as_str(), d.paras[1].label.as_str()), ("1.", "a)"));
        assert_eq!((d.kind(&d.paras[2]), d.base(&d.paras[2]).half), (Some(Kind::Head2), 28));
        let saved = d.save();
        assert_eq!(seen(&Doc::open(saved.clone()).unwrap()), seen(&d));
        let rels = part(&saved, "word/_rels/documento.xml.rels");
        assert!(rels.contains("styles.xml") && rels.contains("numbering.xml"));
    }
}

#[test]
fn enter_and_backspace_do_what_people_expect() {
    let mut d = Doc::new();
    d.change((Spot::new(0, 0), Spot::new(0, 0)), Change::Kind(Kind::Head1));
    let s = d.write(Spot::new(0, 0), "Titolo", None);
    let s = d.enter(s);
    assert_eq!(d.kind(&d.paras[1]), Some(Kind::Text), "dopo un titolo si scrive");
    d.change((s, s), Change::List(Some(false)));
    let s = d.write(s, "voce", None);
    let s = d.enter(s);
    assert_eq!(d.paras[2].label, "•");
    let s = d.enter(s);
    assert_eq!((s.para, d.paras[2].label.as_str(), d.paras.len()), (2, "", 3), "a capo due volte esce dall'elenco");
    let s = d.backspace(s);
    assert_eq!((s, d.paras.len()), (Spot::new(1, 4), 2));
    let s = d.backspace(Spot::new(1, 0));
    assert_eq!((d.paras[1].label.as_str(), s), ("", Spot::new(1, 0)), "prima se ne va il punto");
    let s = d.backspace(s);
    assert_eq!((d.paras[0].text.as_str(), s), ("Titolovoce", Spot::new(0, 6)));
    assert_eq!(d.first_words(), "Titolovoce");
    // Il documento vuoto è giusto, e torna uguale.
    assert_eq!(seen(&Doc::open(d.save()).unwrap()), seen(&d));
}

#[test]
fn tables_keep_their_cells() {
    let mut d = Doc::open(sample()).unwrap();
    let s = d.backspace(Spot::new(3, 0));
    assert_eq!((s, d.paras.len()), (Spot::new(3, 0), 10), "una cella non si unisce a quella prima");
    d.erase((Spot::new(1, 5), Spot::new(6, 2)));
    assert_eq!(texts(&d)[..7], ["Il  molo", "Prima", "", "", "", "", "o"]);
    d.enter(Spot::new(2, 0));
    assert_eq!(d.paras[3].cell, d.paras[2].cell);
    let again = Doc::open(d.save()).unwrap();
    assert_eq!(seen(&again), seen(&d));
}

#[test]
fn a_piece_is_copied_and_pasted() {
    let mut d = Doc::open(sample()).unwrap();
    let piece = d.copy((Spot::new(0, 4), Spot::new(1, 12)));
    let s = d.paste(Spot::new(8, 1), &piece);
    assert_eq!((texts(&d)[8], texts(&d)[9], s), ("dmolo", "Prima grassoue", Spot::new(9, 12)));
    let inner = d.copy((Spot::new(1, 6), Spot::new(1, 9)));
    let s = d.paste(Spot::new(0, 0), &inner);
    assert_eq!((texts(&d)[0], s), ("graIl  molo", Spot::new(0, 3)));
    assert_eq!(seen(&Doc::open(d.save()).unwrap()), seen(&d));
    let found = d.find("MOLO", Spot::new(0, 8)).unwrap();
    assert_eq!(found.0.para, 8);
    assert_eq!(d.find("molo", Spot::new(9, 0)).unwrap().0, Spot::new(0, 7));
    assert_eq!((d.find("xyz", Spot::default()), d.word(Spot::new(1, 8))), (None, 6..12));
}

#[test]
fn change_of_looks_writes_only_what_is_needed() {
    let mut d = Doc::open(sample()).unwrap();
    let all = (Spot::new(0, 0), Spot::new(1, 20));
    d.change(all, Change::Bold(true));
    d.change(all, Change::Align(Align::Center));
    d.change((Spot::new(1, 0), Spot::new(1, 5)), Change::Mark(Some(0xFFFF00)));
    d.change((Spot::new(1, 0), Spot::new(1, 5)), Change::Color(Some(0xC00000)));
    let xml = part(&d.save(), "word/documento.xml");
    // Il titolo è già grasso per il suo stile.
    assert!(xml.contains(r#"<w:pPr><w:pStyle w:val="Titolo1"/><w:jc w:val="center"/></w:pPr><w:r><w:t xml:space="preserve">Il  molo</w:t></w:r>"#), "{xml}");
    assert!(xml.contains(r#"<w:rPr><w:b/><w:color w:val="C00000"/><w:highlight w:val="yellow"/></w:rPr>"#), "{xml}");
    d.change(all, Change::Bold(false));
    assert!(part(&d.save(), "word/documento.xml").contains(r#"<w:rPr><w:b w:val="0"/></w:rPr><w:t xml:space="preserve">Il  molo"#));
}

#[test]
fn another_prefix_is_fine() {
    let file = build(BODY, &[("styles", STYLES.into()), ("numbering", NUMBERS.into())]);
    let a = Archive::open(file).unwrap();
    let mut p = Packer::new();
    for n in a.names() {
        let text = a.text(n, 1 << 20).unwrap().unwrap();
        p.add(n, text.replace("<w:", "<ns0:").replace("</w:", "</ns0:").replace(" w:", " ns0:").replace("xmlns:w", "xmlns:ns0").as_bytes());
    }
    let mut d = Doc::open(p.finish()).unwrap();
    d.write(Spot::new(1, 0), "x", None);
    d.change((Spot::new(0, 0), Spot::new(0, 0)), Change::Kind(Kind::Title));
    d.change((Spot::new(9, 0), Spot::new(9, 0)), Change::List(Some(true)));
    let saved = d.save();
    assert_eq!(seen(&Doc::open(saved.clone()).unwrap()), seen(&d));
    assert!(part(&saved, "word/styles.xml").contains("<w:style xmlns:w="), "{}", part(&saved, "word/styles.xml"));
}

#[test]
fn what_is_not_a_document_says_so() {
    assert!(matches!(Doc::open(b"PK\x03\x04".to_vec()), Err(Trouble::Broken)));
    assert!(matches!(Doc::open(vec![0xD0, 0xCF, 0x11, 0xE0, 1]), Err(Trouble::Old)));
    assert!(matches!(Doc::open(vec![b'a', 0, b'b', 1, 2]), Err(Trouble::Not)));
    let mut p = Packer::new();
    p.add("xl/workbook.xml", b"<workbook/>");
    assert!(matches!(Doc::open(p.finish()), Err(Trouble::Not)));
}

#[test]
fn plain_text_comes_back_as_it_was() {
    let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("è\r\nsì".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    for file in [b"".to_vec(), b"uno\ndue\n".to_vec(), b"uno\r\n\r\ndue".to_vec(), b"\xEF\xBB\xBFciao \xC3\xA8".to_vec(), b"citt\xE0 \x80 10".to_vec(), wide] {
        let d = Doc::open(file.clone()).unwrap();
        assert!(d.plain());
        assert_eq!(d.save(), file);
    }
    let mut d = Doc::open(b"citt\xE0".to_vec()).unwrap();
    assert_eq!(texts(&d), ["città"]);
    d.write(Spot::new(0, 0), "Ж", None);
    assert_eq!(d.save(), "\u{FEFF}Жcittà".as_bytes());
}

/// Modifiche a caso, per migliaia di volte: il documento resta leggibile, e indietro si torna sempre.
#[test]
fn thousands_of_random_edits() {
    let mut seed = 99u32;
    let mut dice = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n.max(1)
    };
    for round in 0..40 {
        let file = sample();
        let mut d = Doc::open(file.clone()).unwrap();
        let mut board = Vec::new();
        for _ in 0..150 {
            let mut spot = || {
                let para = dice(d.paras.len());
                let t = &d.paras[para].text;
                let mut at = dice(t.len() + 1);
                while !t.is_char_boundary(at) {
                    at -= 1;
                }
                Spot::new(para, at)
            };
            let (a, b) = (spot(), spot());
            let reach = (a.min(b), a.max(b));
            match dice(14) {
                0..4 => _ = d.write(a, ["è", "ab ", " ", "\t", "<&"][dice(5)], None),
                4 => _ = d.enter(a),
                5 => _ = d.backspace(a),
                6 if reach.1.para - reach.0.para < 3 => _ = d.erase(reach),
                7 => board = d.copy(reach),
                8 if d.paras.len() < 60 => _ = d.paste(a, &board),
                9 => _ = d.undo(),
                10 => _ = d.redo(),
                n => {
                    let what = [Change::Bold(n > 11), Change::Italic(true), Change::Size(40), Change::List(Some(n > 11)), Change::List(None), Change::Indent(n > 11), Change::Kind(Kind::ALL[dice(6)])];
                    d.change(reach, what[dice(what.len())]);
                }
            }
        }
        let again = Doc::open(d.save()).unwrap();
        assert_eq!(seen(&again), seen(&d), "giro {round}");
        while d.undo().is_some() {}
        if round % 4 == 0 {
            // La memoria per tornare indietro basta per tutti i passi.
            assert_eq!(part(&d.save(), "word/documento.xml"), part(&file, "word/documento.xml"));
        }
    }
}

/// Un file rovinato non deve fermare niente.
#[test]
fn ruined_documents_never_panic() {
    let mut seed = 5u32;
    let mut dice = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n.max(1)
    };
    for _ in 0..3000 {
        let mut body: Vec<char> = BODY.chars().collect();
        for _ in 0..=dice(5) {
            let at = dice(body.len());
            match dice(3) {
                0 => body[at] = ['<', '>', '/', '"', 'è', '&'][dice(6)],
                1 => _ = body.drain(at..(at + dice(40)).min(body.len())),
                _ => body.truncate(at.max(200)),
            }
        }
        let file = build(&body.into_iter().collect::<String>(), &[("styles", STYLES.into()), ("numbering", NUMBERS.into())]);
        if let Ok(mut d) = Doc::open(file) {
            d.write(Spot::default(), "x", None);
            let last = d.paras.len() - 1;
            d.enter(Spot::new(last, 0));
            d.save();
        }
    }
}

#[test]
fn a_template_becomes_a_document() {
    let mut p = Packer::new();
    p.add("[Content_Types].xml", br#"<Types><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"/></Types>"#);
    let a = Archive::open(sample()).unwrap();
    for n in a.names().filter(|n| *n != "[Content_Types].xml") {
        p.add(n, a.text(n, 1 << 20).unwrap().unwrap().as_bytes());
    }
    let d = Doc::open(p.finish()).unwrap();
    assert!(d.template());
    let saved = d.save();
    assert!(part(&saved, "[Content_Types].xml").contains("wordprocessingml.document.main+xml"));
    assert!(!Doc::open(saved).unwrap().template());
}
