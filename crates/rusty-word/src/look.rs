//! L'aspetto di lettere e paragrafi.
//!
//! In un `.docx` un aspetto è un pezzetto di XML con dentro le sue proprietà. Qui resta così com'è, ed è lui che fa fede: per
//! disegnare se ne legge ciò che sappiamo ([`Patch`], [`FormPatch`]), e per cambiarlo si sostituisce una proprietà sola. Le altre,
//! anche quelle che non conosciamo, restano.

use alloc::{format, string::String, vec::Vec};
use rusty_zip::xml::{Reader, Tag, What, children};

/// Come si disegna una lettera.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Face {
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    pub hidden: bool,
    pub caps: bool,
    /// Mezzi punti.
    pub half: u16,
    /// `0xRRGGBB`; `None` è quello della pagina.
    pub color: Option<u32>,
    /// L'evidenziatore.
    pub mark: Option<u32>,
    /// Apice 1, pedice -1.
    pub raise: i8,
}

impl Face {
    pub const PLAIN: Self =
        Self { bold: false, italic: false, under: false, strike: false, hidden: false, caps: false, half: 20, color: None, mark: None, raise: 0 };
}

/// Ciò che un aspetto cambia rispetto a quello sotto.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Patch {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub under: Option<bool>,
    pub strike: Option<bool>,
    pub hidden: Option<bool>,
    pub caps: Option<bool>,
    pub half: Option<u16>,
    pub color: Option<Option<u32>>,
    pub mark: Option<Option<u32>>,
    pub raise: Option<i8>,
}

impl Patch {
    /// Mette `over` sopra a questo.
    pub fn with(self, over: &Self) -> Self {
        Self {
            bold: over.bold.or(self.bold),
            italic: over.italic.or(self.italic),
            under: over.under.or(self.under),
            strike: over.strike.or(self.strike),
            hidden: over.hidden.or(self.hidden),
            caps: over.caps.or(self.caps),
            half: over.half.or(self.half),
            color: over.color.or(self.color),
            mark: over.mark.or(self.mark),
            raise: over.raise.or(self.raise),
        }
    }

