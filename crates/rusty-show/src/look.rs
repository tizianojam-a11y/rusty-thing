//! L'aspetto del testo. Una lettera lo prende da molti posti: il pezzo, il paragrafo, la forma, la disposizione, il modello
//! della presentazione. Ognuno corregge quello di prima.

use crate::{
    color::{Palette, Rgba},
    node::Node,
};
use alloc::string::String;

/// Come sono le lettere di un carattere rispetto a Inter, l'unico che abbiamo: quanto si rimpicciolisce e quanto si stringe
/// per occupare lo stesso posto, e quanto sale e scende una riga di corpo 1. Misurati sui caratteri veri.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Kin {
    pub size: f32,
    pub wide: f32,
    pub up: f32,
    pub down: f32,
}

/// Nome, altezza delle maiuscole, larghezza media rispetto a Inter, salita e discesa.
const KIN: &[(&str, f32, f32, f32, f32)] = &[
    ("calibri", 0.632, 0.860, 0.952, 0.269),
    ("arial black", 0.716, 1.165, 1.101, 0.310),
    ("arial narrow", 0.716, 0.764, 0.936, 0.212),
    ("arial", 0.716, 0.932, 0.905, 0.212),
    ("times", 0.662, 0.860, 0.891, 0.216),
    ("cambria", 0.667, 0.904, 0.950, 0.222),
    ("candara", 0.639, 0.888, 0.952, 0.269),
    ("constantia", 0.687, 0.916, 0.952, 0.269),
    ("corbel", 0.653, 0.865, 0.952, 0.269),
    ("consolas", 0.638, 1.178, 0.920, 0.251),
    ("courier", 0.571, 1.286, 0.833, 0.300),
    ("georgia", 0.693, 0.932, 0.917, 0.219),
    ("garamond", 0.655, 0.823, 0.862, 0.263),
    ("gill sans", 0.683, 0.866, 0.929, 0.230),
    ("franklin", 0.660, 0.890, 0.917, 0.217),
    ("century gothic", 0.718, 1.011, 1.006, 0.220),
    ("century", 0.722, 0.980, 0.986, 0.216),
    ("book antiqua", 0.700, 0.938, 0.923, 0.282),
    ("palatino", 0.716, 0.938, 1.050, 0.299),
    ("bookman", 0.681, 1.034, 0.942, 0.232),
    ("segoe", 0.700, 0.930, 1.079, 0.251),
    ("impact", 0.791, 0.856, 1.009, 0.211),
    ("comic", 0.759, 0.995, 1.102, 0.292),
    ("lucida", 0.723, 1.033, 0.967, 0.211),
    ("perpetua", 0.600, 0.773, 0.820, 0.326),
    ("bradley hand", 0.650, 0.880, 0.849, 0.398),
    ("lato", 0.717, 0.930, 0.987, 0.213),
    ("trebuchet", 0.715, 0.958, 0.939, 0.222),
    ("tahoma", 0.727, 0.937, 1.000, 0.207),
    ("verdana", 0.727, 1.073, 1.005, 0.210),
    ("aptos", 0.660, 0.930, 0.939, 0.282),
    ("tw cen mt condensed", 0.680, 0.633, 0.827, 0.241),
    ("tw cen", 0.680, 0.846, 0.856, 0.233),
    ("rockwell condensed", 0.680, 0.703, 0.941, 0.235),
    ("rockwell", 0.680, 0.974, 0.946, 0.229),
    ("bahnschrift", 0.710, 0.940, 0.994, 0.206),
    ("goudy", 0.690, 0.837, 0.895, 0.237),
    ("bell mt", 0.680, 0.871, 0.841, 0.271),
    ("bodoni", 0.690, 0.887, 0.917, 0.282),
    ("baskerville", 0.660, 0.835, 0.881, 0.259),
    ("calisto", 0.690, 0.897, 0.925, 0.229),
    ("berlin", 0.690, 0.866, 0.896, 0.203),
    ("copperplate", 0.600, 1.175, 0.885, 0.227),
    ("open sans", 0.714, 1.010, 1.069, 0.293),
    ("roboto", 0.711, 0.950, 0.928, 0.244),
    ("helvetica", 0.716, 0.932, 0.905, 0.212),
    ("inter", 0.728, 1.000, 0.969, 0.241),
];

const CAP: f32 = 0.728;

