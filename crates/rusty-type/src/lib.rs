//! Caratteri a ogni grandezza, e testo che va a capo.
//!
//! [`Type`] conosce le facce e tiene i segni già disegnati: mentre si impagina ([`flow`]) disegna quelli nuovi, e quando la
//! pagina va a schermo si legge soltanto, così la possono dipingere due core insieme. Un segno esiste in quattro versioni,
//! spostate di un quarto di pixel: le lettere stanno alla distanza giusta anche nei corpi piccoli.
//!
//! Le facce le prepara `tools/typegen.py`. Inter 4.001, © The Inter Project Authors, licenza in `assets/OFL-Inter.txt`.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod faces;
pub mod flow;
pub mod pad;

use ab_glyph_rasterizer::{Point, Rasterizer, point};
use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use rusty_ui::{Painter, Rect, theme::Ramp};
use ttf_parser::{GlyphId, OutlineBuilder};

/// Parti in cui si divide un pixel nelle larghezze.
pub const UNIT: i32 = 64;
/// Posizioni di un segno dentro a un pixel.
const STEPS: i32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Look {
    /// Altezza del corpo in pixel.
    pub size: u16,
    pub bold: bool,
    pub italic: bool,
    /// Le cifre sono tutte larghe uguali, e nelle colonne stanno una sotto l'altra.
    pub even: bool,
}

impl Look {
    pub const fn new(size: u16) -> Self {
        Self { size, bold: false, italic: false, even: false }
    }
    pub const fn bold(self) -> Self {
        Self { bold: true, ..self }
    }
    pub const fn italic(self) -> Self {
        Self { italic: true, ..self }
    }
    pub const fn even(self) -> Self {
        Self { even: true, ..self }
    }
}

/// Quanto è alta una riga di un certo aspetto, in pixel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Metrics {
    pub ascent: i32,
    pub descent: i32,
    /// Altezza delle maiuscole.
    pub cap: i32,
}

/// Un segno disegnato: due pixel per byte, ogni riga comincia su un byte nuovo.
#[derive(Clone, Copy, Default)]
struct Glyph {
    at: u32,
    w: u16,
    h: u16,
    dx: i16,
    dy: i16,
}

/// Un carattere in un certo aspetto.
#[derive(Clone, Copy)]
struct Known {
    id: u16,
    /// In [`UNIT`]-esimi di pixel.
    advance: i32,
    /// Quanto è più in là del suo posto, perché stia in mezzo.
    shift: i32,
    /// Il disegno per ogni posizione, o [`BLANK`].
    drawn: [u16; STEPS as usize],
}

/// Ancora da disegnare.
const BLANK: u16 = u16::MAX;

struct Sheet {
    look: Look,
    scale: f32,
    metrics: Metrics,
    /// Da `' '` a `'~'`, che sono quasi tutti.
    ascii: Box<[Option<Known>; 95]>,
    rest: BTreeMap<char, Known>,
}

pub struct Type {
    faces: [ttf_parser::Face<'static>; 4],
    sheets: Vec<Sheet>,
    /// Il primo è vuoto.
    glyphs: Vec<Glyph>,
    bits: Vec<u8>,
}

/// Le quattro facce: regolare, grassetto, corsivo, grassetto corsivo. Sulla scheda le tiene il sistema, una volta sola per tutte le
/// app (prima erano mezzo MB dentro ognuna); sul PC stanno qui.
fn files() -> [&'static [u8]; 4] {
    #[cfg(target_os = "none")]
    return rusty_sdk::fonts();
    #[cfg(not(target_os = "none"))]
    [
        &include_bytes!("../assets/regular.ttf")[..],
        &include_bytes!("../assets/bold.ttf")[..],
        &include_bytes!("../assets/italic.ttf")[..],
        &include_bytes!("../assets/bold-italic.ttf")[..],
    ]
}

/// Un aspetto di cui si conoscono le misure: lo dà [`Type::sheet`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SheetId(u16);

/// Caratteri che non si vedono: non hanno posto né segno. Le figurine ci vanno perché nessuna faccia le ha, e un quadratino
/// al loro posto disturba più di niente.
pub fn hidden(c: char) -> bool {
    matches!(c, '\0'..='\x1F' | '\x7F'..='\u{9F}' | '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{1F000}'..='\u{1FAFF}' | '\u{E0000}'..='\u{E0FFF}')
}

impl Type {
    pub fn new() -> Self {
        let face = |data| ttf_parser::Face::parse(data, 0).expect("le facce le prepara typegen");
        Self { faces: files().map(face), sheets: Vec::new(), glyphs: vec![Glyph::default()], bits: Vec::new() }
    }

