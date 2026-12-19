//! I colori di una presentazione: quelli del tema, e ciò che si fa loro (più chiari, più scuri, trasparenti).

use crate::node::{Node, nodes};
use alloc::{borrow::ToOwned, string::String, vec::Vec};

/// Rosso, verde, blu, e quanto è pieno.
pub type Rgba = [u8; 4];

/// I nomi dei colori del tema, nell'ordine in cui si tengono.
const NAMES: [&str; 12] = ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];

/// Colori, caratteri, e gli aspetti pronti fra cui le forme scelgono per numero.
#[derive(Clone, Debug, Default)]
pub struct Theme {
    pub colors: [[u8; 3]; 12],
    /// Il carattere dei titoli, e quello del testo.
    pub major: String,
    pub minor: String,
    pub fills: Vec<String>,
    pub lines: Vec<String>,
    pub backs: Vec<String>,
}

impl Theme {
    pub fn read(xml: &str) -> Self {
        let mut t = Self { colors: OFFICE, major: "Calibri".to_owned(), minor: "Calibri".to_owned(), ..Self::default() };
        let Some(all) = nodes(xml).find(|n| n.name() == "theme" || n.name() == "themeOverride") else { return t };
        // Una correzione del tema non ha l'involucro in più.
        let parts = all.kid("themeElements").unwrap_or(all);
        if let Some(c) = parts.kid("clrScheme") {
            for k in c.kids() {
                if let (Some(i), Some(v)) = (NAMES.iter().position(|n| *n == k.name()), k.kids().next().and_then(|v| base(&v))) {
                    t.colors[i] = v;
                }
            }
        }
        let face = |which: &str| Some(parts.deep(&["fontScheme", which, "latin"])?.tag.get("typeface")?.into_owned());
        if let Some(f) = face("majorFont").filter(|f| !f.is_empty()) {
            t.major = f;
        }
        if let Some(f) = face("minorFont").filter(|f| !f.is_empty()) {
            t.minor = f;
        }
        let list = |which: &str| parts.deep(&["fmtScheme", which]).map_or(Vec::new(), |l| l.kids().map(|k| k.raw.to_owned()).collect());
        (t.fills, t.lines, t.backs) = (list("fillStyleLst"), list("lnStyleLst"), list("bgFillStyleLst"));
        t
    }
}

/// Quelli di Office, se il tema non si legge.
const OFFICE: [[u8; 3]; 12] = [[0, 0, 0], [255, 255, 255], [31, 73, 125], [238, 236, 225], [79, 129, 189], [192, 80, 77], [155, 187, 89], [128, 100, 162], [75, 172, 198], [247, 150, 70], [0, 0, 255], [128, 0, 128]];

/// Quale colore del tema vogliono dire `bg1`, `tx1`, `bg2` e `tx2`: cambia fra un fondo chiaro e uno scuro.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Map([u8; 4]);

impl Default for Map {
    fn default() -> Self {
        Self([1, 0, 3, 2])
    }
}

impl Map {
    /// Da un `<p:clrMap>` o `<a:overrideClrMapping>`.
    pub fn read(n: &Node) -> Self {
        let mut m = Self::default();
        for (i, name) in ["bg1", "tx1", "bg2", "tx2"].iter().enumerate() {
            if let Some(v) = n.tag.get(name).and_then(|v| NAMES.iter().position(|n| *n == v)) {
                m.0[i] = v as u8;
            }
        }
        m
    }
}

/// Ciò che serve per capire un colore.
#[derive(Clone, Copy)]
pub struct Palette<'a> {
    pub theme: &'a Theme,
    pub map: Map,
    /// Il colore che la forma dà al suo aspetto pronto (`phClr`).
    pub own: Option<Rgba>,
}

