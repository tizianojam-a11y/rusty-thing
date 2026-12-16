//! Una presentazione nuova, con i nostri colori: chiara o scura, larga 16:9, con sei modi di fare una diapositiva.

use alloc::{format, string::String, vec::Vec};
use rusty_zip::Packer;

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const SPACES: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const KIND: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const TREE: &str = "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>";
/// Larga e alta, in punti.
pub const SIZE: [i32; 2] = [960, 540];

/// Un posto riservato: genere, indice, nome, riquadro in punti, com'è il testo, e la scritta di quando è vuoto.
struct Place {
    kind: &'static str,
    index: u32,
    name: &'static str,
    at: [i32; 4],
    body: &'static str,
    list: &'static str,
    hint: &'static str,
}

const TITLE: Place = Place { kind: "title", index: 0, name: "Titolo", at: [48, 28, 864, 80], body: " anchor=\"ctr\"", list: "", hint: "Titolo" };
const TEXT: Place = Place { kind: "body", index: 1, name: "Testo", at: [48, 124, 864, 368], body: "", list: "", hint: "Testo" };

fn shape(id: usize, p: &Place, full: bool) -> String {
    let index = if p.index > 0 { format!(" idx=\"{}\"", p.index) } else { String::new() };
    let kind = if p.kind == "obj" { String::new() } else { format!(" type=\"{}\"", p.kind) };
    let [x, y, w, h] = p.at.map(|v| v * 12_700);
    let frame = if full { format!("<a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>") } else { String::new() };
    let list = if p.list.is_empty() { "<a:lstStyle/>".into() } else { format!("<a:lstStyle>{}</a:lstStyle>", p.list) };
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{} {}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph{kind}{index}/></p:nvPr></p:nvSpPr><p:spPr>{frame}</p:spPr>\
         <p:txBody><a:bodyPr{}><a:normAutofit/></a:bodyPr>{list}<a:p><a:r><a:rPr lang=\"it-IT\"/><a:t>{}</a:t></a:r></a:p></p:txBody></p:sp>",
        p.name,
        id - 1,
        p.body,
        p.hint
    )
}

/// Una riga di colore, senza bordo.
fn stripe(id: usize, at: [i32; 4], color: &str) -> String {
    let [x, y, w, h] = at.map(|v| v * 12_700);
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Riga {id}\"/><p:cNvSpPr/><p:nvPr userDrawn=\"1\"/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val=\"{color}\"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr></p:sp>"
    )
}

fn layouts() -> Vec<(&'static str, &'static str, String)> {
    let small = "<a:lvl1pPr marL=\"0\" indent=\"0\"><a:buNone/><a:defRPr sz=\"2400\"><a:solidFill><a:schemeClr val=\"tx2\"/></a:solidFill></a:defRPr></a:lvl1pPr>";
    let cover = [
        Place { kind: "ctrTitle", at: [96, 140, 768, 150], body: " anchor=\"b\"", list: "<a:lvl1pPr><a:defRPr sz=\"5400\"/></a:lvl1pPr>", hint: "Titolo della presentazione", ..TITLE },
        Place { kind: "subTitle", name: "Sottotitolo", at: [96, 316, 768, 90], list: small, hint: "Sottotitolo", ..TEXT },
    ];
    let half = |index, x| Place { kind: "obj", index, at: [x, 124, 420, 368], ..TEXT };
    let part = [
        Place { at: [96, 190, 768, 110], body: " anchor=\"b\"", list: "<a:lvl1pPr><a:defRPr sz=\"4400\"/></a:lvl1pPr>", hint: "Titolo della parte", ..TITLE },
        Place { at: [96, 322, 768, 90], list: small, hint: "Di che cosa parla", ..TEXT },
    ];
    let all = |places: &[Place], more: &str| -> String { places.iter().enumerate().map(|(i, p)| shape(i + 2, p, true)).collect::<String>() + more };
    alloc::vec![
        ("title", "Copertina", all(&cover, &stripe(9, [96, 300, 72, 5], "accent1"))),
        ("obj", "Titolo e testo", shape(2, &TITLE, false) + &shape(3, &Place { kind: "obj", ..TEXT }, false)),
        ("twoObj", "Due colonne", shape(2, &TITLE, false) + &all(&[half(1, 48), half(2, 492)], "").replace("id=\"2\" name", "id=\"5\" name")),
        ("secHead", "Inizio di una parte", all(&part, &stripe(9, [96, 308, 72, 5], "accent1"))),
        ("titleOnly", "Solo titolo", shape(2, &TITLE, false)),
        ("blank", "Vuota", String::new()),
    ]
}

