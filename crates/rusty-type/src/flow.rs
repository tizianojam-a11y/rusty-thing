//! Testo che va a capo in una colonna.
//!
//! Ogni carattere del testo ha il suo posto, spazi e a capo compresi: così da un punto dello schermo si torna al carattere, e
//! viceversa.

use crate::{Look, Placed, SheetId, Type, UNIT};
use alloc::vec::Vec;
use core::ops::Range;
use rusty_ui::{Painter, Rect, theme::Ramp};

/// Un tratto di testo con lo stesso aspetto. Gli a capo li fa `\n`.
#[derive(Clone, Copy, Debug)]
pub struct Span<'a> {
    pub text: &'a str,
    pub look: Look,
    /// Un numero che torna quando si dipinge, per scegliere il colore.
    pub ink: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    /// A filo sui due lati, tranne l'ultima riga.
    Both,
}

/// Come si dispone un testo.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub width: i32,
    pub align: Align,
    /// Altezza delle righe, in centesimi di quella naturale del carattere.
    pub leading: i32,
    /// Pixel in più dopo un a capo.
    pub gap: i32,
    /// Rientro della prima riga, e delle altre.
    pub first: i32,
    pub rest: i32,
}

impl Shape {
    pub const fn new(width: i32) -> Self {
        Self { width, align: Align::Left, leading: 120, gap: 0, first: 0, rest: 0 }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    /// Pixel dall'alto del testo.
    pub top: i32,
    pub height: i32,
    pub base: i32,
    /// I suoi caratteri, contando dall'inizio del testo.
    pub chars: Range<u32>,
    /// Dove finisce la scritta, senza gli spazi in fondo.
    pub end: i32,
    runs: Range<u32>,
}

#[derive(Clone, Debug)]
struct Run {
    chars: Range<u32>,
    ink: u8,
}

/// Un testo impaginato.
#[derive(Clone, Debug, Default)]
pub struct Flow {
    marks: Vec<Placed>,
    runs: Vec<Run>,
    pub rows: Vec<Row>,
    pub height: i32,
}

struct Item {
    c: char,
    sheet: SheetId,
    ink: u8,
    advance: i32,
}

/// Pixel tra una tabulazione e l'altra.
const TAB: i32 = 48;

/// Dopo questo carattere si può andare a capo.
fn breaks(c: char, next: char) -> bool {
    match c {
        ' ' | '\t' | '\u{200B}' | '\u{2002}'..='\u{2006}' | '\u{2008}'..='\u{200A}' => true,
        // «-5» e «10-12» restano interi.
        '-' | '‐' | '–' | '—' | '/' => next.is_alphabetic(),
        '&' | '?' | '=' => next.is_alphanumeric(),
        // Cinese e giapponese: ovunque.
        '\u{3000}'..='\u{9FFF}' => true,
        _ => false,
    }
}

/// Impagina `spans`. Chi tocca una riga deve poterla trovare, quindi anche un testo vuoto ha la sua.
pub fn flow<'a>(t: &mut Type, spans: impl IntoIterator<Item = Span<'a>>, shape: Shape) -> Flow {
    let (mut out, mut items) = (Flow::default(), Vec::new());
    let mut last = None;
    for s in spans {
        let sheet = t.sheet(s.look);
        last = Some((sheet, s.ink));
        for c in s.text.chars() {
            items.push(Item { c, sheet, ink: s.ink, advance: t.advance(sheet, c) });
            if c == '\n' {
                paragraph(t, &mut out, &items, shape, true);
                items.clear();
            }
        }
    }
    if let Some((sheet, ink)) = last {
        if items.is_empty() {
            items.push(Item { c: '\0', sheet, ink, advance: 0 });
        }
        paragraph(t, &mut out, &items, shape, false);
    }
    out
}

