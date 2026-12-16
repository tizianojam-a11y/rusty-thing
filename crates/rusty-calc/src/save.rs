//! Scrivere un `.xlsx`: le parti toccate si rifanno, le altre si ricopiano senza scioglierle.

use crate::{
    book::{Band, Book, Cell, Name, Sheet},
    format::is_date,
    formula::{Node, parse, shifted, write},
    load::{MOST, Origin, Were},
    paint,
    place::{Area, At, COLS, Shift, column, name},
    value::{Tongue, Value},
};
use alloc::{
    collections::BTreeMap,
    format,
    rc::Rc,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Write;
use rusty_zip::{
    Packer,
    parts::{append, from, links, links_of, path, without},
    xml::{Reader, What, children, plain, push_text, root},
};

const SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

/// I testi condivisi: quelli del file, e quelli nuovi in fondo.
struct Texts<'a> {
    /// Le celle che hanno ancora un testo del file ne hanno proprio quello: basta guardare dove sta.
    known: BTreeMap<*const u8, usize>,
    fresh: BTreeMap<&'a str, usize>,
    rows: String,
    had: usize,
    /// Il file non ha questa parte: i testi si scrivono nelle celle.
    inline: bool,
}

impl<'a> Texts<'a> {
    fn find(&mut self, t: &'a Rc<str>) -> usize {
        if let Some(i) = self.known.get(&t.as_ptr()).filter(|_| !t.is_empty()) {
            return *i;
        }
        let n = self.had + self.fresh.len();
        let rows = &mut self.rows;
        *self.fresh.entry(t).or_insert_with(|| {
            rows.push_str("<si><t xml:space=\"preserve\">");
            push_text(rows, t);
            rows.push_str("</t></si>");
            n
        })
    }
}

/// Cosa è successo ai fogli da quando il file è stato letto: serve a ciò che non capiamo fino in fondo.
struct Drift<'a> {
    book: &'a Book,
    was: &'a [Rc<str>],
}