/// Il tema: colori, caratteri, e i tre aspetti pronti che il formato pretende.
fn theme() -> String {
    let colors = [("dk1", "1B1D22"), ("lt1", "FFFFFF"), ("dk2", "5B6472"), ("lt2", "EEF0F3"), ("accent1", "E4572E"), ("accent2", "17798C"), ("accent3", "F3A712"), ("accent4", "5B8E4B"), ("accent5", "7A5C99"), ("accent6", "3F6FB5"), ("hlink", "17798C"), ("folHlink", "7A5C99")];
    let colors: String = colors.iter().map(|(k, v)| format!("<a:{k}><a:srgbClr val=\"{v}\"/></a:{k}>")).collect();
    let font = |k: &str| format!("<a:{k}><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:{k}>");
    let flat = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>".repeat(3);
    let line = |w: u32| format!("<a:ln w=\"{w}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"solid\"/></a:ln>");
    format!(
        "{HEAD}<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Rusty\"><a:themeElements><a:clrScheme name=\"Rusty\">{colors}</a:clrScheme>\
         <a:fontScheme name=\"Rusty\">{}{}</a:fontScheme><a:fmtScheme name=\"Rusty\"><a:fillStyleLst>{flat}</a:fillStyleLst><a:lnStyleLst>{}{}{}</a:lnStyleLst>\
         <a:effectStyleLst>{}</a:effectStyleLst><a:bgFillStyleLst>{flat}</a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>",
        font("majorFont"),
        font("minorFont"),
        line(9525),
        line(19050),
        line(28575),
        "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3)
    )
}

/// L'aspetto di cinque livelli di testo.
fn levels(sizes: [u32; 5], bullets: bool) -> String {
    let one = |(i, size): (usize, &u32)| {
        let (n, left) = (i + 1, if bullets { 285_750 + 342_900 * i } else { 0 });
        let mark = if bullets { "<a:buClr><a:schemeClr val=\"accent1\"/></a:buClr><a:buFont typeface=\"Arial\"/><a:buChar char=\"•\"/>" } else { "<a:buNone/>" };
        let indent = if bullets { " indent=\"-285750\"" } else { "" };
        format!(
            "<a:lvl{n}pPr marL=\"{left}\"{indent} algn=\"l\" defTabSz=\"914400\" rtl=\"0\" eaLnBrk=\"1\" latinLnBrk=\"0\" hangingPunct=\"1\"><a:lnSpc><a:spcPct val=\"95000\"/></a:lnSpc><a:spcBef><a:spcPts val=\"{}\"/></a:spcBef>{mark}\
             <a:defRPr sz=\"{size}\" kern=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/><a:cs typeface=\"+mn-cs\"/></a:defRPr></a:lvl{n}pPr>",
            if bullets { 800 } else { 0 }
        )
    };
    sizes.iter().enumerate().map(one).collect()
}

fn links(rows: &[(&str, &str)]) -> String {
    let rows: String = rows.iter().enumerate().map(|(i, (kind, to))| format!("<Relationship Id=\"rId{}\" Type=\"{RELS}/{kind}\" Target=\"{to}\"/>", i + 1)).collect();
    format!("{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rows}</Relationships>")
}