    pub fn on(&self, f: Face) -> Face {
        Face {
            bold: self.bold.unwrap_or(f.bold),
            italic: self.italic.unwrap_or(f.italic),
            under: self.under.unwrap_or(f.under),
            strike: self.strike.unwrap_or(f.strike),
            hidden: self.hidden.unwrap_or(f.hidden),
            caps: self.caps.unwrap_or(f.caps),
            half: self.half.unwrap_or(f.half),
            color: self.color.unwrap_or(f.color),
            mark: self.mark.unwrap_or(f.mark),
            raise: self.raise.unwrap_or(f.raise),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Both,
}

/// Come si dispone un paragrafo. Le misure sono in ventesimi di punto.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Form {
    pub align: Align,
    pub before: i32,
    pub after: i32,
    /// Altezza delle righe in centesimi, o esatta se negativa.
    pub line: i32,
    pub left: i32,
    pub right: i32,
    /// Quanto rientra la prima riga; negativo se sporge.
    pub first: i32,
    /// Elenco e livello.
    pub list: Option<(u32, u8)>,
    /// Da 1 a 9 se è un titolo.
    pub level: u8,
    /// Niente spazio fra paragrafi con lo stesso stile.
    pub tight: bool,
    /// Comincia una pagina nuova.
    pub page: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FormPatch {
    pub align: Option<Align>,
    pub before: Option<i32>,
    pub after: Option<i32>,
    pub line: Option<i32>,
    pub left: Option<i32>,
    pub right: Option<i32>,
    pub first: Option<i32>,
    /// Elenco 0: nessuno, anche se lo stile ne ha uno.
    pub list: Option<u32>,
    pub deep: Option<u8>,
    pub level: Option<u8>,
    pub tight: Option<bool>,
    pub page: Option<bool>,
}

impl FormPatch {
    pub fn with(self, over: &Self) -> Self {
        Self {
            align: over.align.or(self.align),
            before: over.before.or(self.before),
            after: over.after.or(self.after),
            line: over.line.or(self.line),
            left: over.left.or(self.left),
            right: over.right.or(self.right),
            first: over.first.or(self.first),
            list: over.list.or(self.list),
            deep: over.deep.or(self.deep),
            level: over.level.or(self.level),
            tight: over.tight.or(self.tight),
            page: over.page.or(self.page),
        }
    }

    pub fn form(&self) -> Form {
        Form {
            align: self.align.unwrap_or_default(),
            before: self.before.unwrap_or(0),
            after: self.after.unwrap_or(0),
            line: self.line.unwrap_or(100),
            left: self.left.unwrap_or(0),
            right: self.right.unwrap_or(0),
            first: self.first.unwrap_or(0),
            list: self.list.filter(|n| *n != 0).map(|n| (n, self.deep.unwrap_or(0).min(8))),
            level: self.level.unwrap_or(0),
            tight: self.tight.unwrap_or(false),
            page: self.page.unwrap_or(false),
        }
    }
}

/// `<w:b/>` vuol dire sì, `<w:b w:val="0"/>` no.
pub fn yes(tag: &Tag) -> bool {
    !matches!(tag.get("val").as_deref(), Some("0" | "false" | "off" | "none"))
}

fn rgb(text: &str) -> Option<u32> {
    u32::from_str_radix(text, 16).ok().filter(|_| text.len() == 6)
}

/// I colori dell'evidenziatore, che nel documento hanno un nome.
pub const MARKS: [(&str, u32); 16] = [
    ("yellow", 0xFFFF00),
    ("green", 0x00FF00),
    ("cyan", 0x00FFFF),
    ("magenta", 0xFF00FF),
    ("blue", 0x0000FF),
    ("red", 0xFF0000),
    ("darkBlue", 0x000080),
    ("darkCyan", 0x008080),
    ("darkGreen", 0x008000),
    ("darkMagenta", 0x800080),
    ("darkRed", 0x800000),
    ("darkYellow", 0x808000),
    ("darkGray", 0x808080),
    ("lightGray", 0xC0C0C0),
    ("black", 0x000000),
    ("white", 0xFFFFFF),
];

/// Le proprietà di un tratto, da ciò che sta dentro a `<w:rPr>`. Con loro lo stile che nomina, se c'è.
pub fn read_run(inner: &str) -> (Patch, Option<String>) {
    let (mut p, mut style) = (Patch::default(), None);
    let mut r = Reader::new(inner);
    while let Some(piece) = r.next() {
        let What::Open { tag, empty } = piece.what else { continue };
        let value = || tag.get("val").unwrap_or_default();
        match tag.local() {
            "rStyle" => style = Some(value().into_owned()),
            "b" => p.bold = Some(yes(&tag)),
            "i" => p.italic = Some(yes(&tag)),
            "u" => p.under = Some(yes(&tag)),
            "strike" | "dstrike" => p.strike = Some(yes(&tag)),
            "vanish" => p.hidden = Some(yes(&tag)),
            "caps" => p.caps = Some(yes(&tag)),
            "sz" => p.half = tag.number("val").map(|n| n.clamp(2, 400) as u16),
            "color" => p.color = Some(rgb(&value())),
            "highlight" => p.mark = Some(MARKS.iter().find(|m| m.0 == value()).map(|m| m.1)),
            "shd" => p.mark = Some(tag.get("fill").and_then(|f| rgb(&f)).filter(|f| *f != 0xFFFFFF)),
            "vertAlign" => p.raise = Some(if value() == "superscript" { 1 } else { -i8::from(value() == "subscript") }),
            _ => {}
        }
        if !empty {
            r.close();
        }
    }
    (p, style)
}

/// Le proprietà di un paragrafo, da ciò che sta dentro a `<w:pPr>`. Con loro lo stile che nomina, se c'è.
pub fn read_form(inner: &str) -> (FormPatch, Option<String>) {
    let (mut p, mut style) = (FormPatch::default(), None);
    let mut r = Reader::new(inner);
    while let Some(piece) = r.next() {
        let What::Open { tag, empty } = piece.what else { continue };
        match tag.local() {
            "pStyle" => style = tag.get("val").map(|v| v.into_owned()),
            "numPr" if !empty => {
                for q in r.inside() {
                    let What::Open { tag, .. } = q.what else { continue };
                    match tag.local() {
                        "numId" => p.list = tag.number("val").map(|n| n.max(0) as u32),
                        "ilvl" => p.deep = tag.number("val").map(|n| n.clamp(0, 8) as u8),
                        _ => {}
                    }
                }
                continue;
            }
            "jc" => {
                p.align = Some(match tag.get("val").as_deref() {
                    Some("center") => Align::Center,
                    Some("right" | "end") => Align::Right,
                    Some("both" | "distribute") => Align::Both,
                    _ => Align::Left,
                })
            }
            "spacing" => {
                p.before = tag.number("before").or(p.before);
                p.after = tag.number("after").or(p.after);
                if let Some(n) = tag.number("line").filter(|n| *n > 0) {
                    p.line = Some(match tag.get("lineRule").as_deref() {
                        Some("exact") => -n,
                        // «Almeno»: quasi sempre è meno della riga naturale.
                        Some("atLeast") => 100,
                        _ => n * 100 / 240,
                    });
                }
            }
            "ind" => {
                p.left = tag.number("left").or(tag.number("start")).or(p.left);
                p.right = tag.number("right").or(tag.number("end")).or(p.right);
                p.first = tag.number("hanging").map(|n| -n).or(tag.number("firstLine")).or(p.first);
            }
            "outlineLvl" => p.level = tag.number("val").map(|n| if (0..9).contains(&n) { n as u8 + 1 } else { 0 }),
            "contextualSpacing" => p.tight = Some(yes(&tag)),
            "pageBreakBefore" => p.page = Some(yes(&tag)),
            _ => {}
        }
        if !empty {
            r.close();
        }
    }
    (p, style)
}

/// L'ordine in cui il formato vuole le proprietà di un tratto: Word rifiuta un documento che non lo rispetta.
const RUN_ORDER: &[&str] = &[
    "rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike", "dstrike", "outline", "shadow", "emboss", "imprint", "noProof", "snapToGrid",
    "vanish", "webHidden", "color", "spacing", "w", "kern", "position", "sz", "szCs", "highlight", "u", "effect", "bdr", "shd", "fitText", "vertAlign", "rtl",
    "cs", "em", "lang", "eastAsianLayout", "specVanish", "oMath",
];
const FORM_ORDER: &[&str] = &[
    "pStyle", "keepNext", "keepLines", "pageBreakBefore", "framePr", "widowControl", "numPr", "suppressLineNumbers", "pBdr", "shd", "tabs",
    "suppressAutoHyphens", "kinsoku", "wordWrap", "overflowPunct", "topLinePunct", "autoSpaceDE", "autoSpaceDN", "bidi", "adjustRightInd", "snapToGrid",
    "spacing", "ind", "contextualSpacing", "mirrorIndents", "suppressOverlap", "jc", "textDirection", "textAlignment", "textboxTightWrap", "outlineLvl",
    "divId", "cnfStyle", "rPr", "sectPr", "pPrChange",
];

/// `inner` con la proprietà `name` sostituita da `new`, o tolta se è vuoto.
fn put(inner: &str, order: &[&str], name: &str, new: &str) -> String {
    let rank = |n: &str| order.iter().position(|o| *o == n).unwrap_or(order.len());
    let mine = rank(name);
    let mut all: Vec<(&str, &str)> = children(inner);
    all.retain(|c| c.0 != name);
    let at = all.iter().position(|c| rank(c.0) > mine).unwrap_or(all.len());
    all.insert(at, (name, new));
    all.iter().map(|c| c.1).collect()
}

pub fn put_run(inner: &str, name: &str, new: &str) -> String {
    put(inner, RUN_ORDER, name, new)
}

pub fn put_form(inner: &str, name: &str, new: &str) -> String {
    put(inner, FORM_ORDER, name, new)
}

/// `<w:ind>` con un rientro a sinistra diverso, e il resto com'era.
pub fn indent(inner: &str, left: i32) -> String {
    let old = children(inner).into_iter().find(|c| c.0 == "ind").map_or("", |c| c.1);
    let kept: String = Reader::new(old)
        .next()
        .into_iter()
        .filter_map(|p| if let What::Open { tag, .. } = p.what { Some(tag) } else { None })
        .flat_map(|t| t.attributes())
        .filter(|a| !matches!(rusty_zip::xml::local(a.0), "left" | "start" | "leftChars" | "startChars"))
        .map(|a| format!(" {}=\"{}\"", a.0, a.1))
        .collect();
    put_form(inner, "ind", &format!("<w:ind w:left=\"{left}\"{kept}/>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_we_know_is_read() {
        let (p, s) = read_run(r#"<w:rStyle w:val="Forte"/><w:b/><w:i w:val="0"/><w:color w:val="FF0000"/><w:sz w:val="28"/><w:highlight w:val="yellow"/><w:u w:val="none"/><w:vertAlign w:val="superscript"/>"#);
        assert_eq!((s.as_deref(), p.bold, p.italic, p.under, p.raise), (Some("Forte"), Some(true), Some(false), Some(false), Some(1)));
        assert_eq!((p.half, p.color, p.mark), (Some(28), Some(Some(0xFF0000)), Some(Some(0xFFFF00))));
        let (f, s) = read_form(r#"<w:pStyle w:val="Titolo1"/><w:numPr><w:ilvl w:val="1"/><w:numId w:val="7"/></w:numPr><w:spacing w:before="240" w:line="360" w:lineRule="auto"/><w:ind w:left="720" w:hanging="360"/><w:jc w:val="both"/><w:rPr><w:b/><w:jc w:val="left"/></w:rPr>"#);
        let f2 = f.form();
        assert_eq!((s.as_deref(), f2.list, f2.before, f2.line, f2.left, f2.first, f2.align), (Some("Titolo1"), Some((7, 1)), 240, 150, 720, -360, Align::Both));
        assert_eq!(f.with(&FormPatch { list: Some(0), ..FormPatch::default() }).form().list, None);
    }

    #[test]
    fn one_property_changes_and_the_others_stay_in_order() {
        let raw = r#"<w:rFonts w:ascii="Foo"/><w:strano/><w:sz w:val="20"/>"#;
        let bold = put_run(raw, "b", "<w:b/>");
        // Ciò che non conosciamo tiene il suo posto relativo.
        assert_eq!(bold, r#"<w:rFonts w:ascii="Foo"/><w:b/><w:strano/><w:sz w:val="20"/>"#);
        assert_eq!(put_run(&bold, "b", ""), raw);
        assert_eq!(put_run(&bold, "sz", "<w:sz w:val=\"30\"/>").matches("sz").count(), 1);
        assert_eq!(indent(r#"<w:ind w:left="720" w:hanging="360"/><w:jc w:val="right"/>"#, 1440), r#"<w:ind w:left="1440" w:hanging="360"/><w:jc w:val="right"/>"#);
        assert_eq!(indent("", 360), r#"<w:ind w:left="360"/>"#);
    }
}
