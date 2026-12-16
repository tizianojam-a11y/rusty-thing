//! Legge i `.docx`.

use crate::{
    Cell, Doc, Origin, Para, Picture, Pin, Sign, Style, Table, Trouble, lists,
    look::{FormPatch, Patch, read_form, read_run},
    package::Package,
    para,
};
use alloc::{borrow::ToOwned, boxed::Box, collections::BTreeMap, string::String, vec, vec::Vec};
use core::ops::Range;
use rusty_zip::{
    Archive,
    xml::{Piece, Reader, Tag, What, plain},
};

pub use crate::package::blank;

/// Il testo di un documento, sciolto. Un romanzo intero sta in 2 MB.
pub const MOST: usize = 6 << 20;
/// Memoria che un documento può chiedere in tutto: l'archivio due volte, perché salvando se ne scrive un altro, e il testo
/// com'è nel file, impaginabile, e riscritto.
const ROOM: usize = 16 << 20;

pub(crate) fn open(bytes: Vec<u8>) -> Result<Doc, Trouble> {
    let size = bytes.len();
    let package = Package::open(Archive::open(bytes)?)?;
    if size * 2 + package.xml.len() * 3 > ROOM {
        return Err(Trouble::Big);
    }
    let mut doc = Doc {
        paras: Vec::new(),
        tables: Vec::new(),
        pictures: Vec::new(),
        inks: vec![crate::Ink::default()],
        shapes: Vec::new(),
        styles: package.styles().map_or_else(|| vec![Style::default()], |x| styles(&x)),
        links: vec![String::new()],
        labels: false,
        lists: package.numbering().map_or(Vec::new(), |x| lists::read(&x)),
        origin: Origin::Text(Default::default()),
        history: Default::default(),
    };
    doc.mold("");
    let body = Body { xml: &package.xml, package: &package, forms: BTreeMap::new(), stack: Vec::new(), mark: 0 };
    let tail = body.read(&mut doc).ok_or(Trouble::Broken)?;
    let mut package = package;
    package.tail = tail;
    doc.origin = Origin::Docx(Box::new(package));
    doc.renumber();
    doc.history.news.clear();
    Ok(doc)
}

/// Gli stili, ognuno sommato a quelli su cui si basa. Il primo è quello normale.
fn styles(xml: &str) -> Vec<Style> {
    let (mut base, mut all, mut on): (Style, Vec<Style>, Vec<Option<String>>) = (Style::default(), Vec::new(), Vec::new());
    let mut normal = None;
    let mut r = Reader::new(xml);
    while let Some(p) = r.next() {
        let What::Open { tag, empty: false } = p.what else { continue };
        match tag.local() {
            "rPrDefault" | "pPrDefault" => {
                let (run, form) = inside(xml, &mut r);
                (base.run, base.form) = (base.run.with(&run), base.form.with(&form));
            }
            "style" => {
                let kind = tag.get("type").unwrap_or("paragraph".into()).into_owned();
                let mut s = Style { id: tag.get("styleId").unwrap_or_default().into_owned(), letters: kind == "character", ..Style::default() };
                let mut under = None;
                for q in r.clone().inside() {
                    let What::Open { tag, .. } = q.what else { continue };
                    match tag.local() {
                        "name" if s.name.is_empty() => s.name = tag.get("val").unwrap_or_default().to_lowercase(),
                        "basedOn" => under = tag.get("val").map(|v| v.into_owned()),
                        _ => {}
                    }
                }
                (s.run, s.form) = inside(xml, &mut r);
                if matches!(kind.as_str(), "paragraph" | "character") {
                    if kind == "paragraph" && matches!(tag.get("default").as_deref(), Some("1" | "true" | "on")) {
                        normal = Some(all.len());
                    }
                    all.push(s);
                    on.push(under);
                }
            }
            _ => {}
        }
    }
    // Da ognuno si scende fino in fondo; chi si basa su sé stesso si ferma presto.
    let sum = |i: usize| {
        let (mut chain, mut at) = (vec![i], i);
        while let Some(next) = on[at].as_ref().and_then(|id| all.iter().position(|s| s.id == *id && s.letters == all[i].letters))
            && chain.len() < 12
        {
            chain.push(next);
            at = next;
        }
        let from = if all[i].letters { Style::default() } else { base.clone() };
        chain.iter().rev().fold(from, |s, n| Style { run: s.run.with(&all[*n].run), form: s.form.with(&all[*n].form), ..s })
    };
    let sums: Vec<Style> = (0..all.len()).map(sum).collect();
    for (s, sum) in all.iter_mut().zip(sums) {
        (s.run, s.form) = (sum.run, sum.form);
    }
    match normal.or_else(|| all.iter().position(|s| !s.letters && s.name == "normal")) {
        Some(n) => all.swap(0, n),
        None => all.insert(0, base),
    }
    all
}

