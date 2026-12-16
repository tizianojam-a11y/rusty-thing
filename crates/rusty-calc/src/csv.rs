//! Le tabelle scritte come testo: `.csv`.

use crate::{
    Book, Trouble,
    book::{Cell, Row},
    format::show,
    value::{Entry, Tongue, Value, read},
};
use alloc::{borrow::Cow, string::String, vec::Vec};
use core::mem::take;

/// Quante celle si leggono: come per un `.xlsx`.
const CELLS: usize = 400_000;

/// Le lettere di Windows che non stanno dove uno se le aspetta.
const WINDOWS: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

fn text(data: &[u8]) -> Cow<'_, str> {
    if let Some(rest) = data.strip_prefix(&[0xFF, 0xFE]) {
        return char::decode_utf16(rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))).map(|c| c.unwrap_or('\u{FFFD}')).collect();
    }
    let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
    match core::str::from_utf8(data) {
        Ok(s) => s.into(),
        Err(_) => data.iter().map(|b| if (0x80..0xA0).contains(b) { WINDOWS[*b as usize - 0x80] } else { *b as char }).collect(),
    }
}

/// Cosa separa le colonne: il segno che nelle prime righe torna sempre lo stesso numero di volte.
fn mark(s: &str) -> u8 {
    let score = |m: u8| {
        let (mut counts, mut n, mut quoted) = (Vec::new(), 0u32, false);
        for b in s.bytes().take(16 << 10) {
            match b {
                b'"' => quoted = !quoted,
                b'\n' if !quoted => counts.push(take(&mut n)),
                b if b == m && !quoted => n += 1,
                _ => {}
            }
        }
        if counts.is_empty() {
            counts.push(n);
        }
        let first = counts[0];
        (counts.iter().filter(|c| **c == first && first > 0).count(), first)
    };
    // A parità, il primo.
    [b';', b'\t', b',', b'|'].into_iter().rev().max_by_key(|m| score(*m)).filter(|m| score(*m).1 > 0).unwrap_or(b';')
}

/// Il valore di una casella. I codici con gli zeri davanti e i numeri troppo lunghi restano testo: come numeri perderebbero cifre.
fn value(s: &str, comma: bool, t: Tongue, now: f64) -> Entry {
    let s = s.trim_matches(' ');
    let digits = s.trim_start_matches(['-', '+']);
    let zeros = digits.len() > 1 && digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit());
    let plain = |s: &str| Entry { value: if s.is_empty() { Value::Empty } else { s.into() }, code: None };
    if s.starts_with(['=', '\'']) || zeros || digits.bytes().filter(u8::is_ascii_digit).count() > 15 {
        return plain(s);
    }
    if comma {
        // Se la virgola separa le colonne, i decimali hanno il punto.
        if let Ok(n) = s.parse::<f64>() {
            if n.is_finite() && digits.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
                return Entry { value: n.into(), code: None };
            }
        }
    }
    read(s, t, now)
}

impl Book {
    /// Un libro nuovo con dentro un `.csv`.
    pub fn from_csv(data: &[u8], t: Tongue, now: f64) -> Result<Self, Trouble> {
        let s = text(data);
        if s.contains('\0') {
            return Err(Trouble::Not);
        }
        let (mut s, mut m) = (&*s, None);
        // Excel lo dice nella prima riga.
        if let Some(rest) = s.strip_prefix("sep=").filter(|r| r.len() > 1) {
            m = Some(rest.as_bytes()[0]);
            s = rest[1..].trim_start_matches(['\r', '\n']);
        }
        let m = m.unwrap_or_else(|| mark(s));
        let mut b = Self::blank(t, now);
        let (mut rows, mut cells, mut room): (Vec<Row>, Vec<Cell>, usize) = (Vec::new(), Vec::new(), CELLS);
        let (mut at, mut col, mut row) = (0, 0u32, 0u32);
        let bytes = s.as_bytes();
        let mut wide: Vec<u32> = Vec::new();
        let mut field = String::new();
        while at < bytes.len() {
            field.clear();
            let quoted = bytes[at] == b'"';
            if quoted {
                at += 1;
                loop {
                    let end = s[at..].find('"').map_or(s.len(), |i| at + i);
                    field.push_str(&s[at..end]);
                    at = end + 1;
                    // Due virgolette sono una virgoletta.
                    if bytes.get(at) != Some(&b'"') {
                        break;
                    }
                    field.push('"');
                    at += 1;
                }
                at = at.min(s.len());
            }
            let end = bytes[at..].iter().position(|b| *b == m || *b == b'\n' || *b == b'\r').map_or(s.len(), |i| at + i);
            field.push_str(&s[at..end]);
            if !field.is_empty() && col < crate::place::COLS as u32 {
                room = room.checked_sub(1).ok_or(Trouble::Big)?;
                let e = value(&field, m == b',', t, now);
                let style = e.code.map_or(0, |c| b.styles.with(0, &|l| l.code = c.into()));
                if wide.len() <= col as usize {
                    wide.resize(col as usize + 1, 0);
                }
                wide[col as usize] = wide[col as usize].max(field.chars().count() as u32);
                cells.push(Cell { col: col as u16, style, formula: None, value: e.value });
            }
            col += 1;
            at = end;
            if bytes.get(at) == Some(&m) {
                at += 1;
                continue;
            }
            at += if bytes[at..].starts_with(b"\r\n") { 2 } else { 1 };
            if !cells.is_empty() {
                cells.shrink_to_fit();
                rows.push(Row { at: row, cells: take(&mut cells), ..Row::default() });
            }
            (row, col) = (row + 1, 0);
            if row >= crate::place::ROWS {
                return Err(Trouble::Big);
            }
        }
        if !cells.is_empty() {
            rows.push(Row { at: row, cells, ..Row::default() });
        }
        let sheet = &mut b.sheets[0];
        sheet.rows = rows;
        // Le colonne si allargano quanto basta a ciò che c'è scritto.
        for (i, w) in wide.iter().enumerate().filter(|w| *w.1 > 8) {
            sheet.cols.push(crate::book::Cols { from: i as u16, to: i as u16, look: crate::book::Band { size: (*w).min(50) as f32 + 1.7, ..Default::default() } });
        }
        sheet.touched = true;
        b.chain.stale();
        Ok(b)
    }

    /// Un foglio come `.csv`: ciò che si vede, riga per riga.
    pub fn to_csv(&self, sheet: u16) -> Vec<u8> {
        let mark = if self.tongue == Tongue::En { ',' } else { ';' };
        // Con questo davanti, Excel capisce le accentate.
        let mut out = String::from("\u{FEFF}");
        let s = &self.sheets[sheet as usize];
        let Some(used) = s.used() else { return out.into_bytes() };
        let mut next = 0;
        for r in s.between(0, used.to.row) {
            (next..r.at).for_each(|_| out.push_str("\r\n"));
            let mut col = 0;
            for c in r.cells.iter().take_while(|c| c.col <= used.to.col) {
                (col..c.col).for_each(|_| out.push(mark));
                col = c.col;
                let shown = match &c.value {
                    Value::Text(t) => t.as_ref().into(),
                    v => show(v, &self.styles.get(c.style).code, self.tongue).0,
                };
                let shown = shown.trim();
                if shown.contains([mark, '"', '\n', '\r']) {
                    out.push('"');
                    out.push_str(&shown.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(shown);
                }
            }
            out.push_str("\r\n");
            next = r.at + 1;
        }
        out.into_bytes()
    }
}