impl Drift<'_> {
    /// Le righe e colonne messe e tolte in un foglio.
    fn shifts(&self, sheet: u16) -> &[Shift] {
        self.book.sheets.get(sheet as usize).map_or(&[], |s| &s.shifts)
    }

    /// Niente da aggiustare.
    fn still(&self) -> bool {
        self.book.sheets.iter().all(|s| s.shifts.is_empty()) && self.was.iter().zip(&self.book.sheets).all(|(a, b)| *a == b.name)
    }

    /// Una formula scritta nel file, com'è adesso.
    fn formula(&self, text: &str, home: u16) -> Option<String> {
        let mut nodes = parse(text, Tongue::File, &Were(self.was)).ok()?;
        for s in 0..self.was.len() as u16 {
            for shift in self.shifts(s) {
                if let Some(n) = shifted(&nodes, home, s, *shift) {
                    nodes = n;
                }
            }
        }
        Some(write(&nodes, Tongue::File, self.book))
    }

    fn area(&self, sheet: u16, a: Area) -> Option<Area> {
        self.shifts(sheet).iter().try_fold(a, |a, s| s.area(a))
    }

    /// `A1:B2 C3`, dopo gli spostamenti.
    fn areas(&self, sheet: u16, text: &str) -> Option<String> {
        let mut out = String::new();
        for a in text.split_ascii_whitespace() {
            if let Some(a) = self.area(sheet, Area::parse(a)?) {
                if !out.is_empty() {
                    out.push(' ');
                }
                out += &a.name();
            }
        }
        Some(out)
    }

    /// Un pezzo di XML in cui i riquadri e le formule seguono le righe. Ciò che resta senza celle sparisce.
    fn follow(&self, xml: &str, sheet: u16) -> String {
        let mut out = String::with_capacity(xml.len());
        let (mut at, mut r) = (0, Reader::new(xml));
        while let Some(p) = r.next() {
            let What::Open { tag, empty } = p.what else { continue };
            if matches!(tag.local(), "formula" | "formula1" | "formula2" | "f" | "calculatedColumnFormula" | "totalsRowFormula") && !empty {
                let inside = r.inside();
                let text: String = inside.filter_map(|q| if let What::Text(t) = q.what { Some(plain(t).into_owned()) } else { None }).collect();
                if let Some(new) = self.formula(&text, sheet).filter(|n| *n != text) {
                    let close = xml[p.to..r.at()].rfind("</").map_or(r.at(), |i| p.to + i);
                    out += &xml[at..p.to];
                    push_text(&mut out, &new);
                    at = close;
                }
                continue;
            }
            for (_, v) in tag.attributes().filter(|a| matches!(a.0, "ref" | "sqref")) {
                let Some(new) = self.areas(sheet, v) else { continue };
                if new.is_empty() {
                    // Le sue celle non ci sono più.
                    out += &xml[at..p.from];
                    at = if empty { p.to } else { r.close() };
                    break;
                }
                if new != v {
                    // L'attributo sta dentro il tag: lo si trova da dove punta il suo valore.
                    let i = v.as_ptr() as usize - xml.as_ptr() as usize;
                    out += &xml[at..i];
                    out += &new;
                    at = i + v.len();
                }
            }
        }
        out + &xml[at..]
    }

    /// Una formula lasciata com'era nel file, nel posto in cui sta adesso.
    fn kept(&self, raw: &str, size: (u32, u16), at: At, sheet: u16) -> String {
        if self.still() {
            return raw.to_string();
        }
        let open = raw.find('>').map_or(raw.len(), |i| i + 1);
        let mut out = String::from(&raw[..open]);
        if raw[..open].contains(" ref=") {
            out = with_attribute(&out, "ref", &Area { from: at, to: At::new(at.row + size.0 - 1, at.col + size.1 - 1) }.name());
        }
        let Some(end) = raw.rfind("</") else { return out };
        let text = plain(&raw[open..end]).into_owned();
        push_text(&mut out, &self.formula(&text, sheet).unwrap_or(text));
        out + &raw[end..]
    }

    /// Le ancore di un disegno: righe e colonne da zero.
    fn anchors(&self, xml: &str, sheet: u16) -> String {
        let (mut out, mut at, mut r) = (String::with_capacity(xml.len()), 0, Reader::new(xml));
        while let Some(p) = r.next() {
            let What::Open { tag, empty: false } = p.what else { continue };
            let rows = match tag.local() {
                "row" | "Row" => true,
                "col" | "Column" => false,
                _ => continue,
            };
            let Some(text) = r.next() else { break };
            let What::Text(t) = text.what else { continue };
            let Ok(n) = t.trim().parse::<u32>() else { continue };
            let new = self.shifts(sheet).iter().filter(|s| s.rows == rows).fold(n, |n, s| s.line(n).unwrap_or(s.at));
            out += &xml[at..text.from];
            let _ = write!(out, "{new}");
            at = text.to;
        }
        out + &xml[at..]
    }
}

impl Book {
    /// Il libro è cambiato da quando è stato letto o salvato.
    pub fn changed(&self) -> bool {
        let Some(o) = &self.origin else { return true };
        self.sheets.iter().any(|s| s.touched) || self.tabs != o.tabs || self.names != o.defined || self.tables != o.tables || self.sheets.len() != o.names.len()
    }

    /// Viene da un modello, che non si riscrive.
    pub fn template(&self) -> bool {
        let types = self.origin.as_ref().and_then(|o| o.archive.text("[Content_Types].xml", MOST)).and_then(Result::ok);
        types.is_some_and(|t| t.contains(".template.main+xml") || t.contains(".template.macroEnabled.main"))
    }

