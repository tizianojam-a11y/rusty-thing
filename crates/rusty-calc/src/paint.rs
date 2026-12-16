//! Gli aspetti di un `.xlsx`: i colori del tema, i caratteri, i bordi. Si leggono tutti, e si scrivono solo quelli nuovi.

use crate::{
    format::builtin,
    style::{Across, Down, Look, Side, Styles},
    value::Tongue,
};
use alloc::{
    format,
    rc::Rc,
    string::{String, ToString},
    vec::Vec,
};
use rusty_zip::xml::{Reader, Tag, What, children, push_text, root};

/// I colori coi numeri di una volta.
const INDEXED: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000, 0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366,
    0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00,
    0xFF9900, 0xFF6600, 0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399, 0x333333,
];

/// I dodici colori del tema, nell'ordine in cui le celle li chiamano: prima il chiaro, poi lo scuro.
fn theme(xml: &str) -> [u32; 12] {
    let mut out = [0xFFFFFF, 0x000000, 0xEEECE1, 0x1F497D, 0x4F81BD, 0xC0504D, 0x9BBB59, 0x8064A2, 0x4BACC6, 0xF79646, 0x0000FF, 0x800080];
    let mut r = Reader::new(xml);
    while let Some(p) = r.next() {
        let What::Open { tag, empty: false } = p.what else { continue };
        if tag.local() != "clrScheme" {
            continue;
        }
        let names = ["lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];
        let mut slot = 0;
        for p in r.inside() {
            let What::Open { tag, .. } = p.what else { continue };
            match tag.local() {
                "srgbClr" => out[slot] = hex(tag.get("val").as_deref()).unwrap_or(out[slot]),
                "sysClr" => out[slot] = hex(tag.get("lastClr").as_deref()).unwrap_or(out[slot]),
                n => slot = names.iter().position(|x| *x == n).unwrap_or(slot),
            }
        }
        break;
    }
    out
}

/// Le ultime sei cifre: davanti può esserci la trasparenza, che qui non si usa.
fn hex(v: Option<&str>) -> Option<u32> {
    let v = v?;
    u32::from_str_radix(v.get(v.len().checked_sub(6)?..)?, 16).ok()
}

/// Più chiaro o più scuro, come lo intende Excel: sulla luminosità.
fn tint(c: u32, t: f64) -> u32 {
    if t == 0.0 {
        return c;
    }
    let v = [(c >> 16 & 255) as f64 / 255.0, (c >> 8 & 255) as f64 / 255.0, (c & 255) as f64 / 255.0];
    let (hi, lo) = (v[0].max(v[1]).max(v[2]), v[0].min(v[1]).min(v[2]));
    let l = (hi + lo) / 2.0;
    let new = if t < 0.0 { l * (1.0 + t) } else { l * (1.0 - t) + t };
    let s = if hi == lo {
        0.0
    } else if l < 0.5 {
        (hi - lo) / (hi + lo)
    } else {
        (hi - lo) / (2.0 - hi - lo)
    };
    // Stessa tinta e stessa forza, altra luce.
    let spread = s * if new < 0.5 { new } else { 1.0 - new };
    let half = (hi - lo) / 2.0;
    v.iter().fold(0, |out, c| {
        let k = if half == 0.0 { 0.0 } else { (c - l) / half };
        out << 8 | libm::round((new + k * spread).clamp(0.0, 1.0) * 255.0) as u32
    })
}

fn color(tag: &Tag, theme: &[u32; 12]) -> Option<u32> {
    let base = if let Some(t) = tag.number("theme") {
        *theme.get(t as usize)?
    } else if let Some(i) = tag.number("indexed") {
        *INDEXED.get(i as usize)?
    } else {
        hex(tag.get("rgb").as_deref())?
    };
    Some(tint(base, tag.get("tint").and_then(|t| t.parse().ok()).unwrap_or(0.0)))
}

/// Il primo tag di un pezzo di XML.
fn head(xml: &str) -> Option<Tag<'_>> {
    match Reader::new(xml).next()?.what {
        What::Open { tag, .. } => Some(tag),
        _ => None,
    }
}

/// Ciò che c'è dentro un elemento.
fn inner(xml: &str) -> &str {
    let mut r = Reader::new(xml);
    match r.next() {
        Some(p) if matches!(p.what, What::Open { empty: false, .. }) => &xml[p.to..xml.rfind("</").unwrap_or(p.to).max(p.to)],
        _ => "",
    }
}

fn section<'a>(all: &[(&str, &'a str)], name: &str) -> Vec<(&'a str, &'a str)> {
    all.iter().find(|c| c.0 == name).map_or(Vec::new(), |c| children(inner(c.1)))
}

