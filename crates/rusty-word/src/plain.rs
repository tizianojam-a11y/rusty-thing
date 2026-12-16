//! Il testo semplice, scritto come lo si è trovato: stesse lettere, stessi a capo.

use crate::{Doc, Origin, Para, Style, Trouble, para::Run};
use alloc::{string::String, vec, vec::Vec};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Letters {
    #[default]
    Utf8,
    /// UTF-8 col suo segno all'inizio.
    Marked,
    Utf16(bool),
    /// Quello di Windows in Occidente, prima di UTF-8.
    Windows,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Writing {
    letters: Letters,
    /// A capo con due segni, come Windows.
    both: bool,
}

/// I posti da 0x80 a 0x9F di Windows-1252. Gli altri sono uguali a Unicode.
const WINDOWS: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›',
    'œ', '\u{9D}', 'ž', 'Ÿ',
];

pub(crate) fn open(bytes: &[u8]) -> Result<Doc, Trouble> {
    let wide = |b: &[u8], little: bool| {
        let units: Vec<u16> = b.as_chunks().0.iter().map(|c| if little { u16::from_le_bytes(*c) } else { u16::from_be_bytes(*c) }).collect();
        String::from_utf16_lossy(&units)
    };
    let (text, letters) = match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => (String::from_utf8_lossy(rest).into_owned(), Letters::Marked),
        [0xFF, 0xFE, rest @ ..] => (wide(rest, true), Letters::Utf16(true)),
        [0xFE, 0xFF, rest @ ..] => (wide(rest, false), Letters::Utf16(false)),
        _ => match core::str::from_utf8(bytes) {
            Ok(t) => (t.into(), Letters::Utf8),
            Err(_) => (bytes.iter().map(|b| if let 0x80..0xA0 = b { WINDOWS[(b - 0x80) as usize] } else { *b as char }).collect(), Letters::Windows),
        },
    };
    // Gli zeri non sono testo: è un altro tipo di file.
    if text.contains('\0') {
        return Err(Trouble::Not);
    }
    let both = text.contains("\r\n");
    let mut doc = Doc {
        paras: Vec::new(),
        tables: Vec::new(),
        pictures: Vec::new(),
        inks: vec![crate::Ink::default()],
        shapes: Vec::new(),
        styles: vec![Style::default()],
        links: vec![String::new()],
        labels: false,
        lists: Vec::new(),
        origin: Origin::Text(Writing { letters, both }),
        history: Default::default(),
    };
    doc.styles[0].run.half = Some(21);
    doc.mold("");
    // `split` e non `lines`: un a capo in fondo è una riga vuota, e deve tornare com'era.
    for line in text.split('\n') {
        let text: String = line.strip_suffix('\r').unwrap_or(line).into();
        let runs = if text.is_empty() { Vec::new() } else { vec![Run { len: text.len() as u32, ..Run::default() }] };
        doc.paras.push(Para { text, runs, ..Para::default() });
    }
    Ok(doc)
}

pub(crate) fn save(doc: &Doc, how: &Writing) -> Vec<u8> {
    let end = if how.both { "\r\n" } else { "\n" };
    let mut text = String::with_capacity(doc.paras.iter().map(|p| p.text.len() + end.len()).sum());
    for (i, p) in doc.paras.iter().enumerate() {
        if i > 0 {
            text.push_str(end);
        }
        // Una riga spezzata dentro a un paragrafo, incollata da un altro documento.
        text.push_str(&p.text);
    }
    match how.letters {
        Letters::Utf8 => text.into_bytes(),
        Letters::Marked => [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat(),
        Letters::Utf16(little) => core::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(|u| if little { u.to_le_bytes() } else { u.to_be_bytes() }).collect(),
        Letters::Windows => {
            let one = |c: char| match c {
                '\0'..='\x7F' | '\u{A0}'..='\u{FF}' => Some(c as u8),
                c => WINDOWS.iter().position(|w| *w == c).map(|i| i as u8 + 0x80),
            };
            // Con una lettera che lì non esiste si passa a UTF-8, e lo si segna.
            text.chars().map(one).collect::<Option<Vec<u8>>>().unwrap_or_else(|| [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat())
        }
    }
}