impl Palette<'_> {
    fn scheme(&self, name: &str) -> Option<Rgba> {
        if name == "phClr" {
            return self.own;
        }
        let i = match ["bg1", "tx1", "bg2", "tx2"].iter().position(|n| *n == name) {
            Some(i) => self.map.0[i] as usize,
            None => NAMES.iter().position(|n| *n == name)?,
        };
        let [r, g, b] = self.theme.colors[i];
        Some([r, g, b, 255])
    }

    /// Il colore scritto dentro a un elemento (`<a:solidFill>`, `<a:buClr>`...).
    pub fn within(&self, n: &Node) -> Option<Rgba> {
        n.kids().find_map(|k| self.color(&k))
    }

    /// Un elemento che è un colore.
    pub fn color(&self, n: &Node) -> Option<Rgba> {
        let start = if n.name() == "schemeClr" {
            self.scheme(&n.tag.get("val")?)?
        } else {
            let [r, g, b] = base(n)?;
            [r, g, b, 255]
        };
        if n.inner.is_empty() {
            return Some(start);
        }
        let mut c = [start[0], start[1], start[2]].map(|v| f32::from(v) / 255.0);
        let mut alpha = f32::from(start[3]) / 255.0;
        for k in n.kids() {
            let v = k.val().unwrap_or(100_000) as f32 / 100_000.0;
            let hsl = |c: [f32; 3], f: &dyn Fn(&mut [f32; 3])| {
                let mut h = to_hsl(c);
                f(&mut h);
                from_hsl([h[0], h[1].clamp(0.0, 1.0), h[2].clamp(0.0, 1.0)])
            };
            match k.name() {
                "lumMod" => c = hsl(c, &|h| h[2] *= v),
                "lumOff" => c = hsl(c, &|h| h[2] += v),
                "lum" => c = hsl(c, &|h| h[2] = v),
                "satMod" => c = hsl(c, &|h| h[1] *= v),
                "satOff" => c = hsl(c, &|h| h[1] += v),
                "sat" => c = hsl(c, &|h| h[1] = v),
                "hueMod" => c = hsl(c, &|h| h[0] = wrap(h[0] * v)),
                "hueOff" => c = hsl(c, &|h| h[0] = wrap(h[0] + k.val().unwrap_or(0) as f32 / 21_600_000.0)),
                "comp" => c = hsl(c, &|h| h[0] = wrap(h[0] + 0.5)),
                "shade" => c = c.map(|x| bent(straight(x) * v)),
                "tint" => c = c.map(|x| bent(1.0 - (1.0 - straight(x)) * v)),
                "inv" => c = c.map(|x| 1.0 - x),
                "gray" => c = [0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]; 3],
                "alpha" => alpha = v,
                "alphaMod" => alpha *= v,
                "alphaOff" => alpha += v,
                _ => {}
            }
        }
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        Some([byte(c[0]), byte(c[1]), byte(c[2]), byte(alpha)])
    }
}

fn wrap(h: f32) -> f32 {
    h - rusty_math::floorf(h)
}

/// Da com'è scritto a quanta luce fa, e viceversa.
fn straight(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { libm::powf((v + 0.055) / 1.055, 2.4) }
}

fn bent(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * libm::powf(v, 1.0 / 2.4) - 0.055 }
}

fn to_hsl([r, g, b]: [f32; 3]) -> [f32; 3] {
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((high + low) / 2.0, high - low);
    if d <= 0.0 {
        return [0.0, 0.0, l];
    }
    let s = if l > 0.5 { d / (2.0 - high - low) } else { d / (high + low) };
    let h = if high == r { (g - b) / d } else if high == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    [wrap(h / 6.0), s, l]
}

fn from_hsl([h, s, l]: [f32; 3]) -> [f32; 3] {
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    [h + 1.0 / 3.0, h, h - 1.0 / 3.0].map(|t| {
        let t = wrap(t);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    })
}