fn font(xml: &str, theme: &[u32; 12], l: &mut Look) {
    let on = |t: &Tag| !t.get("val").is_some_and(|v| v == "0" || v == "false" || v == "none");
    for (name, x) in children(inner(xml)) {
        let Some(t) = head(x) else { continue };
        match name {
            "b" => l.bold = on(&t),
            "i" => l.italic = on(&t),
            "u" => l.under = on(&t),
            "strike" => l.strike = on(&t),
            "sz" => l.size = t.get("val").and_then(|v| v.parse::<f64>().ok()).map_or(110, |v| (v * 10.0).clamp(10.0, 4090.0) as u16),
            // Il testo del colore di tutti i testi non ha un colore suo.
            "color" if t.number("theme") == Some(1) && t.get("tint").is_none() || t.number("indexed") == Some(64) => {}
            "color" => l.color = color(&t, theme),
            _ => {}
        }
    }
}

fn fill(xml: &str, theme: &[u32; 12]) -> Option<u32> {
    let (_, pattern) = *children(inner(xml)).first()?;
    let tag = head(pattern)?;
    if tag.local() == "gradientFill" {
        // Di una sfumatura, il primo colore.
        return children(inner(pattern)).iter().find(|c| c.0 == "stop").and_then(|c| head(inner(c.1))).and_then(|t| color(&t, theme));
    }
    let parts = children(inner(pattern));
    let get = |n: &str| parts.iter().find(|c| c.0 == n).and_then(|c| head(c.1)).and_then(|t| color(&t, theme));
    match tag.get("patternType").as_deref() {
        None | Some("none") => None,
        Some("solid") => get("fgColor").or(get("bgColor")),
        // I puntini stanno in mezzo fra i due colori.
        Some(_) => get("bgColor").or(get("fgColor")),
    }
}

fn border(xml: &str, theme: &[u32; 12]) -> [Side; 4] {
    let mut out = [Side::default(); 4];
    for (name, x) in children(inner(xml)) {
        let slot = match name {
            "left" | "start" => 0,
            "right" | "end" => 1,
            "top" => 2,
            "bottom" => 3,
            _ => continue,
        };
        let weight = match head(x).and_then(|t| t.get("style")).as_deref() {
            None | Some("none") => continue,
            Some("medium" | "mediumDashed" | "mediumDashDot" | "mediumDashDotDot" | "slantDashDot") => 2,
            Some("thick" | "double") => 3,
            Some(_) => 1,
        };
        let c = head(inner(x)).filter(|t| t.number("indexed") != Some(64)).and_then(|t| color(&t, theme));
        out[slot] = Side { weight, color: c };
    }
    out
}

/// Tutti gli aspetti di un libro.
pub fn styles(xml: &str, theme_xml: &str, t: Tongue) -> Styles {
    let theme = theme(theme_xml);
    let all = children(inner_root(xml));
    let codes: Vec<(u32, Rc<str>)> = section(&all, "numFmts").iter().filter_map(|c| head(c.1)).filter_map(|t| Some((t.number("numFmtId")? as u32, t.get("formatCode")?.into()))).collect();
    let fonts: Vec<Look> = section(&all, "fonts")
        .iter()
        .map(|c| {
            let mut l = Look::default();
            font(c.1, &theme, &mut l);
            l
        })
        .collect();
    let fills: Vec<Option<u32>> = section(&all, "fills").iter().map(|c| fill(c.1, &theme)).collect();
    let borders: Vec<[Side; 4]> = section(&all, "borders").iter().map(|c| border(c.1, &theme)).collect();
    let looks: Vec<Look> = section(&all, "cellXfs")
        .iter()
        .filter_map(|c| {
            let tag = head(c.1)?;
            let n = |name: &str| tag.number(name).unwrap_or(0) as usize;
            let mut l = fonts.get(n("fontId")).cloned().unwrap_or_default();
            l.fill = fills.get(n("fillId")).copied().flatten();
            l.sides = borders.get(n("borderId")).copied().unwrap_or_default();
            let id = n("numFmtId") as u32;
            // Un libro può ridefinire anche i formati coi numeri bassi, ma quelli delle date corte seguono chi legge.
            l.code = codes.iter().find(|c| c.0 == id && id != 14).map_or_else(|| builtin(id, t).into(), |c| c.1.clone());
            if let Some(a) = children(inner(c.1)).iter().find(|c| c.0 == "alignment").and_then(|c| head(c.1)) {
                l.across = match a.get("horizontal").as_deref() {
                    Some("left" | "justify" | "fill" | "distributed") => Across::Left,
                    Some("center" | "centerContinuous") => Across::Center,
                    Some("right") => Across::Right,
                    _ => Across::Auto,
                };
                l.down = match a.get("vertical").as_deref() {
                    Some("top" | "justify") => Down::Top,
                    Some("center" | "distributed") => Down::Middle,
                    _ => Down::Bottom,
                };
                l.wrap = a.get("wrapText").is_some_and(|v| v == "1" || v == "true");
                l.indent = a.number("indent").unwrap_or(0).clamp(0, 15) as u8;
            }
            Some(l)
        })
        .collect();
    if looks.is_empty() {
        return Styles::default();
    }
    Styles { base: (0..looks.len() as u16).collect(), known: looks.len(), looks }
}