/// Una riga sola, con i puntini se non ci sta in `width`.
pub fn line(t: &mut Type, text: &str, look: Look, ink: u8, width: i32) -> Flow {
    let sheet = t.sheet(look);
    let (room, dots) = (width * UNIT, t.advance(sheet, '…'));
    let (mut x, mut keep, mut kept) = (0, 0, "");
    for (i, c) in text.char_indices() {
        if x + dots <= room {
            (keep, kept) = (i, "…");
        }
        x += t.advance(sheet, c);
        if x > room {
            break;
        }
    }
    if x <= room {
        (keep, kept) = (text.len(), "");
    }
    let shape = Shape::new(i32::from(i16::MAX));
    flow(t, [Span { text: text[..keep].trim_end_matches(if kept.is_empty() { '\0' } else { ' ' }), look, ink }, Span { text: kept, look, ink }], shape)
}

fn paragraph(t: &mut Type, out: &mut Flow, items: &[Item], shape: Shape, ended: bool) {
    let mut at = 0;
    while at < items.len() {
        let indent = if at == 0 { shape.first } else { shape.rest };
        let room = (shape.width - indent).max(1) * UNIT;
        let (end, wide) = cut(&items[at..], room);
        let end = at + end;
        row(t, out, &items[at..end], (indent * UNIT, room, wide), shape, end == items.len());
        at = end;
    }
    if ended {
        out.height += shape.gap;
        if let Some(r) = out.rows.last_mut() {
            r.height += shape.gap;
        }
    }
}

/// Quanti caratteri entrano in una riga, e quanto è larga senza gli spazi in fondo.
fn cut(items: &[Item], room: i32) -> (usize, i32) {
    let (mut x, mut ink) = (0, 0);
    let mut good = None;
    for (i, it) in items.iter().enumerate() {
        let blank = it.c.is_whitespace() || it.c == '\0';
        x += if it.c == '\t' { TAB * UNIT - x % (TAB * UNIT) } else { it.advance };
        if !blank {
            if x > room {
                // Una parola più lunga della riga si spezza dove capita.
                return good.unwrap_or((i.max(1), ink));
            }
            ink = x;
        }
        if items.get(i + 1).is_some_and(|n| !n.c.is_whitespace() && breaks(it.c, n.c)) {
            good = Some((i + 1, ink));
        }
    }
    (items.len(), ink)
}

fn row(t: &mut Type, out: &mut Flow, items: &[Item], (indent, room, wide): (i32, i32, i32), shape: Shape, last: bool) {
    let (mut up, mut down) = (0, 0);
    let mut sheet = None;
    for it in items {
        if sheet != Some(it.sheet) {
            let m = t.metrics(it.sheet);
            (up, down, sheet) = (up.max(m.ascent), down.max(m.descent), Some(it.sheet));
        }
    }
    let height = (up + down) * shape.leading / 100;
    let base = (height - up - down) / 2 + up;
    let free = (room - wide).max(0);
    let (mut x, mut stretch) = (indent, 0);
    match shape.align {
        Align::Left => {}
        Align::Center => x += free / 2,
        Align::Right => x += free,
        Align::Both if !last => {
            let text = items.iter().rposition(|i| !i.c.is_whitespace()).unwrap_or(0);
            let gaps = items[..text].iter().filter(|i| i.c == ' ').count() as i32;
            // Con poche parole i buchi sarebbero più larghi delle lettere.
            if gaps > 0 && free / gaps < up * UNIT {
                stretch = free / gaps;
            }
        }
        Align::Both => {}
    }
    let (chars, runs) = (out.marks.len() as u32, out.runs.len() as u32);
    let start = x;
    let mut end = x;
    for it in items {
        let n = out.marks.len() as u32;
        match out.runs.get_mut(runs as usize..).and_then(|r| r.last_mut()) {
            Some(r) if r.ink == it.ink => r.chars.end = n + 1,
            _ => out.runs.push(Run { chars: n..n + 1, ink: it.ink }),
        }
        out.marks.push(if it.c == '\n' || it.c == '\t' { Placed { x: (x / UNIT) as i16, ..Placed::default() } } else { t.place(it.sheet, it.c, x) });
        x += match it.c {
            '\t' => TAB * UNIT - (x - start) % (TAB * UNIT),
            ' ' => it.advance + stretch,
            _ => it.advance,
        };
        if !it.c.is_whitespace() {
            end = x;
        }
    }
    out.rows.push(Row { top: out.height, height, base: out.height + base, chars: chars..out.marks.len() as u32, end: end / UNIT, runs: runs..out.runs.len() as u32 });
    out.height += height;
}

