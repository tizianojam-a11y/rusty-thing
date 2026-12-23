//! Caratteri e icone: immagini a 4 bit generate da `tools/fontgen`, lettura dei nomi di rete.

/// Un glifo: dove stanno i suoi pixel e come si appoggia alla riga di base.
pub struct Glyph {
    /// Primo byte in [`Font::bits`]; due pixel per byte, ogni riga comincia su un byte nuovo.
    pub at: u32,
    pub w: u8,
    pub h: u8,
    pub dx: i8,
    pub dy: i8,
    pub advance: u8,
}

pub struct Font {
    /// Altezza delle maiuscole: serve a centrare il testo in un riquadro.
    pub cap: i32,
    /// Il carattere del primo glifo: il corpo grande ha solo quelli che servono.
    pub first: char,
    pub bits: &'static [u8],
    pub glyphs: &'static [Glyph],
}

#[rustfmt::skip]
const fn g(at: u32, w: u8, h: u8, dx: i8, dy: i8, advance: u8) -> Glyph {
    Glyph { at, w, h, dx, dy, advance }
}

include!("../assets/glyphs.rs");

/// Ciò che si mostra al posto di un carattere illeggibile o che il font non ha.
pub const REPLACEMENT: char = '\u{FFFD}';
pub const ELLIPSIS: char = '…';
pub const BULLET: char = '•';

/// I caratteri dopo ASCII, Latin-1, Latin Extended-A e cirillico, nell'ordine di `tools/fontgen`.
const EXTRA: [char; 17] = [
    '€', BULLET, '–', '—', '‘', '’', '“', '”', ELLIPSIS, REPLACEMENT, '\u{E000}', '\u{E001}', '\u{E002}', '„', '‚', '‹', '›',
];
/// Dove cominciano, fra i glifi, Latin-1 con Latin Extended-A, il cirillico e gli altri.
const LATIN: usize = 95;
const CYRILLIC: usize = LATIN + 0x180 - 0xA0;
const OTHERS: usize = CYRILLIC + 0x60;

/// La forma che non si confonde: `I` con le grazie, `l` con la coda, `0` barrato. Per le password.
pub fn unambiguous(c: char) -> char {
    match c {
        'I' => '\u{E000}',
        'l' => '\u{E001}',
        '0' => '\u{E002}',
        _ => c,
    }
}

impl Font {
    /// Il glifo di `c`, o il segno di sostituzione se manca.
    pub fn glyph(&self, c: char) -> &Glyph {
        let i = match c {
            ' '..='~' => c as usize - 0x20,
            '\u{A0}'..='\u{17F}' => c as usize - 0xA0 + LATIN,
            '\u{400}'..='\u{45F}' => c as usize - 0x400 + CYRILLIC,
            _ => OTHERS + EXTRA.iter().position(|&e| e == c).unwrap_or(9),
        };
        // Dove manca anche il segno di sostituzione si mostra il primo glifo, e non ci si ferma.
        self.glyphs.get((i + 0x20).wrapping_sub(self.first as usize)).unwrap_or(&self.glyphs[0])
    }

    pub fn advance(&self, c: char) -> i32 {
        self.glyph(c).advance as i32
    }

    pub fn width(&self, text: impl Iterator<Item = char>) -> i32 {
        text.map(|c| self.advance(c)).sum()
    }

    /// Quanti caratteri entrano in `max` pixel. `None` se entra tutto; altrimenti il numero lascia
    /// lo spazio per i puntini.
    pub fn fit(&self, text: impl Iterator<Item = char>, max: i32) -> Option<usize> {
        let room = max - self.advance(ELLIPSIS);
        let (mut w, mut kept) = (0, 0);
        for (i, c) in text.enumerate() {
            w += self.advance(c);
            if w <= room {
                kept = i + 1;
            }
            if w > max {
                return Some(kept);
            }
        }
        None
    }
}

/// Le icone di [`ICONS`], quadrate, 32 px di lato.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Icon {
    Lock,
    Check,
    Back,
    Refresh,
    Wifi,
    Eye,
    EyeOff,
    Shift,
    ShiftOn,
    Caps,
    Backspace,
    Next,
    Sun,
    Globe,
    Bluetooth,
    Gamepad,
    Clock,
    Card,
    Chip,
    Speaker,
    Camera,
    Battery,
    Cable,
    Code,
    Folder,
    Page,
    Picture,
    Copy,
    Move,
    Pen,
    Trash,
    Mail,
    Reply,
    Forward,
    Send,
    Clip,
    Plus,
    Unread,
    Person,
    Minus,
    Fit,
    Save,
    Undo,
    Redo,
    Left,
    Center,
    Right,
    Both,
    Bullets,
    Numbers,
    Indent,
    Outdent,
    Cut,
    Paste,
    Search,
    Keyboard,
    Play,
    Grid,
    Hide,
    SortUp,
    SortDown,
    Wrap,
    Merge,
    Edges,
    Outline,
    Below,
    Bare,
    Freeze,
    AddLine,
    DropLine,
    Sum,
    Letter,
    Square,
    Oval,
    Arrow,
    Line,
    Raise,
    Lower,
    Cast,
    Headphones,
    Mic,
    Bell,
}