    /// Con facce date da chi chiama, per esempio un carattere da cartone animato dentro un gioco: `regular` e `bold`, il
    /// corsivo si scrive dritto. Una faccia sola va bene per tutte e due.
    pub fn custom(regular: &'static [u8], bold: &'static [u8]) -> Self {
        let face = |data| ttf_parser::Face::parse(data, 0).expect("un carattere TrueType o OpenType");
        Self { faces: [regular, bold, regular, bold].map(face), sheets: Vec::new(), glyphs: vec![Glyph::default()], bits: Vec::new() }
    }

    /// Senza corsivo: il corsivo si scrive dritto.
    pub fn upright() -> Self {
        let face = |data| ttf_parser::Face::parse(data, 0).expect("le facce le prepara typegen");
        let [regular, bold, ..] = files();
        Self { faces: [regular, bold, regular, bold].map(face), sheets: Vec::new(), glyphs: vec![Glyph::default()], bits: Vec::new() }
    }

    /// Prepara un aspetto.
    pub fn sheet(&mut self, look: Look) -> SheetId {
        if let Some(i) = self.sheets.iter().position(|s| s.look == look) {
            return SheetId(i as u16);
        }
        let face = &self.faces[look.bold as usize + 2 * look.italic as usize];
        let scale = look.size as f32 / face.units_per_em() as f32;
        let px = |v: i16| libm_round(v as f32 * scale);
        let metrics = Metrics { ascent: px(face.ascender()), descent: -px(face.descender()), cap: px(face.capital_height().unwrap_or(face.ascender())) };
        self.sheets.push(Sheet { look, scale, metrics, ascii: Box::new([None; 95]), rest: BTreeMap::new() });
        SheetId(self.sheets.len() as u16 - 1)
    }

    pub fn metrics(&self, sheet: SheetId) -> Metrics {
        self.sheets[sheet.0 as usize].metrics
    }

    /// Byte di segni già disegnati.
    pub fn drawn(&self) -> usize {
        self.bits.len()
    }

    fn known(&mut self, sheet: SheetId, c: char) -> &mut Known {
        let s = &mut self.sheets[sheet.0 as usize];
        let slot = (c as usize).wrapping_sub(0x20);
        let there = if slot < 95 { s.ascii[slot].is_some() } else { s.rest.contains_key(&c) };
        if !there {
            let face = &self.faces[s.look.bold as usize + 2 * s.look.italic as usize];
            let id = match c {
                _ if hidden(c) => None,
                '\u{A0}' | '\u{202F}' | '\u{2007}' => face.glyph_index(' '),
                _ => face.glyph_index(c).or_else(|| face.glyph_index('□')),
            };
            let advance = id.map_or(0, |id| libm_round(face.glyph_hor_advance(id).unwrap_or(0) as f32 * s.scale * UNIT as f32));
            let wide = |c: char| face.glyph_index(c).and_then(|id| face.glyph_hor_advance(id)).map_or(0, |a| libm_round(a as f32 * s.scale * UNIT as f32));
            let all = if s.look.even && c.is_ascii_digit() { ('0'..='9').map(wide).max().unwrap_or(advance) } else { advance };
            let new = Known { id: id.map_or(0, |id| id.0), advance: all, shift: (all - advance) / 2, drawn: if id.is_some() { [BLANK; 4] } else { [0; 4] } };
            match slot < 95 {
                true => s.ascii[slot] = Some(new),
                false => _ = s.rest.insert(c, new),
            }
        }
        match s.ascii.get_mut(slot) {
            Some(k) => k.as_mut(),
            None => s.rest.get_mut(&c),
        }
        .expect("appena messo")
    }