impl Flow {
    /// Quanto è larga la riga più lunga.
    pub fn width(&self) -> i32 {
        self.rows.iter().map(|r| r.end).max().unwrap_or(0)
    }

    /// Dipinge ciò che cade nella zona del pennello, con l'angolo in (`x`, `y`). `ramp` dà la sfumatura di ogni inchiostro.
    pub fn paint<'r>(&self, t: &Type, p: &mut Painter, (x, y): (i32, i32), ramp: impl Fn(u8) -> &'r Ramp) {
        let area = p.area();
        // I segni possono uscire un poco dalla loro riga.
        let first = self.rows.partition_point(|r| y + r.top + r.height + r.height / 2 <= area.y);
        for r in &self.rows[first..] {
            if y + r.top - r.height / 2 >= area.bottom() {
                break;
            }
            for run in &self.runs[r.runs.start as usize..r.runs.end as usize] {
                let ramp = ramp(run.ink);
                for m in &self.marks[run.chars.start as usize..run.chars.end as usize] {
                    t.paint(p, *m, x, y + r.base, ramp);
                }
            }
        }
    }

    /// I tratti con un certo inchiostro, riga per riga: per sottolinearli, o per sapere se un dito ci è sopra.
    pub fn stretches(&self, ink: u8) -> impl Iterator<Item = Rect> {
        self.rows.iter().flat_map(move |r| {
            self.runs[r.runs.start as usize..r.runs.end as usize].iter().filter(move |run| run.ink == ink).map(move |run| {
                let (from, to) = (self.marks[run.chars.start as usize].x as i32, self.x(run.chars.end, r));
                Rect::new(from, r.top, to.min(r.end) - from, r.height)
            })
        })
    }

    /// I riquadri di un pezzo di testo, riga per riga: per evidenziarlo. Dove il pezzo va avanti nella riga dopo, il riquadro
    /// comprende un poco dell'a capo.
    pub fn cover(&self, chars: Range<usize>) -> impl Iterator<Item = Rect> {
        self.rows.iter().filter_map(move |r| {
            let (from, to) = (chars.start.max(r.chars.start as usize), chars.end.min(r.chars.end as usize));
            let goes_on = chars.end > r.chars.end as usize;
            (from < to).then(|| {
                let (a, b) = (self.marks[from].x as i32, self.x(to as u32, r) + if goes_on { 8 } else { 0 });
                Rect::new(a, r.top, (b - a).max(0), r.height)
            })
        })
    }

    /// L'inizio di un carattere, o la fine della riga.
    fn x(&self, n: u32, r: &Row) -> i32 {
        if n < r.chars.end { self.marks[n as usize].x as i32 } else { r.end }
    }

    /// Dove sta il cursore prima del carattere `n`.
    pub fn caret(&self, n: usize) -> Rect {
        let i = self.rows.partition_point(|r| r.chars.end as usize <= n).min(self.rows.len().saturating_sub(1));
        match self.rows.get(i) {
            Some(r) => Rect::new(self.marks.get(n).map_or(r.end, |m| m.x as i32), r.top, 2, r.height),
            None => Rect::default(),
        }
    }

    /// Il carattere più vicino a un punto, dall'angolo del testo.
    pub fn hit(&self, x: i32, y: i32) -> usize {
        let i = self.rows.partition_point(|r| r.top + r.height <= y).min(self.rows.len().saturating_sub(1));
        let Some(r) = self.rows.get(i) else { return 0 };
        // Dopo l'ultimo carattere di una riga spezzata si è già nella riga dopo.
        let last = if i + 1 == self.rows.len() { r.chars.end } else { r.chars.end - 1 };
        let near = |n: &u32| (if *n < r.chars.end { self.marks[*n as usize].x as i32 } else { r.end } - x).abs();
        (r.chars.start..=last).min_by_key(near).unwrap_or(0) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{string::String, vec::Vec};

    fn plain(text: &str) -> [Span<'_>; 1] {
        [Span { text, look: Look::new(20), ink: 0 }]
    }

    fn rows(text: &str, shape: Shape) -> Vec<String> {
        let f = flow(&mut Type::new(), plain(text), shape);
        let chars: Vec<char> = text.chars().collect();
        f.rows.iter().map(|r| chars[r.chars.start as usize..(r.chars.end as usize).min(chars.len())].iter().collect()).collect()
    }

    #[test]
    fn lines_break_at_words() {
        let r = rows("Il molo è lungo, e il mare-mosso fa https://esempio.it/una/strada/lunghissima 10-12", Shape::new(130));
        assert_eq!(r[..3], ["Il molo è ", "lungo, e il ", "mare-mosso "], "{r:?}");
        assert!(r.iter().any(|l| l.ends_with('/')), "un indirizzo si spezza alle barre: {r:?}");
        assert_eq!(r.last().unwrap(), "10-12");
        assert_eq!(rows("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", Shape::new(100)).concat().len(), 30);
        assert_eq!(rows("", Shape::new(100)).len(), 1);
        assert_eq!(rows("a\n\nb\n", Shape::new(100)).len(), 4);
        assert_eq!(rows("abc", Shape::new(1)).len(), 3, "una colonna impossibile non ferma niente");
    }

    #[test]
    fn nothing_leaves_the_column() {
        let text = "Parole di ogni lunghezza, qualcuna precipitevolissimevolmente lunga, e poi basta così.\n".repeat(4);
        let mut t = Type::new();
        for align in [Align::Left, Align::Center, Align::Right, Align::Both] {
            for width in [90, 200, 333] {
                let f = flow(&mut t, plain(&text), Shape { align, first: 24, rest: 8, ..Shape::new(width) });
                let long = |r: &Row| r.end > width + 1 && r.chars.len() > 1;
                assert!(!f.rows.iter().any(long), "{align:?} {width}");
                let chars: u32 = f.rows.iter().map(|r| r.chars.len() as u32).sum();
                assert_eq!(chars as usize, text.chars().count() + 1);
            }
        }
    }

    #[test]
    fn both_edges_are_straight() {
        let text = "una riga di parole corte e tutte uguali, ".repeat(8);
        let f = flow(&mut Type::new(), plain(&text), Shape { align: Align::Both, ..Shape::new(300) });
        let (last, rows) = f.rows.split_last().unwrap();
        assert!(rows.len() > 5 && rows.iter().all(|r| (299..=301).contains(&r.end)) && last.end < 300, "{rows:?}");
    }

    #[test]
    fn a_touch_finds_the_letter_and_back() {
        let text = "uno due\ntre quattro cinque sei";
        let f = flow(&mut Type::new(), plain(text), Shape::new(120));
        for n in 0..=text.chars().count() {
            let c = f.caret(n);
            assert_eq!(f.hit(c.x, c.y + c.h / 2), n, "carattere {n}");
        }
        assert_eq!(f.hit(-50, -50), 0);
        assert_eq!(f.hit(999, 999), text.chars().count());
    }

    #[test]
    fn one_line_never_overflows() {
        let mut t = Type::new();
        let text = "Una riga lunga da accorciare con i puntini";
        let whole = line(&mut t, text, Look::new(20), 0, 900).rows[0].end;
        for width in 20..whole + 5 {
            let f = line(&mut t, text, Look::new(20), 0, width);
            assert!(f.rows.len() == 1 && f.rows[0].end <= width, "{width}: {}", f.rows[0].end);
            assert!(width <= whole || f.rows[0].end == whole);
        }
    }

    #[test]
    fn inks_keep_their_place() {
        let look = Look::new(20);
        let f = flow(&mut Type::new(), [Span { text: "vai ", look, ink: 0 }, Span { text: "qui e poi là", look: look.bold(), ink: 7 }], Shape::new(80));
        let s: Vec<_> = f.stretches(7).collect();
        assert!(s.len() >= 2 && s[0].x > 30 && s[1].x == 0, "{s:?}");
        assert_eq!(f.stretches(3).count(), 0);
    }
}