/// Il file, con la copertina vuota.
pub fn blank(dark: bool) -> Vec<u8> {
    let mut p = Packer::new();
    let all = layouts();
    let mut types = format!(
        "{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/ppt/presentation.xml\" ContentType=\"{KIND}.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"{KIND}.slideMaster+xml\"/>\
         <Override PartName=\"/ppt/slides/slide1.xml\" ContentType=\"{KIND}.slide+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>"
    );
    for i in 1..=all.len() {
        types += &format!("<Override PartName=\"/ppt/slideLayouts/slideLayout{i}.xml\" ContentType=\"{KIND}.slideLayout+xml\"/>");
    }
    p.add("[Content_Types].xml", (types + "</Types>").as_bytes());
    p.add("_rels/.rels", links(&[("officeDocument", "ppt/presentation.xml")]).as_bytes());
    let [w, h] = SIZE.map(|v| v * 12_700);
    let main = format!(
        "{HEAD}<p:presentation {SPACES}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id=\"256\" r:id=\"rId2\"/></p:sldIdLst>\
         <p:sldSz cx=\"{w}\" cy=\"{h}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/><p:defaultTextStyle>{}</p:defaultTextStyle></p:presentation>",
        levels([1800; 5], false)
    );
    p.add("ppt/presentation.xml", main.as_bytes());
    p.add("ppt/_rels/presentation.xml.rels", links(&[("slideMaster", "slideMasters/slideMaster1.xml"), ("slide", "slides/slide1.xml"), ("theme", "theme/theme1.xml")]).as_bytes());
    p.add("ppt/theme/theme1.xml", theme().as_bytes());
    let (bg, fg, bg2, fg2) = if dark { ("dk1", "lt1", "dk2", "lt2") } else { ("lt1", "dk1", "lt2", "dk2") };
    let ids: String = (0..all.len()).map(|i| format!("<p:sldLayoutId id=\"{}\" r:id=\"rId{}\"/>", 2_147_483_649 + i as u64, i + 1)).collect();
    let title = levels([3600; 5], false).split_inclusive("</a:lvl1pPr>").next().unwrap_or("").replace("+mn-", "+mj-").replace("kern=\"1200\"", "b=\"1\" kern=\"1200\"");
    let master = format!(
        "{HEAD}<p:sldMaster {SPACES}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{TREE}{}{}</p:spTree></p:cSld>\
         <p:clrMap bg1=\"{bg}\" tx1=\"{fg}\" bg2=\"{bg2}\" tx2=\"{fg2}\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>\
         <p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst><p:txStyles><p:titleStyle>{title}</p:titleStyle><p:bodyStyle>{}</p:bodyStyle><p:otherStyle>{}</p:otherStyle></p:txStyles></p:sldMaster>",
        shape(2, &TITLE, true),
        shape(3, &TEXT, true),
        levels([2600, 2200, 2000, 1800, 1800], true),
        levels([1800; 5], false)
    );
    p.add("ppt/slideMasters/slideMaster1.xml", master.as_bytes());
    let parts: Vec<String> = (1..=all.len()).map(|i| format!("../slideLayouts/slideLayout{i}.xml")).collect();
    let mut rows: Vec<(&str, &str)> = parts.iter().map(|p| ("slideLayout", p.as_str())).collect();
    rows.push(("theme", "../theme/theme1.xml"));
    p.add("ppt/slideMasters/_rels/slideMaster1.xml.rels", links(&rows).as_bytes());
    for (i, (kind, name, shapes)) in all.iter().enumerate() {
        let n = i + 1;
        let text = format!("{HEAD}<p:sldLayout {SPACES} type=\"{kind}\" preserve=\"1\"><p:cSld name=\"{name}\"><p:spTree>{TREE}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>");
        p.add(&format!("ppt/slideLayouts/slideLayout{n}.xml"), text.as_bytes());
        p.add(&format!("ppt/slideLayouts/_rels/slideLayout{n}.xml.rels"), links(&[("slideMaster", "../slideMasters/slideMaster1.xml")]).as_bytes());
    }
    let empty = |id: usize, kind: &str, name: &str| {
        format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name} {}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph {kind}/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp>", id - 1)
    };
    let slide = format!(
        "{HEAD}<p:sld {SPACES}><p:cSld><p:spTree>{TREE}{}{}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
        empty(2, "type=\"ctrTitle\"", "Titolo"),
        empty(3, "type=\"subTitle\" idx=\"1\"", "Sottotitolo")
    );
    p.add("ppt/slides/slide1.xml", slide.as_bytes());
    p.add("ppt/slides/_rels/slide1.xml.rels", links(&[("slideLayout", "../slideLayouts/slideLayout1.xml")]).as_bytes());
    p.finish()
}
