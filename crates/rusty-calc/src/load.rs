//! Leggere un `.xlsx`.

use crate::{
    book::{Band, Book, Cell, Cols, Formula, Name, Row, Sheet, Table, same_name},
    chain::Changed,
    formula::{Sheets, moved, parse},
    place::{Area, At, COLS, ROWS},
    paint,
    value::{Fault, Tongue, Value},
};
use alloc::{collections::BTreeMap, format, rc::Rc, string::String, vec::Vec};
pub use rusty_zip::Trouble;
use rusty_zip::{
    Archive, Packer,
    parts::{Link, links},
    xml::{Reader, Tag, What, plain, push_text},
};

/// Quanto può essere grande una parte sciolta.
pub const MOST: usize = 12 << 20;
/// Quante celle si tengono: oltre, la memoria dell'app non basta.
const CELLS: usize = 400_000;

/// Il file da cui viene un libro.
pub struct Origin {
    pub(crate) archive: Archive,
    /// La parte del libro.
    pub(crate) part: String,
    pub(crate) links: Vec<Link>,
    /// I testi condivisi, nell'ordine del file. Una cella che ne ha uno ce l'ha per intero, con i suoi pezzi in grassetto.
    pub(crate) texts: Vec<Rc<str>>,
    /// I nomi dei fogli com'erano.
    pub(crate) names: Vec<Rc<str>>,
    pub(crate) tabs: Vec<u16>,
    pub(crate) defined: Vec<Name>,
    pub(crate) tables: Vec<Table>,
    /// Il file conta i giorni dal 1904.
    pub(crate) late: bool,
}

impl core::fmt::Debug for Origin {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str(&self.part)
    }
}

impl Origin {
    pub(crate) fn kin(&self, kind: &str) -> Option<&str> {
        self.links.iter().find(|l| l.kind == kind).map(|l| l.target.as_str())
    }
}

/// I nomi dei fogli di un file, com'erano.
pub(crate) struct Were<'a>(pub &'a [Rc<str>]);
impl Sheets for Were<'_> {
    fn find(&self, name: &str) -> Option<u16> {
        self.0.iter().position(|n| same_name(n, name)).map(|n| n as u16)
    }
    fn name(&self, sheet: u16) -> &str {
        self.0.get(sheet as usize).map_or("", |n| n)
    }
}

/// Sì, per l'XML: `1`, `true`, o l'attributo da solo.
fn yes(tag: &Tag, name: &str) -> bool {
    tag.get(name).is_some_and(|v| v == "1" || v == "true")
}

/// Il testo di un elemento, con i pezzi di diverso aspetto messi in fila.
fn words(r: &mut Reader, out: &mut String) {
    let mut inside = r.inside();
    while let Some(p) = inside.next() {
        match p.what {
            // La pronuncia del giapponese non è testo.
            What::Open { tag, empty: false } if tag.local() == "rPh" => _ = inside.close(),
            What::Text(t) => out.push_str(&unescape(&plain(t))),
            What::Raw(t) => out.push_str(t),
            _ => {}
        }
    }
}

