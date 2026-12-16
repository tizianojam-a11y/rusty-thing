//! I formati dei numeri: `#,##0.00`, `dd/mm/yyyy`, `0%`... Nel file sono scritti all'inglese; a schermo, nella lingua di chi legge.

use crate::{
    date::{Moment, moment},
    value::{Tongue, Value, fixed, plain},
};
use alloc::{format, string::String, vec::Vec};

/// I formati che nel file hanno solo un numero. Le date corte seguono la lingua.
pub fn builtin(id: u32, t: Tongue) -> &'static str {
    let it = t != Tongue::En;
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5..=8 | 42 | 44 => {
            if it {
                "#,##0.00 [$€-410];-#,##0.00 [$€-410]"
            } else {
                "$#,##0.00;-$#,##0.00"
            }
        }
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => {
            if it {
                "dd/mm/yyyy"
            } else {
                "m/d/yyyy"
            }
        }
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => {
            if it {
                "dd/mm/yyyy h:mm"
            } else {
                "m/d/yyyy h:mm"
            }
        }
        37 | 38 => "#,##0;(#,##0)",
        39 | 40 => "#,##0.00;(#,##0.00)",
        41 => "#,##0",
        43 => "#,##0.00",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => "General",
    }
}

pub(crate) const MONTHS: [[&str; 12]; 2] = [
    ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
];
const DAYS: [[&str; 7]; 2] = [
    ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"],
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
];

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    /// `0`, `#` o `?`.
    Digit(u8),
    Point,
    Comma,
    Percent,
    /// `E+`, o `E-` che scrive solo il meno.
    Power(bool),
    Text(String),
    /// Una lettera di data, e quante volte. Maiuscola se è un tempo che non ricomincia (`[h]`).
    Date(char, usize),
    Noon,
    Slash,
    General,
    /// Il testo della cella.
    Whole,
}

struct Section {
    toks: Vec<Tok>,
    color: Option<u32>,
    when: Option<(u8, f64)>,
}

fn section(code: &str) -> Section {
    let (mut toks, mut color, mut when): (Vec<Tok>, _, _) = (Vec::new(), None, None);
    let text = |toks: &mut Vec<Tok>, s: &str| match toks.last_mut() {
        Some(Tok::Text(t)) => t.push_str(s),
        _ => toks.push(Tok::Text(s.into())),
    };
    let starts = |s: &str, what: &str| s.get(..what.len()).is_some_and(|s| s.eq_ignore_ascii_case(what));
    let mut rest = code;
    while let Some(c) = rest.chars().next() {
        let here = &rest[..c.len_utf8()];
        let after = &rest[c.len_utf8()..];
        rest = after;
        match c {
            '"' => {
                let end = after.find('"').unwrap_or(after.len());
                text(&mut toks, &after[..end]);
                rest = after.get(end + 1..).unwrap_or("");
            }
            '\\' | '_' | '*' => {
                if let Some(n) = after.chars().next() {
                    rest = &after[n.len_utf8()..];
                    // `_x` lascia il posto di una x, `*x` riempie: qui bastano uno spazio e niente.
                    match c {
                        '\\' => text(&mut toks, &after[..n.len_utf8()]),
                        '_' => text(&mut toks, " "),
                        _ => {}
                    }
                }
            }
            '[' => {
                let end = after.find(']').unwrap_or(after.len());
                let inner = &after[..end];
                rest = after.get(end + 1..).unwrap_or("");
                if let Some(money) = inner.strip_prefix('$') {
                    text(&mut toks, money.split('-').next().unwrap_or(""));
                } else if let Some(n) = inner.chars().next().filter(|c| matches!(c, 'h' | 'H' | 'm' | 'S' | 's')).filter(|n| inner.chars().all(|c| c == *n)) {
                    toks.push(Tok::Date(n.to_ascii_uppercase(), inner.len()));
                } else if inner.starts_with(['<', '>', '=']) {
                    let split = inner.find(|c: char| !matches!(c, '<' | '>' | '=')).unwrap_or(inner.len());
                    let op = match &inner[..split] {
                        "<" => 0,
                        "<=" => 1,
                        ">" => 2,
                        ">=" => 3,
                        "=" => 4,
                        _ => 5,
                    };
                    when = inner[split..].trim().parse().ok().map(|n| (op, n));
                } else {
                    let names = [("red", 0xFF0000), ("blue", 0x0000FF), ("green", 0x00FF00), ("yellow", 0xFFFF00), ("cyan", 0x00FFFF), ("magenta", 0xFF00FF), ("white", 0xFFFFFF)];
                    color = color.or(names.iter().find(|n| n.0.eq_ignore_ascii_case(inner)).map(|n| n.1));
                }
            }
            '0' | '#' | '?' => toks.push(Tok::Digit(c as u8)),
            '.' => toks.push(Tok::Point),
            ',' => toks.push(Tok::Comma),
            '%' => toks.push(Tok::Percent),
            '/' => toks.push(Tok::Slash),
            '@' => toks.push(Tok::Whole),
            'E' | 'e' if after.starts_with(['+', '-']) => {
                toks.push(Tok::Power(after.starts_with('+')));
                rest = &after[1..];
            }
            'A' | 'a' if starts(after, "M/PM") => {
                toks.push(Tok::Noon);
                rest = &after[4..];
            }
            'A' | 'a' if starts(after, "/P") => {
                toks.push(Tok::Noon);
                rest = &after[2..];
            }
            'G' | 'g' if starts(after, "eneral") => {
                toks.push(Tok::General);
                rest = &after[6..];
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let low = c.to_ascii_lowercase();
                let more = after.chars().take_while(|x| x.to_ascii_lowercase() == low).count();
                toks.push(Tok::Date(low, more + 1));
                rest = &after[more..];
            }
            _ => text(&mut toks, here),
        }
    }
    Section { toks, color, when }
}

