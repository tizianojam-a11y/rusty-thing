//! Le parti di un `.docx`: si trovano, e salvando si riscrivono solo quelle che cambiano.

use crate::{Doc, FormPatch, Kind, Para, Patch, Style, Trouble, docx::MOST, lists, look::{read_form, read_run}};
use alloc::{
    borrow::ToOwned,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::ops::Range;
use rusty_zip::{
    Archive, Packer,
    xml::{Reader, What, children, push_text},
};

pub(crate) struct Package {
    pub archive: Archive,
    /// Il documento vero e proprio, com'è nel file, e come si chiama.
    pub xml: String,
    part: String,
    /// Ciò che viene dopo l'ultimo paragrafo.
    pub tail: Range<u32>,
    /// Da cosa si va a cosa: nome, tipo, destinazione, se è fuori dal file.
    links: Vec<(String, String, String, bool)>,
    /// Gli stili e gli elenchi che il documento non aveva.
    pub styles: Vec<Kind>,
    pub lists: Vec<(u32, bool)>,
}

const SPACE: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// I collegamenti di una parte.
fn rels(archive: &Archive, part: &str) -> Vec<(String, String, String, bool)> {
    let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
    let Some(Ok(xml)) = archive.text(&format!("{folder}/_rels/{name}.rels"), MOST) else { return Vec::new() };
    Reader::new(&xml)
        .filter_map(|p| {
            let What::Open { tag, .. } = p.what else { return None };
            let target = tag.get("Target")?.into_owned();
            let out = tag.get("TargetMode").is_some_and(|m| m == "External");
            Some((tag.get("Id")?.into_owned(), tag.get("Type")?.into_owned(), if out { target } else { path(folder, &target) }, out))
        })
        .collect()
}

/// Dove porta un percorso scritto in una parte della cartella `folder`.
fn path(folder: &str, target: &str) -> String {
    let full = if target.starts_with('/') { target.to_owned() } else { format!("{folder}/{target}") };
    let mut steps = Vec::new();
    for s in full.split('/') {
        match s {
            "" | "." => {}
            ".." => _ = steps.pop(),
            s => steps.push(s),
        }
    }
    steps.join("/")
}

impl Package {
    pub fn open(archive: Archive) -> Result<Self, Trouble> {
        let part = rels(&archive, "").into_iter().find(|r| r.1.ends_with("/officeDocument")).map_or("word/document.xml".into(), |r| r.2);
        let xml = archive.text(&part, MOST).ok_or(Trouble::Not)??;
        // Un foglio di calcolo è fatto allo stesso modo, ma non è un documento di testo.
        if !Reader::new(&xml).find_map(|p| if let What::Open { tag, .. } = p.what { Some(tag.local() == "document") } else { None }).unwrap_or(false) {
            return Err(Trouble::Not);
        }
        let links = rels(&archive, &part);
        Ok(Self { archive, xml, part, tail: 0..0, links, styles: Vec::new(), lists: Vec::new() })
    }

    fn kin(&self, kind: &str) -> Option<&str> {
        self.links.iter().find(|r| r.1.rsplit('/').next() == Some(kind)).map(|r| r.2.as_str())
    }

    fn read(&self, kind: &str) -> Option<String> {
        self.archive.text(self.kin(kind)?, MOST)?.ok()
    }

    pub fn styles(&self) -> Option<String> {
        self.read("styles")
    }

    pub fn numbering(&self) -> Option<String> {
        self.read("numbering")
    }

    /// Il nome della parte a cui porta un collegamento.
    pub fn part(&self, id: &str) -> Option<String> {
        self.links.iter().find(|r| r.0 == id && !r.3).map(|r| r.2.clone())
    }

    /// Dove porta un `<w:hyperlink>`, se è fuori dal documento.
    pub fn target(&self, tag: &str) -> Option<String> {
        let What::Open { tag, .. } = Reader::new(tag).next()?.what else { return None };
        let id = tag.get("id")?;
        self.links.iter().find(|r| r.0 == id && r.3).map(|r| r.2.clone())
    }

    /// Viene da un modello, che non si riscrive.
    pub fn template(&self) -> bool {
        self.archive.text("[Content_Types].xml", MOST).and_then(Result::ok).is_some_and(|t| t.contains(".template.main+xml"))
    }

    pub fn save(&self, doc: &Doc) -> Vec<u8> {
        let mut out = Packer::new();
        let (styles, numbering) = (self.new_styles(), self.new_numbering());
        // Le parti che si aggiungono vanno dichiarate.
        let mut fresh: Vec<(&str, &str, &str)> = Vec::new();
        if styles.is_some() && self.kin("styles").is_none() {
            fresh.push(("styles", "rustyStyles", "styles"));
        }
        if numbering.is_some() && self.kin("numbering").is_none() {
            fresh.push(("numbering", "rustyNumbering", "numbering"));
        }
        let (folder, name) = self.part.rsplit_once('/').unwrap_or(("", &self.part));
        let kin = |kind: &str| self.kin(kind).map_or_else(|| path(folder, &format!("{kind}.xml")), |k| k.to_owned());
        let rels = path(folder, &format!("_rels/{name}.rels"));
        let (styles_at, numbering_at) = (kin("styles"), kin("numbering"));
        for n in self.archive.names() {
            let at = n.trim_start_matches('/');
            let text = || self.archive.text(n, MOST).and_then(Result::ok).unwrap_or_default();
            if at.eq_ignore_ascii_case(&self.part) {
                out.add(n, self.document(doc).as_bytes());
            } else if let Some(s) = styles.as_ref().filter(|_| at.eq_ignore_ascii_case(&styles_at)) {
                out.add(n, s.as_bytes());
            } else if let Some(s) = numbering.as_ref().filter(|_| at.eq_ignore_ascii_case(&numbering_at)) {
                out.add(n, s.as_bytes());
            } else if at == "[Content_Types].xml" {
                let rows: String = fresh
                    .iter()
                    .map(|f| {
                        let part = path(folder, &format!("{}.xml", f.0));
                        format!("<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{}+xml\"/>", f.2)
                    })
                    .collect();
                // Da un modello nasce un documento vero.
                out.add(n, before(&text(), "</Types>", &rows).replace("template.main+xml", "document.main+xml").as_bytes());
            } else if at.eq_ignore_ascii_case(&rels) && !fresh.is_empty() {
                out.add(n, before(&text(), "</Relationships>", &ties(&fresh)).as_bytes());
            } else {
                out.copy(&self.archive, n);
            }
        }
        if !fresh.is_empty() && !self.archive.has(&rels) {
            let all = format!("{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>", ties(&fresh));
            out.add(&rels, all.as_bytes());
        }
        for (part, text) in [(styles_at, styles), (numbering_at, numbering)] {
            if let Some(t) = text.filter(|_| !self.archive.has(&part)) {
                out.add(&part, t.as_bytes());
            }
        }
        out.finish()
    }

    /// Il documento: i paragrafi uguali com'erano, gli altri scritti da noi.
    fn document(&self, doc: &Doc) -> String {
        let cut = |r: &Range<u32>| &self.xml[r.start as usize..r.end as usize];
        let mut out = String::with_capacity(self.xml.len() + 4096);
        // `w:` deve voler dire la stessa cosa anche dove il documento lo chiama in un altro modo.
        let space = if self.xml.contains("xmlns:w=") { String::new() } else { format!(" xmlns:w=\"{SPACE}\"") };
        for p in &doc.paras {
            out.push_str(cut(&p.before));
            match &p.source {
                Some(s) => out.push_str(cut(s)),
                None => paragraph(&mut out, doc, p, &space),
            }
        }
        out.push_str(cut(&self.tail));
        out
    }

    fn new_styles(&self) -> Option<String> {
        if self.styles.is_empty() {
            return None;
        }
        let old = self.styles().unwrap_or_else(|| format!("{HEAD}<w:styles xmlns:w=\"{SPACE}\"></w:styles>"));
        let rows: String = self.styles.iter().map(|k| style_xml(*k, &id(&old, *k))).collect();
        Some(closing(&old, "styles", &rows))
    }

    fn new_numbering(&self) -> Option<String> {
        if self.lists.is_empty() {
            return None;
        }
        let old = self.numbering().unwrap_or_else(|| format!("{HEAD}<w:numbering xmlns:w=\"{SPACE}\"></w:numbering>"));
        // Prima tutti i modelli, poi tutti gli elenchi: il formato vuole così.
        let (mut first, mut last, mut top) = (None, None, 0);
        let mut r = Reader::new(&old);
        while let Some(p) = r.next() {
            let What::Open { tag, empty } = p.what else { continue };
            match tag.local() {
                "abstractNum" => {
                    top = top.max(tag.number("abstractNumId").unwrap_or(0) + 1);
                    if !empty {
                        r.close();
                    }
                }
                "num" => {
                    first = first.or(Some(p.from));
                    last = Some(if empty { p.to } else { r.close() });
                }
                "numIdMacAtCleanup" => first = first.or(Some(p.from)),
                _ => {}
            }
        }
        let top = top.max(0) as u32;
        let mut models = String::new();
        for ordered in [false, true] {
            if self.lists.iter().any(|l| l.1 == ordered) {
                models += &lists::model(top + ordered as u32, ordered);
            }
        }
        let numbers: String = self.lists.iter().map(|l| lists::number(l.0, top + l.1 as u32, l.1)).collect();
        Some(match (first, last) {
            (Some(f), Some(l)) => [&old[..f], &models, &old[f..l], &numbers, &old[l..]].concat(),
            (Some(f), None) => [&old[..f], &models, &numbers, &old[f..]].concat(),
            _ => closing(&old, "numbering", &(models + &numbers)),
        })
    }
}

fn ties(fresh: &[(&str, &str, &str)]) -> String {
    fresh.iter().map(|f| format!("<Relationship Id=\"{}\" Type=\"{RELS}/{}\" Target=\"{}.xml\"/>", f.1, f.0, f.0)).collect()
}

/// Mette `new` prima dell'ultimo `mark`.
fn before(text: &str, mark: &str, new: &str) -> String {
    let at = text.rfind(mark).unwrap_or(text.len());
    [&text[..at], new, &text[at..]].concat()
}

/// Mette `new` in fondo all'elemento `name`, con il prefisso che ha. Uno vuoto si apre.
fn closing(text: &str, name: &str, new: &str) -> String {
    let space = if text.contains("xmlns:w=") { String::new() } else { format!(" xmlns:w=\"{SPACE}\"") };
    // Se là `w:` non c'è, lo si dice su ognuno dei nostri.
    let new = match space.is_empty() {
        true => new.to_owned(),
        false => children(new).iter().flat_map(|c| c.1.split_once(' ').map(|(name, rest)| [name, &space, " ", rest])).flatten().collect(),
    };
    for p in Reader::new(text) {
        match p.what {
            What::Open { tag, empty: true } if tag.local() == name => {
                let full = tag.name;
                return [&text[..p.to - 2], ">", &new, "</", full, ">", &text[p.to..]].concat();
            }
            What::Close(n) if rusty_zip::xml::local(n) == name => return [&text[..p.from], &new, &text[p.from..]].concat(),
            _ => {}
        }
    }
    text.to_owned()
}

/// Un paragrafo scritto da noi.
fn paragraph(out: &mut String, doc: &Doc, p: &Para, space: &str) {
    out.push_str("<w:p");
    out.push_str(space);
    out.push('>');
    let shape = &doc.shapes[p.form as usize].raw;
    if !shape.is_empty() {
        out.push_str("<w:pPr>");
        out.push_str(shape);
        out.push_str("</w:pPr>");
    }
    let mut pins: Vec<&crate::Pin> = p.pins.iter().collect();
    pins.sort_by_key(|x| x.at);
    let mut pins = pins.into_iter().peekable();
    let mut link = 0;
    let mut enter = |out: &mut String, to: u16| {
        if to != link {
            if link != 0 {
                out.push_str("</w:hyperlink>");
            }
            if to != 0 {
                out.push_str(&hyperlink(&doc.links[to as usize]));
            }
            link = to;
        }
    };
    for (range, run) in p.stretches() {
        let mut at = range.start;
        while at < range.end {
            while let Some(x) = pins.next_if(|x| x.at as usize <= at) {
                enter(out, x.link);
                out.push_str(&x.raw);
            }
            enter(out, run.link);
            let to = pins.peek().map_or(range.end, |x| (x.at as usize).min(range.end));
            letters(out, &p.text[at..to], &doc.inks[run.kind as usize].raw);
            at = to;
        }
    }
    for x in pins {
        enter(out, x.link);
        out.push_str(&x.raw);
    }
    enter(out, 0);
    out.push_str("</w:p>");
}

/// Il tag d'apertura com'era, ma col nome che chiudiamo noi.
fn hyperlink(raw: &str) -> String {
    match raw.find(|c: char| c.is_ascii_whitespace() || c == '>') {
        Some(i) => format!("<w:hyperlink{}", &raw[i..]),
        None => "<w:hyperlink>".into(),
    }
}

fn letters(out: &mut String, text: &str, raw: &str) {
    out.push_str("<w:r>");
    if !raw.is_empty() {
        out.push_str("<w:rPr>");
        out.push_str(raw);
        out.push_str("</w:rPr>");
    }
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(['\t', '\n', '\u{2011}', '\u{AD}']).unwrap_or(rest.len());
        if end > 0 {
            out.push_str("<w:t xml:space=\"preserve\">");
            push_text(out, &rest[..end]);
            out.push_str("</w:t>");
        }
        rest = &rest[end..];
        if let Some(c) = rest.chars().next() {
            out.push_str(match c {
                '\t' => "<w:tab/>",
                '\n' => "<w:br/>",
                '\u{AD}' => "<w:softHyphen/>",
                _ => "<w:noBreakHyphen/>",
            });
            rest = &rest[c.len_utf8()..];
        }
    }
    out.push_str("</w:r>");
}

