//! Il documento sullo schermo: una colonna larga quanto si può, che va a capo per conto suo.
//!
//! Un blocco è un paragrafo, o una riga di tabella con le celle affiancate. Si impagina solo ciò che si vede; degli altri si
//! stima l'altezza, e quando arrivano ciò che si sta leggendo non si sposta.

use alloc::{string::String, vec, vec::Vec};
use core::ops::Range;
use rusty_type::{
    Look, Type,
    flow::{self, Flow, Span, flow},
};
use rusty_ui::{
    Painter, Rect,
    theme::{Color, DARK, Ramp, blend, mix},
};
use rusty_word::{
    Doc, Para, Reach, Sign, Spot,
    look::{Align, Face},
};

/// Pixel per punto tipografico, nei passi dello zoom, in decimi.
pub const ZOOMS: [i32; 7] = [12, 15, 18, 21, 25, 30, 38];
pub const USUAL: usize = 2;
/// Spazio dentro alle celle, e sopra alla prima riga.
const IN: i32 = 8;

/// I colori delle scritte: un inchiostro è un numero in questa tavolozza.
struct Pen {
    ink: u16,
    /// Evidenziato.
    mark: Option<u16>,
    ramp: Ramp,
    /// Su un pezzo scelto.
    lit: Ramp,
}

pub struct Block {
    pub first: usize,
    pub count: usize,
    pub height: i32,
    top: i32,
    laid: Option<Vec<Item>>,
    /// L'altezza non è una stima.
    known: bool,
}

