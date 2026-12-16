//! La griglia sullo schermo: quali celle si vedono, dove, e con che aspetto.
//!
//! Le celle che si vedono si preparano una volta, e scorrendo si aggiungono solo quelle che arrivano. Chi disegna trova tutto
//! pronto e non guarda mai il libro.

use crate::{axis::Axis, tint};
use alloc::{string::String, vec::Vec};
use core::ops::RangeInclusive;
use rusty_calc::{
    Across, Area, At, Book, Cell, Down, Look, Sheet, Value,
    place::{COLS, ROWS},
    value::plain,
};
use rusty_desk::slide::Slide;
use rusty_type::{
    Look as Letters, Type,
    flow::{Align, Flow, Shape, Span, flow},
};
use rusty_ui::{
    Painter, R4, R12, Rect,
    font::SMALL,
    theme::{Color, DARK, Ramp, blend, mix},
};

/// Pixel per punto, in centesimi.
pub const ZOOMS: [i32; 7] = [100, 133, 160, 200, 240, 300, 400];
pub const USUAL: usize = 3;
/// Altezza dell'intestazione delle colonne.
pub const HEAD: i32 = 28;
/// Le cifre del nostro carattere sono più larghe di quelle per cui sono fatte le colonne: si scrive un po' più piccolo.
const SHRINK: i32 = 80;
const KNOB: i32 = 24;
/// Celle che vanno a capo e si misurano per davvero, in un foglio.
const WRAPPED: usize = 2000;

const fn rgb(c: u32) -> u16 {
    ((c >> 8 & 0xF800) | (c >> 5 & 0x07E0) | (c >> 3 & 0x001F)) as u16
}

/// I colori dei riferimenti di una formula, gli stessi sul foglio e nella scritta.
pub const MARKS: [u16; 5] = [rgb(0x78B0FF), rgb(0x80D890), rgb(0xF0D060), rgb(0xF090C8), rgb(0x70E0E0)];

/// Una scritta di un colore su un fondo, e lo stesso in un pezzo scelto.
struct Pen {
    under: u16,
    ink: u16,
    ramp: Ramp,
    lit: u16,
    lit_ramp: Ramp,
}

#[derive(Clone, Copy, Default)]
struct Edge {
    weight: u8,
    color: u16,
}

/// Dove un testo continua su una cella vuota accanto: quale, da dove a dove, e con che penna.
struct Over {
    col: u16,
    from: i32,
    to: i32,
    pen: u16,
}

/// Una cella pronta da disegnare. I posti sono sul foglio, non sullo schermo.
struct Drawn {
    at: At,
    r: Rect,
    /// Ha un fondo suo, o copre più celle.
    body: bool,
    pen: u16,
    flow: Option<Flow>,
    /// Dove sta la scritta, dall'angolo della cella.
    text: (i32, i32),
    over: Vec<Over>,
    edges: [Edge; 4],
    under: bool,
    strike: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Cell(At),
    Col(u16),
    Row(u32),
    Corner,
    Out,
}

/// Le righe e le colonne preparate, oltre a quelle ferme.
#[derive(Clone, PartialEq)]
struct Seen {
    rows: RangeInclusive<u32>,
    cols: RangeInclusive<u16>,
}

impl Seen {
    fn has(&self, a: At, frozen: (u32, u16)) -> bool {
        (a.row < frozen.0 || self.rows.contains(&a.row)) && (a.col < frozen.1 || self.cols.contains(&a.col))
    }
}

pub struct Grid {
    pub area: Rect,
    pub slide: Slide,
    pub zoom: usize,
    rows: Axis,
    cols: Axis,
    /// Quanto serve in altezza, in punti, alle righe che non lo dicono.
    tall: Vec<(u32, f32)>,
    frozen: (u32, u16),
    /// Larghezza dell'intestazione delle righe.
    side: i32,
    lines: bool,
    cells: Vec<Drawn>,
    seen: Option<Seen>,
    pens: Vec<Pen>,
    last: At,
    pub chosen: Area,
    pub active: At,
    /// La cella scelta, con quelle unite.
    whole: Area,
    /// I riquadri di cui parla la formula che si scrive.
    pub marks: Vec<(Area, u16)>,
    /// A che cosa stanno i pomelli.
    pub knobs: Option<Area>,
}

/// Le lettere di una colonna, senza chiedere memoria: le disegnano due fili insieme.
fn letters(col: u16) -> impl Iterator<Item = char> + Clone {
    let (mut n, mut out, mut k) = (col as u32 + 1, [' '; 3], 3);
    while n > 0 && k > 0 {
        k -= 1;
        out[k] = (b'A' + ((n - 1) % 26) as u8) as char;
        n = (n - 1) / 26;
    }
    out.into_iter().skip(k)
}

fn digits(mut n: u32) -> impl Iterator<Item = char> + Clone {
    let (mut out, mut k) = (['0'; 8], 8);
    loop {
        k -= 1;
        out[k] = (b'0' + (n % 10) as u8) as char;
        n /= 10;
        if n == 0 || k == 0 {
            break;
        }
    }
    out.into_iter().skip(k)
}

/// Quanto è larga una colonna, in punti, se ci stanno `chars` cifre.
fn wide(chars: f32) -> f32 {
    (chars * 7.0 + 5.0) * 0.75
}