/// Il nostro modo di fare uno stile: `<w:pPr>` e `<w:rPr>`.
fn looks(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Text => ("", ""),
        Kind::Title => (
            "<w:keepNext/><w:spacing w:before=\"0\" w:after=\"240\" w:line=\"240\" w:lineRule=\"auto\"/><w:contextualSpacing/>",
            "<w:b/><w:sz w:val=\"52\"/><w:szCs w:val=\"52\"/>",
        ),
        Kind::Head1 => (
            "<w:keepNext/><w:keepLines/><w:spacing w:before=\"360\" w:after=\"120\" w:line=\"240\" w:lineRule=\"auto\"/><w:outlineLvl w:val=\"0\"/>",
            "<w:b/><w:color w:val=\"B8441C\"/><w:sz w:val=\"36\"/><w:szCs w:val=\"36\"/>",
        ),
        Kind::Head2 => (
            "<w:keepNext/><w:keepLines/><w:spacing w:before=\"280\" w:after=\"80\" w:line=\"240\" w:lineRule=\"auto\"/><w:outlineLvl w:val=\"1\"/>",
            "<w:b/><w:color w:val=\"B8441C\"/><w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/>",
        ),
        Kind::Head3 => (
            "<w:keepNext/><w:keepLines/><w:spacing w:before=\"200\" w:after=\"60\" w:line=\"240\" w:lineRule=\"auto\"/><w:outlineLvl w:val=\"2\"/>",
            "<w:b/><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/>",
        ),
        Kind::Quote => ("<w:spacing w:before=\"120\" w:after=\"160\"/><w:ind w:left=\"720\" w:right=\"720\"/>", "<w:i/><w:color w:val=\"595959\"/>"),
    }
}

