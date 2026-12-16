//! Le facce da sole, per chi disegna le lettere a modo suo: girate, strette, a ogni grandezza. Non si ricorda niente di ciò
//! che disegna, e così la possono usare due core insieme.

use crate::{BOLD, BOLD_ITALIC, ITALIC, REGULAR, hidden};
use alloc::vec::Vec;
use rusty_pen::El;
use ttf_parser::{GlyphId, OutlineBuilder};

pub struct Faces {
    faces: [ttf_parser::Face<'static>; 4],
    /// Da `' '` a `'~'`, che sono quasi tutti: il segno e la sua larghezza.
    ascii: [[(u16, u16); 95]; 4],
    /// Un quadratone, nelle misure della faccia.
    em: f32,
}

/// Quale faccia.
pub fn face(bold: bool, italic: bool) -> u8 {
    bold as u8 + 2 * italic as u8
}

/// Quanto si sale e si scende dalla riga di base, per un corpo di 1.
pub const ASCENT: f32 = 0.969;
pub const DESCENT: f32 = 0.241;

impl Faces {
    pub fn new() -> Self {
        let faces = [REGULAR, BOLD, ITALIC, BOLD_ITALIC].map(|data| ttf_parser::Face::parse(data, 0).expect("le facce le prepara typegen"));
        let em = f32::from(faces[0].units_per_em());
        let mut all = Self { faces, ascii: [[(0, 0); 95]; 4], em };
        for f in 0..4 {
            for c in 0..95u8 {
                all.ascii[f][c as usize] = all.look(f, (c + 32).into());
            }
        }
        all
    }

    fn look(&self, face: usize, c: char) -> (u16, u16) {
        let f = &self.faces[face];
        let id = match c {
            _ if hidden(c) => None,
            '\u{A0}' | '\u{202F}' | '\u{2007}' | '\t' => f.glyph_index(' '),
            _ => f.glyph_index(c).or_else(|| f.glyph_index('□')),
        };
        id.map_or((0, 0), |id| (id.0, f.glyph_hor_advance(id).unwrap_or(0)))
    }

    /// Se una lettera c'è davvero, e non è un quadratino.
    pub fn has(&self, c: char) -> bool {
        self.faces[0].glyph_index(c).is_some()
    }

    /// Il segno di una lettera, e quanto è largo per un corpo di 1.
    pub fn find(&self, face: u8, c: char) -> (u16, f32) {
        let face = usize::from(face & 3);
        let (id, wide) = match self.ascii[face].get((c as usize).wrapping_sub(32)) {
            Some(k) => *k,
            None => self.look(face, c),
        };
        (id, f32::from(wide) / self.em)
    }

    /// Aggiunge a `to` il contorno di un segno, per un corpo di 1 e con la riga di base a zero. Si scende andando avanti.
    pub fn outline(&self, face: u8, id: u16, to: &mut Vec<El>) {
        struct Pen<'a>(&'a mut Vec<El>, f32);
        impl Pen<'_> {
            fn p(&self, x: f32, y: f32) -> [f32; 2] {
                [x * self.1, -y * self.1]
            }
        }
        impl OutlineBuilder for Pen<'_> {
            fn move_to(&mut self, x: f32, y: f32) {
                self.0.push(El::Move(self.p(x, y)));
            }
            fn line_to(&mut self, x: f32, y: f32) {
                self.0.push(El::Line(self.p(x, y)));
            }
            fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
                self.0.push(El::Quad(self.p(a, b), self.p(x, y)));
            }
            fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
                self.0.push(El::Cubic(self.p(a, b), self.p(c, d), self.p(x, y)));
            }
            fn close(&mut self) {
                self.0.push(El::Close);
            }
        }
        if id != 0 {
            self.faces[usize::from(face & 3)].outline_glyph(GlyphId(id), &mut Pen(to, 1.0 / self.em));
        }
    }
}

impl Default for Faces {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_a_size_and_a_shape() {
        let f = Faces::new();
        let (id, wide) = f.find(0, 'H');
        assert!((0.6..0.9).contains(&wide) && f.find(1, 'H').1 > wide && f.find(0, 'i').1 < wide);
        let mut path = Vec::new();
        f.outline(0, id, &mut path);
        let top = path.iter().map(|e| if let El::Move(p) | El::Line(p) = e { p[1] } else { 0.0 }).fold(0.0, f32::min);
        assert!((-0.76..-0.7).contains(&top), "{top}");
        assert_eq!(f.find(0, '\u{200B}'), (0, 0.0));
        assert!(f.has('è') && !f.has('漢'));
        let sizes = (f32::from(f.faces[0].ascender()) / f.em, -f32::from(f.faces[0].descender()) / f.em);
        assert!((sizes.0 - ASCENT).abs() < 0.001 && (sizes.1 - DESCENT).abs() < 0.001, "{sizes:?}");
    }
}