/// Ciò che c'è dentro l'elemento più esterno, saltando la testata.
fn inner_root(xml: &str) -> &str {
    let from = root(xml).map_or(0, |p| p.to);
    &xml[from..xml.rfind("</").unwrap_or(from).max(from)]
}

/// Gli aspetti nuovi aggiunti in fondo a quelli del file.
pub fn add(xml: &str, s: &Styles, t: Tongue) -> String {
    let all = children(inner_root(xml));
    let rows = |n: &str| section(&all, n);
    let (fonts, fills, borders, xfs) = (rows("fonts"), rows("fills"), rows("borders"), rows("cellXfs"));
    let codes: Vec<(u32, String)> = rows("numFmts").iter().filter_map(|c| head(c.1)).filter_map(|t| Some((t.number("numFmtId")? as u32, t.get("formatCode")?.into_owned()))).collect();
    let mut top = codes.iter().map(|c| c.0).max().unwrap_or(0).max(163);
    let mut new: [Vec<String>; 5] = Default::default();
    // Uno uguale a quello appena scritto non si ripete.
    let put = |list: &mut Vec<String>, had: usize, x: String| match list.iter().position(|y| *y == x) {
        Some(i) => had + i,
        None => {
            list.push(x);
            had + list.len() - 1
        }
    };
    let mut made: Vec<(String, u32)> = Vec::new();
    for (i, l) in s.looks.iter().enumerate().skip(s.known) {
        let was = s.base[i] as usize;
        let (old, raw) = (&s.looks[was], xfs.get(was).map_or("<xf/>", |x| x.1));
        let Some(tag) = head(raw) else { continue };
        let id = |n: &str| tag.number(n).unwrap_or(0).max(0) as usize;
        let mut fields: Vec<(String, String)> = tag.attributes().map(|a| (a.0.to_string(), a.1.to_string())).collect();
        let mut set = |n: &str, v: usize, flag: &str| {
            fields.retain(|f| f.0 != n && f.0 != flag);
            fields.push((n.into(), v.to_string()));
            fields.push((flag.into(), "1".into()));
        };
        let strip = |l: &Look| Look { fill: None, sides: Default::default(), across: Across::Auto, down: Down::Bottom, wrap: false, indent: 0, code: "".into(), ..l.clone() };
        if strip(l) != strip(old) {
            let x = font_xml(fonts.get(id("fontId")).map_or("<font/>", |f| f.1), old, l);
            set("fontId", put(&mut new[0], fonts.len(), x), "applyFont");
        }
        if l.fill != old.fill {
            let n = match l.fill {
                None => 0,
                Some(c) => put(&mut new[1], fills.len(), format!("<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{c:06X}\"/><bgColor indexed=\"64\"/></patternFill></fill>")),
            };
            set("fillId", n, "applyFill");
        }
        if l.sides != old.sides {
            let x = border_xml(borders.get(id("borderId")).map_or("<border/>", |b| b.1), old, l);
            set("borderId", put(&mut new[2], borders.len(), x), "applyBorder");
        }
        if l.code != old.code {
            let known = (0..50).find(|n| builtin(*n, t) == &*l.code && (*n == 0 || builtin(*n, t) != "General")).or_else(|| codes.iter().find(|c| c.1 == *l.code).map(|c| c.0)).or_else(|| made.iter().find(|c| c.0 == *l.code).map(|c| c.1));
            let n = known.unwrap_or_else(|| {
                top += 1;
                made.push((l.code.to_string(), top));
                let mut x = format!("<numFmt numFmtId=\"{top}\" formatCode=\"");
                push_text(&mut x, &l.code);
                new[3].push(x + "\"/>");
                top
            });
            set("numFmtId", n as usize, "applyNumberFormat");
        }
        let mut body = String::new();
        let place = |l: &Look| (l.across, l.down, l.wrap, l.indent);
        let aligned = place(l) != place(old);
        if aligned {
            body += &align_xml(children(inner(raw)).iter().find(|c| c.0 == "alignment").map_or("<alignment/>", |c| c.1), l);
            fields.retain(|f| f.0 != "applyAlignment");
            fields.push(("applyAlignment".into(), "1".into()));
        }
        children(inner(raw)).iter().filter(|c| !(aligned && c.0 == "alignment")).for_each(|c| body += c.1);
        let fields: String = fields.iter().map(|f| format!(" {}=\"{}\"", f.0, f.1)).collect();
        new[4].push(format!("<xf{fields}>{body}</xf>"));
    }
    let mut out = xml.to_string();
    for (name, rows) in ["fonts", "fills", "borders", "numFmts", "cellXfs"].iter().zip(&new) {
        if !rows.is_empty() {
            out = grow(&out, name, rows);
        }
    }
    out
}