/// Le proprietà di lettere e paragrafi dentro a un elemento aperto.
fn inside(xml: &str, r: &mut Reader) -> (Patch, FormPatch) {
    let (mut run, mut form) = (Patch::default(), FormPatch::default());
    let mut deep = 1;
    while deep > 0
        && let Some(p) = r.next()
    {
        match p.what {
            What::Close(_) => deep -= 1,
            What::Open { tag, empty: false } => match tag.local() {
                "rPr" => run = read_run(&xml[inner(r)]).0,
                "pPr" => form = read_form(&xml[inner(r)]).0,
                // Le parti di una tabella hanno i loro aspetti, che non sono di questo stile.
                "tblStylePr" | "tblPr" | "trPr" | "tcPr" => _ = r.close(),
                _ => deep += 1,
            },
            _ => {}
        }
    }
    (run, form)
}

/// Dopo un `Open`, i byte di ciò che contiene; e si va oltre.
fn inner(r: &mut Reader) -> Range<usize> {
    let from = r.at();
    let to = r.clone().inside().last().map_or(from, |p| p.to);
    r.close();
    from..to
}

struct Level {
    table: u16,
    row: u16,
    column: u16,
    span: u16,
}

struct Body<'a> {
    xml: &'a str,
    package: &'a Package,
    /// Le forme già viste: nel documento se ne ripetono poche migliaia di volte.
    forms: BTreeMap<&'a str, u16>,
    stack: Vec<Level>,
    /// Da qui in poi nessun paragrafo se n'è ancora preso cura.
    mark: usize,
}

impl<'a> Body<'a> {
    /// Legge tutto, e dice che cosa resta dopo l'ultimo paragrafo.
    fn read(mut self, doc: &mut Doc) -> Option<Range<u32>> {
        let mut r = Reader::new(self.xml);
        r.by_ref().find(|p| matches!(p.what, What::Open { tag, empty: false } if tag.local() == "body"))?;
        let mut end = None;
        while let Some(p) = r.next() {
            let (tag, empty) = match p.what {
                What::Close(name) => {
                    match rusty_zip::xml::local(name) {
                        "tbl" => _ = self.stack.pop(),
                        "tr" => {
                            if let Some(l) = self.stack.last_mut() {
                                (l.row, l.column, l.span) = (l.row.saturating_add(1), 0, 1);
                            }
                        }
                        "tc" => {
                            if let Some(l) = self.stack.last_mut() {
                                l.column = l.column.saturating_add(l.span);
                                l.span = 1;
                            }
                        }
                        "body" => {
                            end = Some(p.from);
                            break;
                        }
                        _ => {}
                    }
                    continue;
                }
                What::Open { tag, empty } => (tag, empty),
                _ => continue,
            };
            match tag.local() {
                "p" => {
                    self.para(doc, p, &mut r, empty);
                }
                "tbl" if !empty => {
                    let lines = self.frame(&r);
                    doc.tables.push(Table { lines, ..Table::default() });
                    self.stack.push(Level { table: doc.tables.len() as u16 - 1, row: 0, column: 0, span: 1 });
                }
                "gridCol" => {
                    if let (Some(l), Some(w)) = (self.stack.last(), tag.number("w")) {
                        doc.tables[l.table as usize].columns.push(w.max(0) as u32);
                    }
                }
                "gridSpan" => {
                    if let (Some(l), Some(n)) = (self.stack.last_mut(), tag.number("val")) {
                        l.span = n.clamp(1, 64) as u16;
                    }
                }
                // Dentro non ci sono paragrafi del documento.
                "sectPr" | "tblPrEx" | "trPr" | "sdtPr" | "AlternateContent" | "del" | "moveFrom" if !empty => _ = r.close(),
                _ => {}
            }
        }
        // Un corpo senza paragrafi non è ammesso, ma qualcuno lo scrive: si comincia con uno vuoto, al suo posto.
        let end = end?;
        if doc.paras.is_empty() {
            let at = self.xml[..end].rfind("<w:sectPr").filter(|i| *i > self.mark).unwrap_or(end);
            doc.paras.push(Para { before: self.mark as u32..at as u32, ..Para::default() });
            self.mark = at;
        }
        Some(self.mark as u32..self.xml.len() as u32)
    }

