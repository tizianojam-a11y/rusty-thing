//! Nomi, misure e date: come si ordinano, come si accorciano, come si scrivono.

use alloc::{format, string::String, vec::Vec};
use core::iter::repeat_n;
use rusty_sdk::files::When;
use rusty_ui::{
    font::{ELLIPSIS, Font},
    strings::{Lang, MONTHS},
};

/// Dopo quanti byte un nome è troppo lungo per la chiave: oltre, l'ordine non si guarda più.
const KEY: usize = 64;

/// La chiave per ordinare: maiuscole e accenti non contano, e "foto 2" viene prima di "foto 10".
pub fn key(name: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(KEY);
    let mut rest = name;
    while let Some(c) = rest.chars().next() {
        if key.len() >= KEY {
            break;
        }
        if c.is_ascii_digit() {
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            let number = rest[..end].trim_start_matches('0');
            // Prima quante cifre, poi le cifre: a parità di cifre l'ordine è quello dei numeri.
            key.extend([b'0', number.len().min(255) as u8]);
            key.extend(number.bytes());
            rest = &rest[end..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        let mut utf8 = [0; 4];
        c.to_lowercase().for_each(|c| key.extend(plain(c).encode_utf8(&mut utf8).bytes()));
    }
    key
}

/// Senza accento, per le lettere europee.
fn plain(c: char) -> char {
    match c {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' | 'ø' => 'o',
        'ù'..='ü' => 'u',
        _ => c,
    }
}

/// Nome e tipo, col suo punto: "mare.jpg" è "mare" e ".jpg". Le cartelle non hanno tipo.
pub fn split(name: &str, folder: bool) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && !folder => name.split_at(at),
        _ => (name, ""),
    }
}

/// Lo stesso nome quando è già preso: "mare (2).jpg". La prima volta è quello vero.
pub fn numbered(name: &str, folder: bool, n: u32) -> String {
    let (stem, kind) = split(name, folder);
    if n < 2 { name.into() } else { format!("{stem} ({n}){kind}") }
}

/// Si può scrivere in un nome: le altre lettere non le vogliono né exFAT né Windows.
pub fn allowed(c: char) -> bool {
    !c.is_control() && !matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|')
}

/// Il tipo di file dal nome: solo per scegliere l'icona, perché l'anteprima guarda il contenuto.
pub fn is_picture(name: &str) -> bool {
    let kind = split(name, false).1;
    [".jpg", ".jpeg", ".png", ".bmp"].iter().any(|k| kind.eq_ignore_ascii_case(k))
}

/// Accorciato in mezzo per stare in `width`: la fine dice il tipo e il numero, e si deve vedere.
pub fn shorten(name: &str, font: &Font, width: i32) -> String {
    if font.width(name.chars()) <= width {
        return name.into();
    }
    let room = width - font.advance(ELLIPSIS);
    let fits = |room: i32, chars: &mut dyn Iterator<Item = char>| {
        let mut left = room;
        chars.take_while(|&c| (left -= font.advance(c), left >= 0).1).map(char::len_utf8).sum::<usize>()
    };
    let end = fits(room * 2 / 5, &mut name.chars().rev());
    let tail = &name[name.len() - end..];
    let start = fits(room - font.width(tail.chars()), &mut name.chars());
    format!("{}{ELLIPSIS}{tail}", &name[..start])
}

/// A capo tra le parole, o dove capita se una parola è più lunga di una riga. Al massimo `most` righe: se ne restano,
/// l'ultima ha i puntini.
pub fn wrap(text: &str, font: &Font, width: i32, most: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut rest = paragraph.trim_end();
        loop {
            if lines.len() == most {
                if let Some(last) = lines.last_mut() {
                    cut(last, font, width);
                }
                return lines;
            }
            let (mut w, mut end, mut word) = (0, rest.len(), None);
            for (i, c) in rest.char_indices() {
                w += font.advance(c);
                if c == ' ' {
                    word = Some(i);
                } else if w > width && i > 0 {
                    end = word.filter(|&w| w > 0).unwrap_or(i);
                    break;
                }
            }
            lines.push(rest[..end].trim_end().into());
            rest = rest[end..].trim_start();
            if rest.is_empty() {
                break;
            }
        }
    }
    lines
}

fn cut(line: &mut String, font: &Font, width: i32) {
    while font.width(line.chars()) + font.advance(ELLIPSIS) > width && line.pop().is_some() {}
    line.push(ELLIPSIS);
}

/// Come Windows: 1 GB sono 1024 MB. Così i numeri si confrontano col PC.
pub fn size(bytes: u64, lang: Lang) -> String {
    let (unit, shift) = match bytes {
        0..0x400 => return format!("{bytes} byte{}", if lang.words() == Lang::En && bytes != 1 { "s" } else { "" }),
        0x400..0x10_0000 => ("KB", 10),
        0x10_0000..0x4000_0000 => ("MB", 20),
        0x4000_0000..0x100_0000_0000 => ("GB", 30),
        _ => ("TB", 40),
    };
    let tenths = (bytes as u128 * 10 >> shift) as u64;
    match (tenths, lang.comma()) {
        (100.., _) => format!("{} {unit}", tenths / 10),
        (_, true) => format!("{},{} {unit}", tenths / 10, tenths % 10),
        (_, false) => format!("{}.{} {unit}", tenths / 10, tenths % 10),
    }
}