/// L'identificatore di uno stile nuovo: quello di sempre, se nel documento non ce l'ha già un altro.
fn id(styles: &str, kind: Kind) -> String {
    let usual = match kind {
        Kind::Text => "Normal",
        Kind::Title => "Title",
        Kind::Head1 => "Heading1",
        Kind::Head2 => "Heading2",
        Kind::Head3 => "Heading3",
        Kind::Quote => "Quote",
    };
    if styles.contains(&format!("\"{usual}\"")) { format!("Rusty{usual}") } else { usual.to_string() }
}

fn style_xml(kind: Kind, id: &str) -> String {
    let (form, run) = looks(kind);
    let name = match kind {
        Kind::Title => "Title",
        Kind::Quote => "Quote",
        _ => kind.name(),
    };
    format!("<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:qFormat/><w:pPr>{form}</w:pPr><w:rPr>{run}</w:rPr></w:style>")
}

impl Doc {
    /// L'identificatore dello stile di un certo tipo, che si aggiunge se il documento non ce l'ha.
    pub(crate) fn style_for(&mut self, kind: Kind) -> String {
        if let Some(s) = self.styles.iter().find(|s| !s.letters && s.name == kind.name()) {
            return s.id.clone();
        }
        let crate::Origin::Docx(p) = &mut self.origin else { return String::new() };
        let id = id(&p.styles().unwrap_or_default(), kind);
        p.styles.push(kind);
        let (form, run) = looks(kind);
        let (run, form): (Patch, FormPatch) = (read_run(run).0, read_form(form).0);
        let base = self.styles[0].clone();
        self.styles.push(Style { id: id.clone(), name: kind.name().into(), letters: false, run: base.run.with(&run), form: base.form.with(&form) });
        id
    }
}