    /// Il file `.xlsx`, da salvare.
    pub fn save(&mut self) -> Vec<u8> {
        if self.origin.is_none() {
            // Un libro fatto a mano nasce da uno vuoto.
            let blank = Self::blank(self.tongue, self.now);
            self.origin = blank.origin;
            for (i, s) in self.sheets.iter_mut().enumerate() {
                s.touched = true;
                s.part = blank.sheets.get(i).and_then(|b| b.part.clone());
            }
        }
        let o = self.origin.as_ref().expect("c'è");
        let names: Vec<Rc<str>> = (0..self.sheets.len()).map(|i| o.names.get(i).unwrap_or(&self.sheets[i].name).clone()).collect();
        let drift = Drift { book: self, was: &names };
        let still = drift.still();
        let folder = o.part.rsplit_once('/').map_or("", |p| p.0);
        let mut out = Packer::new();
        let mut texts = Texts { known: o.texts.iter().enumerate().rev().map(|(i, t)| (t.as_ptr(), i)).collect(), fresh: BTreeMap::new(), rows: String::new(), had: o.texts.len(), inline: o.kin("sharedStrings").is_none() };

        // I fogli nuovi, e quelli tolti.
        let mut fresh: Vec<(u16, String)> = Vec::new();
        for &t in self.tabs.iter().filter(|t| self.sheets[**t as usize].part.is_none() && **t as usize >= o.names.len()) {
            fresh.push((t, path(folder, &format!("worksheets/rusty{}.xml", t + 1))));
        }
        let dropped: Vec<&str> = (0..self.sheets.len() as u16).filter(|s| self.gone(*s)).filter_map(|s| self.sheets[s as usize].part.as_deref()).collect();
        // Cosa è ogni parte che va riscritta seguendo gli spostamenti: i disegni e i commenti sanno il loro foglio.
        let mut near: BTreeMap<String, (u16, bool)> = BTreeMap::new();
        for (i, s) in self.sheets.iter().enumerate() {
            let Some(p) = s.part.as_deref().filter(|_| !still) else { continue };
            for l in links(&o.archive, p) {
                match l.kind.as_str() {
                    "drawing" | "vmlDrawing" => near.insert(l.target, (i as u16, true)),
                    "comments" => near.insert(l.target, (i as u16, false)),
                    _ => None,
                };
            }
        }
        let calc = o.kin("calcChain");
        let styles = o.kin("styles").filter(|_| self.styles.looks.len() > self.styles.known);
        let strings = o.kin("sharedStrings");
        for n in o.archive.names() {
            let at = n.trim_start_matches('/');
            let text = || o.archive.text(n, MOST).and_then(Result::ok).unwrap_or_default();
            let sheet = self.sheets.iter().position(|s| s.part.as_deref() == Some(at)).map(|i| i as u16);
            if Some(at) == calc || dropped.iter().any(|d| *d == at || links_of(d) == at) {
                // Excel la rifà da solo.
            } else if at == o.part {
                out.add(n, self.workbook(&text(), o, &fresh, &drift).as_bytes());
            } else if let Some(s) = sheet.filter(|s| self.sheets[*s as usize].touched || !still) {
                out.add(n, self.sheet(&text(), s, &mut texts, o.late, &drift).as_bytes());
            } else if Some(at) == strings {
                // Alla fine, quando si sa cosa c'è da aggiungere.
            } else if Some(at) == styles {
                out.add(n, paint::add(&text(), &self.styles, self.tongue).as_bytes());
            } else if let Some(t) = self.tables.iter().zip(&o.tables).find(|(t, was)| *t.part == *at && (!still || t.area != was.area)) {
                out.add(n, self.table(&text(), t.0, &drift).as_bytes());
            } else if at == "[Content_Types].xml" {
                let lost = |p: &str| dropped.contains(&p) || Some(p) == calc;
                let rows: String = fresh.iter().map(|f| format!("<Override PartName=\"/{}\" ContentType=\"{SHEET}.worksheet+xml\"/>", f.1)).collect();
                let kept = without(&text(), &|t| t.get("PartName").is_some_and(|p| lost(p.trim_start_matches('/'))));
                // Da un modello nasce un libro vero.
                out.add(n, append(&kept, &rows).replace("template.main+xml", "sheet.main+xml").replace("template.macroEnabled.main", "sheet.macroEnabled.main").as_bytes());
            } else if at == links_of(&o.part) {
                let lost: Vec<&str> = o.links.iter().filter(|l| dropped.contains(&l.target.as_str()) || l.kind == "calcChain").map(|l| l.id.as_str()).collect();
                let rows: String = fresh.iter().map(|f| format!("<Relationship Id=\"rusty{}\" Type=\"{RELS}/worksheet\" Target=\"{}\"/>", f.0 + 1, from(folder, &f.1))).collect();
                let kept = without(&text(), &|t| t.get("Id").is_some_and(|i| lost.contains(&&*i)));
                out.add(n, append(&kept, &rows).as_bytes());
            } else if let Some((s, places)) = near.get(at) {
                let x = text();
                out.add(n, if *places { drift.anchors(&x, *s) } else { drift.follow(&x, *s) }.as_bytes());
            } else if !still && at.contains("/charts/") && at.ends_with(".xml") {
                // I grafici chiamano le celle per nome, foglio compreso.
                out.add(n, drift.follow(&text(), u16::MAX - 1).as_bytes());
            } else {
                out.copy(&o.archive, n);
            }
        }
        for (s, part) in &fresh {
            let blank = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"{MAIN}\"><sheetViews><sheetView workbookViewId=\"0\"/></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><sheetData/></worksheet>");
            out.add(part, self.sheet(&blank, *s, &mut texts, o.late, &drift).as_bytes());
        }
        if let Some(part) = strings {
            match texts.rows.is_empty() {
                true => out.copy(&o.archive, part),
                false => {
                    let old = o.archive.text(part, MOST).and_then(Result::ok).unwrap_or_default();
                    // I conti in testa sono facoltativi, e ora sarebbero sbagliati.
                    let old = match root(&old).map(|p| (p.from, p.to)) {
                        Some((a, b)) => {
                            let root = old[a..b].split(' ').filter(|w| !w.starts_with("count=") && !w.starts_with("uniqueCount=")).collect::<Vec<_>>().join(" ");
                            let root = if root.contains('>') { root } else { root + if old[a..b].ends_with("/>") { "/>" } else { ">" } };
                            [&old[..a], &root, &old[b..]].concat()
                        }
                        None => old,
                    };
                    out.add(part, append(&old, &texts.rows).as_bytes());
                }
            }
        }
        out.finish()
    }

    /// Il libro: i fogli nel loro ordine, i nomi, e la richiesta di rifare i conti.
    fn workbook(&self, xml: &str, o: &Origin, fresh: &[(u16, String)], drift: &Drift) -> String {
        let root = root(xml).map_or(0, |p| p.to);
        let Some(end) = xml.rfind("</") else { return xml.to_string() };
        let moved = self.tabs != o.tabs;
        let renamed = !drift.still();
        let mut out = String::from(&xml[..root]);
        let mut named = false;
        let names = |out: &mut String| {
            let rows: String = self.names.iter().enumerate().filter_map(|(i, n)| self.defined_name(n, o.defined.get(i), xml, drift)).collect();
            if !rows.is_empty() {
                let _ = write!(out, "<definedNames>{rows}</definedNames>");
            }
        };
        for (n, x) in children(&xml[root..end]) {
            match n {
                "sheets" if moved || renamed => {
                    let inner = Reader::new(x).next().map_or(0, |p| p.to);
                    let rows = children(&x[inner..x.rfind("</").unwrap_or(inner)]);
                    let mut top = rows.iter().filter_map(|r| head_number(r.1, "sheetId")).max().unwrap_or(0);
                    out += &x[..inner];
                    for &t in &self.tabs {
                        let mut name = String::new();
                        push_text(&mut name, &self.sheets[t as usize].name);
                        match rows.get(t as usize) {
                            Some(r) => out += &with_attribute(r.1, "name", &name),
                            None if fresh.iter().any(|f| f.0 == t) => {
                                top += 1;
                                let _ = write!(out, "<sheet xmlns:r=\"{RELS}\" name=\"{name}\" sheetId=\"{top}\" r:id=\"rusty{}\"/>", t + 1);
                            }
                            None => {}
                        }
                    }
                    out += "</sheets>";
                    if !named && !xml.contains("<definedNames") {
                        names(&mut out);
                        named = true;
                    }
                }
                // Il foglio davanti potrebbe non esserci più.
                "bookViews" if moved => out += &without_attribute(&without_attribute(x, "activeTab"), "firstSheet"),
                "definedNames" if self.names != o.defined || moved || renamed => {
                    names(&mut out);
                    named = true;
                }
                "calcPr" => out += &with_attribute(x, "fullCalcOnLoad", "1"),
                _ => out += x,
            }
        }
        if !xml.contains("<calcPr") {
            // Va dopo i fogli e i nomi, e prima di ciò che qui non c'è quasi mai.
            let at = ["</definedNames>", "</externalReferences>", "</sheets>"].iter().find_map(|m| out.rfind(m).map(|i| i + m.len())).unwrap_or(out.len());
            out.insert_str(at, "<calcPr fullCalcOnLoad=\"1\"/>");
        }
        out + &xml[end..]
    }

    fn defined_name(&self, n: &Name, was: Option<&Name>, xml: &str, drift: &Drift) -> Option<String> {
        if n.sheet.is_some_and(|s| self.gone(s)) {
            return None;
        }
        // Com'era nel file, con tutti i suoi attributi.
        let mut raw = None;
        let mut r = Reader::new(xml);
        while let Some(p) = r.next() {
            let What::Open { tag, empty: false } = p.what else { continue };
            if tag.local() == "definedName" && tag.get("name").is_some_and(|x| *x == *n.name) && tag.number("localSheetId").map(|s| s as u16) == was.and_then(|w| w.sheet) {
                let end = r.close();
                raw = Some((p, &xml[p.from..p.to], &xml[p.to..end]));
                break;
            }
        }
        let place = n.sheet.and_then(|s| self.tabs.iter().position(|t| *t == s));
        let open = match (raw, place) {
            (Some((_, open, _)), Some(i)) => with_attribute(open, "localSheetId", &i.to_string()),
            (Some((_, open, _)), None) => open.to_string(),
            (None, _) => {
                let mut open = String::from("<definedName name=\"");
                push_text(&mut open, &n.name);
                open + "\">"
            }
        };
        let mut out = open;
        match (&n.nodes, raw) {
            (Some(nodes), _) => push_text(&mut out, &self.written(nodes)),
            (None, Some((_, _, rest))) => {
                let old = plain(&rest[..rest.rfind("</").unwrap_or(0)]);
                push_text(&mut out, &drift.formula(&old, u16::MAX - 1).unwrap_or(old.into_owned()));
            }
            _ => return None,
        }
        Some(out + "</definedName>")
    }

    /// Una formula per il file. Un foglio che non c'è più è un riferimento perso.
    fn written(&self, nodes: &[Node]) -> String {
        if nodes.iter().any(|n| matches!(n, Node::Ref(r) if r.sheet != crate::place::Ref::HERE && self.gone(r.sheet))) {
            let fixed: Vec<Node> = nodes.iter().map(|n| if matches!(n, Node::Ref(r) if r.sheet != crate::place::Ref::HERE && self.gone(r.sheet)) { Node::Err(crate::Fault::Ref) } else { n.clone() }).collect();
            return write(&fixed, Tongue::File, self);
        }
        write(nodes, Tongue::File, self)
    }

    fn table(&self, xml: &str, t: &crate::book::Table, drift: &Drift) -> String {
        drift.follow(xml, t.sheet)
    }

    /// Un foglio: le celle scritte da noi, il resto com'era.
    fn sheet<'a>(&'a self, xml: &str, s: u16, texts: &mut Texts<'a>, late: bool, drift: &Drift) -> String {
        let sheet = &self.sheets[s as usize];
        let Some(root) = root(xml) else { return xml.to_string() };
        let end = xml.rfind("</").unwrap_or(xml.len());
        let mut out = String::with_capacity(xml.len() + 1024);
        out += &xml[..root.to];
        let kids = children(&xml[root.to..end]);
        let cols = cols_xml(sheet);
        let merged = if sheet.merged.is_empty() { String::new() } else { format!("<mergeCells count=\"{}\">{}</mergeCells>", sheet.merged.len(), sheet.merged.iter().map(|m| format!("<mergeCell ref=\"{}\"/>", m.name())).collect::<String>()) };
        // Le celle unite vengono dopo questi.
        const BEFORE: [&str; 9] = ["sheetData", "sheetCalcPr", "sheetProtection", "protectedRanges", "scenarios", "autoFilter", "sortState", "dataConsolidate", "customSheetViews"];
        let last = kids.iter().rposition(|k| BEFORE.contains(&k.0)).unwrap_or(0);
        let shifted = !drift.still();
        for (i, (n, x)) in kids.iter().enumerate() {
            match *n {
                "dimension" => {
                    if let Some(u) = sheet.used() {
                        let _ = write!(out, "<dimension ref=\"{}\"/>", u.name());
                    }
                }
                "sheetViews" => out += &views(x, sheet),
                "cols" | "mergeCells" => {}
                "sheetData" => {
                    out += &cols;
                    self.rows(&mut out, s, texts, late, drift);
                }
                _ if shifted => out += &drift.follow(x, s),
                _ => out += x,
            }
            if i == last {
                out += &merged;
            }
        }
        out + &xml[end..]
    }

    fn rows<'a>(&'a self, out: &mut String, s: u16, texts: &mut Texts<'a>, late: bool, drift: &Drift) {
        out.push_str("<sheetData>");
        for r in &self.sheets[s as usize].rows {
            let _ = write!(out, "<row r=\"{}\"", r.at + 1);
            if let Some(s) = r.look.style {
                let _ = write!(out, " s=\"{s}\" customFormat=\"1\"");
            }
            if r.look.size > 0.0 {
                let _ = write!(out, " ht=\"{}\" customHeight=\"1\"", r.look.size);
            }
            levels(out, &r.look);
            if r.cells.is_empty() {
                out.push_str("/>");
                continue;
            }
            out.push('>');
            for c in &r.cells {
                self.cell(out, s, At::new(r.at, c.col), c, texts, late, drift);
            }
            out.push_str("</row>");
        }
        out.push_str("</sheetData>");
    }

    #[allow(clippy::too_many_arguments)]
    fn cell<'a>(&'a self, out: &mut String, sheet: u16, at: At, c: &'a Cell, texts: &mut Texts<'a>, late: bool, drift: &Drift) {
        out.push_str("<c r=\"");
        out.push_str(&name(at));
        out.push('"');
        if c.style != 0 {
            let _ = write!(out, " s=\"{}\"", c.style);
        }
        let kind = match (&c.value, &c.formula) {
            (Value::Text(_), Some(_)) => " t=\"str\"",
            (Value::Text(_), None) => {
                if texts.inline {
                    " t=\"inlineStr\""
                } else {
                    " t=\"s\""
                }
            }
            (Value::Bool(_), _) => " t=\"b\"",
            (Value::Error(_), _) => " t=\"e\"",
            _ => "",
        };
        out.push_str(kind);
        if c.formula.is_none() && c.value == Value::Empty {
            return out.push_str("/>");
        }
        out.push('>');
        if let Some(f) = &c.formula {
            match &f.raw {
                Some(raw) => out.push_str(&drift.kept(raw, f.size, at, sheet)),
                None => {
                    if f.grid {
                        let _ = write!(out, "<f t=\"array\" ref=\"{}\">", name(at));
                    } else {
                        out.push_str("<f>");
                    }
                    push_text(out, &self.written(&f.nodes));
                    out.push_str("</f>");
                }
            }
        }
        match &c.value {
            Value::Empty => {}
            Value::Number(n) => {
                let n = if late && is_date(&self.styles.get(c.style).code) { n - 1462.0 } else { *n };
                // La scrittura più corta che torna allo stesso numero.
                let _ = if n == 0.0 || (1e-5..1e16).contains(&libm::fabs(n)) { write!(out, "<v>{n}</v>") } else { write!(out, "<v>{n:E}</v>") };
            }
            Value::Bool(b) => out.push_str(if *b { "<v>1</v>" } else { "<v>0</v>" }),
            Value::Error(e) => {
                let _ = write!(out, "<v>{}</v>", e.name(Tongue::File));
            }
            Value::Text(t) if c.formula.is_some() => {
                out.push_str("<v>");
                push_text(out, t);
                out.push_str("</v>");
            }
            Value::Text(t) if texts.inline => {
                out.push_str("<is><t xml:space=\"preserve\">");
                push_text(out, t);
                out.push_str("</t></is>");
            }
            Value::Text(t) => {
                let _ = write!(out, "<v>{}</v>", texts.find(t));
            }
        }
        out.push_str("</c>");
    }
}