    /// Larghezza di un carattere, in [`UNIT`]-esimi di pixel.
    pub fn advance(&mut self, sheet: SheetId, c: char) -> i32 {
        self.known(sheet, c).advance
    }

    /// Il segno di `c` con la penna in `x` (in [`UNIT`]-esimi), e il pixel a cui va messo.
    pub fn place(&mut self, sheet: SheetId, c: char, x: i32) -> Placed {
        let k = *self.known(sheet, c);
        let x = x + k.shift + UNIT / STEPS / 2;
        let (pixel, step) = (x.div_euclid(UNIT), x.rem_euclid(UNIT) * STEPS / UNIT);
        let mut glyph = k.drawn[step as usize];
        if glyph == BLANK {
            glyph = self.draw(sheet, k.id, step);
            self.known(sheet, c).drawn[step as usize] = glyph;
        }
        Placed { glyph, x: pixel as i16 }
    }

    /// Disegna un segno, spostato di `step` quarti di pixel. Zero se è vuoto, o se non c'è più posto.
    fn draw(&mut self, sheet: SheetId, id: u16, step: i32) -> u16 {
        struct Pen {
            to: Rasterizer,
            scale: f32,
            dx: f32,
            dy: f32,
            start: Point,
            at: Point,
        }
        impl Pen {
            fn p(&self, x: f32, y: f32) -> Point {
                point(x * self.scale + self.dx, self.dy - y * self.scale)
            }
        }
        impl OutlineBuilder for Pen {
            fn move_to(&mut self, x: f32, y: f32) {
                (self.start, self.at) = (self.p(x, y), self.p(x, y));
            }
            fn line_to(&mut self, x: f32, y: f32) {
                let to = self.p(x, y);
                self.to.draw_line(self.at, to);
                self.at = to;
            }
            fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
                let (by, to) = (self.p(x1, y1), self.p(x, y));
                self.to.draw_quad(self.at, by, to);
                self.at = to;
            }
            fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
                let (a, b, to) = (self.p(x1, y1), self.p(x2, y2), self.p(x, y));
                self.to.draw_cubic(self.at, a, b, to);
                self.at = to;
            }
            fn close(&mut self) {
                self.to.draw_line(self.at, self.start);
            }
        }
        let s = &self.sheets[sheet.0 as usize];
        let face = &self.faces[s.look.bold as usize + 2 * s.look.italic as usize];
        if self.glyphs.len() >= BLANK as usize {
            return 0;
        }
        let Some(b) = face.glyph_bounding_box(GlyphId(id)) else { return 0 };
        let shift = step as f32 / STEPS as f32;
        let floor = |v: f32| (v as i32) - (v < v as i32 as f32) as i32;
        let (left, right) = (floor(b.x_min as f32 * s.scale + shift), floor(b.x_max as f32 * s.scale + shift) + 1);
        let (top, bottom) = (floor(-(b.y_max as f32) * s.scale), floor(-(b.y_min as f32) * s.scale) + 1);
        let (w, h) = ((right - left) as usize, (bottom - top) as usize);
        if w == 0 || h == 0 || w > 2048 || h > 2048 {
            return 0;
        }
        let mut pen = Pen { to: Rasterizer::new(w, h), scale: s.scale, dx: shift - left as f32, dy: -top as f32, start: point(0.0, 0.0), at: point(0.0, 0.0) };
        face.outline_glyph(GlyphId(id), &mut pen);
        let (at, pitch) = (self.bits.len(), w.div_ceil(2));
        self.bits.resize(at + pitch * h, 0);
        let bits = &mut self.bits[at..];
        pen.to.for_each_pixel_2d(|x, y, cover| {
            let v = (cover * 15.0 + 0.5) as u8;
            bits[y as usize * pitch + x as usize / 2] |= v.min(15) << (4 * (1 - x % 2));
        });
        self.glyphs.push(Glyph { at: at as u32, w: w as u16, h: h as u16, dx: left as i16, dy: top as i16 });
        self.glyphs.len() as u16 - 1
    }

    /// Dipinge un segno messo da [`Type::place`], con `x` e la riga di base dello schermo.
    #[inline]
    pub fn paint(&self, p: &mut Painter, g: Placed, x: i32, base: i32, ramp: &Ramp) {
        if g.glyph != 0 {
            let s = &self.glyphs[g.glyph as usize];
            let at = Rect::new(x + g.x as i32 + s.dx as i32, base + s.dy as i32, s.w as i32, s.h as i32);
            p.mask(&self.bits[s.at as usize..], at, ramp);
        }
    }
}