/// Con le migliaia staccate: "12.480", o "12,480" in inglese.
pub fn count(n: usize, lang: Lang) -> String {
    let digits = format!("{n}");
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(if lang.comma() { '.' } else { ',' });
        }
        out.push(c);
    }
    out
}

/// "16 dicembre 2026, 9:30". Vuoto se la data non ha senso.
pub fn date(when: When, lang: Lang) -> String {
    let month = MONTHS[lang as usize].get((when.month() as usize).wrapping_sub(1));
    match month {
        Some(month) if when.day() > 0 => format!("{} {month} {}, {}:{:02}", when.day(), when.year(), when.hour(), when.minute()),
        _ => String::new(),
    }
}

/// I tabulatori diventano spazi, e ciò che non si può disegnare sparisce.
pub fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\t' => out.extend(repeat_n(' ', 4)),
            '\n' => out.push(c),
            '\u{FEFF}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_ui::font::SMALL;
    use std::vec;

    #[test]
    fn names_sort_like_a_person_would() {
        let want = ["2 cose", "10 cose", "Àncora", "anta", "foto 2.jpg", "foto 10.jpg", "Foto 010b.jpg", "zeta"];
        let mut got = want;
        got.reverse();
        got.sort_by_key(|n| key(n));
        assert_eq!(got, want);
        key(&"9".repeat(300));
        key(&"漢".repeat(300));
    }

    #[test]
    fn the_kind_survives() {
        assert_eq!((split("mare.jpg", false), split("v1.2", true), split(".nomedia", false), split("a.tar.gz", false)), (("mare", ".jpg"), ("v1.2", ""), (".nomedia", ""), ("a.tar", ".gz")));
        assert_eq!((numbered("mare.jpg", false, 1), numbered("mare.jpg", false, 2), numbered("v1.2", true, 3)), ("mare.jpg".into(), "mare (2).jpg".into(), "v1.2 (3)".into()));
        assert!(is_picture("A.JPG") && !is_picture("jpg") && !is_picture("a.txt"));
    }

    #[test]
    fn long_names_fit_and_keep_their_end() {
        for name in ["IMG_20261216_093012_burst_0001.jpeg", "漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字", "è lunghissimo davvero questo nome senza fine è"] {
            for width in (60..500).step_by(7) {
                let s = shorten(name, &SMALL, width);
                assert!(SMALL.width(s.chars()) <= width, "{s} in {width}");
                assert!(s.ends_with(name.chars().next_back().unwrap()) || width < 80, "{s}");
            }
        }
    }

    #[test]
    fn text_goes_to_the_next_line() {
        let text = "una riga breve\n\nuna riga molto più lunga che di sicuro non sta tutta in trecento pixel\nparolasenzaspazilunghissimachenonfiniscemaieancoraancora";
        let lines = wrap(text, &SMALL, 300, 20);
        assert!(lines.iter().all(|l| SMALL.width(l.chars()) <= 300), "{lines:?}");
        assert_eq!((lines[0].as_str(), lines[1].as_str()), ("una riga breve", ""));
        assert_eq!(lines.concat().replace(' ', ""), text.replace([' ', '\n'], ""));
        let few = wrap(text, &SMALL, 300, 3);
        assert_eq!(few.len(), 3);
        assert!(few[2].ends_with(ELLIPSIS) && SMALL.width(few[2].chars()) <= 300);
        assert_eq!(wrap("", &SMALL, 300, 3), Vec::<String>::new());
        assert_eq!(wrap("漢", &SMALL, 1, 3), vec![String::from("漢")], "una lettera ci va comunque");
    }

    #[test]
    fn sizes_dates_and_counts() {
        let sizes = [0, 1, 1023, 1024, 10 << 10, 5_100_000, 7_900_000_000, u64::MAX].map(|n| size(n, Lang::It));
        assert_eq!(sizes[..7], ["0 byte", "1 byte", "1023 byte", "1,0 KB", "10 KB", "4,8 MB", "7,3 GB"]);
        assert_eq!((size(2, Lang::En), size(5_100_000, Lang::En)), ("2 bytes".into(), "4.8 MB".into()));
        assert_eq!((count(7, Lang::It), count(12_480, Lang::It), count(1_000_000, Lang::En)), ("7".into(), "12.480".into(), "1,000,000".into()));
        let when = When((46 << 25) | (12 << 21) | (16 << 16) | (9 << 11) | (5 << 5));
        assert_eq!(date(when, Lang::It), "16 dicembre 2026, 9:05");
        assert_eq!(date(When(0), Lang::It), "");
    }
}
