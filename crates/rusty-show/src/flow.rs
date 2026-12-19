//! Mette le lettere al loro posto: a capo, rientri, pallini, righe alte quanto serve. Tutto in punti, e così una diapositiva
//! va a capo negli stessi posti a ogni grandezza.

use crate::{
    body::{BREAK, Body, Kind, PIN},
    color::Rgba,
    look::{Align, Bullet, CharLook, Count, Gap, ParaLook, counted},
};
use alloc::{string::String, vec::Vec};
use core::ops::Range;
use rusty_type::faces::{Faces, face};

/// Una lettera al suo posto.
#[derive(Clone, Copy, Debug)]
pub struct Letter {
    pub x: f32,
    /// La riga di base.
    pub y: f32,
    /// Quanto è grande, e quanto è larga in proporzione.
    pub size: f32,
    pub wide: f32,
    pub id: u16,
    pub face: u8,
    pub ink: u8,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub top: f32,
    pub bottom: f32,
    pub base: f32,
    pub left: f32,
    pub right: f32,
    /// I suoi caratteri.
    pub chars: Range<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Flow {
    pub letters: Vec<Letter>,
    /// Sottolineature e barrature: un rettangolo e il suo colore.
    pub rules: Vec<([f32; 4], u8)>,
    pub rows: Vec<Row>,
    pub inks: Vec<Rgba>,
    /// Dove comincia ogni carattere.
    at: Vec<f32>,
    pub height: f32,
    /// Quanto è larga la riga più lunga.
    pub width: f32,
    /// Quanto si è rimpicciolito.
    pub scale: f32,
}

/// Ciò che serve di un carattere per andare a capo.
#[derive(Clone, Copy)]
struct Cell {
    c: char,
    wide: f32,
    look: u16,
    /// Una maiuscola che sta per una minuscola.
    small: bool,
}

/// Quanto sono alte le maiuscole che stanno per le minuscole.
const SMALL: f32 = 0.8;
/// Il nostro pallino è più grosso di quello degli altri.
const DOT: f32 = 0.88;
/// Quanto si può stringere una riga sola perché non vada a capo: le nostre lettere non sono larghe proprio come le loro.
const SQUEEZE: f32 = 0.965;
/// E se è una parola sola, o un numero col suo segno: spezzati non si leggono.
const SQUEEZE_WORD: f32 = 0.8;

/// Il posto che c'è.
#[derive(Clone, Copy)]
pub struct Room {
    /// Infinita: non si va a capo da soli.
    pub width: f32,
    /// Quanto si rimpicciolisce il testo, e quanto si stringono le righe.
    pub scale: f32,
    pub tight: f32,
}

/// Dove si fermano i tabulatori, in punti.
const TAB: f32 = 72.0;

/// Di un paragrafo: il suo aspetto, quello di ogni suo pezzo, e quello di ciò che si scriverebbe in fondo.
#[derive(Clone, Debug)]
pub struct Looks {
    pub para: ParaLook,
    pub runs: Vec<CharLook>,
    pub end: CharLook,
    pub level: u8,
}

/// Impagina. `page` è il numero della diapositiva.
pub fn flow(faces: &Faces, body: &Body, looks: &[Looks], room: Room, page: &str) -> Flow {
    let mut f = Flow::default();
    let mut y = 0.0;
    let mut counts: [(Option<Count>, u32); 10] = [(None, 0); 10];
    let mut index = 0;
    for (n, (p, looks)) in body.paras.iter().zip(looks).enumerate() {
        let (look, last) = (&looks.para, scaled(looks.end, room.scale));
        let mut cells: Vec<Cell> = Vec::new();
        let mut kinds: Vec<CharLook> = looks.runs.iter().map(|l| scaled(*l, room.scale)).collect();
        // Ciò che non è testo vale un carattere, ma mostra una scritta.
        let mut pins: Vec<String> = Vec::new();
        for (i, (r, l)) in p.runs.iter().zip(&kinds).enumerate() {
            if let Kind::Pin(raw, shown) = &r.kind {
                let shown = if raw.contains("type=\"slidenum\"") { page.into() } else { shown.clone() };
                cells.push(Cell { c: PIN, wide: shown.chars().map(|c| width(faces, l, c)).sum(), look: i as u16, small: false });
                pins.push(shown);
                continue;
            }
            for c in r.text.chars() {
                let up = if l.caps || l.small { big(c) } else { c };
                let small = l.small && up != c;
                let wide = if matches!(c, BREAK | '\t') { 0.0 } else { width(faces, l, up) * if small { SMALL } else { 1.0 } };
                cells.push(Cell { c: up, wide, look: i as u16, small });
            }
        }
        let first = kinds.first().copied().unwrap_or(last);
        let gap = |g: Gap, size: f32| match g {
            Gap::Part(v) => v * size * 1.2,
            Gap::Points(v) => v * room.scale,
        };
        if n > 0 {
            y += gap(look.before, first.size);
        }
        // Il pallino. Un paragrafo vuoto non ne ha, e non conta.
        let mut mark = String::new();
        if !cells.is_empty() {
            let level = usize::from(looks.level.min(8));
            match look.bullet {
                Bullet::None => {}
                Bullet::Dot(c) => mark.push(if faces.has(c) { c } else { '•' }),
                Bullet::Number(how, from, a, b) => {
                    let k = &mut counts[level];
                    *k = if k.0 == Some(how) { (Some(how), k.1 + 1) } else { (Some(how), from) };
                    mark.push_str(a);
                    counted(how, k.1, &mut mark);
                    mark.push_str(b);
                }
            }
            if !matches!(look.bullet, Bullet::Number(..)) {
                counts[level].0 = None;
            }
            counts[level + 1..].iter_mut().for_each(|k| k.0 = None);
        }
        let dot = CharLook {
            under: false,
            strike: false,
            raise: 0.0,
            color: look.bullet_color.unwrap_or(first.color),
            size: match look.bullet_size {
                Gap::Part(v) => first.size * v * if mark == "•" { DOT } else { 1.0 },
                Gap::Points(v) => v * room.scale,
            },
            ..first
        };
        let mark_at = (look.left + look.indent).max(0.0);
        let mut start = mark_at;
        if !mark.is_empty() {
            let wide: f32 = mark.chars().map(|c| width(faces, &dot, c)).sum();
            start = if mark_at + wide <= look.left { look.left } else { mark_at + wide + dot.size * 0.25 };
        }
        let full: f32 = cells.iter().map(|c| c.wide).sum();
        let part = (room.width - start) / full;
        let most = if cells.iter().filter(|c| c.c == ' ').count() < 2 { SQUEEZE_WORD } else { SQUEEZE };
        if (most..1.0).contains(&part) && !cells.iter().any(|c| matches!(c.c, BREAK | '\t')) {
            cells.iter_mut().for_each(|c| c.wide *= part);
            kinds.iter_mut().for_each(|l| (l.kin.wide, l.space) = (l.kin.wide * part, l.space * part));
        }
        let mut pin = pins.iter();
        let (mut i, mut from, mut head) = (0, start, true);
        loop {
            let (end, ends) = split(&mut cells, i, from, look.left, room.width);
            let row = &cells[i..end];
            let (mut up, mut down) = (0.0f32, 0.0f32);
            for c in row {
                let l = &kinds[usize::from(c.look)];
                (up, down) = (up.max(l.size * l.kin.up), down.max(l.size * l.kin.down));
            }
            if row.is_empty() {
                (up, down) = (last.size * last.kin.up, last.size * last.kin.down);
            }
            let (up, down) = match look.line {
                Gap::Part(v) => {
                    let v = (v - room.tight).max(0.1);
                    // Ciò che si toglie a una riga si toglie sopra.
                    (up * v + down * (v - 1.0).min(0.0), down * v.max(1.0))
                }
                Gap::Points(v) => (v * room.scale * 0.8, v * room.scale * 0.2),
            };
            let base = y + up;
            // Gli spazi in fondo non contano per allineare.
            let seen = row.iter().rposition(|c| !matches!(c.c, ' ' | BREAK)).map_or(0, |k| k + 1);
            let long: f32 = row[..seen].iter().map(|c| c.wide).sum();
            let free = if room.width.is_finite() { room.width - from - long } else { 0.0 };
            let (mut x, mut more) = (from, 0.0);
            match look.align {
                Align::Center => x += free / 2.0,
                Align::Right => x += free,
                Align::Full if !ends => {
                    let spaces = row[..seen].iter().filter(|c| c.c == ' ').count();
                    more = if spaces > 0 { (free / spaces as f32).max(0.0) } else { 0.0 };
                }
                Align::Left | Align::Full => {}
            }
            if head && !mark.is_empty() {
                let mut mx = mark_at + (x - from);
                // Rimpicciolito resta all'altezza di prima.
                let base = if mark == "•" { base - dot.size * dot.kin.size * (1.0 - DOT) * 0.4 } else { base };
                let ink = f.ink(dot.color);
                for c in mark.chars() {
                    mx = f.letter(faces, &dot, c, mx, base, ink);
                }
            }
            let left = x;
            let mut line: Option<(f32, u16)> = None;
            for (k, c) in row.iter().enumerate() {
                f.at.push(x);
                let l = &kinds[usize::from(c.look)];
                let ruled = l.under || l.strike;
                if line.is_some_and(|o| !ruled || o.1 != c.look) {
                    f.rule(&kinds, line.take(), x, base);
                }
                if ruled && line.is_none() {
                    line = Some((x, c.look));
                }
                let ink = f.ink(l.color);
                if c.c == PIN {
                    let mut px = x;
                    for s in pin.next().into_iter().flat_map(|p| p.chars()) {
                        px = f.letter(faces, l, s, px, base, ink);
                    }
                } else if !matches!(c.c, ' ' | '\t' | BREAK) {
                    let l = if c.small { &CharLook { size: l.size * SMALL, ..*l } } else { l };
                    f.letter(faces, l, c.c, x, base, ink);
                }
                x += c.wide + if c.c == ' ' && k < seen { more } else { 0.0 };
            }
            f.rule(&kinds, line, x, base);
            f.width = f.width.max(from + long);
            f.rows.push(Row { top: y, bottom: y + (up + down), base, left, right: x, chars: index + i..index + end });
            y += up + down;
            (i, from, head) = (end, look.left, false);
            if ends {
                break;
            }
        }
        f.at.push(f.rows.last().map_or(0.0, |r| r.right));
        index += cells.len() + 1;
        if n + 1 < body.paras.len() {
            y += gap(look.after, last.size);
        }
    }
    (f.height, f.scale) = (y, room.scale);
    f
}

/// Dove finisce la riga che comincia in `i`, e se finisce anche il paragrafo. I tabulatori prendono qui la loro larghezza.
fn split(cells: &mut [Cell], i: usize, from: f32, left: f32, width: f32) -> (usize, bool) {
    let (mut x, mut good) = (from, None);
    for k in i..cells.len() {
        let c = cells[k];
        match c.c {
            // Dopo l'ultimo a capo c'è ancora una riga, vuota.
            BREAK => return (k + 1, false),
            '\t' => {
                // Anche il rientro è un posto dove fermarsi.
                let stop = (rusty_math::floorf(x / TAB + 0.001) + 1.0) * TAB;
                cells[k].wide = if x < left - 0.01 { stop.min(left) } else { stop } - x;
                x += cells[k].wide;
                good = Some(k + 1);
            }
            ' ' => {
                x += c.wide;
                good = Some(k + 1);
            }
            _ => {
                x += c.wide;
                if x > width + 0.01 && k > i {
                    // Una parola più lunga della riga si spezza dove capita.
                    return (good.unwrap_or(k), false);
                }
                if matches!(c.c, '-' | '–' | '—' | '/') {
                    good = Some(k + 1);
                }
            }
        }
    }
    (cells.len(), true)
}

fn scaled(l: CharLook, by: f32) -> CharLook {
    CharLook { size: l.size * by, space: l.space * by, ..l }
}

fn big(c: char) -> char {
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

/// Un testo alzato o abbassato è anche più piccolo.
fn real(l: &CharLook) -> f32 {
    l.size * l.kin.size * if l.raise == 0.0 { 1.0 } else { 0.66 }
}

fn width(faces: &Faces, l: &CharLook, c: char) -> f32 {
    let (_, wide) = faces.find(face(l.bold, l.italic), c);
    wide * real(l) * l.kin.wide + if wide > 0.0 { l.space } else { 0.0 }
}

impl Flow {
    fn ink(&mut self, c: Rgba) -> u8 {
        let there = self.inks.iter().position(|i| *i == c).unwrap_or_else(|| {
            if self.inks.len() < 255 {
                self.inks.push(c);
            }
            self.inks.len() - 1
        });
        there as u8
    }

    fn letter(&mut self, faces: &Faces, l: &CharLook, c: char, x: f32, base: f32, ink: u8) -> f32 {
        let face = face(l.bold, l.italic);
        let (id, wide) = faces.find(face, c);
        let size = real(l);
        if id != 0 && l.color[3] > 0 {
            self.letters.push(Letter { x, y: base - l.raise * l.size, size, wide: l.kin.wide, id, face, ink });
        }
        x + wide * size * l.kin.wide + if wide > 0.0 { l.space } else { 0.0 }
    }

    fn rule(&mut self, kinds: &[CharLook], open: Option<(f32, u16)>, x: f32, base: f32) {
        let Some((from, look)) = open.filter(|o| o.0 < x) else { return };
        let l = kinds[usize::from(look)];
        let ink = self.ink(l.color);
        let thick = (l.size * 0.06).max(0.5);
        for (on, y) in [(l.under, base + l.size * 0.1), (l.strike, base - l.size * 0.28)] {
            if on {
                self.rules.push(([from, y, x, y + thick], ink));
            }
        }
    }

    /// Il paragrafo va avanti in una riga che comincia dal carattere `at`.
    fn goes_on(&self, at: usize) -> bool {
        self.rows.iter().any(|r| r.chars.start == at)
    }

    /// Dove sta il cursore prima di un carattere: x, alto, basso.
    pub fn caret(&self, at: usize) -> (f32, f32, f32) {
        let row = self.rows.iter().rfind(|r| r.chars.start <= at).or(self.rows.first());
        let Some(r) = row else { return (0.0, 0.0, 10.0) };
        let x = if at < r.chars.end { self.at.get(at).copied().unwrap_or(r.right) } else { r.right };
        (x, r.top, r.bottom)
    }

    /// Il carattere più vicino a un punto.
    pub fn hit(&self, x: f32, y: f32) -> usize {
        let Some(r) = self.rows.iter().find(|r| y < r.bottom).or(self.rows.last()) else { return 0 };
        // L'ultimo posto di una riga che va avanti è il primo di quella dopo.
        let end = if !r.chars.is_empty() && self.goes_on(r.chars.end) { r.chars.end - 1 } else { r.chars.end };
        let mut best = (f32::MAX, r.chars.start);
        for at in r.chars.start..=end {
            let far = (if at < r.chars.end { self.at[at] } else { r.right } - x).abs();
            if far < best.0 {
                best = (far, at);
            }
        }
        best.1
    }

    /// I riquadri di un pezzo di testo, riga per riga.
    pub fn cover(&self, range: Range<usize>) -> impl Iterator<Item = [f32; 4]> {
        self.rows.iter().filter_map(move |r| {
            let (a, b) = (range.start.max(r.chars.start), range.end.min(r.chars.end));
            // La fine di un paragrafo scelta si vede: un poco in più.
            let past = range.end > r.chars.end && range.start <= r.chars.end;
            if a >= b && !past {
                return None;
            }
            let x = if a < r.chars.end { self.at[a] } else { r.right };
            let end = if b < r.chars.end { self.at[b] } else { r.right };
            Some([x, r.top, end + if past { 4.0 } else { 0.0 }, r.bottom])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lay(text: &str, align: Align, width: f32) -> (Flow, usize) {
        let mut b = Body::read("<p:txBody><a:bodyPr/><a:p/></p:txBody>").unwrap();
        b.insert(0, text);
        let mut para = ParaLook::plain([0, 0, 0, 255], "Arial");
        para.align = align;
        let looks: Vec<_> = b.paras.iter().map(|q| Looks { para, runs: q.runs.iter().map(|_| para.chars).collect(), end: para.chars, level: 0 }).collect();
        (flow(&Faces::new(), &b, &looks, Room { width, scale: 1.0, tight: 0.0 }, "1"), b.len())
    }

    #[test]
    fn words_go_to_the_next_row() {
        let (f, n) = lay("Una frase abbastanza lunga da andare a capo\nE un'altra\n", Align::Left, 150.0);
        assert!((4..8).contains(&f.rows.len()), "{}", f.rows.len());
        assert!(f.rows.iter().all(|r| r.right <= 156.0) && f.width <= 150.0);
        assert_eq!((f.rows[0].chars.start, f.rows.last().unwrap().chars.end), (0, n));
        // Ogni riga comincia dove finisce quella prima, o dopo la fine del paragrafo.
        assert!(f.rows.windows(2).all(|w| w[1].chars.start - w[0].chars.end <= 1 && w[0].bottom <= w[1].top));
        for at in 0..=n {
            let (x, top, bottom) = f.caret(at);
            assert_eq!(f.hit(x, (top + bottom) / 2.0), at, "{at}");
        }
        assert_eq!(f.at.len(), n + 1);
    }

    #[test]
    fn rows_are_put_where_asked() {
        let side = |a| lay("Ciao", a, 200.0).0.rows[0].clone();
        let (l, c, r) = (side(Align::Left), side(Align::Center), side(Align::Right));
        assert!(l.left == 0.0 && (c.left + c.right - 200.0).abs() < 0.01 && (r.right - 200.0).abs() < 0.01);
        // A filo: tutte le righe arrivano in fondo, tranne l'ultima.
        let (f, _) = lay("Una frase abbastanza lunga da andare a capo due volte", Align::Full, 200.0);
        let n = f.rows.len();
        let end = |r: &Row| f.letters.iter().filter(|l| l.y == r.base).map(|l| l.x).fold(0.0, f32::max);
        assert!(f.rows[..n - 1].iter().all(|r| end(r) > 180.0) && end(&f.rows[n - 1]) < 180.0);
    }

    #[test]
    fn a_word_too_long_is_broken() {
        let (f, _) = lay("Precipitevolissimevolmente", Align::Left, 60.0);
        assert!(f.rows.len() > 3 && f.width <= 60.0);
        assert_eq!(lay("stretta", Align::Left, 1.0).0.rows.len(), 7);
        assert_eq!(lay("", Align::Left, 50.0).0.rows.len(), 1);
    }
}