fn levels(out: &mut String, b: &Band) {
    if b.hidden {
        out.push_str(" hidden=\"1\"");
    }
    if b.level & 7 != 0 {
        let _ = write!(out, " outlineLevel=\"{}\"", b.level & 7);
    }
    if b.level & 128 != 0 {
        out.push_str(" collapsed=\"1\"");
    }
}

fn cols_xml(s: &Sheet) -> String {
    if s.cols.is_empty() {
        return String::new();
    }
    let mut out = String::from("<cols>");
    for c in &s.cols {
        let width = if c.look.size > 0.0 { c.look.size } else { s.width };
        let _ = write!(out, "<col min=\"{}\" max=\"{}\" width=\"{width}\"", c.from as u32 + 1, c.to as u32 + 1);
        if let Some(s) = c.look.style {
            let _ = write!(out, " style=\"{s}\"");
        }
        levels(&mut out, &c.look);
        out.push_str(if c.look.size > 0.0 { " customWidth=\"1\"/>" } else { "/>" });
    }
    out + "</cols>"
}

/// Le viste di un foglio, con le righe ferme di adesso.
fn views(xml: &str, s: &Sheet) -> String {
    let old = Reader::new(xml).find_map(|p| match p.what {
        What::Open { tag, .. } if tag.local() == "pane" => Some((tag.number("ySplit").unwrap_or(0) as u32, tag.number("xSplit").unwrap_or(0) as u16, tag.get("state").is_some_and(|s| s.starts_with("frozen")))),
        _ => None,
    });
    let same = match old {
        Some((y, x, true)) => (y, x) == s.frozen,
        _ => s.frozen == (0, 0),
    };
    if same {
        return xml.to_string();
    }
    let bare = without(xml, &|t| matches!(t.local(), "pane" | "selection" | "pivotSelection"));
    if s.frozen == (0, 0) {
        return bare;
    }
    let (rows, cols) = s.frozen;
    let corner = match (rows, cols) {
        (_, 0) => "bottomLeft",
        (0, _) => "topRight",
        _ => "bottomRight",
    };
    let mut pane = String::from("<pane");
    if cols > 0 {
        let _ = write!(pane, " xSplit=\"{cols}\"");
    }
    if rows > 0 {
        let _ = write!(pane, " ySplit=\"{rows}\"");
    }
    let _ = write!(pane, " topLeftCell=\"{}{}\" activePane=\"{corner}\" state=\"frozen\"/><selection pane=\"{corner}\"/>", column(cols.min(COLS - 1)), rows + 1);
    // Dentro la prima vista, per primo.
    for p in Reader::new(&bare) {
        if let What::Open { tag, empty } = p.what {
            if tag.local() == "sheetView" {
                return if empty { [&bare[..p.to - 2], ">", &pane, "</", tag.name, ">", &bare[p.to..]].concat() } else { [&bare[..p.to], &pane, &bare[p.to..]].concat() };
            }
        }
    }
    bare
}