    /// Se una tabella ha le righe: sue, o del suo stile.
    fn frame(&self, r: &Reader<'a>) -> bool {
        for p in r.clone().inside() {
            let What::Open { tag, .. } = p.what else { continue };
            match tag.local() {
                "tblStyle" => return tag.get("val").is_some_and(|v| v != "TableNormal"),
                "top" | "insideH" | "insideV" if !matches!(tag.get("val").as_deref(), Some("nil" | "none")) => return true,
                "tr" => return false,
                _ => {}
            }
        }
        false
    }

    /// Ciò che sta fra due paragrafi e non conta: lo si tiene col paragrafo dopo.
    fn light(&self, between: Range<usize>) -> bool {
        Reader::new(&self.xml[between]).all(|p| match p.what {
            What::Open { tag, empty } => empty && matches!(tag.local(), "bookmarkStart" | "bookmarkEnd" | "proofErr" | "permStart" | "permEnd" | "commentRangeStart" | "commentRangeEnd"),
            What::Text(t) => t.trim().is_empty(),
            _ => false,
        })
    }

    fn para(&mut self, doc: &mut Doc, open: Piece<'a>, r: &mut Reader<'a>, empty: bool) {
        let between = self.mark..open.from;
        // Le tabelle dentro alle tabelle si leggono come testo della cella che le contiene.
        let cell = self.stack.first().map(|l| Cell { table: l.table, row: l.row, column: l.column, span: l.span });
        let mut p = Para { cell, ..Para::default() };
        let mut from = between.start;
        if self.light(between.clone()) && !doc.paras.is_empty() {
            let raw = self.xml[between].trim();
            if !raw.is_empty() {
                p.pins.push(Pin { at: 0, sign: Sign::Quiet, link: 0, raw: raw.to_owned() });
            }
        } else {
            p.before = from as u32..open.from as u32;
            from = open.from;
        }
        if !empty {
            let mut story = Story { xml: self.xml, package: self.package, doc, p: &mut p, kinds: &mut self.forms };
            story.read(r.inside(), 0);
        }
        // Una posizione fuori posto non deve esserci: i tratti coprono il testo.
        debug_assert_eq!(p.runs.iter().map(|r| r.len as usize).sum::<usize>(), p.text.len());
        p.source = Some(from as u32..r.at() as u32);
        self.mark = r.at();
        doc.paras.push(p);
    }
}

struct Story<'a, 'b> {
    xml: &'a str,
    package: &'a Package,
    doc: &'b mut Doc,
    p: &'b mut Para,
    kinds: &'b mut BTreeMap<&'a str, u16>,
}