/// Quante cifre stanno in una colonna larga così.
pub fn chars(points: f32) -> f32 {
    ((points / 0.75 - 5.0) / 7.0).max(0.1)
}

fn long(b: &Book, c: &Cell) -> bool {
    matches!(c.value, Value::Text(_)) && !b.styles.get(c.style).wrap
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            area: Rect::new(0, 0, 0, 0),
            slide: Slide::default(),
            zoom: USUAL,
            rows: Axis::new(1, 1, []),
            cols: Axis::new(1, 1, []),
            tall: Vec::new(),
            frozen: (0, 0),
            side: 52,
            lines: true,
            cells: Vec::new(),
            seen: None,
            pens: Vec::new(),
            last: At::default(),
            chosen: Area::default(),
            active: At::default(),
            whole: Area::default(),
            marks: Vec::new(),
            knobs: None,
        }
    }
}

impl Grid {
    fn px(&self, points: f32) -> i32 {
        (points * ZOOMS[self.zoom] as f32 / 100.0 + 0.5) as i32
    }

    pub fn points(&self, px: i32) -> f32 {
        px as f32 * 100.0 / ZOOMS[self.zoom] as f32
    }

    fn letters(&self, l: &Look) -> Letters {
        let size = (l.size as i32 * ZOOMS[self.zoom] * SHRINK / 10_000 + 5) / 10;
        Letters { size: size.clamp(5, 200) as u16, bold: l.bold, italic: l.italic, even: true }
    }

    fn pad(&self) -> i32 {
        ZOOMS[self.zoom] / 50
    }

    fn indent(&self, l: &Look) -> i32 {
        l.indent as i32 * ZOOMS[self.zoom] * 7 / 100
    }

    /// Rilegge le misure del foglio. `changed`: solo queste righe possono aver cambiato altezza.
    pub fn measure(&mut self, b: &Book, n: u16, t: &mut Type, changed: Option<(u32, u32)>) {
        let s = &b.sheets[n as usize];
        let width = |w: f32| wide(if w > 0.0 { w } else { s.width });
        let odd: Vec<_> = s.cols.iter().map(|c| (c.from as u32, c.to as u32, if c.look.hidden { 0 } else { self.px(width(c.look.size)).max(1) })).collect();
        self.cols = Axis::new(self.px(width(0.0)), COLS as u32, odd);
        // Le righe senza misura sono alte quanto serve a ciò che c'è dentro.
        let usual = s.height;
        let needs: Vec<f32> = b.styles.looks.iter().map(|l| l.size as f32 * 0.132).collect();
        let (from, to) = changed.unwrap_or((0, ROWS - 1));
        self.tall.retain(|r| changed.is_some() && !(from..=to).contains(&r.0));
        let mut wrapped = 0;
        for r in s.between(from, to).iter().filter(|r| r.look.size == 0.0) {
            let mut most = usual;
            for c in r.cells.iter().filter(|c| c.value != Value::Empty) {
                let need = needs.get(c.style as usize).copied().unwrap_or(0.0);
                let l = b.styles.get(c.style);
                match &c.value {
                    Value::Text(x) if l.wrap && wrapped < WRAPPED && s.whole(At::new(r.at, c.col)).single() => {
                        wrapped += 1;
                        let f = self.lay(t, x, l, self.cols.size(c.col as u32), Align::Left);
                        most = most.max(need * f.rows.len() as f32);
                    }
                    _ => most = most.max(need),
                }
            }
            if most > usual {
                self.tall.push((r.at, most));
            }
        }
        self.tall.sort_unstable_by_key(|r| r.0);
        let mut tall = self.tall.iter().peekable();
        let mut odd = Vec::new();
        for r in &s.rows {
            while tall.next_if(|x| x.0 < r.at).is_some() {}
            let auto = tall.next_if(|x| x.0 == r.at).map(|x| x.1);
            let size = if r.look.size > 0.0 { Some(r.look.size) } else { auto };
            if r.look.hidden || size.is_some() {
                odd.push((r.at, r.at, if r.look.hidden { 0 } else { self.px(size.unwrap_or(usual)).max(1) }));
            }
        }
        self.rows = Axis::new(self.px(usual), ROWS, odd);
        self.lines = s.lines;
        self.last = s.used().map_or(At::default(), |u| u.to);
        self.whole = s.whole(self.active);
        self.forget();
        self.arrange(s);
    }

    /// Le celle già pronte non vanno più bene.
    pub fn forget(&mut self) {
        self.cells.clear();
        self.pens.clear();
        self.seen = None;
    }

    /// Ciò che resta fermo, e fin dove si può andare.
    fn arrange(&mut self, s: &Sheet) {
        let (w, h) = (self.area.w, (self.area.h - HEAD).max(1));
        self.side = match self.rows.find(self.slide.y + h) {
            0..999 => 52,
            999..99_999 => 72,
            _ => 92,
        };
        // Se ciò che sta fermo prendesse quasi tutto, non si vedrebbe altro.
        let fits = |px: i32, room: i32| px * 5 <= room * 4;
        let (r, c) = s.frozen;
        let frozen = (if fits(self.rows.at(r), h) { r } else { 0 }, if fits(self.cols.at(c as u32), w - self.side) { c } else { 0 });
        if frozen != self.frozen {
            self.frozen = frozen;
            self.forget();
        }
        let last = At::new(self.last.row.max(self.active.row), self.last.col.max(self.active.col));
        let end = |a: &Axis, i: u32, room: i32| (a.at(i + 1) + room / 2).min(a.at(a.count())) - room;
        self.slide.limit(end(&self.cols, last.col as u32, w - self.side), end(&self.rows, last.row, h));
    }

