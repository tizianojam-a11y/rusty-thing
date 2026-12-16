//! Una lettera in HTML ridotta a ciò che si legge: paragrafi, titoli, elenchi, grassetto, corsivo, collegamenti.
//!
//! Tutto il resto si butta: colori, tabelle (le celle diventano righe), programmi, stili. Le immagini non si scaricano mai:
//! chi le manda saprebbe che e quando la lettera è stata aperta.

use alloc::{string::String, vec::Vec};

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    /// Dove porta, se è un collegamento: un indice in [`Page::links`].
    pub link: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Shape {
    #[default]
    Plain,
    Title,
    /// Una voce di elenco.
    Item,
    /// Una riga che divide.
    Rule,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Block {
    pub shape: Shape,
    /// Quante volte è una citazione di una citazione.
    pub quote: u8,
    pub runs: Vec<Run>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Page {
    pub blocks: Vec<Block>,
    pub links: Vec<String>,
}

impl Page {
    /// Solo il testo, una riga per blocco, con `>` davanti alle citazioni.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for b in &self.blocks {
            out.extend(core::iter::repeat_n("> ", b.quote as usize));
            match b.shape {
                Shape::Item => out.push_str("• "),
                Shape::Rule => out.push_str("———"),
                _ => {}
            }
            out.extend(b.runs.iter().map(|r| &*r.text));
            out.push('\n');
        }
        out
    }
}

/// Byte oltre i quali non si legge: una lettera così lunga è una pubblicità.
const MOST: usize = 1 << 20;
/// Blocchi oltre i quali ci si ferma.
const BLOCKS: usize = 4000;

#[derive(Default)]
struct Maker {
    page: Page,
    now: Block,
    bold: u32,
    italic: u32,
    quote: u8,
    link: Option<u16>,
    /// Elemento di cui si salta il contenuto, fino alla sua fine.
    skip: Option<String>,
    pre: u32,
    /// C'è uno spazio da mettere prima della prossima parola.
    gap: bool,
}

impl Maker {
    fn close(&mut self, next: Shape) {
        self.gap = false;
        let empty = self.now.runs.iter().all(|r| r.text.trim().is_empty());
        let done = core::mem::replace(&mut self.now, Block { shape: next, quote: self.quote, runs: Vec::new() });
        if (!empty || done.shape == Shape::Rule) && self.page.blocks.len() < BLOCKS {
            self.page.blocks.push(done);
        } else if next == Shape::Plain && done.shape == Shape::Item {
            // Un paragrafo appena dentro una voce: resta la voce.
            self.now.shape = Shape::Item;
        }
    }

    fn add(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let style = (self.bold > 0, self.italic > 0, self.link);
        match self.now.runs.last_mut().filter(|r| (r.bold, r.italic, r.link) == style) {
            Some(r) => r.text.push_str(text),
            None => self.now.runs.push(Run { text: text.into(), bold: style.0, italic: style.1, link: style.2 }),
        }
    }

    fn text(&mut self, text: &str) {
        if self.skip.is_some() {
            return;
        }
        if self.pre > 0 {
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    self.close(Shape::Plain);
                }
                self.add(line.trim_end_matches('\r'));
            }
            return;
        }
        for (i, word) in text.split(|c: char| c.is_ascii_whitespace()).enumerate() {
            self.gap |= i > 0;
            if word.is_empty() {
                continue;
            }
            if core::mem::take(&mut self.gap) && !self.now.runs.is_empty() {
                self.add(" ");
            }
            self.add(word);
        }
    }

    fn tag(&mut self, name: &str, end: bool, attributes: &str) {
        if let Some(skip) = &self.skip {
            if end && skip == name {
                self.skip = None;
            }
            return;
        }
        let count = |n: &mut u32| *n = if end { n.saturating_sub(1) } else { *n + 1 };
        match name {
            "style" | "script" | "head" | "title" | "template" | "noscript" | "svg" if !end => self.skip = Some(name.into()),
            "b" | "strong" | "th" => {
                count(&mut self.bold);
                if name == "th" {
                    self.gap = true;
                }
            }
            "i" | "em" | "cite" => count(&mut self.italic),
            "a" => {
                self.link = None;
                let to = if end { None } else { attribute(attributes, "href") };
                if let Some(to) = to.filter(|t| ["http://", "https://", "mailto:"].iter().any(|p| t.starts_with(p)))
                    && self.page.links.len() < u16::MAX as usize
                {
                    self.page.links.push(to);
                    self.link = Some(self.page.links.len() as u16 - 1);
                }
            }
            "br" => self.close(self.now.shape),
            "hr" => {
                self.close(Shape::Rule);
                self.close(Shape::Plain);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.close(if end { Shape::Plain } else { Shape::Title }),
            "li" => self.close(if end { Shape::Plain } else { Shape::Item }),
            "blockquote" => {
                self.quote = if end { self.quote.saturating_sub(1) } else { (self.quote + 1).min(6) };
                self.close(Shape::Plain);
            }
            "pre" => {
                self.close(Shape::Plain);
                count(&mut self.pre);
            }
            "td" => self.gap = true,
            "p" | "div" | "tr" | "table" | "ul" | "ol" | "section" | "article" | "header" | "footer" | "center" | "dt" | "dd" | "body" | "html" => self.close(Shape::Plain),
            "img" if !end => {
                // Ciò che dice l'immagine, se lo dice.
                if let Some(alt) = attribute(attributes, "alt").filter(|a| !a.trim().is_empty()) {
                    self.italic += 1;
                    self.text(&alt);
                    self.italic -= 1;
                }
            }
            _ => {}
        }
    }
}