impl Default for Type {
    fn default() -> Self {
        Self::new()
    }
}

/// Un segno e il suo pixel, dall'inizio della riga.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Placed {
    glyph: u16,
    pub x: i16,
}

fn libm_round(v: f32) -> i32 {
    (v + if v < 0.0 { -0.5 } else { 0.5 }) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Shape, Span, flow};
    use rusty_ui::theme::{Color, DARK};

    #[test]
    fn every_face_has_every_letter() {
        for data in files() {
            let f = ttf_parser::Face::parse(data, 0).unwrap();
            for c in "Perché, où, ¿ñ? Łódź Ţară ẹ̀kọ́ ŋɛɔɗ Tiếng Việt Ελληνικά Русский Українська „ok“ €₺₽ → ≤ ✓ □".chars() {
                assert!(hidden(c) || f.glyph_index(c).is_some(), "{c:?}");
            }
        }
    }

    #[test]
    fn even_digits_stand_in_columns() {
        let mut t = Type::new();
        let (even, plain) = (t.sheet(Look::new(19).even()), t.sheet(Look::new(19)));
        let one = t.advance(even, '1');
        assert!(('0'..='9').all(|c| t.advance(even, c) == one) && one > t.advance(plain, '1'));
        assert_eq!(t.advance(even, 'a'), t.advance(plain, 'a'));
    }

    #[test]
    fn letters_are_drawn_once_and_where_they_should() {
        let mut t = Type::new();
        let s = t.sheet(Look::new(24));
        let a = t.place(s, 'H', 0);
        let used = t.drawn();
        assert_eq!((t.place(s, 'H', 5 * UNIT).glyph, t.drawn()), (a.glyph, used));
        assert_ne!(t.place(s, 'H', UNIT / 4).glyph, a.glyph, "un quarto di pixel più in là è un altro disegno");
        assert_eq!((t.place(s, ' ', 0).glyph, t.place(s, '\u{FE0F}', 0).glyph, t.advance(s, '📎')), (0, 0, 0));
        // La H sta sulla riga di base, ed è alta quanto una maiuscola.
        let g = t.glyphs[a.glyph as usize];
        assert_eq!((-g.dy as i32 - t.metrics(s).cap).abs() <= 1, true, "{} {}", g.dy, t.metrics(s).cap);
        assert!((g.dy as i32 + g.h as i32).abs() <= 1);
    }

    #[test]
    fn bands_of_any_height_paint_the_same_page() {
        let mut t = Type::new();
        let look = Look::new(19);
        let f = flow(&mut t, [Span { text: "Ågj è un'altra ", look, ink: 0 }, Span { text: "cosa, più bella di ogni altra", look: look.italic(), ink: 1 }], Shape::new(120));
        let (w, h) = (140, 160);
        let inks = [Color::Text, Color::Accent];
        let paint = |rows: usize| {
            let mut px = vec![0u16; w * h];
            for (i, band) in px.chunks_mut(w * rows).enumerate() {
                f.paint(&t, &mut Painter::new(band, w, (i * rows) as i32, &DARK), (7, 5), |i| DARK.ramp(Color::Screen, inks[i as usize]));
            }
            px
        };
        let whole = paint(h);
        assert!(whole.iter().filter(|p| **p != 0).count() > 500);
        for rows in [1, 8, 40] {
            assert!(paint(rows) == whole, "fasce da {rows}");
        }
    }
}