/// `_x000D_` è un carattere che l'XML non sa scrivere.
fn unescape(s: &str) -> alloc::borrow::Cow<'_, str> {
    if !s.contains("_x") {
        return s.into();
    }
    let (mut out, mut rest) = (String::new(), s);
    while let Some(i) = rest.find("_x") {
        let code = rest.get(i + 2..i + 7).filter(|c| c.ends_with('_')).and_then(|c| u32::from_str_radix(&c[..4], 16).ok()).and_then(char::from_u32);
        out.push_str(&rest[..i]);
        match code {
            Some(c) => {
                if c != '\r' {
                    out.push(c);
                }
                rest = &rest[i + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out.into()
}

fn texts(xml: &str) -> Vec<Rc<str>> {
    let (mut r, mut out, mut s) = (Reader::new(xml), Vec::new(), String::new());
    while let Some(p) = r.next() {
        if let What::Open { tag, empty } = p.what {
            if tag.local() == "si" {
                s.clear();
                if !empty {
                    words(&mut r, &mut s);
                }
                out.push(s.as_str().into());
            }
        }
    }
    out
}

/// Una cella per nome, la strada svelta: `B7`.
fn spot(name: &str) -> Option<At> {
    let (mut col, mut row) = (0u32, 0u32);
    for b in name.bytes() {
        match b {
            b'A'..=b'Z' if row == 0 => col = col * 26 + (b - b'A') as u32 + 1,
            b'0'..=b'9' => row = row.checked_mul(10)?.checked_add((b - b'0') as u32)?,
            _ => return None,
        }
        if col > COLS as u32 {
            return None;
        }
    }
    Some(At::new(row.checked_sub(1).filter(|r| *r < ROWS)?, col.checked_sub(1)? as u16))
}

fn band(tag: &Tag, size: &str, custom: &str) -> Band {
    let size = if custom.is_empty() || yes(tag, custom) { tag.get(size).and_then(|v| v.parse().ok()).unwrap_or(0.0) } else { 0.0 };
    let level = tag.number("outlineLevel").unwrap_or(0).clamp(0, 7) as u8 | (yes(tag, "collapsed") as u8) << 7;
    Band { size, hidden: yes(tag, "hidden"), style: None, level }
}

impl Book {
    /// Apre un `.xlsx`, un `.xltx` o un `.xlsm`.
    pub fn open(data: Vec<u8>, t: Tongue, now: f64) -> Result<Self, Trouble> {
        let archive = Archive::open(data)?;
        let part = links(&archive, "").into_iter().find(|l| l.kind == "officeDocument").map_or("xl/workbook.xml".into(), |l| l.target);
        let xml = archive.text(&part, MOST).ok_or(Trouble::Not)??;
        if !Reader::new(&xml).find_map(|p| if let What::Open { tag, .. } = p.what { Some(tag.local() == "workbook") } else { None }).unwrap_or(false) {
            return Err(Trouble::Not);
        }
        let mut o = Origin { links: links(&archive, &part), archive, part, texts: Vec::new(), names: Vec::new(), tabs: Vec::new(), defined: Vec::new(), tables: Vec::new(), late: false };
        let read = |o: &Origin, kind: &str| o.kin(kind).and_then(|p| o.archive.text(p, MOST)).transpose();
        o.texts = read(&o, "sharedStrings")?.map_or(Vec::new(), |x| texts(&x));
        let theme = read(&o, "theme")?.unwrap_or_default();
        let styles = read(&o, "styles")?.map_or_else(Default::default, |x| paint::styles(&x, &theme, t));
        let mut b = Book { sheets: Vec::new(), tabs: Vec::new(), styles, tongue: t, now, ..Book::default() };

        // Prima i nomi di tutti i fogli: le formule del primo possono parlare dell'ultimo.
        let mut names: Vec<(String, Option<u16>, String)> = Vec::new();
        let mut r = Reader::new(&xml);
        while let Some(p) = r.next() {
            let What::Open { tag, empty } = p.what else { continue };
            match tag.local() {
                "workbookPr" => o.late = yes(&tag, "date1904"),
                "sheet" => {
                    let link = tag.attributes().find(|a| a.0.ends_with(":id")).and_then(|a| o.links.iter().find(|l| l.id == a.1));
                    // I fogli che sono solo un grafico non hanno celle: si tengono nel file e basta.
                    let part = link.filter(|l| l.kind == "worksheet").map(|l| l.target.as_str().into());
                    b.sheets.push(Sheet { name: tag.get("name").unwrap_or_default().into(), hidden: part.is_none() || tag.get("state").is_some_and(|s| s != "visible"), part, ..Sheet::default() });
                }
                "definedName" if !empty => {
                    let mut text = String::new();
                    words(&mut r, &mut text);
                    names.push((tag.get("name").unwrap_or_default().into(), tag.number("localSheetId").map(|n| n as u16), text));
                }
                _ => {}
            }
        }
        if b.sheets.is_empty() || b.sheets.len() > 1000 {
            return Err(Trouble::Broken);
        }
        b.tabs = (0..b.sheets.len() as u16).collect();
        if b.sheets.iter().all(|s| s.hidden) {
            b.sheets[0].hidden = false;
        }
        o.names = b.sheets.iter().map(|s| s.name.clone()).collect();
        o.tabs = b.tabs.clone();
        b.names = names.into_iter().map(|(name, sheet, text)| Name { name: name.into(), sheet, nodes: parse(&text, Tongue::File, &b).ok().map(Into::into) }).collect();
        for s in 0..b.sheets.len() {
            let Some(part) = b.sheets[s].part.clone() else { continue };
            for l in links(&o.archive, &part).into_iter().filter(|l| l.kind == "table") {
                if let Some(Ok(x)) = o.archive.text(&l.target, MOST) {
                    b.tables.extend(table(&x, s as u16, &l.target));
                }
            }
        }
        o.defined = b.names.clone();
        o.tables = b.tables.clone();
        let mut fresh = Changed::default();
        let mut room = CELLS;
        for s in 0..b.sheets.len() {
            let Some(part) = b.sheets[s].part.clone() else { continue };
            let xml = o.archive.text(&part, MOST).ok_or(Trouble::Broken)??;
            b.fill_sheet(s as u16, &xml, &o, &mut fresh, &mut room)?;
        }
        b.arrays = b.sheets.iter().flat_map(|s| &s.rows).flat_map(|r| &r.cells).any(|c| c.formula.as_ref().is_some_and(|f| f.size != (1, 1)));
        b.origin = Some(o);
        // I conti che il file non aveva fatto, e quelli che cambiano da soli.
        b.recalc(fresh);
        b.sheets.iter_mut().for_each(|s| s.touched = false);
        Ok(b)
    }

    fn fill_sheet(&mut self, s: u16, xml: &str, o: &Origin, fresh: &mut Changed, room: &mut usize) -> Result<(), Trouble> {
        let mut sheet = core::mem::take(&mut self.sheets[s as usize]);
        // Le formule condivise: la prima le dice tutte, le altre solo dove sono.
        let mut shared: BTreeMap<u32, (At, Option<Rc<Formula>>)> = BTreeMap::new();
        let mut r = Reader::new(xml);
        let mut row = 0u32;
        let mut text = String::new();
        while let Some(p) = r.next() {
            let What::Open { tag, empty } = p.what else { continue };
            match tag.local() {
                "sheetFormatPr" => {
                    sheet.height = tag.get("defaultRowHeight").and_then(|v| v.parse().ok()).unwrap_or(15.0);
                    if let Some(w) = tag.get("defaultColWidth").and_then(|v| v.parse().ok()) {
                        sheet.width = w;
                    }
                }
                "sheetView" => sheet.lines = !tag.get("showGridLines").is_some_and(|v| v == "0" || v == "false"),
                "pane" if tag.get("state").is_some_and(|s| s.starts_with("frozen")) => sheet.frozen = (tag.number("ySplit").unwrap_or(0).max(0) as u32, tag.number("xSplit").unwrap_or(0).clamp(0, 1000) as u16),
                "col" => {
                    let (a, b) = (tag.number("min").unwrap_or(1).max(1) as u32 - 1, tag.number("max").unwrap_or(1).max(1) as u32 - 1);
                    let look = Band { style: tag.number("style").map(|n| n as u16), ..band(&tag, "width", "") };
                    if a <= b && a < COLS as u32 {
                        sheet.cols.push(Cols { from: a as u16, to: b.min(COLS as u32 - 1) as u16, look });
                    }
                }
                "row" => {
                    row = tag.number("r").map_or(row, |n| (n.max(1) as u32 - 1).min(ROWS - 1));
                    let look = Band { style: if yes(&tag, "customFormat") { tag.number("s").map(|n| n as u16) } else { None }, ..band(&tag, "ht", "") };
                    let cells = if empty { Vec::new() } else { self.cells(s, &mut r, row, &mut shared, o, fresh, &mut text) };
                    *room = room.checked_sub(cells.len()).ok_or(Trouble::Big)?;
                    let new = Row { at: row, look, cells };
                    match sheet.rows.last() {
                        // Quasi sempre sono già in ordine.
                        Some(l) if l.at >= row => match sheet.rows.binary_search_by_key(&row, |r| r.at) {
                            Ok(i) => sheet.rows[i] = new,
                            Err(i) => sheet.rows.insert(i, new),
                        },
                        _ => sheet.rows.push(new),
                    }
                    row = (row + 1).min(ROWS - 1);
                }
                "mergeCell" => sheet.merged.extend(tag.get("ref").and_then(|r| Area::parse(&r)).filter(|a| !a.single())),
                // Di ciò che viene dopo le celle serve solo questo.
                "sheetData" | "worksheet" | "sheetViews" | "cols" | "mergeCells" => {}
                _ if !empty => _ = r.close(),
                _ => {}
            }
        }
        self.sheets[s as usize] = sheet;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn cells(&self, s: u16, r: &mut Reader, row: u32, shared: &mut BTreeMap<u32, (At, Option<Rc<Formula>>)>, o: &Origin, fresh: &mut Changed, text: &mut String) -> Vec<Cell> {
        let (mut out, mut col): (Vec<Cell>, u32) = (Vec::new(), 0);
        while let Some(p) = r.next() {
            let (tag, empty) = match p.what {
                What::Open { tag, empty } => (tag, empty),
                What::Close(_) => break,
                _ => continue,
            };
            if tag.local() != "c" {
                if !empty {
                    r.close();
                }
                continue;
            }
            let (mut kind, mut style, mut at) = ("n", 0u16, None);
            for (name, v) in tag.attributes() {
                match name {
                    "r" => at = spot(v),
                    "s" => style = v.parse().ok().filter(|s| (*s as usize) < self.styles.known).unwrap_or(0),
                    "t" => kind = v,
                    _ => {}
                }
            }
            let at = at.unwrap_or(At::new(row, col.min(COLS as u32 - 1) as u16));
            col = at.col as u32 + 1;
            let mut cell = Cell { col: at.col, style, formula: None, value: Value::Empty };
            if !empty {
                let mut there = false;
                while let Some(p) = r.next() {
                    let (tag, empty) = match p.what {
                        What::Open { tag, empty } => (tag, empty),
                        What::Close(_) => break,
                        _ => continue,
                    };
                    match tag.local() {
                        "f" => {
                            text.clear();
                            let mut to = p.to;
                            if !empty {
                                words(r, text);
                                to = r.at();
                            }
                            cell.formula = self.loaded(s, at, &tag, text, r.cut(p.from, to), shared);
                        }
                        "v" | "is" if !empty => {
                            text.clear();
                            words(r, text);
                            there = true;
                            cell.value = match kind {
                                "s" => text.trim().parse::<usize>().ok().and_then(|i| o.texts.get(i)).map_or(Value::Empty, |t| Value::Text(t.clone())),
                                "str" | "inlineStr" => text.as_str().into(),
                                "b" => (text.trim() == "1" || text.trim() == "true").into(),
                                "e" => Fault::parse(text.trim(), Tongue::File).unwrap_or(Fault::Value).into(),
                                "d" => Value::Text(text.as_str().into()),
                                _ => text.trim().parse::<f64>().map_or(Value::Empty, |n| self.dated(n, style, o).into()),
                            };
                        }
                        _ if !empty => _ = r.close(),
                        _ => {}
                    }
                }
                if cell.formula.as_ref().is_some_and(|f| !f.frozen && (!there || f.restless)) {
                    fresh.add(s, at);
                }
            }
            match out.last() {
                Some(l) if l.col >= cell.col => match out.binary_search_by_key(&cell.col, |c| c.col) {
                    Ok(i) => out[i] = cell,
                    Err(i) => out.insert(i, cell),
                },
                _ => out.push(cell),
            }
        }
        out.shrink_to_fit();
        out
    }

    /// Un numero del file. Quelli che contano dal 1904, se sono date, si portano al 1900.
    fn dated(&self, n: f64, style: u16, o: &Origin) -> f64 {
        if o.late && crate::format::is_date(&self.styles.get(style).code) { n + 1462.0 } else { n }
    }

    fn loaded(&self, s: u16, at: At, tag: &Tag, text: &str, raw: &str, shared: &mut BTreeMap<u32, (At, Option<Rc<Formula>>)>) -> Option<Rc<Formula>> {
        let size = tag.get("ref").and_then(|r| Area::parse(&r)).filter(|_| matches!(tag.get("t").as_deref(), Some("array" | "dataTable"))).map_or((1, 1), |a| (a.rows() as u32, a.cols() as u16));
        let frozen = || Some(Rc::new(Formula { nodes: Vec::new(), needs: Vec::new(), raw: Some(raw.into()), restless: false, grid: false, frozen: true, size }));
        let here = |text: &str| parse(text, Tongue::File, self).ok();
        match tag.get("t").as_deref() {
            Some("shared") => {
                let si = tag.number("si").unwrap_or(0) as u32;
                if text.is_empty() {
                    let (home, f) = shared.get(&si)?;
                    let Some(f) = f else { return frozen() };
                    return Some(Rc::new(self.formula(moved(&f.nodes, at.row as i32 - home.row as i32, at.col as i32 - home.col as i32), s, at, false)));
                }
                let f = here(text).map(|n| Rc::new(self.formula(n, s, at, false)));
                shared.insert(si, (at, f.clone()));
                f.or_else(frozen)
            }
            Some("array") => {
                // Una matrice su più celle la sa rifare solo chi l'ha fatta.
                match here(text).filter(|_| size == (1, 1)) {
                    Some(n) => Some(Rc::new(self.formula(n, s, at, true))),
                    None => frozen(),
                }
            }
            Some("dataTable") => frozen(),
            _ if text.is_empty() => None,
            _ => here(text).map(|n| Rc::new(self.formula(n, s, at, false))).or_else(frozen),
        }
    }

    /// Un libro nuovo, con un foglio vuoto.
    pub fn blank(t: Tongue, now: f64) -> Self {
        Self::open(empty(t), t, now).expect("quello vuoto è nostro")
    }
}

fn table(xml: &str, sheet: u16, part: &str) -> Option<Table> {
    let mut out: Option<Table> = None;
    for p in Reader::new(xml) {
        let What::Open { tag, .. } = p.what else { continue };
        match tag.local() {
            "table" => {
                let count = |n: &str, def| tag.number(n).unwrap_or(def) > 0;
                out = Some(Table { name: tag.get("displayName").or(tag.get("name"))?.into(), sheet, area: Area::parse(&tag.get("ref")?)?, header: count("headerRowCount", 1), totals: count("totalsRowCount", 0), cols: Vec::new(), part: part.into() });
            }
            "tableColumn" => {
                let name = tag.get("name")?;
                out.as_mut()?.cols.push(unescape(&name).as_ref().into());
            }
            _ => {}
        }
    }
    out
}

/// Un `.xlsx` vuoto.
fn empty(t: Tongue) -> Vec<u8> {
    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    const MAIN: &str = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"";
    const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let mut p = Packer::new();
    let mut add = |name: &str, body: String| p.add(name, format!("{HEAD}{body}").as_bytes());
    add(
        "[Content_Types].xml",
        format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"{SHEET}.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"{SHEET}.worksheet+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"{SHEET}.styles+xml\"/><Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"{SHEET}.sharedStrings+xml\"/></Types>"),
    );
    let ties = |rows: &[(&str, &str)]| {
        let rows: String = rows.iter().enumerate().map(|(i, r)| format!("<Relationship Id=\"rId{}\" Type=\"{RELS}/{}\" Target=\"{}\"/>", i + 1, r.0, r.1)).collect();
        format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rows}</Relationships>")
    };
    add("_rels/.rels", ties(&[("officeDocument", "xl/workbook.xml")]));
    add("xl/_rels/workbook.xml.rels", ties(&[("worksheet", "worksheets/sheet1.xml"), ("styles", "styles.xml"), ("sharedStrings", "sharedStrings.xml")]));
    let mut name = String::new();
    push_text(&mut name, if t == Tongue::It { "Foglio1" } else { "Sheet1" });
    add("xl/workbook.xml", format!("<workbook {MAIN} xmlns:r=\"{RELS}\"><sheets><sheet name=\"{name}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"));
    add("xl/worksheets/sheet1.xml", format!("<worksheet {MAIN}><sheetViews><sheetView tabSelected=\"1\" workbookViewId=\"0\"/></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><sheetData/></worksheet>"));
    add("xl/sharedStrings.xml", format!("<sst {MAIN} count=\"0\" uniqueCount=\"0\"></sst>"));
    add(
        "xl/styles.xml",
        format!("<styleSheet {MAIN}><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/></cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>"),
    );
    p.finish()
}