/// Il valore di un attributo, con le entità già sciolte.
fn attribute(all: &str, name: &str) -> Option<String> {
    let mut rest = all;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        let end = rest.find(|c: char| c.is_ascii_whitespace() || c == '=').unwrap_or(rest.len());
        if end == 0 {
            if rest.is_empty() {
                return None;
            }
            rest = &rest[1..];
            continue;
        }
        let key = &rest[..end];
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (v, r) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => after[1..].split_once(q).unwrap_or((&after[1..], "")),
                _ => after.split_at(after.find(|c: char| c.is_ascii_whitespace()).unwrap_or(after.len())),
            };
            (value, rest) = (v, r);
        }
        if key.eq_ignore_ascii_case(name) {
            return Some(entities(value.trim()));
        }
    }
}

const NAMED: [(&str, &str); 44] = [
    ("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\""), ("apos", "'"), ("nbsp", "\u{A0}"), ("euro", "€"), ("pound", "£"), ("copy", "©"), ("reg", "®"),
    ("trade", "™"), ("hellip", "…"), ("ndash", "–"), ("mdash", "—"), ("lsquo", "‘"), ("rsquo", "’"), ("ldquo", "“"), ("rdquo", "”"), ("laquo", "«"), ("raquo", "»"),
    ("bull", "•"), ("middot", "·"), ("deg", "°"), ("agrave", "à"), ("aacute", "á"), ("egrave", "è"), ("eacute", "é"), ("igrave", "ì"), ("iacute", "í"), ("ograve", "ò"),
    ("oacute", "ó"), ("ugrave", "ù"), ("uacute", "ú"), ("Agrave", "À"), ("Egrave", "È"), ("Eacute", "É"), ("ccedil", "ç"), ("ntilde", "ñ"), ("ouml", "ö"), ("uuml", "ü"),
    ("auml", "ä"), ("szlig", "ß"), ("zwnj", ""), ("shy", ""),
];

/// Scioglie `&amp;` e compagne.
pub fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // Il nome più lungo qui sopra, o un numero fino a 0x10FFFF.
        let end = rest.bytes().take(10).position(|b| b == b';');
        let found = end.and_then(|end| {
            let name = &rest[1..end];
            let got = match name.strip_prefix('#') {
                Some(n) => {
                    let n = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok(),
                        None => n.parse().ok(),
                    };
                    let c = n.and_then(char::from_u32).filter(|c| !c.is_control());
                    Some(c.map(String::from).unwrap_or_default())
                }
                None => NAMED.iter().find(|n| n.0 == name).map(|n| n.1.into()),
            };
            got.map(|g| (g, end + 1))
        });
        let (got, n) = found.unwrap_or(("&".into(), 1));
        out.push_str(&got);
        rest = &rest[n..];
    }
    out.push_str(rest);
    out
}