impl Kin {
    /// Quello che non si conosce si tratta come Arial.
    pub fn of(name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        let (_, cap, wide, up, down) = KIN.iter().find(|k| name.starts_with(k.0)).copied().unwrap_or(KIN[3]);
        let size = (cap / CAP).clamp(0.8, 1.05);
        Self { size, wide: wide / size, up, down }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CharLook {
    /// In punti.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    pub color: Rgba,
    pub kin: Kin,
    /// Quanto è alzata, in parti del corpo.
    pub raise: f32,
    /// Tutte maiuscole.
    pub caps: bool,
    /// Le minuscole sono maiuscole piccole.
    pub small: bool,
    /// Spazio in più fra le lettere, in punti.
    pub space: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
    /// A filo sui due lati.
    Full,
}

/// Un'altezza: in parti della riga, o in punti.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gap {
    Part(f32),
    Points(f32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Count {
    Arabic,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bullet {
    None,
    Dot(char),
    /// Come si conta, da quanto, e che cosa c'è prima e dopo.
    Number(Count, u32, &'static str, &'static str),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ParaLook {
    pub align: Align,
    /// Dove comincia il testo, e quanto più in là la prima riga: in punti.
    pub left: f32,
    pub indent: f32,
    pub bullet: Bullet,
    pub bullet_color: Option<Rgba>,
    /// In parti del testo, o in punti.
    pub bullet_size: Gap,
    pub line: Gap,
    pub before: Gap,
    pub after: Gap,
    pub chars: CharLook,
}

pub const EMU: f32 = 12_700.0;

impl ParaLook {
    pub fn plain(color: Rgba, face: &str) -> Self {
        Self {
            align: Align::Left,
            left: 0.0,
            indent: 0.0,
            bullet: Bullet::None,
            bullet_color: None,
            bullet_size: Gap::Part(1.0),
            line: Gap::Part(1.0),
            before: Gap::Points(0.0),
            after: Gap::Points(0.0),
            chars: CharLook { size: 18.0, bold: false, italic: false, under: false, strike: false, color, kin: Kin::of(face), raise: 0.0, caps: false, small: false, space: 0.0 },
        }
    }

    /// Corregge con un `<a:pPr>` o un `<a:lvl1pPr>`.
    pub fn apply(&mut self, n: &Node, pal: &Palette) {
        if let Some(v) = n.number("marL") {
            self.left = v as f32 / EMU;
        }
        if let Some(v) = n.number("indent") {
            self.indent = v as f32 / EMU;
        }
        match n.tag.get("algn").as_deref() {
            Some("l") => self.align = Align::Left,
            Some("ctr") => self.align = Align::Center,
            Some("r") => self.align = Align::Right,
            Some(_) => self.align = Align::Full,
            None => {}
        }
        let gap = |n: &Node| {
            let k = n.kids().next()?;
            let v = k.val()? as f32;
            Some(if k.name() == "spcPct" { Gap::Part(v / 100_000.0) } else { Gap::Points(v / 100.0) })
        };
        for k in n.kids() {
            match k.name() {
                "lnSpc" => self.line = gap(&k).unwrap_or(self.line),
                "spcBef" => self.before = gap(&k).unwrap_or(self.before),
                "spcAft" => self.after = gap(&k).unwrap_or(self.after),
                "buNone" => self.bullet = Bullet::None,
                "buChar" => self.bullet = Bullet::Dot(k.tag.get("char").and_then(|c| c.chars().next()).unwrap_or('•')),
                "buBlip" => self.bullet = Bullet::Dot('•'),
                "buAutoNum" => self.bullet = number(&k.tag.get("type").unwrap_or_default(), k.number("startAt").unwrap_or(1).max(1) as u32),
                "buClr" => self.bullet_color = pal.within(&k),
                "buClrTx" => self.bullet_color = None,
                "buSzPct" => self.bullet_size = Gap::Part(k.val().unwrap_or(100_000) as f32 / 100_000.0),
                "buSzPts" => self.bullet_size = Gap::Points(k.val().unwrap_or(1800) as f32 / 100.0),
                "buSzTx" => self.bullet_size = Gap::Part(1.0),
                "defRPr" => self.chars.apply(&k, pal),
                _ => {}
            }
        }
        // I segni di Wingdings hanno il posto di altre lettere.
        let font = n.kid("buFont").and_then(|f| f.tag.get("typeface"));
        if let (Bullet::Dot(c), Some(f)) = (&mut self.bullet, font) {
            *c = sign(*c, &f);
        }
    }
}

/// Il segno che somiglia di più a quello di un carattere fatto di disegnini.
fn sign(c: char, font: &str) -> char {
    if !font.starts_with("Wingdings") && font != "Symbol" && font != "Webdings" {
        return c;
    }
    // Qualcuno li scrive nella zona privata.
    let c = match u32::from(c) {
        v @ 0xF020..=0xF0FF => char::from((v - 0xF000) as u8),
        _ => c,
    };
    match c {
        _ if font == "Symbol" => '•',
        'n' | 'q' | 'o' | 'r' | '¨' => '■',
        '§' | 'g' => '▪',
        '¡' => '○',
        'u' | 'v' | 'w' => '◆',
        'Ø' | 'Ü' | '\u{84}' => '▶',
        'ü' | 'P' | 'þ' => '✓',
        'à' | 'è' | 'ð' => '→',
        _ => '•',
    }
}

fn number(kind: &str, from: u32) -> Bullet {
    let count = match kind.get(..7) {
        Some("alphaLc") => Count::LowerLetter,
        Some("alphaUc") => Count::UpperLetter,
        Some("romanLc") => Count::LowerRoman,
        Some("romanUc") => Count::UpperRoman,
        _ => Count::Arabic,
    };
    let (a, b) = if kind.ends_with("ParenBoth") {
        ("(", ")")
    } else if kind.ends_with("ParenR") {
        ("", ")")
    } else if kind.ends_with("Plain") {
        ("", "")
    } else {
        ("", ".")
    };
    Bullet::Number(count, from, a, b)
}

/// Un numero d'elenco.
pub fn counted(how: Count, n: u32, out: &mut String) {
    let up = matches!(how, Count::UpperLetter | Count::UpperRoman);
    let mut put = |c: char| out.push(if up { c.to_ascii_uppercase() } else { c });
    match how {
        Count::Arabic => alloc::format!("{n}").chars().for_each(put),
        Count::LowerLetter | Count::UpperLetter => {
            let k = n.max(1) - 1;
            (0..=(k / 26).min(5)).for_each(|_| put(char::from(b'a' + (k % 26) as u8)));
        }
        Count::LowerRoman | Count::UpperRoman => {
            let mut n = n.min(3999);
            for (v, s) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
                while n >= v {
                    s.chars().for_each(&mut put);
                    n -= v;
                }
            }
        }
    }
}

impl CharLook {
    /// Corregge con un `<a:rPr>`, un `<a:defRPr>`, o un `<a:endParaRPr>`.
    pub fn apply(&mut self, n: &Node, pal: &Palette) {
        if let Some(v) = n.number("sz").filter(|v| *v > 0) {
            self.size = v as f32 / 100.0;
        }
        self.bold = n.flag("b").unwrap_or(self.bold);
        self.italic = n.flag("i").unwrap_or(self.italic);
        if let Some(u) = n.tag.get("u") {
            self.under = u != "none";
        }
        if let Some(s) = n.tag.get("strike") {
            self.strike = s != "noStrike";
        }
        if let Some(v) = n.number("baseline") {
            self.raise = v as f32 / 100_000.0;
        }
        if let Some(c) = n.tag.get("cap") {
            (self.caps, self.small) = (c == "all", c == "small");
        }
        if let Some(v) = n.number("spc") {
            self.space = v as f32 / 100.0;
        }
        for k in n.kids() {
            match k.name() {
                "solidFill" => self.color = pal.within(&k).unwrap_or(self.color),
                "gradFill" => {
                    let first = k.kid("gsLst").and_then(|l| l.kids().next()).and_then(|g| pal.within(&g));
                    self.color = first.unwrap_or(self.color);
                }
                "noFill" => self.color[3] = 0,
                "latin" => {
                    if let Some(f) = k.tag.get("typeface").filter(|f| !f.is_empty()) {
                        self.kin = Kin::of(face(&f, pal));
                    }
                }
                "hlinkClick" => {
                    // Un collegamento ha il colore del tema, se non ne ha uno suo.
                    if n.kid("solidFill").is_none() {
                        let [r, g, b] = pal.theme.colors[10];
                        self.color = [r, g, b, 255];
                    }
                    self.under = true;
                }
                _ => {}
            }
        }
    }
}

/// Il nome vero di un carattere: `+mj-lt` è quello dei titoli del tema.
pub fn face<'a>(name: &'a str, pal: &Palette<'a>) -> &'a str {
    if name.starts_with("+mj") {
        &pal.theme.major
    } else if name.starts_with("+mn") {
        &pal.theme.minor
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::{Map, Theme};

    #[test]
    fn each_place_corrects_the_one_before() {
        let t = Theme::read("<a:theme><a:themeElements/></a:theme>");
        let pal = Palette { theme: &t, map: Map::default(), own: None };
        let mut p = ParaLook::plain([0, 0, 0, 255], "Arial");
        p.apply(&Node::first("<a:lvl1pPr marL='342900' indent='-342900' algn='ctr'><a:lnSpc><a:spcPct val='90000'/></a:lnSpc><a:buFont typeface='Wingdings'/><a:buChar char='ü'/><a:defRPr sz='3200' b='1'><a:solidFill><a:schemeClr val='accent2'/></a:solidFill><a:latin typeface='+mn-lt'/></a:defRPr></a:lvl1pPr>").unwrap(), &pal);
        assert_eq!((p.left, p.indent, p.align, p.line, p.bullet), (27.0, -27.0, Align::Center, Gap::Part(0.9), Bullet::Dot('✓')));
        assert_eq!((p.chars.size, p.chars.bold, p.chars.color, p.chars.kin), (32.0, true, [192, 80, 77, 255], Kin::of("Calibri")));
        p.chars.apply(&Node::first("<a:rPr b='0' u='sng' baseline='30000'/>").unwrap(), &pal);
        assert_eq!((p.chars.bold, p.chars.under, p.chars.raise, p.chars.size), (false, true, 0.3, 32.0));
    }

    #[test]
    fn lists_count_in_many_ways() {
        let c = |how, n| {
            let mut s = String::new();
            counted(how, n, &mut s);
            s
        };
        assert_eq!((c(Count::Arabic, 12), c(Count::LowerLetter, 28), c(Count::UpperRoman, 1994)), ("12".into(), "bb".into(), "MCMXCIV".into()));
        assert_eq!(number("alphaUcParenR", 3), Bullet::Number(Count::UpperLetter, 3, "", ")"));
    }
}