    pub fn resize(&mut self, b: &Book, n: u16, area: Rect) {
        if self.area != area {
            self.area = area;
            self.arrange(&b.sheets[n as usize]);
        }
    }

    fn left(&self) -> i32 {
        self.area.x + self.side
    }
    fn top(&self) -> i32 {
        self.area.y + HEAD
    }
    /// Quanto è grande ciò che sta fermo.
    fn still(&self) -> (i32, i32) {
        (self.cols.at(self.frozen.1 as u32), self.rows.at(self.frozen.0))
    }

    /// Dove comincia una colonna sullo schermo.
    fn x(&self, col: u32) -> i32 {
        self.left() + self.cols.at(col) - if col < self.frozen.1 as u32 { 0 } else { self.slide.x }
    }
    fn y(&self, row: u32) -> i32 {
        self.top() + self.rows.at(row) - if row < self.frozen.0 { 0 } else { self.slide.y }
    }

    /// Un riquadro sullo schermo. Ciò che sta sotto alle parti ferme non conta.
    pub fn rect(&self, a: Area) -> Rect {
        let (fx, fy) = self.still();
        let x0 = if a.from.col < self.frozen.1 { self.x(a.from.col as u32) } else { self.x(a.from.col as u32).max(self.left() + fx) };
        let y0 = if a.from.row < self.frozen.0 { self.y(a.from.row) } else { self.y(a.from.row).max(self.top() + fy) };
        let x1 = self.x(a.to.col as u32) + self.cols.size(a.to.col as u32);
        let y1 = self.y(a.to.row) + self.rows.size(a.to.row);
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    pub fn hit(&self, x: i32, y: i32) -> Hit {
        if !self.area.contains(x, y) {
            return Hit::Out;
        }
        let at = self.cell(x, y);
        match (x < self.left(), y < self.top()) {
            (true, true) => Hit::Corner,
            (true, _) => Hit::Row(at.row),
            (_, true) => Hit::Col(at.col),
            _ => Hit::Cell(at),
        }
    }

    /// La cella più vicina a un punto.
    pub fn cell(&self, x: i32, y: i32) -> At {
        let (fx, fy) = self.still();
        let (x, y) = ((x - self.left()).min(self.area.w - self.side - 1).max(0), (y - self.top()).min(self.area.h - HEAD - 1).max(0));
        At::new(self.rows.find(if y < fy { y } else { y + self.slide.y }), self.cols.find(if x < fx { x } else { x + self.slide.x }) as u16)
    }

    /// La cella accanto, saltando quelle nascoste e uscendo da quelle unite.
    pub fn next(&self, b: &Book, n: u16, at: At, rows: i32, cols: i32) -> At {
        let w = b.sheets[n as usize].whole(at);
        let go = |a: &Axis, from: u32, to: u32, by: i32| match by {
            0 => from,
            1.. => a.seen((to + by as u32).min(a.count() - 1), true),
            _ => a.seen(from.saturating_sub(by.unsigned_abs()), false),
        };
        At::new(go(&self.rows, w.from.row, w.to.row, rows), go(&self.cols, w.from.col as u32, w.to.col as u32, cols) as u16)
    }

    /// Porta una cella dove si vede, lasciando liberi gli ultimi `low` pixel.
    pub fn reveal(&mut self, b: &Book, n: u16, at: At, low: i32) {
        self.arrange(&b.sheets[n as usize]);
        let (fx, fy) = self.still();
        let axis = |a: &Axis, i: u32, still: i32, now: i32, room: i32| {
            let (p, s) = (a.at(i), a.size(i));
            now.max(p + s.min(room - still) - room).min(p - still)
        };
        let x = if at.col < self.frozen.1 { self.slide.x } else { axis(&self.cols, at.col as u32, fx, self.slide.x, self.area.w - self.side) };
        let y = if at.row < self.frozen.0 { self.slide.y } else { axis(&self.rows, at.row, fy, self.slide.y, self.area.h - HEAD - low) };
        self.slide.go(x, y);
    }

    /// Porta una cella in alto a sinistra.
    pub fn put_first(&mut self, at: At) {
        let (fx, fy) = self.still();
        self.slide.go(self.cols.at(at.col as u32) - fx, self.rows.at(at.row) - fy);
    }

    /// Cambia ingrandimento, e il punto fra le dita resta dov'è.
    pub fn rezoom(&mut self, b: &Book, n: u16, t: &mut Type, zoom: usize, (x, y): (i32, i32)) {
        let at = self.cell(x, y);
        // Quanto si è dentro alla cella, in parti di 256.
        let part = |p: i32, start: i32, size: i32| ((p - start) * 256 / size.max(1)).clamp(0, 256);
        let (px, py) = (part(x, self.x(at.col as u32), self.cols.size(at.col as u32)), part(y, self.y(at.row), self.rows.size(at.row)));
        self.zoom = zoom;
        self.measure(b, n, t, None);
        let to = |a: &Axis, i: u32, part: i32| a.at(i) + a.size(i) * part / 256;
        let (x, y) = (to(&self.cols, at.col as u32, px) - (x - self.left()), to(&self.rows, at.row, py) - (y - self.top()));
        self.slide.go(x, y);
    }

    pub fn choose(&mut self, b: &Book, n: u16, a: Area, active: At) {
        (self.chosen, self.active, self.whole) = (a, active, b.sheets[n as usize].whole(active));
    }

    /// Le celle ferme in alto a sinistra, e la prima di quelle che scorrono.
    pub fn first(&self) -> At {
        let (fx, fy) = self.still();
        At::new(self.rows.find(self.slide.y + fy), self.cols.find(self.slide.x + fx) as u16)
    }

    /// Il segno di righe o colonne scelte, che si trascina per allargarle. `true`: sono righe.
    pub fn handle(&self) -> Option<(Rect, bool)> {
        let a = self.chosen;
        let r = self.rect(a);
        match (a.to.row + 1 == ROWS, a.to.col + 1 == COLS) {
            (true, false) if r.right() > self.left() => Some((Rect::new(r.right() - 5, self.area.y + 3, 10, HEAD - 6), false)),
            (false, true) if r.bottom() > self.top() => Some((Rect::new(self.area.x + 8, r.bottom() - 5, self.side - 16, 10), true)),
            _ => None,
        }
    }

    pub fn size(&self, rows: bool, i: u32) -> i32 {
        if rows { self.rows.size(i) } else { self.cols.size(i) }
    }

    /// I pomelli agli angoli: dove sono, e se è quello in fondo.
    pub fn knobs(&self) -> impl Iterator<Item = (Rect, bool)> {
        let one = |a: Area, last: bool| {
            let r = self.rect(a);
            let (x, y) = if last { (r.right(), r.bottom()) } else { (self.x(a.from.col as u32), self.y(a.from.row)) };
            let seen = x >= self.left() - 2 && y >= self.top() - 2 && x <= self.area.right() + 2 && y <= self.area.bottom() + 2;
            seen.then_some((Rect::new(x - KNOB / 2, y - KNOB / 2, KNOB, KNOB), last))
        };
        // Per una cella sola ne basta uno.
        self.knobs.into_iter().flat_map(move |a| [one(a, true), one(a, false).filter(|_| a != self.whole)]).flatten()
    }

    fn lay(&self, t: &mut Type, text: &str, l: &Look, width: i32, align: Align) -> Flow {
        let look = self.letters(l);
        if l.wrap {
            return flow(t, [Span { text, look, ink: 0 }], Shape { align, ..Shape::new((width - 2 * self.pad()).max(8)) });
        }
        let shape = Shape::new(i32::from(i16::MAX));
        if !text.contains('\n') {
            return flow(t, [Span { text, look, ink: 0 }], shape);
        }
        let one: String = text.chars().map(|c| if c == '\n' { ' ' } else { c }).collect();
        flow(t, [Span { text: &one, look, ink: 0 }], shape)
    }

    fn pen(&mut self, under: u16, ink: u16) -> u16 {
        if let Some(i) = self.pens.iter().position(|p| p.under == under && p.ink == ink) {
            return i as u16;
        }
        let lit = tint::lit(under);
        self.pens.push(Pen { under, ink, ramp: blend(under, ink), lit, lit_ramp: blend(lit, ink) });
        self.pens.len() as u16 - 1
    }

    /// Prepara una cella. `None` se non c'è niente da disegnare.
    fn make(&mut self, b: &Book, n: u16, t: &mut Type, at: At, merged: &[Area]) -> Option<Drawn> {
        let s = &b.sheets[n as usize];
        let whole = merged.iter().find(|m| m.has(at)).copied().unwrap_or(Area::one(at));
        let cell = s.cell(at);
        let style = cell.map_or_else(|| s.plain(at), |c| c.style);
        let l = b.styles.get(style);
        let bordered = l.sides.iter().any(|s| s.weight > 0);
        if cell.is_none() && whole.single() && l.fill.is_none() && !bordered {
            return None;
        }
        let screen = DARK.color(Color::Screen);
        let under = l.fill.map_or(screen, tint::fill);
        let mut edges = [Edge::default(); 4];
        // Di celle unite contano solo i bordi di fuori.
        let outer = [at.col == whole.from.col, at.col == whole.to.col, at.row == whole.from.row, at.row == whole.to.row];
        for ((e, side), out) in edges.iter_mut().zip(l.sides).zip(outer) {
            if side.weight > 0 && out {
                *e = Edge { weight: side.weight, color: if side.color.is_none_or(|c| c == 0) { mix(screen, DARK.color(Color::Text), 10) } else { tint::ink(side.color, screen) } };
            }
        }
        let edged = edges.iter().any(|e| e.weight > 0);
        let covered = at != whole.from;
        let end = if covered { at } else { whole.to };
        let (x, y) = (self.cols.at(at.col as u32), self.rows.at(at.row));
        let r = Rect::new(x, y, self.cols.at(end.col as u32 + 1) - x, self.rows.at(end.row + 1) - y);
        let mut d = Drawn { at, r, body: false, pen: 0, flow: None, text: (0, 0), over: Vec::new(), edges, under: l.under, strike: l.strike };
        if covered {
            return edged.then_some(d);
        }
        d.body = l.fill.is_some() || !whole.single();
        let value = cell.map_or(&Value::Empty, |c| &c.value);
        let (text, color) = if *value == Value::Empty { (String::new(), None) } else { b.shown(n, at) };
        let ink = tint::ink(color.or(l.color), under);
        d.pen = self.pen(under, ink);
        if text.is_empty() || r.w <= 2 || r.h <= 2 {
            return (d.body || edged).then_some(d);
        }
        let align = match (l.across, value) {
            (Across::Left, _) | (Across::Auto, Value::Text(_)) => Align::Left,
            (Across::Right, _) | (Across::Auto, Value::Number(_)) => Align::Right,
            _ => Align::Center,
        };
        let (pad, indent) = (self.pad(), self.indent(l));
        let one = Look { wrap: false, ..l.clone() };
        let wrap = l.wrap && matches!(value, Value::Text(_));
        let mut f = self.lay(t, &text, if wrap { l } else { &one }, r.w - indent, align);
        if let Value::Number(v) = value
            && f.width() > r.w
        {
            // Un numero si arrotonda finché ci sta; se no si dice che non ci sta, perché tagliato sarebbe un altro numero.
            let short = (3..11).rev().filter(|_| &*l.code == "General").find_map(|m| Some(self.lay(t, &plain(*v, b.tongue, m), &one, 0, align)).filter(|f| f.width() <= r.w));
            f = short.unwrap_or_else(|| {
                let each = self.lay(t, "#", &one, 0, align).width().max(1);
                self.lay(t, &"#".repeat((r.w / each).max(1) as usize), &one, 0, align)
            });
        }
        let w = if wrap { r.w - 2 * pad - indent } else { f.width() };
        let tx = match align {
            Align::Right => r.w - pad - indent - w,
            Align::Center => (r.w - w) / 2,
            _ => pad + indent,
        };
        let ty = match l.down {
            // Un testo più alto della cella si vede dall'inizio.
            _ if f.height > r.h && f.rows.len() > 1 => 0,
            Down::Top => 0,
            Down::Middle => (r.h - f.height) / 2,
            Down::Bottom => r.h - f.height,
        };
        if matches!(value, Value::Text(_)) && !wrap && whole.single() {
            d.over = self.spread(b, n, at, (tx + w - r.w, -tx), ink, merged);
        }
        (d.flow, d.text) = (Some(f), (tx, ty));
        Some(d)
    }

    /// Le celle vuote accanto su cui un testo lungo può continuare: quanto gli manca a destra e a sinistra.
    fn spread(&mut self, b: &Book, n: u16, at: At, (right, left): (i32, i32), ink: u16, merged: &[Area]) -> Vec<Over> {
        let s = &b.sheets[n as usize];
        let mut over = Vec::new();
        for (step, mut need) in [(1i32, right), (-1, left)] {
            let mut col = at.col as i32 + step;
            while need > 0 && (0..COLS as i32).contains(&col) {
                let a = At::new(at.row, col as u16);
                if *s.value(a) != Value::Empty || merged.iter().any(|m| m.has(a)) {
                    break;
                }
                let (x, size) = (self.cols.at(col as u32), self.cols.size(col as u32));
                let under = b.styles.get(s.style(a)).fill.map_or(DARK.color(Color::Screen), tint::fill);
                let pen = self.pen(under, ink);
                let used = size.min(need + 2);
                let (from, to) = if step > 0 { (x, x + used) } else { (x + size - used, x + size) };
                over.push(Over { col: a.col, from, to, pen });
                need -= size;
                col += step;
            }
        }
        over
    }

    /// Prepara le celle che si vedono e ancora non ci sono.
    pub fn settle(&mut self, b: &Book, n: u16, t: &mut Type) {
        let s = &b.sheets[n as usize];
        let (fx, fy) = self.still();
        let (w, h) = (self.area.w - self.side - 1, self.area.h - HEAD - 1);
        let rows = self.rows.find(self.slide.y + fy)..=self.rows.find(self.slide.y + h.max(fy));
        let cols = self.cols.find(self.slide.x + fx) as u16..=self.cols.find(self.slide.x + w.max(fx)) as u16;
        let now = Seen { rows: rows.clone(), cols: cols.clone() };
        if self.seen.as_ref() == Some(&now) {
            return;
        }
        if self.pens.len() > 400 {
            self.forget();
        }
        let frozen = self.frozen;
        let old = self.seen.replace(now.clone());
        let lines = || (0..frozen.0).chain(rows.clone().filter(|r| *r >= frozen.0));
        let (low, high) = (At::new(if frozen.0 > 0 { 0 } else { *rows.start() }, 0), At::new(*rows.end(), COLS - 1));
        let merged: Vec<Area> = s.merged.iter().copied().filter(|m| m.meets(&Area { from: low, to: high })).collect();
        // Di fuori contano le celle unite che arrivano fin qui, e i testi lunghi che continuano fin qui.
        let seen = |a: &At| now.has(*a, frozen);
        let mut outside: Vec<At> = merged.iter().map(|m| m.from).filter(|a| !seen(a)).collect();
        for r in lines().filter_map(|r| s.row(r)) {
            let full = |c: &&Cell| c.value != Value::Empty;
            let k = r.cells.partition_point(|c| c.col < *cols.start());
            let before = r.cells[..k].iter().rfind(full).filter(|c| long(b, c));
            let k = r.cells.partition_point(|c| c.col <= *cols.end());
            let after = r.cells[k..].iter().find(full).filter(|c| long(b, c) && matches!(b.styles.get(c.style).across, Across::Right | Across::Center));
            outside.extend([before, after].into_iter().flatten().map(|c| At::new(r.at, c.col)).filter(|a| !seen(a)));
        }
        outside.sort_unstable();
        outside.dedup();
        let mut cells = core::mem::take(&mut self.cells);
        cells.retain(|d| seen(&d.at) || outside.binary_search(&d.at).is_ok());
        let had = cells.len();
        for at in outside {
            if cells[..had].binary_search_by_key(&at, |d| d.at).is_err() {
                cells.extend(self.make(b, n, t, at, &merged));
            }
        }
        for row in lines().filter(|r| self.rows.size(*r) > 0).collect::<Vec<_>>() {
            for col in (0..frozen.1).chain(cols.clone().filter(|c| *c >= frozen.1)) {
                let at = At::new(row, col);
                if self.cols.size(col as u32) > 0 && !old.as_ref().is_some_and(|o| o.has(at, frozen)) {
                    cells.extend(self.make(b, n, t, at, &merged));
                }
            }
        }
        cells.sort_unstable_by_key(|d| d.at);
        // Una cella che era di fuori e ora si vede è già pronta.
        cells.dedup_by_key(|d| d.at);
        self.cells = cells;
    }

    /// Quanto dovrebbe essere larga una colonna per ciò che c'è scritto, in caratteri. Zero se è vuota.
    pub fn fit(&self, b: &Book, n: u16, t: &mut Type, col: u16) -> f32 {
        let s = &b.sheets[n as usize];
        let mut most = 0;
        for (at, c) in s.each(Area { from: At::new(0, col), to: At::new(ROWS - 1, col) }).filter(|(_, c)| c.value != Value::Empty).take(4000) {
            if !b.styles.get(c.style).wrap && s.whole(at).single() {
                most = most.max(self.wide_as(b, n, t, at));
            }
        }
        if most == 0 { 0.0 } else { self.chars(most) }
    }

    fn wide_as(&self, b: &Book, n: u16, t: &mut Type, at: At) -> i32 {
        let l = b.look(n, at);
        self.lay(t, &b.shown(n, at).0, &Look { wrap: false, ..l.clone() }, 0, Align::Left).width() + self.indent(l)
    }

    fn chars(&self, px: i32) -> f32 {
        chars(self.points(px + 2 * self.pad() + 2)).min(80.0)
    }

    /// Quanto dovrebbe essere larga una colonna perché ci stia il numero di una cella. Uno senza formato si accorcia da solo.
    pub fn fit_one(&self, b: &Book, n: u16, t: &mut Type, at: At) -> f32 {
        if &*b.look(n, at).code == "General" { 0.0 } else { self.chars(self.wide_as(b, n, t, at)) }
    }

    pub fn paint(&self, t: &Type, p: &mut Painter) {
        if !p.touches(self.area) {
            return;
        }
        let (left, top) = (self.left(), self.top());
        let (fx, fy) = self.still();
        let (w, h) = (self.area.right() - left, self.area.bottom() - top);
        let (sx, sy) = (self.slide.x, self.slide.y);
        // Ciò che scorre, poi le righe ferme, le colonne ferme e l'angolo.
        let quads = [(Rect::new(left + fx, top + fy, w - fx, h - fy), sx, sy), (Rect::new(left + fx, top, w - fx, fy), sx, 0), (Rect::new(left, top + fy, fx, h - fy), 0, sy), (Rect::new(left, top, fx, fy), 0, 0)];
        for (r, sx, sy) in quads {
            if r.w > 0 && r.h > 0 && p.touches(r) {
                self.quad(t, &mut p.clipped(r), r, (left - sx, top - sy));
            }
        }
        if fx > 0 {
            p.fill(Rect::new(left + fx - 1, top, 1, h), Color::Pressed);
        }
        if fy > 0 {
            p.fill(Rect::new(left, top + fy - 1, w, 1), Color::Pressed);
        }
        self.heads(p);
        let p = &mut p.clipped(self.area);
        for (r, _) in self.knobs() {
            p.round(r, R12, Color::Accent, Color::Screen);
        }
    }

    /// Un riquadro del foglio sullo schermo, se il foglio comincia in `o`.
    fn over(&self, a: Area, o: (i32, i32)) -> Rect {
        let (x, y) = (self.cols.at(a.from.col as u32), self.rows.at(a.from.row));
        Rect::new(o.0 + x, o.1 + y, self.cols.at(a.to.col as u32 + 1) - x, self.rows.at(a.to.row + 1) - y)
    }

    fn quad(&self, t: &Type, p: &mut Painter, view: Rect, o: (i32, i32)) {
        let screen = DARK.color(Color::Screen);
        let many = self.chosen != self.whole && self.marks.is_empty();
        let (chosen, active) = (self.over(self.chosen, o), self.over(self.whole, o));
        if many {
            p.paint(chosen, tint::lit(screen));
            p.fill(active, Color::Screen);
        }
        let lit = |at: At| many && self.chosen.has(at) && !self.whole.has(at);
        let area = p.area();
        if self.lines {
            for r in self.rows.find(area.y - o.1)..=self.rows.find(area.bottom() - 1 - o.1) {
                p.fill(Rect::new(view.x, o.1 + self.rows.at(r + 1) - 1, view.w, 1), Color::Line);
            }
            for c in self.cols.find(view.x - o.0)..=self.cols.find(view.right() - 1 - o.0) {
                p.fill(Rect::new(o.0 + self.cols.at(c + 1) - 1, view.y, 1, view.h), Color::Line);
            }
        }
        // Un bordo sporge dalla sua cella.
        let near = |d: &&Drawn| d.r.y + o.1 - 3 < area.bottom() && d.r.bottom() + o.1 + 3 > area.y;
        let on = |d: &Drawn| Rect::new(d.r.x + o.0, d.r.y + o.1, d.r.w, d.r.h);
        for d in self.cells.iter().filter(near).filter(|d| d.body) {
            let (pen, r) = (&self.pens[d.pen as usize], on(d));
            let line = (self.lines && pen.under == screen) as i32;
            p.paint(Rect::new(r.x, r.y, r.w - line, r.h - line), if lit(d.at) { pen.lit } else { pen.under });
        }
        for d in self.cells.iter().filter(near) {
            let Some(f) = &d.flow else { continue };
            let r = on(d);
            // Quella sotto a un testo che continua non mostra le righe della griglia.
            let line = d.over.is_empty() as i32;
            self.piece(t, p, d, f, (r.x, r.y), (r.x, r.right() - line), d.pen, lit(d.at), false);
            for v in &d.over {
                self.piece(t, p, d, f, (r.x, r.y), (v.from + o.0, v.to + o.0), v.pen, lit(At::new(d.at.row, v.col)), true);
            }
        }
        for d in self.cells.iter().filter(near) {
            let r = on(d);
            for (i, e) in d.edges.iter().enumerate().filter(|(_, e)| e.weight > 0) {
                let (w, back) = (e.weight as i32, (e.weight as i32 + 1) / 2);
                let rect = match i {
                    0 => Rect::new(r.x - back, r.y - 1, w, r.h + 1),
                    1 => Rect::new(r.right() - back, r.y - 1, w, r.h + 1),
                    2 => Rect::new(r.x - 1, r.y - back, r.w + 1, w),
                    _ => Rect::new(r.x - 1, r.bottom() - back, r.w + 1, w),
                };
                p.paint(rect, e.color);
            }
        }
        for (a, color) in &self.marks {
            outline(p, self.over(*a, o), *color);
        }
        if many {
            outline(p, chosen, mix(screen, DARK.color(Color::Accent), 11));
        }
        outline(p, active, DARK.color(Color::Accent));
    }

    /// Un pezzo di scritta, tra due punti, col suo fondo.
    #[allow(clippy::too_many_arguments)]
    fn piece(&self, t: &Type, p: &mut Painter, d: &Drawn, f: &Flow, (x, y): (i32, i32), (from, to): (i32, i32), pen: u16, lit: bool, clean: bool) {
        let pen = &self.pens[pen as usize];
        let (ramp, under) = if lit { (&pen.lit_ramp, pen.lit) } else { (&pen.ramp, pen.under) };
        let mut p = p.clipped(Rect::new(from - clean as i32, y, to - from + clean as i32, d.r.h));
        if p.area().w <= 0 || p.area().h <= 0 {
            return;
        }
        if clean {
            p.paint(Rect::new(from - 1, y, to - from + 1, d.r.h - 1), under);
        }
        let (x, y) = (x + d.text.0, y + d.text.1);
        f.paint(t, &mut p, (x, y), |_| ramp);
        for row in f.rows.iter().filter(|_| d.under || d.strike) {
            let mut line = |dy: i32| p.paint(Rect::new(x, y + row.base + dy, f.width(), (row.height / 20).max(1)), pen.ink);
            if d.under {
                line(row.height / 10);
            }
            if d.strike {
                line(-row.height / 4);
            }
        }
    }

    fn heads(&self, p: &mut Painter) {
        let (left, top, a) = (self.left(), self.top(), self.area);
        let (fx, fy) = self.still();
        let (across, down) = (self.chosen.to.row + 1 == ROWS, self.chosen.to.col + 1 == COLS);
        let face = |on: bool, full: bool| match (on, full) {
            (true, true) => (Color::Accent, Color::OnAccent),
            (true, false) => (Color::Key, Color::Text),
            _ => (Color::Panel, Color::Dim),
        };
        if p.touches(Rect::new(a.x, a.y, a.w, HEAD)) {
            p.fill(Rect::new(a.x, a.y, a.w, HEAD), Color::Panel);
            for (r, from) in [(Rect::new(left + fx, a.y, a.right() - left - fx, HEAD), self.slide.x + fx), (Rect::new(left, a.y, fx, HEAD), 0)] {
                if r.w <= 0 {
                    continue;
                }
                let mut p = p.clipped(r);
                for c in self.cols.find(from)..=self.cols.find(from + r.w - 1) {
                    let here = Rect::new(r.x + self.cols.at(c) - from, a.y, self.cols.size(c), HEAD);
                    if here.w == 0 {
                        continue;
                    }
                    let (bg, ink) = face((self.chosen.from.col as u32..=self.chosen.to.col as u32).contains(&c), across);
                    p.fill(Rect::new(here.x, here.y, here.w - 1, HEAD - 1), bg);
                    p.fill(Rect::new(here.right() - 1, a.y + 6, 1, HEAD - 12), Color::Key);
                    p.clipped(here).label(&SMALL, here, rusty_ui::Align::Center, letters(c as u16), ink, bg);
                }
            }
        }
        let side = Rect::new(a.x, top, self.side, a.bottom() - top);
        if p.touches(side) {
            p.fill(side, Color::Panel);
            for (r, from) in [(Rect::new(a.x, top + fy, self.side, a.bottom() - top - fy), self.slide.y + fy), (Rect::new(a.x, top, self.side, fy), 0)] {
                if r.h <= 0 || !p.touches(r) {
                    continue;
                }
                let mut p = p.clipped(r);
                let (y0, y1) = (p.area().y, p.area().bottom());
                for n in self.rows.find(from + y0 - r.y)..=self.rows.find(from + y1 - r.y - 1) {
                    let here = Rect::new(a.x, r.y + self.rows.at(n) - from, self.side, self.rows.size(n));
                    if here.h == 0 {
                        continue;
                    }
                    let (bg, ink) = face((self.chosen.from.row..=self.chosen.to.row).contains(&n), down);
                    p.fill(Rect::new(here.x, here.y, self.side - 1, here.h - 1), bg);
                    p.fill(Rect::new(a.x + 8, here.bottom() - 1, self.side - 16, 1), Color::Key);
                    p.clipped(here).label(&SMALL, here, rusty_ui::Align::Center, digits(n + 1), ink, bg);
                }
            }
        }
        if let Some((r, _)) = self.handle() {
            p.clipped(a).round(r, R4, Color::Text, Color::Accent);
        }
    }
}

/// Un contorno di due pixel.
fn outline(p: &mut Painter, r: Rect, color: u16) {
    for s in [Rect::new(r.x - 1, r.y - 1, r.w + 1, 2), Rect::new(r.x - 1, r.bottom() - 2, r.w + 1, 2), Rect::new(r.x - 1, r.y - 1, 2, r.h + 1), Rect::new(r.right() - 2, r.y - 1, 2, r.h + 1)] {
        p.paint(s, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_calc::Tongue;

    fn cell(s: &str) -> At {
        Area::parse(s).unwrap().from
    }

    #[test]
    fn a_grid_knows_its_places() {
        let mut t = Type::new();
        let mut b = Book::blank(Tongue::It, 46000.0);
        b.enter(0, cell("A1"), "un titolo molto lungo che continua sulle celle accanto").unwrap();
        b.enter(0, cell("B3"), "1234567,891").unwrap();
        b.enter(0, cell("H40"), "7").unwrap();
        b.merge(0, Area::parse("C5:D6").unwrap()).unwrap();
        b.resize(0, true, 9, 9, &|l| l.hidden = true).unwrap();
        b.freeze(0, 1, 1);
        let mut g = Grid { area: Rect::new(0, 88, 1024, 464), ..Grid::default() };
        g.measure(&b, 0, &mut t, None);
        g.settle(&b, 0, &mut t);
        assert_eq!((g.hit(60, 120), g.hit(10, 100), g.hit(10, 150), g.hit(60, 100)), (Hit::Cell(cell("A1")), Hit::Corner, Hit::Row(1), Hit::Col(0)));
        let first = g.cells.iter().find(|d| d.at == cell("A1")).unwrap();
        assert!(first.over.len() > 2, "{}", first.over.len());
        assert_eq!(g.next(&b, 0, cell("C5"), 0, 1), cell("E5"));
        assert_eq!(g.next(&b, 0, cell("A9"), 1, 0), cell("A11"));
        // Ogni punto dello schermo appartiene alla cella che ci si vede, anche dopo aver scorso.
        for to in ["A1", "H40", "C200", "Z1"] {
            g.choose(&b, 0, Area::one(cell(to)), cell(to));
            g.reveal(&b, 0, cell(to), 0);
            g.settle(&b, 0, &mut t);
            let r = g.rect(Area::one(cell(to)));
            assert!(r.y >= 116 && r.bottom() <= 552 && r.x >= 52 && r.right() <= 1024, "{to} {r:?}");
            for (x, y) in [(r.x, r.y), (r.right() - 1, r.bottom() - 1)] {
                assert_eq!(g.hit(x, y), Hit::Cell(cell(to)));
            }
            // Le celle preparate a pezzi sono le stesse che si avrebbero da capo.
            let had: Vec<At> = g.cells.iter().map(|d| d.at).collect();
            g.forget();
            g.settle(&b, 0, &mut t);
            assert_eq!(had, g.cells.iter().map(|d| d.at).collect::<Vec<_>>(), "{to}");
        }
    }
}