/// Le parti di un formato, divise dai punti e virgola che non stanno fra virgolette.
fn split(code: &str) -> Vec<&str> {
    let (mut out, mut start, mut quoted, mut skip) = (Vec::new(), 0, false, false);
    for (i, c) in code.char_indices() {
        match c {
            _ if skip => skip = false,
            '\\' => skip = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                out.push(&code[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&code[start..]);
    out
}

/// Il formato mostra una data o un'ora.
pub fn is_date(code: &str) -> bool {
    section(split(code)[0]).toks.iter().any(|t| matches!(t, Tok::Date(..) | Tok::Noon))
}

/// Un valore come lo mostra il suo formato, e il colore se il formato ne dice uno.
pub fn show(v: &Value, code: &str, t: Tongue) -> (String, Option<u32>) {
    let n = match v {
        Value::Empty => return (String::new(), None),
        Value::Bool(b) => return (t.truth(*b).into(), None),
        Value::Error(f) => return (f.name(t).into(), None),
        Value::Text(s) => {
            let parts = split(code);
            // Solo la quarta parte, o una sola con la chiocciola, riguarda i testi.
            let Some(code) = parts.get(3).or_else(|| parts.first().filter(|c| parts.len() == 1 && c.contains('@'))) else { return ((**s).into(), None) };
            let sec = section(code);
            let mut out = String::new();
            for k in &sec.toks {
                match k {
                    Tok::Whole => out.push_str(s),
                    Tok::Text(x) => out.push_str(x),
                    _ => {}
                }
            }
            return (out, sec.color);
        }
        Value::Number(n) => *n,
    };
    if code == "General" || code == "@" || code.is_empty() {
        return (plain(n, t, 10), None);
    }
    let sections: Vec<Section> = split(code).into_iter().take(3).map(section).collect();
    let fits = |s: &Section| match s.when {
        Some((0, x)) => n < x,
        Some((1, x)) => n <= x,
        Some((2, x)) => n > x,
        Some((3, x)) => n >= x,
        Some((4, x)) => n == x,
        Some((_, x)) => n != x,
        None => true,
    };
    let chosen = if sections.iter().any(|s| s.when.is_some()) {
        sections.iter().position(fits).unwrap_or(sections.len() - 1)
    } else if n < 0.0 && sections.len() > 1 {
        1
    } else if n == 0.0 && sections.len() > 2 {
        2
    } else {
        0
    };
    let s = &sections[chosen];
    // La parte dei negativi si scrive il segno da sola, se lo vuole.
    let bare = chosen == 1 && sections.iter().all(|s| s.when.is_none());
    let out = if s.toks.iter().any(|t| matches!(t, Tok::Date(..) | Tok::Noon)) { when(n, &s.toks, t) } else { Some(digits(if bare { -n } else { n }, &s.toks, t)) };
    (out.unwrap_or_else(|| "########".into()), s.color)
}

fn when(n: f64, toks: &[Tok], t: Tongue) -> Option<String> {
    let m: Moment = moment(n)?;
    let half = toks.contains(&Tok::Noon);
    let lang = usize::from(t == Tongue::En);
    let first = |s: &str, n| -> String { s.chars().take(n).collect() };
    let letter = |k: &Tok| if let Tok::Date(c, _) = k { Some(c.to_ascii_lowercase()) } else { None };
    let mut out = String::new();
    for (i, k) in toks.iter().enumerate() {
        match k {
            Tok::Date(c, many) => {
                // `m` dopo le ore, o prima dei secondi, sono i minuti.
                let minutes = *c == 'm' && *many < 3 && (toks[..i].iter().rev().find_map(letter) == Some('h') || toks[i + 1..].iter().find_map(letter) == Some('s'));
                let two = |v: u32| if *many >= 2 { format!("{v:02}") } else { format!("{v}") };
                let long = |v: f64| format!("{:0w$}", v as u64, w = (*many).min(9));
                out.push_str(&match (c, many) {
                    _ if minutes => two(m.minute),
                    ('y', 1..=2) => format!("{:02}", m.year % 100),
                    ('y', _) => format!("{}", m.year),
                    ('m', 1..=2) => two(m.month),
                    ('m', 3) => first(MONTHS[lang][m.month as usize - 1], 3),
                    ('m', 5) => first(MONTHS[lang][m.month as usize - 1], 1),
                    ('m', _) => MONTHS[lang][m.month as usize - 1].into(),
                    ('d', 1..=2) => two(m.day),
                    ('d', 3) => first(DAYS[lang][m.weekday as usize], 3),
                    ('d', _) => DAYS[lang][m.weekday as usize].into(),
                    ('h', _) => two(if half { (m.hour + 11) % 12 + 1 } else { m.hour }),
                    ('s', _) => two(m.second),
                    ('H', _) => long(n * 24.0 + 1e-9),
                    ('M', _) => long(n * 1440.0 + 1e-7),
                    _ => long(libm::round(n * 86_400.0)),
                });
            }
            Tok::Noon => out.push_str(if m.hour < 12 { "AM" } else { "PM" }),
            Tok::Text(s) => out.push_str(s),
            Tok::Slash => out.push('/'),
            Tok::Comma => out.push(','),
            Tok::Point => out.push(t.point()),
            // I decimi di secondo: il conto è al secondo.
            Tok::Digit(_) => out.push('0'),
            _ => {}
        }
    }
    Some(out)
}

/// La frazione più vicina con al più `most` cifre sotto.
fn fraction(v: f64, most: u32) -> (u64, u64) {
    let last = 10u64.pow(most.clamp(1, 3)) - 1;
    let away = |d: &u64| libm::fabs(v * *d as f64 - libm::round(v * *d as f64)) / *d as f64;
    let d = (1..=last).min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or(1);
    (libm::round(v * d as f64) as u64, d)
}

fn digits(n: f64, toks: &[Tok], t: Tongue) -> String {
    let is = |k: &Tok| matches!(k, Tok::Digit(_));
    let sign = if n < 0.0 { "-" } else { "" };
    let mut v = libm::fabs(n);
    v *= libm::pow(100.0, toks.iter().filter(|k| **k == Tok::Percent).count() as f64);
    let power = toks.iter().position(|k| matches!(k, Tok::Power(_)));
    let body = power.unwrap_or(toks.len());
    let point = toks[..body].iter().position(|k| *k == Tok::Point);
    let end = point.unwrap_or(body);
    let last = toks[..end].iter().rposition(is);
    // Le virgole dopo l'ultima cifra dividono per mille; in mezzo, separano le migliaia.
    let after = last.map_or(0, |l| toks[l + 1..end].iter().take_while(|k| **k == Tok::Comma).count())
        + point.and_then(|p| toks[p..body].iter().rposition(is).map(|l| toks[p + l + 1..body].iter().take_while(|k| **k == Tok::Comma).count())).unwrap_or(0);
    v /= libm::pow(1000.0, after as f64);
    let grouped = last.is_some_and(|l| toks[..l].contains(&Tok::Comma));
    let places = point.map_or(0, |p| toks[p..body].iter().filter(|k| is(k)).count()) as i32;

    if let Some(slash) = toks.iter().position(|k| *k == Tok::Slash).filter(|s| *s > 0 && is(&toks[s - 1])) {
        let many = toks[slash + 1..].iter().filter(|k| is(k)).count() as u32;
        let mixed = toks[..slash].iter().any(|k| matches!(k, Tok::Text(x) if x.contains(' ')));
        let whole = if mixed { libm::floor(v) } else { 0.0 };
        let (a, b) = fraction(v - whole, many);
        let (whole, a) = if a == b && mixed { (whole as u64 + 1, 0) } else { (whole as u64, a) };
        // Le frazioni stanno in colonna: sotto e sopra si riempiono di spazi.
        let wide = if mixed { many as usize } else { 0 };
        return match (whole, a) {
            (w, 0) if mixed => format!("{sign}{w}{:1$}", "", 2 + 2 * wide),
            (0, _) if mixed => format!("{sign} {a:>wide$}/{b:<wide$}"),
            (w, _) if mixed => format!("{sign}{w} {a:>wide$}/{b:<wide$}"),
            _ => format!("{sign}{a}/{b}"),
        };
    }

    let mut exponent = 0;
    if power.is_some() && v > 0.0 {
        let wide = toks[..end].iter().filter(|k| is(k)).count().max(1) as i32;
        // Con più cifre davanti l'esponente va a multipli: `##0.0E+0`.
        exponent = (libm::floor(libm::log10(v)) as i32).div_euclid(wide) * wide;
        let scale = |v: f64, e: i32| if e > 300 { v / 1e300 / libm::pow(10.0, (e - 300) as f64) } else { v / libm::pow(10.0, e as f64) };
        let mut m = scale(v, exponent);
        if fixed(m, places).split('.').next().is_some_and(|w| w.len() as i32 > wide) {
            exponent += wide;
            m = scale(v, exponent);
        }
        v = m;
    }
    let shown = fixed(v, places);
    let (whole, part) = shown.split_once('.').unwrap_or((&shown, ""));
    let zero = shown.bytes().all(|c| c == b'0' || c == b'.');

    // La parte intera si riempie dal fondo: ciò che avanza va tutto al primo posto.
    let mut left: Vec<String> = Vec::new();
    let mut stock: Vec<char> = if whole == "0" { Vec::new() } else { whole.chars().collect() };
    let first = toks[..end].iter().position(is);
    let mut written = 0;
    for (i, k) in toks[..end].iter().enumerate().rev() {
        match k {
            Tok::Digit(kind) => {
                let mut here = Vec::new();
                let mut put = |here: &mut Vec<char>, c: char| {
                    if grouped && written > 0 && written % 3 == 0 {
                        here.push(t.thousands());
                    }
                    here.push(c);
                    written += 1;
                };
                match (stock.pop(), kind) {
                    (Some(c), _) => put(&mut here, c),
                    (None, b'0') => put(&mut here, '0'),
                    (None, b'?') => here.push(' '),
                    _ => {}
                }
                if Some(i) == first {
                    while let Some(c) = stock.pop() {
                        put(&mut here, c);
                    }
                }
                left.push(here.into_iter().rev().collect());
            }
            Tok::Text(s) => left.push(s.clone()),
            Tok::Percent => left.push("%".into()),
            Tok::Slash => left.push("/".into()),
            Tok::General => left.push(plain(v, t, 10)),
            _ => {}
        }
    }
    let mut out: String = left.into_iter().rev().collect();
    if let Some(p) = point {
        out.push(t.point());
        let mut part: Vec<char> = part.chars().collect();
        let kinds: Vec<u8> = toks[p..body].iter().filter_map(|k| if let Tok::Digit(d) = k { Some(*d) } else { None }).collect();
        while part.last() == Some(&'0') && kinds.get(part.len() - 1) != Some(&b'0') {
            part.pop();
        }
        let mut next = part.into_iter();
        for k in &toks[p + 1..body] {
            match k {
                Tok::Digit(_) => out.extend(next.next()),
                Tok::Text(s) => out.push_str(s),
                Tok::Percent => out.push('%'),
                _ => {}
            }
        }
    }
    if let Some(p) = power {
        let wide = toks[p..].iter().filter(|k| is(k)).count().min(6);
        let sign = if exponent < 0 {
            "-"
        } else if toks[p] == Tok::Power(true) {
            "+"
        } else {
            ""
        };
        out.push_str(&format!("E{sign}{:0wide$}", exponent.abs()));
        toks[p..].iter().for_each(|k| if let Tok::Text(s) = k { out.push_str(s) });
    }
    if zero { out } else { format!("{sign}{out}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fault;

    fn it(v: f64, code: &str) -> String {
        show(&Value::Number(v), code, Tongue::It).0
    }

    #[test]
    fn numbers_follow_their_format() {
        for (v, code, want) in [
            (1234.5, "General", "1234,5"),
            (1234.567, "#,##0.00", "1.234,57"),
            (1234567.0, "#,##0", "1.234.567"),
            (12.0, "#,##0.00 [$€-410]", "12,00 €"),
            (-12.0, "#,##0.00\\ \"€\"", "-12,00 €"),
            (0.256, "0%", "26%"),
            (0.256, "0.0%", "25,6%"),
            (0.5, "#.##", ",5"),
            (2.0, "0.##", "2,"),
            (7.0, "000", "007"),
            (-5.0, "0;(0)", "(5)"),
            (0.0, "0;(0);\"-\"", "-"),
            (-0.001, "0.00", "0,00"),
            (12345.0, "0.00E+00", "1,23E+04"),
            (0.00012, "0.0E+0", "1,2E-4"),
            (12345.0, "##0.0E+0", "12,3E+3"),
            (3331234567.0, "000-000-0000", "333-123-4567"),
            (1500000.0, "0.0,,\" M\"", "1,5 M"),
            (2.5, "# ?/?", "2 1/2"),
            (0.333, "?/?", "1/3"),
            (5.0, "_-* #,##0.00_-", " 5,00 "),
            (150.0, "[>100]\"tanto\";\"poco\"", "tanto"),
            (9.0, "[>100]\"tanto\";\"poco\"", "poco"),
        ] {
            assert_eq!(it(v, code), want, "{v} {code}");
        }
        assert_eq!(show(&Value::Number(-3.0), "0;[Red]-0", Tongue::En), ("-3".into(), Some(0xFF0000)));
        assert_eq!(show(&Value::Number(1234.5), "#,##0.00", Tongue::En).0, "1,234.50");
        assert_eq!(show(&"ciao".into(), "0.00", Tongue::It).0, "ciao");
        assert_eq!(show(&"ciao".into(), "\"~\"@", Tongue::It).0, "~ciao");
        assert_eq!(show(&Value::Error(Fault::Missing), "0", Tongue::It).0, "#N/D");
    }

    #[test]
    fn dates_follow_their_format() {
        let day = 46_372.0 + (14.0 * 60.0 + 5.0) / 1440.0;
        for (code, want) in [
            ("dd/mm/yyyy", "16/12/2026"),
            ("d mmmm yyyy", "16 dicembre 2026"),
            ("ddd d-mmm-yy", "mer 16-dic-26"),
            ("h:mm AM/PM", "2:05 PM"),
            ("hh:mm:ss", "14:05:00"),
            ("yyyy-mm-dd\\Thh:mm", "2026-12-16T14:05"),
            ("[$-410]dddd", "mercoledì"),
            ("mm:ss", "05:00"),
        ] {
            assert_eq!(it(day, code), want, "{code}");
        }
        assert_eq!((it(1.5, "[h]:mm"), it(-1.0, "dd/mm/yyyy")), ("36:00".into(), "########".into()));
        assert!(is_date("dd/mm/yyyy") && !is_date("#,##0.00 [$€-410]") && !is_date("\"giorni\" 0") && !is_date("[Red]0"));
    }

    #[test]
    fn strange_formats_never_panic() {
        let mut seed = 3u32;
        let mut dice = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 9) as usize % n
        };
        let bits = ["0", "#", "?", ".", ",", "%", "E+", "/", "@", "\"", "\\", "_", "*", "[", "]", "$€-4", "h", "mm", "yyyy", "ss", "AM/PM", "General", ";", " ", "è", ">1"];
        for _ in 0..20_000 {
            let code: String = (0..dice(9)).map(|_| bits[dice(bits.len())]).collect();
            for v in [0.0, -1.5, 1e300, 1e-300, 46_372.6] {
                show(&Value::Number(v), &code, Tongue::It);
            }
            show(&"è".into(), &code, Tongue::It);
        }
    }
}