/// Un documento vuoto, A4.
pub fn blank() -> Vec<u8> {
    let mut p = Packer::new();
    let types = format!(
        "{HEAD}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>"
    );
    let rel = |id: &str, kind: &str, target: &str| {
        format!("{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"{id}\" Type=\"{RELS}/{kind}\" Target=\"{target}\"/></Relationships>")
    };
    let kinds = [Kind::Title, Kind::Head1, Kind::Head2, Kind::Head3, Kind::Quote];
    let styles = format!(
        "{HEAD}<w:styles xmlns:w=\"{SPACE}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"Calibri\" w:cs=\"Calibri\"/>\
         <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"264\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>{}</w:styles>",
        kinds.iter().map(|k| style_xml(*k, &id("", *k)).replace("<w:qFormat/>", "<w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>")).collect::<String>()
    );
    let document = format!(
        "{HEAD}<w:document xmlns:w=\"{SPACE}\" xmlns:r=\"{RELS}\"><w:body><w:p/><w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    p.add("[Content_Types].xml", types.as_bytes());
    p.add("_rels/.rels", rel("rId1", "officeDocument", "word/document.xml").as_bytes());
    p.add("word/document.xml", document.as_bytes());
    p.add("word/_rels/document.xml.rels", rel("rId1", "styles", "styles.xml").as_bytes());
    p.add("word/styles.xml", styles.as_bytes());
    p.finish()
}