/// Un paragrafo impaginato. I posti sono dall'angolo del blocco.
struct Item {
    x: i32,
    y: i32,
    width: i32,
    /// Con ciò che gli sta sopra e sotto.
    area: Rect,
    flow: Flow,
    label: Option<(Flow, i32)>,
    label_text: String,
    pictures: Vec<(u16, Rect)>,
    /// Una riga che vuol dire «pagina nuova», a queste altezze.
    pages: Vec<i32>,
    /// Sottolineati, barrati ed evidenziati: caratteri e che cosa.
    lines: Vec<(Range<usize>, Deco)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Deco {
    Under(u8),
    Strike(u8),
    Mark(u8),
}

pub struct Lay {
    pub blocks: Vec<Block>,
    pens: Vec<Pen>,
    pub zoom: usize,
    pub width: i32,
    pub total: i32,
}

/// Un colore del documento, pensato per la carta, che si legga anche sul fondo scuro.
fn readable(rgb: u32) -> u16 {
    let part = |shift: u32| (rgb >> shift & 255) as i32;
    let (mut r, mut g, mut b) = (part(16), part(8), part(0));
    // Si schiarisce finché la sua luce non basta.
    while (r * 54 + g * 183 + b * 19) / 256 < 110 {
        (r, g, b) = (r + (255 - r) / 8 + 1, g + (255 - g) / 8 + 1, b + (255 - b) / 8 + 1);
    }
    pixel((r as u32) << 16 | (g as u32) << 8 | b as u32)
}

pub fn pixel(rgb: u32) -> u16 {
    ((rgb >> 8 & 0xF800) | (rgb >> 5 & 0x07E0) | (rgb >> 3 & 0x001F)) as u16
}

/// Un evidenziatore: il suo colore sul fondo scuro, smorzato perché la scritta chiara ci si legga sopra.
pub fn marker(rgb: u32) -> u16 {
    mix(DARK.color(Color::Screen), pixel(rgb), 6)
}

/// Il colore di una scritta. Il nero e i grigi scuri sono il colore della pagina.
pub fn ink(rgb: Option<u32>) -> u16 {
    match rgb {
        Some(c) if [16, 8, 0].iter().any(|s| c >> s & 255 > 0x40) => readable(c),
        _ => DARK.color(Color::Text),
    }
}

/// Il fondo di un pezzo scelto.
pub fn lit() -> u16 {
    mix(DARK.color(Color::Screen), DARK.color(Color::Accent), 6)
}

/// Un carattere per ognuno del documento, così i conti tornano: quelli nascosti non occupano posto.
fn shown(text: &str, f: Face) -> Option<String> {
    if f.hidden {
        return Some(text.chars().map(|_| '\u{200B}').collect());
    }
    f.caps.then(|| {
        text.chars()
            .map(|c| {
                let mut up = c.to_uppercase();
                up.next().filter(|_| up.next().is_none()).unwrap_or(c)
            })
            .collect()
    })
}

/// Il carattere a cui sta un byte, e viceversa.
fn char_at(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

fn byte_at(text: &str, n: usize) -> usize {
    text.char_indices().nth(n).map_or(text.len(), |c| c.0)
}

impl Lay {
    pub fn new(width: i32) -> Self {
        Self { blocks: Vec::new(), pens: Vec::new(), zoom: USUAL, width, total: 0 }
    }

    /// Pixel da ventesimi di punto.
    fn px(&self, twips: i32) -> i32 {
        (twips as i64 * ZOOMS[self.zoom] as i64 / 200) as i32
    }

    /// Le lettere di un aspetto alla grandezza giusta.
    fn look(&self, f: Face) -> Look {
        let size = f.half as i32 * ZOOMS[self.zoom] / 20;
        let size = if f.raise != 0 { size * 2 / 3 } else { size };
        Look { size: size.clamp(9, 160) as u16, bold: f.bold, italic: f.italic, even: false }
    }

    fn pen(&mut self, f: Face, link: bool) -> u8 {
        let ink = if link && f.color.is_none() { DARK.color(Color::AccentPressed) } else { ink(f.color) };
        let mark = f.mark.map(marker);
        if let Some(i) = self.pens.iter().position(|p| p.ink == ink && p.mark == mark) {
            return i as u8;
        }
        if self.pens.len() == 255 {
            return 0;
        }
        self.pens.push(Pen { ink, mark, ramp: blend(mark.unwrap_or(DARK.color(Color::Screen)), ink), lit: blend(lit(), ink) });
        self.pens.len() as u8 - 1
    }

    /// I paragrafi `from..to`, divisi in blocchi.
    fn cut(&self, doc: &Doc, from: usize, to: usize) -> Vec<Block> {
        let mut out: Vec<Block> = Vec::new();
        for i in from..to {
            let p = &doc.paras[i];
            let same = i > from && p.cell.is_some_and(|c| doc.paras[i - 1].cell.is_some_and(|b| (b.table, b.row) == (c.table, c.row)));
            match out.last_mut().filter(|_| same) {
                Some(b) => b.count += 1,
                None => out.push(Block { first: i, count: 1, height: 0, top: 0, laid: None, known: false }),
            }
        }
        out.iter_mut().for_each(|b| b.height = self.guess(doc, b));
        out
    }

    /// Quanto sarà alto, a occhio.
    fn guess(&self, doc: &Doc, b: &Block) -> i32 {
        let one = |p: &Para| {
            let size = doc.base(p).half as i32 * ZOOMS[self.zoom] / 20;
            let width = p.cell.map_or(self.width, |_| self.width / 3);
            let rows = p.text.len() as i32 * size / 2 / width.max(1) + 1;
            let form = doc.form(p);
            let pictures: i32 = p.pins.iter().map(|x| if let Sign::Picture(n) = x.sign { self.frame(doc, n, width).1 } else { 0 }).sum();
            rows * size * 5 / 4 + self.px(form.before + form.after) + pictures
        };
        let all = doc.paras[b.first..b.first + b.count].iter().map(one);
        if b.count > 1 { all.max().unwrap_or(0) + 2 * IN } else { all.sum() }.max(8)
    }

    /// Ricomincia da capo: documento o zoom nuovi.
    pub fn reset(&mut self, doc: &Doc) {
        self.blocks = self.cut(doc, 0, doc.paras.len());
        self.pens.clear();
        self.measure(0);
    }

    /// Rifà i conti delle altezze dal blocco `from`.
    fn measure(&mut self, from: usize) {
        let mut top = from.checked_sub(1).map_or(0, |i| self.blocks[i].top + self.blocks[i].height);
        for b in &mut self.blocks[from..] {
            b.top = top;
            top += b.height;
        }
        self.total = top;
    }

    /// Il documento è cambiato: `old` paragrafi da `at` sono diventati `new`. Dice il primo blocco toccato.
    pub fn splice(&mut self, doc: &Doc, at: usize, old: usize, new: usize) -> usize {
        // Anche i vicini: gli spazi fra paragrafi dipendono da chi c'è accanto, e una riga di tabella può cambiare.
        let from = self.block_of(at.saturating_sub(1));
        let to = self.block_of((at + old).min(self.paras().saturating_sub(1))).max(from) + 1;
        let first = self.blocks[from].first;
        let end = self.blocks[to - 1].first + self.blocks[to - 1].count + new - old;
        let mut fresh = self.cut(doc, first, end);
        if old == new && fresh.len() == to - from {
            // Finché non è reimpaginato vale l'altezza di prima, che è più vicina al vero di una stima.
            fresh.iter_mut().zip(&self.blocks[from..to]).for_each(|(f, b)| (f.height, f.known) = (b.height, b.known));
        } else {
            fresh.iter_mut().for_each(|f| f.known = true);
        }
        self.blocks.splice(from..to, fresh);
        if old != new {
            let mut first = first;
            for b in &mut self.blocks[from..] {
                b.first = first;
                first += b.count;
            }
        }
        self.measure(from);
        from
    }

    fn paras(&self) -> usize {
        self.blocks.last().map_or(0, |b| b.first + b.count)
    }

    pub fn block_of(&self, para: usize) -> usize {
        self.blocks.partition_point(|b| b.first + b.count <= para).min(self.blocks.len().saturating_sub(1))
    }

    /// Il blocco a un'altezza.
    fn block_at(&self, y: i32) -> usize {
        self.blocks.partition_point(|b| b.top + b.height <= y).min(self.blocks.len().saturating_sub(1))
    }

    pub fn top(&self, block: usize) -> i32 {
        self.blocks.get(block).map_or(0, |b| b.top)
    }

    /// Impagina ciò che si vede tra `y` e `y + height`. Dice di quanto è cresciuto ciò che sta sopra: di tanto bisogna
    /// scorrere, perché niente si muova.
    pub fn show(&mut self, doc: &Doc, t: &mut Type, y: i32, height: i32) -> i32 {
        let (mut shift, mut y) = (0, y);
        let mut i = self.block_at(y);
        let mut changed = usize::MAX;
        while let Some(b) = self.blocks.get(i).filter(|b| b.top < y + height) {
            let top = b.top;
            // I numeri degli elenchi cambiano anche se il paragrafo è lo stesso.
            let stale = match &b.laid {
                None => true,
                Some(items) => items.iter().zip(&doc.paras[b.first..]).any(|(i, p)| i.label_text != p.label),
            };
            if stale {
                let (old, known) = (b.height, b.known);
                let (items, height) = self.lay(doc, t, i);
                let b = &mut self.blocks[i];
                (b.laid, b.height, b.known) = (Some(items), height, true);
                if height != old {
                    if !known && top < y {
                        // Era una stima, e comincia sopra lo schermo: cresce verso l'alto.
                        shift += height - old;
                        y += height - old;
                    }
                    changed = changed.min(i);
                    self.measure(i);
                }
            }
            i += 1;
        }
        // Lontano dallo schermo si dimentica: si fa presto a rifarlo, e la memoria è poca.
        let (near, far) = (self.block_at(y - 3 * height), self.block_at(y + 4 * height));
        for (i, b) in self.blocks.iter_mut().enumerate() {
            if i < near || i > far {
                b.laid = None;
            }
        }
        shift
    }

    /// Quanto è grande un'immagine in una colonna.
    fn frame(&self, doc: &Doc, n: u16, width: i32) -> (i32, i32) {
        let Some(it) = doc.pictures.get(n as usize) else { return (0, 0) };
        let (w, h) = (self.px(it.width as i32).max(1), self.px(it.height as i32).max(1));
        let (w, h) = if w > width { (width, (h as i64 * width as i64 / w as i64) as i32) } else { (w, h) };
        if h > 560 { (w * 560 / h, 560) } else { (w.max(1), h.max(1)) }
    }

    /// Le colonne di una cella, da sinistra, in pixel.
    fn column(&self, doc: &Doc, table: u16, column: u16, span: u16) -> (i32, i32) {
        let Some(t) = doc.tables.get(table as usize).filter(|t| !t.columns.is_empty()) else { return (0, self.width) };
        let total: i32 = t.columns.iter().map(|c| *c as i32).sum::<i32>().max(1);
        let wide = self.px(total).min(self.width);
        let at = |n: usize| (t.columns.iter().take(n).map(|c| *c as i64).sum::<i64>() * wide as i64 / total as i64) as i32;
        let from = at(column as usize);
        (from, (at(column as usize + span.max(1) as usize) - from).max(24))
    }

    fn lay(&mut self, doc: &Doc, t: &mut Type, block: usize) -> (Vec<Item>, i32) {
        let (first, count) = (self.blocks[block].first, self.blocks[block].count);
        let (mut items, mut height) = (Vec::with_capacity(count), 0);
        let mut last = None;
        let mut y = 0;
        for i in first..first + count {
            let cell = doc.paras[i].cell;
            let (x, width) = match cell {
                None => (0, self.width),
                Some(c) => {
                    let (x, w) = self.column(doc, c.table, c.column, c.span);
                    (x + IN, (w - 2 * IN).max(8))
                }
            };
            if last != Some(cell.map(|c| c.column)) {
                (last, y) = (Some(cell.map(|c| c.column)), if cell.is_some() { IN / 2 } else { 0 });
            }
            let item = self.item(doc, t, i, (x, y, width));
            y = item.area.bottom();
            height = height.max(y + if cell.is_some() { IN / 2 } else { 0 });
            items.push(item);
        }
        (items, height)
    }

    fn item(&mut self, doc: &Doc, t: &mut Type, i: usize, (x, y, width): (i32, i32, i32)) -> Item {
        let p = &doc.paras[i];
        let (form, base) = (doc.form(p), doc.base(p));
        let near = |j: Option<usize>| j.and_then(|j| doc.paras.get(j)).filter(|q| q.cell == p.cell);
        let (above, below) = (near(i.checked_sub(1)), near(Some(i + 1)));
        // Tra due paragrafi vale lo spazio più grande, non la somma.
        let before = above.map_or(form.before, |a| if doc.close(a, p) { 0 } else { (form.before - doc.form(a).after).max(0) });
        let after = below.map_or(form.after, |b| if doc.close(p, b) { 0 } else { form.after });
        let mut top = y + self.px(before);
        let mut pages = Vec::new();
        let breaks = p.pins.iter().filter(|x| x.sign == Sign::Page).count() + usize::from(form.page && i > 0);
        if breaks > 0 {
            pages.push(top + 12);
            top += 24;
        }

        // Un rientro non può mangiarsi la colonna.
        let most = width / 2;
        let (left, right) = (self.px(form.left).clamp(0, most), self.px(form.right).clamp(0, most / 2));
        let mut first = (left + self.px(form.first)).clamp(0, most);
        let label = (!p.label.is_empty()).then(|| {
            let face = Face { under: false, strike: false, ..doc.face(base, p.runs.first().map_or(0, |r| r.kind)) };
            let pen = self.pen(face, false);
            let f = flow::line(t, &p.label, Look { italic: false, ..self.look(face) }, pen, width);
            let at = first;
            first = left.max(at + f.width() + 8);
            (f, x + at)
        });

        let (mut spans, mut lines): (Vec<(Option<String>, Range<usize>, Look, u8)>, Vec<_>) = (Vec::new(), Vec::new());
        let (mut n, mut tall) = (0, self.look(base));
        for (range, run) in p.stretches() {
            let face = doc.face(base, run.kind);
            let (look, pen) = (self.look(face), self.pen(face, run.link != 0));
            tall = look;
            let chars = p.text[range.clone()].chars().count();
            let mut line = |d| match lines.last_mut() {
                // Il tratto dopo può avere solo il grassetto in più: la riga sotto è una sola.
                Some((r, l)) if *l == d && Range::<usize>::clone(r).end == n => r.end = n + chars,
                _ => lines.push((n..n + chars, d)),
            };
            if face.mark.is_some() {
                line(Deco::Mark(pen));
            }
            if face.under || run.link != 0 {
                line(Deco::Under(pen));
            }
            if face.strike {
                line(Deco::Strike(pen));
            }
            spans.push((shown(&p.text[range.clone()], face), range, look, pen));
            n += chars;
        }
        let pen = self.pen(base, false);
        // In fondo c'è un posto per il cursore.
        let spans = spans.iter().map(|(own, range, look, ink)| Span { text: own.as_deref().unwrap_or(&p.text[range.clone()]), look: *look, ink: *ink });
        let spans = spans.chain([Span { text: "\0", look: tall, ink: pen }]);
        let natural = t.sheet(tall);
        let natural = t.metrics(natural);
        let leading = match form.line {
            exact if exact < 0 => self.px(-exact) * 100 / (natural.ascent + natural.descent).max(1),
            line => line,
        };
        let shape = flow::Shape {
            width: (width - left - right).max(24) + left,
            align: match form.align {
                Align::Left => flow::Align::Left,
                Align::Center => flow::Align::Center,
                Align::Right => flow::Align::Right,
                Align::Both => flow::Align::Both,
            },
            leading: leading.clamp(70, 400),
            gap: 0,
            first,
            rest: left,
        };
        let mut words = flow(t, spans, shape);
        let pictures: Vec<u16> = p.pins.iter().filter_map(|x| if let Sign::Picture(n) = x.sign { Some(n) } else { None }).collect();
        if !pictures.is_empty() && p.text.trim().is_empty() {
            // Un'immagine da sola: la riga vuota non serve a nessuno, ma il cursore ci deve poter stare.
            words.height = words.height.min(12);
        }
        let mut low = top + words.height;
        let mut frames = vec![];
        for n in pictures {
            let (w, h) = self.frame(doc, n, width - left - right);
            let at = match form.align {
                Align::Center => (width - w) / 2,
                Align::Right => width - right - w,
                _ => left,
            };
            frames.push((n, Rect::new(x + at, low + 4, w, h)));
            low += h + 8;
        }
        let bottom = low + self.px(after);
        Item { x, y: top, width, area: Rect::new(x, y, width, bottom - y), flow: words, label, label_text: p.label.clone(), pictures: frames, pages, lines }
    }

    /// L'impaginato di un paragrafo, e l'altezza del suo blocco.
    fn find(&self, para: usize) -> Option<(&Item, i32)> {
        let b = self.blocks.get(self.block_of(para))?;
        Some((b.laid.as_ref()?.get(para - b.first)?, b.top))
    }

    /// Dove sta il cursore, dall'inizio del documento. `None` se quel paragrafo non è impaginato.
    pub fn caret(&self, doc: &Doc, s: Spot) -> Option<Rect> {
        let (item, top) = self.find(s.para)?;
        let c = item.flow.caret(char_at(&doc.paras[s.para].text, s.at));
        Some(Rect::new(item.x + c.x.min(item.width), top + item.y + c.y, 2, c.h))
    }

    /// Il posto più vicino a un punto.
    pub fn hit(&self, doc: &Doc, x: i32, y: i32) -> Spot {
        let Some(b) = self.blocks.get(self.block_at(y)) else { return Spot::default() };
        let Some(items) = &b.laid else { return Spot::new(b.first, 0) };
        let (x, y) = (x, y - b.top);
        // Prima la cella in cui cade, poi il paragrafo dentro alla cella.
        let away = |from: i32, to: i32, v: i32| (from - v).max(v - to + 1).max(0);
        let near = |i: &Item| (away(i.area.x, i.area.right(), x), away(i.area.y, i.area.bottom(), y));
        let Some((n, item)) = items.iter().enumerate().min_by_key(|(_, i)| near(i)) else { return Spot::new(b.first, 0) };
        let para = b.first + n;
        let text = &doc.paras[para].text;
        Spot::new(para, byte_at(text, item.flow.hit(x - item.x, y - item.y)))
    }

    /// Le immagini che si vedono, e quanto sono grandi.
    pub fn pictures(&self, y: i32, height: i32) -> impl Iterator<Item = (u16, (i32, i32))> {
        let from = self.block_at(y);
        let seen = self.blocks[from.min(self.blocks.len())..].iter().take_while(move |b| b.top < y + height);
        seen.flat_map(|b| b.laid.iter().flatten().map(move |i| (b, i)))
            .flat_map(|(b, i)| i.pictures.iter().map(move |(n, r)| (*n, b.top + r.y, *r)))
            .filter(move |(_, top, r)| *top < y + height && top + r.h > y)
            .map(|(n, _, r)| (n, (r.w, r.h)))
    }

    /// Dipinge il documento nella zona `view`, scorso di `y`.
    pub fn paint(&self, doc: &Doc, t: &Type, p: &mut Painter, (view, y): (Rect, i32), chosen: Option<Reach>, picture: impl Fn(&mut Painter, u16, Rect)) {
        if !p.touches(view) {
            return;
        }
        let p = &mut p.clipped(view);
        let area = p.area();
        // Uno in più: la riga in fondo a una tabella sta un pixel sotto al suo blocco.
        let from = self.block_at(y + area.y - view.y).saturating_sub(1);
        for b in &self.blocks[from.min(self.blocks.len())..] {
            let top = view.y + b.top - y;
            if top >= area.bottom() {
                break;
            }
            let Some(items) = &b.laid else { continue };
            self.grid(doc, p, b, (view.x, top));
            for (i, item) in items.iter().enumerate() {
                let at = (view.x + item.x, top + item.y);
                for h in &item.pages {
                    (0..).map(|n| view.x + item.x + n * 16).take_while(|x| *x < view.x + item.x + item.width).for_each(|x| p.fill(Rect::new(x, top + h, 8, 2), Color::Pressed));
                }
                if let Some((f, x)) = &item.label {
                    f.paint(t, p, (view.x + x, at.1), |ink| &self.pens[ink as usize].ramp);
                }
                self.decorate(p, item, at, true);
                item.flow.paint(t, p, at, |ink| &self.pens[ink as usize].ramp);
                self.decorate(p, item, at, false);
                for (n, r) in &item.pictures {
                    let r = Rect::new(view.x + r.x, top + r.y, r.w, r.h);
                    if p.touches(r) {
                        picture(p, *n, r);
                    }
                }
                let para = b.first + i;
                if let Some((a, z)) = chosen.filter(|(a, z)| a.para <= para && para <= z.para && a != z) {
                    let text = &doc.paras[para].text;
                    let part = doc.part((a, z), para);
                    let (from, to) = (char_at(text, part.start), char_at(text, part.end) + if para < z.para { 2 } else { 0 });
                    for r in item.flow.cover(from..to) {
                        let r = Rect::new(at.0 + r.x, at.1 + r.y, r.w, r.h);
                        if p.touches(r) {
                            let p = &mut p.clipped(r);
                            p.paint(r, lit());
                            item.flow.paint(t, p, at, |ink| &self.pens[ink as usize].lit);
                        }
                    }
                }
            }
        }
    }

    /// Le righe di una tabella che ne ha.
    fn grid(&self, doc: &Doc, p: &mut Painter, b: &Block, (x, top): (i32, i32)) {
        let mut last = None;
        for c in doc.paras[b.first..b.first + b.count].iter().filter_map(|q| q.cell) {
            if last.replace(c.column) == Some(c.column) || !doc.tables.get(c.table as usize).is_some_and(|t| t.lines) {
                continue;
            }
            let (left, w) = self.column(doc, c.table, c.column, c.span);
            let r = Rect::new(x + left, top, w + 1, b.height + 1);
            for edge in [Rect::new(r.x, r.y, r.w, 1), Rect::new(r.x, r.bottom() - 1, r.w, 1), Rect::new(r.x, r.y, 1, r.h), Rect::new(r.right() - 1, r.y, 1, r.h)] {
                p.fill(edge, Color::Pressed);
            }
        }
    }

    /// Ciò che sta dietro alle lettere, o sopra.
    fn decorate(&self, p: &mut Painter, item: &Item, (x, y): (i32, i32), behind: bool) {
        for (chars, what) in &item.lines {
            let (pen, behind_it) = match what {
                Deco::Mark(n) => (*n, true),
                Deco::Under(n) | Deco::Strike(n) => (*n, false),
            };
            if behind_it != behind {
                continue;
            }
            let pen = &self.pens[pen as usize];
            for r in item.flow.cover(chars.clone()) {
                let r = Rect::new(x + r.x, y + r.y, r.w, r.h);
                if !p.touches(r) {
                    continue;
                }
                let thick = (r.h / 18).max(1);
                // Le lettere stanno circa in mezzo alla loro riga: la base è a tre quarti.
                match what {
                    Deco::Mark(_) => p.paint(r, pen.mark.unwrap_or_default()),
                    Deco::Under(_) => p.paint(Rect::new(r.x, r.y + r.h * 84 / 100, r.w, thick), pen.ink),
                    Deco::Strike(_) => p.paint(Rect::new(r.x, r.y + r.h * 56 / 100, r.w, thick), pen.ink),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;
    use rusty_word::{Change, Kind};

    /// Dopo modifiche a caso i blocchi sono quelli che si farebbero da capo, e il cursore si trova sempre.
    #[test]
    fn edits_keep_the_layout_true() {
        let (mut doc, mut t) = (Doc::new(), Type::new());
        let mut lay = Lay::new(800);
        lay.reset(&doc);
        let mut seed = 7u32;
        let mut dice = move |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n.max(1)
        };
        for n in 0..3000 {
            let para = dice(doc.paras.len());
            let text = &doc.paras[para].text;
            let at = text.char_indices().map(|c| c.0).nth(dice(text.chars().count() + 1)).unwrap_or(text.len());
            let s = Spot::new(para, at);
            match dice(12) {
                0..4 => _ = doc.write(s, &format!("parola{n} più "), None),
                4..6 => _ = doc.enter(s),
                6 => _ = doc.backspace(s),
                7 => doc.change((s, s), Change::List([None, Some(true), Some(false)][dice(3)])),
                8 => doc.change((s, s), Change::Kind(Kind::ALL[dice(6)])),
                9 => _ = doc.undo(),
                10 => _ = doc.redo(),
                _ => {
                    let end = Spot::new((para + dice(3)).min(doc.paras.len() - 1), 0);
                    if s < end {
                        let copied = doc.copy((s, end));
                        doc.erase((s, end));
                        doc.paste(s, &copied);
                    }
                }
            }
            for x in doc.news() {
                lay.splice(&doc, x.at, x.old, x.new);
            }
            let shape = |l: &Lay| l.blocks.iter().map(|b| (b.first, b.count)).collect::<Vec<_>>();
            let mut fresh = Lay::new(800);
            fresh.reset(&doc);
            assert_eq!(shape(&lay), shape(&fresh), "passo {n}");
            let y = dice(lay.total.max(1) as usize) as i32;
            let y = y + lay.show(&doc, &mut t, y, 600);
            let hit = lay.hit(&doc, dice(800) as i32, y + 10);
            let caret = lay.caret(&doc, hit).expect("si è toccato ciò che si vede");
            assert!((0..=800).contains(&caret.x) && lay.hit(&doc, caret.x, caret.y + caret.h / 2).para == hit.para);
            let sum: i32 = lay.blocks.iter().map(|b| b.height).sum();
            assert_eq!(sum, lay.total);
        }
    }

    #[test]
    fn paper_colours_are_readable_on_dark() {
        for c in [0x000080, 0x800000, 0xB8441C, 0x0000FF, 0x404041] {
            let p = ink(Some(c));
            let light = (p >> 11) as u32 * 8 * 54 + (p >> 5 & 63) as u32 * 4 * 183 + (p & 31) as u32 * 8 * 19;
            assert!(light / 256 >= 95, "{c:06X}");
        }
        assert_eq!(ink(Some(0x101010)), ink(None));
    }
}