fn head_number(xml: &str, name: &str) -> Option<i32> {
    match Reader::new(xml).next()?.what {
        What::Open { tag, .. } => tag.number(name),
        _ => None,
    }
}

/// Il primo tag con un attributo cambiato, o aggiunto. `value` è già scritto per l'XML.
fn with_attribute(xml: &str, name: &str, value: &str) -> String {
    let Some(p) = Reader::new(xml).next() else { return xml.to_string() };
    let What::Open { tag, empty } = p.what else { return xml.to_string() };
    if let Some((_, v)) = tag.attributes().find(|a| a.0 == name) {
        let i = v.as_ptr() as usize - xml.as_ptr() as usize;
        return [&xml[..i], value, &xml[i + v.len()..]].concat();
    }
    let at = p.to - if empty { 2 } else { 1 };
    [&xml[..at], " ", name, "=\"", value, "\"", &xml[at..]].concat()
}

/// Tutti i tag senza un attributo.
fn without_attribute(xml: &str, name: &str) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for p in Reader::new(xml) {
        let What::Open { tag, .. } = p.what else { continue };
        if let Some((n, v)) = tag.attributes().find(|a| a.0 == name) {
            let from = n.as_ptr() as usize - xml.as_ptr() as usize;
            out += &xml[at..from];
            at = v.as_ptr() as usize - xml.as_ptr() as usize + v.len() + 1;
        }
    }
    out + &xml[at..]
}