pub fn read(html: &str) -> Page {
    let mut m = Maker::default();
    let mut rest = &html[..html.floor_char_boundary(MOST)];
    while !rest.is_empty() && m.page.blocks.len() < BLOCKS {
        let at = rest.find('<').unwrap_or(rest.len());
        if at > 0 {
            m.text(&entities(&rest[..at]));
            rest = &rest[at..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |c| c.1);
            continue;
        }
        let inner = &rest[1..];
        let end = inner.starts_with('/');
        let body = &inner[end as usize..];
        if !body.starts_with(|c: char| c.is_ascii_alphabetic() || "!?".contains(c)) {
            m.text("<");
            rest = inner;
            continue;
        }
        // La fine, che dentro le virgolette non conta.
        let mut quote = None;
        let close = body.bytes().position(|b| {
            match quote {
                Some(q) if b == q => quote = None,
                None if b == b'"' || b == b'\'' => quote = Some(b),
                _ => {}
            }
            b == b'>' && quote.is_none()
        });
        // Virgolette mai chiuse: vale il primo `>`.
        let close = close.or_else(|| body.find('>')).unwrap_or(body.len());
        let tag = &body[..close];
        let n = tag.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(tag.len());
        m.tag(&tag[..n].to_ascii_lowercase(), end, &tag[n..]);
        rest = body.get(close + 1..).unwrap_or("");
    }
    m.close(Shape::Plain);
    m.page
}

/// Un testo semplice, riga per riga. Riconosce citazioni e indirizzi web.
pub fn plain(text: &str) -> Page {
    let mut page = Page::default();
    for line in text[..text.floor_char_boundary(MOST)].lines().take(BLOCKS) {
        let (mut quote, mut rest) = (0, line);
        while let Some(r) = rest.strip_prefix('>') {
            (quote, rest) = (quote + 1, r.strip_prefix(' ').unwrap_or(r));
        }
        let mut runs = Vec::new();
        while let Some(at) = ["https://", "http://"].iter().filter_map(|p| rest.find(p)).min() {
            let link = &rest[at..];
            let end = link.find(|c: char| c.is_whitespace() || "<>\"".contains(c)).unwrap_or(link.len());
            // Il punto alla fine è della frase.
            let end = link[..end].trim_end_matches(['.', ',', ';', ':', ')', '!', '?']).len();
            if page.links.len() == u16::MAX as usize {
                break;
            }
            if at > 0 {
                runs.push(Run { text: rest[..at].into(), ..Run::default() });
            }
            page.links.push(link[..end].into());
            runs.push(Run { text: link[..end].into(), link: Some(page.links.len() as u16 - 1), ..Run::default() });
            rest = &link[end..];
        }
        if !rest.is_empty() {
            runs.push(Run { text: rest.into(), ..Run::default() });
        }
        page.blocks.push(Block { shape: Shape::Plain, quote: quote.min(6), runs });
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_becomes_text() {
        let page = read(
            "<html><head><title>no</title><style>p { color: red }</style></head><body><h1>Ciao&nbsp;a tutti</h1>\n<p>Una <b>riga</b>\n  con\tspazi &amp; <a href=\"https://esempio.it/?a=1&amp;b=2\">un link</a>.</p>\
             <ul><li><p>uno</p></li><li>due</li></ul><script>if (a < b) alert('>')</script><blockquote>citato<br>sotto</blockquote>\
             <table><tr><td>A</td><td>B</td></tr></table><img src=x alt='Il logo'><!-- <p>mai</p> -->fine",
        );
        assert_eq!(page.text(), "Ciao\u{A0}a tutti\nUna riga con spazi & un link.\n• uno\n• due\n> citato\n> sotto\nA B\nIl logofine\n");
        assert_eq!(page.links, ["https://esempio.it/?a=1&b=2"]);
        assert_eq!(page.blocks[0].shape, Shape::Title);
        assert!(page.blocks[1].runs[1].bold && page.blocks[1].runs[3].link == Some(0));
    }

    #[test]
    fn broken_html_never_breaks() {
        let html = "<p>a<b>b</p></b></b></blockquote><a href='x y>c<d e=\"f\">&#x41;&#0;&#xFFFFFF;&boh;&<<>< 3 </p <li <!-- ";
        for n in 0..=html.len() {
            if html.is_char_boundary(n) {
                read(&html[..n]);
            }
        }
        assert_eq!(entities("&#x41;&#0;&#233;&boh; & &amp"), "Aé&boh; & &amp");
        // Niente programmi travestiti da collegamenti.
        assert!(read("<a href='javascript:alert(1)'>x</a>").links.is_empty());
    }

    #[test]
    fn plain_text_keeps_its_lines() {
        let page = plain("Guarda https://a.it/b, poi\n\n> vecchio\n>> più vecchio");
        assert_eq!(page.links, ["https://a.it/b"]);
        assert_eq!(page.blocks.iter().map(|b| b.quote).collect::<Vec<_>>(), [0, 0, 1, 2]);
        assert_eq!(page.blocks[0].runs.len(), 3);
    }
}