pub const ICON: i32 = 32;

impl Icon {
    pub fn glyph(self) -> &'static Glyph {
        &ICONS.glyphs[self as usize]
    }
}

/// I caratteri di un nome che arriva dalla radio: può non essere UTF-8 e può contenere caratteri
/// di controllo. Tutto ciò che non si può mostrare diventa [`REPLACEMENT`].
pub fn lossy(bytes: &[u8]) -> impl Iterator<Item = char> + Clone {
    bytes.utf8_chunks().flat_map(|c| {
        let bad = (!c.invalid().is_empty()).then_some(REPLACEMENT);
        c.valid().chars().map(|c| if c.is_control() { REPLACEMENT } else { c }).chain(bad)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    #[test]
    fn tables_match_the_generator() {
        for f in [&SMALL, &BODY, &TITLE] {
            assert_eq!(f.glyphs.len(), OTHERS + EXTRA.len());
            // Caratteri diversi, immagini diverse; lo spazio non ha immagine.
            assert_eq!(f.glyph(' ').w, 0);
            assert!(f.glyph('è').h > f.glyph('e').h);
            assert_eq!(f.glyph('漢').at, f.glyph(REPLACEMENT).at);
            assert_ne!(f.glyph(unambiguous('0')).at, f.glyph('0').at);
            assert!(f.glyph('€').w > 0 && f.glyph('’').w > 0);
        }
        assert_eq!(ICONS.glyphs.len(), Icon::Bell as usize + 1);
        assert_eq!(CLOCK.glyphs.len(), 11);
        assert!(CLOCK.glyph('7').at > CLOCK.glyph('6').at && CLOCK.glyph('x').at == 0);
        for f in [&SMALL, &BODY, &TITLE, &CLOCK, &ICONS] {
            assert!(f.glyphs.iter().all(|g| g.at as usize + (g.w as usize).div_ceil(2) * g.h as usize <= f.bits.len()));
        }
    }

    /// Le lettere di tedesco, francese, spagnolo e russo (e delle lingue vicine) si disegnano tutte, ognuna con la sua
    /// immagine.
    #[test]
    fn european_alphabets_draw() {
        let letters = "ÄÖÜäöüẞß„“‚‘ ÀÂÆÇÉÈÊËÎÏÔŒÙÛÜŸàâæçéèêëîïôœùûüÿ«»‹› ÁÉÍÓÚÑÜáéíóúñü¿¡ \
                       ĄĆĘŁŃŚŹŻąćęłńśźż ČĎĚŇŘŠŤŮŽčďěňřšťůž ŐŰőű ĞİŞğış \
                       АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдеёжзийклмнопрстуфхцчшщъыьэюя ЄІЇҐєіїґЂЈЉЊЋЏђјљњћџ";
        for f in [&SMALL, &BODY, &TITLE] {
            for c in letters.chars().filter(|&c| c != ' ' && c != 'ẞ' && c != 'Ґ' && c != 'ґ') {
                assert_ne!(f.glyph(c).at, f.glyph(REPLACEMENT).at, "{c:?} non si disegna");
                assert!(f.glyph(c).w > 0, "{c:?} è vuoto");
            }
        }
        // Lettere diverse, immagini diverse: il conto degli indici non scivola.
        assert_ne!(BODY.glyph('Я').at, BODY.glyph('я').at);
        assert_ne!(BODY.glyph('ž').at, BODY.glyph('Ž').at);
        assert_ne!(BODY.glyph('Ё').at, BODY.glyph('Е').at);
    }

    #[test]
    fn names_never_break() {
        let read = |b: &[u8]| lossy(b).collect::<String>();
        assert_eq!(read("Città".as_bytes()), "Città");
        assert_eq!(read(b"a\xFF\xFEb\x00\x1B"), "a\u{FFFD}\u{FFFD}b\u{FFFD}\u{FFFD}");
        // Sequenza troncata a metà, come un nome tagliato a 32 byte.
        assert_eq!(read(b"x\xE2\x82"), "x\u{FFFD}");
    }

    #[test]
    fn ellipsis_fits_in_the_room_given() {
        let text = "una rete dal nome davvero lungo";
        let full = BODY.width(text.chars());
        assert_eq!(BODY.fit(text.chars(), full), None);
        for max in 0..full {
            let kept = BODY.fit(text.chars(), max).expect("non può entrare tutto");
            let w = |n: usize| BODY.width(text.chars().take(n)) + BODY.advance(ELLIPSIS);
            assert!(kept == 0 || w(kept) <= max);
            assert!(w(kept + 1) > max, "{max}: ne entrava un altro");
        }
    }
}