/// Aggiunge righe in fondo a una sezione, e ne aggiorna il conto. I formati, se non c'erano, vanno per primi.
fn grow(xml: &str, name: &str, rows: &[String]) -> String {
    let mut r = Reader::new(xml);
    let mut root = 0;
    while let Some(p) = r.next() {
        let What::Open { tag, empty } = p.what else { continue };
        if root == 0 {
            root = p.to;
            continue;
        }
        let end = if empty { p.to } else { r.close() };
        if tag.local() != name {
            continue;
        }
        let old = inner(&xml[p.from..end]);
        let count = children(old).len() + rows.len();
        let fields: String = tag.attributes().filter(|a| a.0 != "count").map(|a| format!(" {}=\"{}\"", a.0, a.1)).collect();
        return [&xml[..p.from], &format!("<{} count=\"{count}\"{fields}>", tag.name), old, &rows.concat(), "</", tag.name, ">", &xml[end..]].concat();
    }
    [&xml[..root], &format!("<{name} count=\"{}\">{}</{name}>", rows.len(), rows.concat()), &xml[root..]].concat()
}

fn font_xml(raw: &str, old: &Look, l: &Look) -> String {
    let same = [("b", old.bold == l.bold), ("i", old.italic == l.italic), ("u", old.under == l.under), ("strike", old.strike == l.strike), ("color", old.color == l.color), ("sz", old.size == l.size)];
    let was = children(inner(raw));
    let keep = |n: &str| was.iter().find(|c| c.0 == n).map_or("", |c| c.1);
    let mut out = String::from("<font>");
    // L'ordine che il formato vuole.
    for n in ["b", "i", "strike", "condense", "extend", "outline", "shadow", "u", "vertAlign", "sz", "color", "name", "family", "charset", "scheme"] {
        if same.iter().any(|s| s.0 == n && !s.1) {
            match n {
                "b" if l.bold => out += "<b/>",
                "i" if l.italic => out += "<i/>",
                "u" if l.under => out += "<u/>",
                "strike" if l.strike => out += "<strike/>",
                "color" => out += &l.color.map_or("<color theme=\"1\"/>".into(), |c| format!("<color rgb=\"FF{c:06X}\"/>")),
                "sz" => out += &format!("<sz val=\"{}\"/>", l.size as f32 / 10.0),
                _ => {}
            }
        } else {
            out += keep(n);
        }
    }
    out + "</font>"
}

fn border_xml(raw: &str, old: &Look, l: &Look) -> String {
    let was = children(inner(raw));
    let mut out = String::from("<border>");
    for (i, n) in ["left", "right", "top", "bottom"].into_iter().enumerate() {
        if l.sides[i] == old.sides[i] {
            out += was.iter().find(|c| c.0 == n).map_or("", |c| c.1);
            continue;
        }
        let s = l.sides[i];
        out += &match s.weight {
            0 => format!("<{n}/>"),
            w => {
                let c = s.color.map_or("<color indexed=\"64\"/>".into(), |c| format!("<color rgb=\"FF{c:06X}\"/>"));
                format!("<{n} style=\"{}\">{c}</{n}>", ["thin", "medium", "thick"][w as usize - 1])
            }
        };
    }
    out += was.iter().find(|c| c.0 == "diagonal").map_or("<diagonal/>", |c| c.1);
    out + "</border>"
}

fn align_xml(raw: &str, l: &Look) -> String {
    let mut out = String::from("<alignment");
    if l.across != Across::Auto {
        out += match l.across {
            Across::Center => " horizontal=\"center\"",
            Across::Right => " horizontal=\"right\"",
            _ => " horizontal=\"left\"",
        };
    }
    out += match l.down {
        Down::Top => " vertical=\"top\"",
        Down::Middle => " vertical=\"center\"",
        Down::Bottom => "",
    };
    if l.wrap {
        out += " wrapText=\"1\"";
    }
    if l.indent > 0 {
        out += &format!(" indent=\"{}\"", l.indent);
    }
    if let Some(t) = head(raw) {
        t.attributes().filter(|a| !matches!(a.0, "horizontal" | "vertical" | "wrapText" | "indent")).for_each(|a| out += &format!(" {}=\"{}\"", a.0, a.1));
    }
    out + "/>"
}