fn hex(v: &str) -> Option<[u8; 3]> {
    let v = u32::from_str_radix(v.get(..6)?, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Un colore che non viene dal tema, prima dei ritocchi.
fn base(n: &Node) -> Option<[u8; 3]> {
    match n.name() {
        "srgbClr" => hex(&n.tag.get("val")?),
        "sysClr" => n.tag.get("lastClr").and_then(|v| hex(&v)).or_else(|| Some(if n.is("val", "window") { [255; 3] } else { [0; 3] })),
        "scrgbClr" => {
            let part = |name| bent(n.number(name).unwrap_or(0) as f32 / 100_000.0);
            Some([part("r"), part("g"), part("b")].map(|v| (v * 255.0 + 0.5) as u8))
        }
        "hslClr" => {
            let part = |name| n.number(name).unwrap_or(0) as f32;
            let c = from_hsl([wrap(part("hue") / 21_600_000.0), (part("sat") / 100_000.0).clamp(0.0, 1.0), (part("lum") / 100_000.0).clamp(0.0, 1.0)]);
            Some(c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8))
        }
        "prstClr" => {
            let name = n.tag.get("val")?;
            Some(PRESETS.iter().find(|p| p.0 == name).map_or([128; 3], |p| [(p.1 >> 16) as u8, (p.1 >> 8) as u8, p.1 as u8]))
        }
        _ => None,
    }
}

/// I colori con un nome che si incontrano davvero.
const PRESETS: &[(&str, u32)] = &[
    ("black", 0), ("white", 0xFFFFFF), ("red", 0xFF0000), ("green", 0x008000), ("blue", 0x0000FF), ("yellow", 0xFFFF00), ("orange", 0xFFA500),
    ("purple", 0x800080), ("gray", 0x808080), ("grey", 0x808080), ("ltGray", 0xD3D3D3), ("lightGray", 0xD3D3D3), ("dkGray", 0xA9A9A9), ("darkGray", 0xA9A9A9),
    ("silver", 0xC0C0C0), ("navy", 0x000080), ("teal", 0x008080), ("maroon", 0x800000), ("olive", 0x808000), ("lime", 0x00FF00), ("aqua", 0x00FFFF), ("cyan", 0x00FFFF),
    ("magenta", 0xFF00FF), ("fuchsia", 0xFF00FF), ("pink", 0xFFC0CB), ("brown", 0xA52A2A), ("gold", 0xFFD700), ("beige", 0xF5F5DC), ("ivory", 0xFFFFF0), ("coral", 0xFF7F50),
    ("crimson", 0xDC143C), ("indigo", 0x4B0082), ("khaki", 0xF0E68C), ("lavender", 0xE6E6FA), ("salmon", 0xFA8072), ("skyBlue", 0x87CEEB), ("steelBlue", 0x4682B4),
    ("tan", 0xD2B48C), ("tomato", 0xFF6347), ("turquoise", 0x40E0D0), ("violet", 0xEE82EE), ("wheat", 0xF5DEB3), ("whiteSmoke", 0xF5F5F5), ("gainsboro", 0xDCDCDC),
    ("dkBlue", 0x00008B), ("darkBlue", 0x00008B), ("dkGreen", 0x006400), ("darkGreen", 0x006400), ("dkRed", 0x8B0000), ("darkRed", 0x8B0000), ("dkOrange", 0xFF8C00),
    ("ltBlue", 0xADD8E6), ("lightBlue", 0xADD8E6), ("ltGreen", 0x90EE90), ("lightGreen", 0x90EE90), ("ltYellow", 0xFFFFE0), ("lightYellow", 0xFFFFE0), ("chocolate", 0xD2691E),
    ("slateGray", 0x708090), ("dimGray", 0x696969), ("royalBlue", 0x4169E1), ("cornflowerBlue", 0x6495ED), ("forestGreen", 0x228B22), ("seaGreen", 0x2E8B57), ("limeGreen", 0x32CD32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn look(xml: &str) -> Rgba {
        let t = Theme { colors: OFFICE, ..Theme::default() };
        Palette { theme: &t, map: Map::default(), own: Some([10, 20, 30, 255]) }.color(&Node::first(xml).unwrap()).unwrap()
    }

    #[test]
    fn colors_are_what_powerpoint_says() {
        assert_eq!(look("<a:schemeClr val='accent1'/>"), [79, 129, 189, 255]);
        assert_eq!(look("<a:schemeClr val='tx1'/>"), [0, 0, 0, 255]);
        assert_eq!(look("<a:schemeClr val='phClr'/>"), [10, 20, 30, 255]);
        // «Più chiaro 80%» e «Più scuro 25%» del menu dei colori: B8CCE4 è il 40% più chiaro... scritti come fa PowerPoint.
        let near = |a: Rgba, b: [u8; 3]| (0..3).all(|i| a[i].abs_diff(b[i]) <= 1);
        assert!(near(look("<a:schemeClr val='accent1'><a:lumMod val='20000'/><a:lumOff val='80000'/></a:schemeClr>"), [0xDC, 0xE6, 0xF2]));
        assert!(near(look("<a:schemeClr val='accent1'><a:lumMod val='75000'/></a:schemeClr>"), [0x37, 0x60, 0x92]));
        assert_eq!(look("<a:srgbClr val='FF8000'><a:alpha val='50000'/></a:srgbClr>"), [255, 128, 0, 128]);
        assert_eq!(look("<a:prstClr val='white'><a:shade val='0'/></a:prstClr>"), [0, 0, 0, 255]);
    }
}