impl<'a> Story<'a, '_> {
    fn pin(&mut self, sign: Sign, link: u16, raw: String) {
        let at = self.p.text.len() as u32;
        match self.p.pins.last_mut() {
            Some(last) if last.at == at && last.link == link && last.sign == Sign::Quiet && sign == Sign::Quiet => last.raw.push_str(&raw),
            _ => self.p.pins.push(Pin { at, sign, link, raw }),
        }
    }

    fn push(&mut self, text: &str, kind: u16, link: u16) {
        let p = &mut *self.p;
        p.text.push_str(text);
        match p.runs.last_mut() {
            Some(r) if r.kind == kind && r.link == link => r.len += text.len() as u32,
            _ if text.is_empty() => {}
            _ => p.runs.push(para::Run { len: text.len() as u32, kind, link }),
        }
    }

    fn read(&mut self, mut r: Reader<'a>, link: u16) {
        while let Some(p) = r.next() {
            let What::Open { tag, empty } = p.what else { continue };
            match tag.local() {
                "pPr" if !empty => {
                    let raw = &self.xml[inner(&mut r)];
                    self.p.form = match self.kinds.get(raw) {
                        Some(n) => *n,
                        None => {
                            let n = self.doc.mold(raw);
                            self.kinds.insert(raw, n);
                            n
                        }
                    };
                }
                "r" if !empty => self.run(r.inside(), link),
                "hyperlink" if !empty => {
                    let raw = &self.xml[p.from..p.to];
                    let n = match self.doc.links.iter().position(|l| l == raw) {
                        Some(n) => n,
                        None => {
                            self.doc.links.push(raw.to_owned());
                            self.doc.links.len() - 1
                        }
                    };
                    self.read(r.inside(), n.min(u16::MAX as usize) as u16);
                }
                // Il testo che contengono è testo come l'altro. Se il paragrafo cambia, la modifica in sospeso vale accettata.
                "ins" | "moveTo" | "smartTag" | "sdt" | "sdtContent" | "customXml" | "fldSimple" | "dir" | "bdo" if !empty => self.read(r.inside(), link),
                "proofErr" | "pPr" | "r" => {}
                "sdtPr" | "sdtEndPr" | "customXmlPr" | "smartTagPr" => {
                    if !empty {
                        r.close();
                    }
                }
                name => {
                    let to = if empty { p.to } else { r.close() };
                    let sign = if name.starts_with("oMath") { Sign::Strange } else { Sign::Quiet };
                    self.pin(sign, link, self.xml[p.from..to].to_owned());
                }
            }
        }
    }

    fn run(&mut self, mut r: Reader<'a>, link: u16) {
        let (mut raw, mut kind) = ("", 0);
        while let Some(p) = r.next() {
            let What::Open { tag, empty } = p.what else { continue };
            match tag.local() {
                "rPr" if !empty => {
                    raw = &self.xml[inner(&mut r)];
                    kind = self.doc.ink(raw);
                }
                "t" if !empty => {
                    for q in r.inside() {
                        match q.what {
                            What::Text(t) => self.push(&plain(t).replace(['\r', '\n'], " "), kind, link),
                            What::Raw(t) => self.push(t, kind, link),
                            _ => {}
                        }
                    }
                }
                "tab" | "ptab" => self.push("\t", kind, link),
                "cr" => self.push("\n", kind, link),
                "br" if !matches!(tag.get("type").as_deref(), Some("page" | "column")) => self.push("\n", kind, link),
                "noBreakHyphen" => self.push("\u{2011}", kind, link),
                "softHyphen" => self.push("\u{AD}", kind, link),
                "lastRenderedPageBreak" | "rPr" | "t" => {
                    if !empty {
                        r.close();
                    }
                }
                name => {
                    let to = if empty { p.to } else { r.close() };
                    let it = &self.xml[p.from..to];
                    let sign = match name {
                        "br" => Sign::Page,
                        "drawing" | "pict" | "object" | "AlternateContent" => self.picture(it),
                        "footnoteReference" | "endnoteReference" | "sym" => Sign::Strange,
                        _ => Sign::Quiet,
                    };
                    let mut whole = String::with_capacity(raw.len() + it.len() + 40);
                    whole.push_str("<w:r>");
                    if !raw.is_empty() {
                        whole.push_str("<w:rPr>");
                        whole.push_str(raw);
                        whole.push_str("</w:rPr>");
                    }
                    whole.push_str(it);
                    whole.push_str("</w:r>");
                    self.pin(sign, link, whole);
                }
            }
        }
    }

    /// Un disegno: se dentro c'è un'immagine di quelle che sappiamo leggere, quale e quanto è grande.
    fn picture(&mut self, xml: &str) -> Sign {
        let (mut size, mut part) = ((0, 0), None);
        for p in Reader::new(xml) {
            let What::Open { tag, .. } = p.what else { continue };
            let emu = |n| tag.number(n).unwrap_or(0).max(0) as u32 / 635;
            match tag.local() {
                "extent" if size == (0, 0) => size = (emu("cx"), emu("cy")),
                "blip" => part = part.or_else(|| self.package.part(tag.get("embed")?.as_ref())),
                "imagedata" => part = part.or_else(|| self.package.part(tag.get("id")?.as_ref())),
                "shape" if size == (0, 0) => size = css(&tag),
                _ => {}
            }
        }
        let Some(part) = part else { return Sign::Strange };
        self.doc.pictures.push(Picture { part, width: size.0, height: size.1 });
        Sign::Picture(self.doc.pictures.len() as u16 - 1)
    }
}

/// Le misure di un disegno alla vecchia maniera: `style="width:200pt;height:100pt"`.
fn css(tag: &Tag) -> (u32, u32) {
    let style = tag.get("style").unwrap_or_default();
    let size = |name: &str| {
        let v = style.split(';').find_map(|p| p.split_once(':').filter(|p| p.0.trim() == name))?.1.trim();
        let digits = v.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let n = digits.split('.').next()?.parse::<u32>().ok()?;
        Some(match &v[digits.len()..] {
            "in" => n * 1440,
            "px" => n * 15,
            _ => n * 20,
        })
    };
    (size("width").unwrap_or(0), size("height").unwrap_or(0))
}
