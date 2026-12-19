//! Una diapositiva pronta da disegnare: forme, linee, immagini e lettere, nell'ordine in cui si coprono. Da qui si legge
//! soltanto, e la possono disegnare due core insieme, ognuno la sua fascia.

use crate::{
    color::Rgba,
    flow::{Flow, Looks},
};
use alloc::{sync::Arc, vec::Vec};
use core::ops::Range;
use rusty_pen::{
    Area, Cap, Cells, El, Flat, Join, Move, P, Pen,
    ink::{Glass, dim, from_565, glass, lay, scatter, times, to_565},
    pen::{bounds, fill, stroke},
};
use rusty_type::faces::Faces;

/// Un'immagine sciolta.
#[derive(Clone, Debug, Default)]
pub struct Photo {
    pub width: usize,
    pub height: usize,
    /// Già moltiplicati per quanto sono pieni.
    pub pixels: Vec<u16>,
    /// Quanto è pieno ogni punto. Vuoto: lo sono tutti.
    pub veil: Vec<u8>,
}

/// Chi ha le immagini.
pub trait Photos: Sync {
    fn photo(&self, n: u32) -> Option<&Photo>;
}

/// Nessuna immagine.
pub struct NoPhotos;

impl Photos for NoPhotos {
    fn photo(&self, _: u32) -> Option<&Photo> {
        None
    }
}

/// Una sfumatura: i colori lungo la strada, da 0 a 1.
#[derive(Clone, Debug)]
pub struct Ramp {
    pub stops: Vec<(f32, Rgba)>,
    pub way: Way,
}

#[derive(Clone, Copy, Debug)]
pub enum Way {
    /// Si va avanti così: `a * x + b * y + c`.
    Line([f32; 3]),
    /// Dal centro ai bordi: il centro, e le distanze a cui si arriva in fondo. `true`: a cerchi, se no a rettangoli.
    Center(P, [f32; 2], bool),
}

/// Un'immagine che riempie.
#[derive(Clone, Copy, Debug)]
pub struct Print {
    pub photo: u32,
    /// Dal quadrato di lato 1, che è l'immagine intera, alla forma.
    pub to: Move,
    pub alpha: u8,
    pub tile: bool,
    pub tone: Tone,
}

/// I colori di un'immagine, cambiati.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Same,
    /// Dal primo colore, dove è nera, al secondo, dove è bianca.
    Two([u8; 3], [u8; 3]),
    /// Più chiara e più contrastata: in parti di 1.
    Light(f32, f32),
}

impl Tone {
    pub const GRAY: Self = Self::Two([0; 3], [255; 3]);

    /// `c` è già moltiplicato per quanto è pieno.
    fn on(self, c: Glass) -> Glass {
        let [r, g, b, a] = c.to_le_bytes();
        let new: [u8; 3] = match self {
            Self::Same => return c,
            Self::Two(from, to) => {
                let v = (u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8;
                let dark = u32::from(a).saturating_sub(v);
                core::array::from_fn(|i| ((u32::from(from[i]) * dark + u32::from(to[i]) * v) / 255) as u8)
            }
            Self::Light(light, sharp) => {
                let a = f32::from(a);
                [r, g, b].map(|v| ((f32::from(v) - a / 2.0) * sharp + a / 2.0 + light * a).clamp(0.0, a) as u8)
            }
        };
        u32::from_le_bytes([new[0], new[1], new[2], a])
    }
}

#[derive(Clone, Debug)]
pub enum Ink {
    Flat(Rgba),
    Ramp(Ramp),
    Photo(Print),
}

#[derive(Clone, Debug)]
pub struct Stroke {
    pub width: f32,
    /// In larghezze di linea.
    pub dash: &'static [f32],
    pub cap: Cap,
    pub join: Join,
}

#[derive(Clone, Debug)]
pub enum What {
    Fill(Vec<El>, Ink),
    Line(Vec<El>, Stroke, Ink),
    Text(Flow),
}

/// Una cosa da disegnare.
#[derive(Clone, Debug)]
pub struct Mark {
    /// Dalle sue misure a quelle della diapositiva.
    pub to: Move,
    /// Dove cade, sulla diapositiva.
    pub bounds: [f32; 4],
    pub what: What,
    /// Si vede solo mentre si lavora.
    pub hint: bool,
}

impl Mark {
    pub fn new(to: Move, what: What) -> Self {
        let b = match &what {
            What::Fill(els, _) => bounds(els.iter().copied(), to),
            What::Line(els, s, _) => bounds(els.iter().copied(), to).map(|b| {
                // Gli angoli a punta sporgono.
                let k = s.width * if s.join == Join::Miter { 2.0 } else { 0.5 } + 1.0;
                [b[0] - k, b[1] - k, b[2] + k, b[3] + k]
            }),
            What::Text(f) => {
                let right = f.rows.iter().map(|r| r.right).fold(f.width, f32::max);
                let left = f.rows.iter().map(|r| r.left).fold(0.0, f32::min);
                // Accenti, code, e lettere che pendono.
                let k = f.letters.iter().map(|l| l.size).fold(0.0, f32::max) * 0.4;
                let c = [[left - k, -k], [right + k, -k], [right + k, f.height + k], [left - k, f.height + k]];
                bounds(c.map(El::Line), to)
            }
        };
        Self { to, bounds: b.unwrap_or_default(), what, hint: false }
    }
}

/// Dove si scrive: il testo di una forma, o di una cella.
#[derive(Clone, Debug)]
pub struct Spot {
    /// Di quale oggetto della diapositiva, e da che byte comincia nel suo XML.
    pub node: usize,
    pub at: usize,
    /// Il suo segno fra quelli della scena.
    pub mark: usize,
    /// Il riquadro in cui sta, nelle misure del testo.
    pub rect: [f32; 4],
    /// Com'è ogni paragrafo, con i suoi pezzi.
    pub looks: Vec<Looks>,
}

/// Un oggetto della diapositiva, per toccarlo: il suo riquadro, girato come serve.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    pub to: Move,
    pub size: [f32; 2],
    /// Si può spostare: ha un posto suo, o lo prende dalla disposizione.
    pub placed: bool,
}

/// Ciò che sta sotto, uguale per tutte le diapositive fatte allo stesso modo.
#[derive(Clone, Debug)]
pub struct Under {
    pub back: Ink,
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug)]
pub struct Scene {
    /// In punti.
    pub size: [f32; 2],
    pub under: Arc<Under>,
    /// Il fondo suo, se ne ha uno.
    pub back: Option<Ink>,
    pub marks: Vec<Mark>,
    /// I segni di ogni oggetto.
    pub nodes: Vec<Range<usize>>,
    pub things: Vec<Thing>,
    pub spots: Vec<Spot>,
}

/// Ciò che si riusa da una volta all'altra. Uno per core.
#[derive(Default)]
pub struct Tools {
    cells: Cells,
    path: Vec<El>,
    /// I colori di una sfumatura.
    ramp: Vec<Glass>,
    line: Vec<Glass>,
}

/// Come si guarda: quanti pixel per punto, e dove cade l'angolo della diapositiva.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub scale: f32,
    pub left: f32,
    pub top: f32,
}

impl View {
    fn over(&self, to: Move) -> Move {
        to.then(Move::from_parts([self.scale, 0.0, 0.0, self.scale, self.left, self.top]))
    }

    fn area(&self, b: [f32; 4]) -> Area {
        let (s, l, t) = (self.scale, self.left, self.top);
        Area::around(b[0] * s + l, b[1] * s + t, b[2] * s + l, b[3] * s + t)
    }
}

/// Quali pezzi si disegnano.
#[derive(Clone, Copy, Default)]
pub struct Choice {
    /// Anche ciò che si vede solo mentre si lavora.
    pub hints: bool,
    /// Tutto tranne un oggetto, che si sta scrivendo o spostando.
    pub without: Option<usize>,
}

impl Scene {
    /// Le immagini che servono e quanto devono essere grandi, in pixel.
    pub fn photos(&self, scale: f32) -> Vec<(u32, u32, u32)> {
        let mut all: Vec<(u32, u32, u32)> = Vec::new();
        let inks = self.under.marks.iter().chain(&self.marks).filter_map(|m| match &m.what {
            What::Fill(_, i) | What::Line(_, _, i) => Some((i, m.to)),
            What::Text(_) => None,
        });
        let still = Move::STILL;
        for (ink, to) in [(self.back.as_ref().unwrap_or(&self.under.back), still)].into_iter().chain(inks) {
            let Ink::Photo(p) = ink else { continue };
            let (w, h) = p.to.then(to).sides();
            let px = |v: f32| rusty_math::ceilf(v * scale).clamp(1.0, 4000.0) as u32;
            let (w, h) = (px(w), px(h));
            match all.iter_mut().find(|a| a.0 == p.photo) {
                Some(a) => (a.1, a.2) = (a.1.max(w), a.2.max(h)),
                None => all.push((p.photo, w, h)),
            }
        }
        all
    }

    /// Disegna `area` dello schermo, di cui `pixels` sono i punti.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, view: View, area: Area, pixels: &mut [u16], tools: &mut Tools, faces: &Faces, photos: &dyn Photos, choice: Choice) {
        let mut c = Canvas { area, clip: area, pixels, tools, photos };
        let [w, h] = self.size;
        let back = [El::Move([0.0, 0.0]), El::Line([w, 0.0]), El::Line([w, h]), El::Line([0.0, h]), El::Close];
        c.fill(&back, view.over(Move::STILL), view.area([0.0, 0.0, w, h]), self.back.as_ref().unwrap_or(&self.under.back));
        let gone = choice.without.and_then(|n| self.nodes.get(n).cloned()).unwrap_or(0..0);
        for m in &self.under.marks {
            c.mark(m, view, faces, choice.hints);
        }
        for (i, m) in self.marks.iter().enumerate() {
            if !gone.contains(&i) {
                c.mark(m, view, faces, choice.hints);
            }
        }
    }

    /// I segni di un oggetto.
    pub fn marks_of(&self, node: usize) -> &[Mark] {
        self.nodes.get(node).map_or(&[], |r| &self.marks[r.clone()])
    }

    /// Dove cade un oggetto, sulla diapositiva.
    pub fn bounds(&self, node: usize) -> Option<[f32; 4]> {
        self.marks_of(node).iter().map(|m| m.bounds).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
    }

    /// L'oggetto più in alto in un punto della diapositiva, con un po' di margine: quelli sottili sono difficili da prendere.
    pub fn hit(&self, p: P, slack: f32) -> Option<usize> {
        let inside = |t: &Thing, more: f32| {
            let Some([x, y]) = t.to.back().map(|b| b.at(p)) else { return false };
            (-more..=t.size[0] + more).contains(&x) && (-more..=t.size[1] + more).contains(&y)
        };
        (0..self.things.len()).rev().find(|i| inside(&self.things[*i], 0.0)).or_else(|| (0..self.things.len()).rev().find(|i| inside(&self.things[*i], slack)))
    }

    /// I testi di un oggetto.
    pub fn spots(&self, node: usize) -> impl Iterator<Item = &Spot> {
        self.spots.iter().filter(move |s| s.node == node)
    }

    /// Il testo di un posto in cui si scrive, e come si arriva alla diapositiva dalle sue misure.
    pub fn text(&self, s: &Spot) -> (&Flow, Move) {
        let m = &self.marks[s.mark];
        match &m.what {
            What::Text(f) => (f, m.to),
            _ => unreachable!("un posto in cui si scrive ha un testo"),
        }
    }
}

/// Disegna dei segni sopra a ciò che c'è, dentro `clip`.
#[allow(clippy::too_many_arguments)]
pub fn paint_marks(marks: &[Mark], view: View, area: Area, clip: Area, pixels: &mut [u16], tools: &mut Tools, faces: &Faces, photos: &dyn Photos) {
    let mut c = Canvas { area, clip: clip.meet(area), pixels, tools, photos };
    for m in marks {
        c.mark(m, view, faces, true);
    }
}

struct Canvas<'a> {
    area: Area,
    /// Dove si può scrivere.
    clip: Area,
    pixels: &'a mut [u16],
    tools: &'a mut Tools,
    photos: &'a dyn Photos,
}

impl Canvas<'_> {
    fn mark(&mut self, m: &Mark, view: View, faces: &Faces, hints: bool) {
        if m.hint && !hints {
            return;
        }
        let seen = view.area(m.bounds);
        if seen.meet(self.clip).is_empty() {
            return;
        }
        let to = view.over(m.to);
        match &m.what {
            What::Fill(els, ink) => self.fill(els, to, seen, ink),
            What::Line(els, s, ink) => {
                let mut cells = core::mem::take(&mut self.tools.cells);
                cells.begin(seen.meet(self.clip));
                // Mai più sottile di un pixel.
                let width = s.width.max(1.0 / to.scale().max(1e-6));
                let dash: Vec<f32> = s.dash.iter().map(|d| d * width).collect();
                stroke(&mut cells, els.iter().copied(), to, &Pen { width, cap: s.cap, join: s.join, miter: 8.0, dash: &dash, phase: 0.0 });
                self.pour(&mut cells, to, ink);
                self.tools.cells = cells;
            }
            What::Text(f) => self.text(f, to, faces),
        }
    }

    fn fill(&mut self, els: &[El], to: Move, seen: Area, ink: &Ink) {
        let mut cells = core::mem::take(&mut self.tools.cells);
        cells.begin(seen.meet(self.clip));
        fill(&mut cells, els.iter().copied(), to);
        self.pour(&mut cells, to, ink);
        self.tools.cells = cells;
    }

    fn text(&mut self, f: &Flow, to: Move, faces: &Faces) {
        let inks: Vec<Flat> = f.inks.iter().map(|c| Flat::new(*c)).collect();
        let (mut cells, mut path) = (core::mem::take(&mut self.tools.cells), core::mem::take(&mut self.tools.path));
        for l in &f.letters {
            let t = Move::from_parts([l.size * l.wide, 0.0, 0.0, l.size, l.x, l.y]).then(to);
            // Prima di disegnarla si guarda se si vede.
            let box_of = [[-0.4, -1.2], [1.6, -1.2], [1.6, 0.4], [-0.4, 0.4]].map(El::Line);
            let Some(b) = bounds(box_of, t) else { continue };
            let seen = Area::around(b[0], b[1], b[2], b[3]).meet(self.clip);
            if seen.is_empty() {
                continue;
            }
            path.clear();
            faces.outline(l.face, l.id, &mut path);
            cells.begin(seen);
            fill(&mut cells, path.iter().copied(), t);
            self.flat(&mut cells, &inks[usize::from(l.ink)]);
        }
        for ([x0, y0, x1, y1], ink) in &f.rules {
            let els = [El::Move([*x0, *y0]), El::Line([*x1, *y0]), El::Line([*x1, *y1]), El::Line([*x0, *y1]), El::Close];
            let Some(b) = bounds(els, to) else { continue };
            cells.begin(Area::around(b[0], b[1], b[2], b[3]).meet(self.clip));
            fill(&mut cells, els, to);
            self.flat(&mut cells, &inks[usize::from(*ink)]);
        }
        (self.tools.cells, self.tools.path) = (cells, path);
    }

    fn flat(&mut self, cells: &mut Cells, ink: &Flat) {
        let (area, wide) = (self.area, self.area.width());
        cells.sweep(false, |y, x, n, a| {
            let at = (y - area.y0) as usize * wide + (x - area.x0) as usize;
            let row = &mut self.pixels[at..at + n as usize];
            match times(a, ink.alpha) {
                255 => row.fill(ink.solid),
                a => row.iter_mut().for_each(|d| *d = ink.on(*d, a)),
            }
        });
    }

    /// Riempie ciò che `cells` ha misurato.
    fn pour(&mut self, cells: &mut Cells, to: Move, ink: &Ink) {
        let (area, wide) = (self.area, self.area.width());
        match ink {
            Ink::Flat(c) => self.flat(cells, &Flat::new(*c)),
            Ink::Ramp(r) => {
                let Some(back) = to.back() else { return };
                r.spread(&mut self.tools.ramp);
                let colors = &self.tools.ramp;
                let [a, b, ..] = back.parts();
                cells.sweep(false, |y, x, n, cover| {
                    let at = (y - area.y0) as usize * wide + (x - area.x0) as usize;
                    let mut p = back.at([x as f32 + 0.5, y as f32 + 0.5]);
                    for (i, d) in self.pixels[at..at + n as usize].iter_mut().enumerate() {
                        let c = colors[(r.way.at(p).clamp(0.0, 1.0) * 255.0 + 0.5) as usize];
                        let c = if cover == 255 { scatter(c, x + i as i32, y) } else { dim(c, cover) };
                        *d = if c >> 24 == 255 { to_565(c) } else { to_565(lay(from_565(*d), c)) };
                        p = [p[0] + a, p[1] + b];
                    }
                });
            }
            Ink::Photo(print) => {
                let Some(photo) = self.photos.photo(print.photo).filter(|p| p.width > 0 && p.height > 0) else {
                    // Finché non arriva, il suo posto.
                    return self.flat(cells, &Flat::new([128, 128, 128, 64]));
                };
                let size = Move::from_parts([1.0 / photo.width as f32, 0.0, 0.0, 1.0 / photo.height as f32, 0.0, 0.0]);
                let Some(back) = size.then(print.to).then(to).back() else { return };
                let line = &mut self.tools.line;
                cells.sweep(false, |y, x, n, cover| {
                    let at = (y - area.y0) as usize * wide + (x - area.x0) as usize;
                    let row = &mut self.pixels[at..at + n as usize];
                    let start = back.at([x as f32 + 0.5, y as f32 + 0.5]);
                    let [a, b, ..] = back.parts();
                    // Grande giusta e dritta: si copia.
                    if cover == 255 && print.alpha == 255 && print.tone == Tone::Same && !print.tile && photo.veil.is_empty() && (a - 1.0).abs() < 0.002 && b == 0.0 {
                        let line = &photo.pixels[(start[1].max(0.0) as usize).min(photo.height - 1) * photo.width..][..photo.width];
                        let from = start[0] as i32;
                        if from >= 0 && from as usize + row.len() <= line.len() {
                            return row.copy_from_slice(&line[from as usize..][..row.len()]);
                        }
                    }
                    line.clear();
                    photo.sample(start, [a, b], n as usize, print.tile, line);
                    let cover = times(cover, print.alpha);
                    for (d, c) in row.iter_mut().zip(line.iter()) {
                        let c = print.tone.on(*c);
                        let c = if cover == 255 { c } else { dim(c, cover) };
                        *d = if c >> 24 == 255 { to_565(c) } else { to_565(lay(from_565(*d), c)) };
                    }
                });
            }
        }
    }
}

impl Way {
    fn at(&self, [x, y]: P) -> f32 {
        match *self {
            Self::Line([a, b, c]) => a * x + b * y + c,
            Self::Center([cx, cy], [w, h], round) => {
                let (u, v) = ((x - cx) / w, (y - cy) / h);
                if round { rusty_math::sqrtf(u * u + v * v) } else { u.abs().max(v.abs()) }
            }
        }
    }
}

impl Ramp {
    /// I 256 colori lungo la strada.
    fn spread(&self, to: &mut Vec<Glass>) {
        to.clear();
        let mut k = 0;
        for i in 0..256 {
            let t = i as f32 / 255.0;
            while k + 1 < self.stops.len() && self.stops[k + 1].0 <= t {
                k += 1;
            }
            let (from, a) = self.stops.get(k).copied().unwrap_or((0.0, [0; 4]));
            let c = match self.stops.get(k + 1) {
                Some((end, b)) if t > from => {
                    let m = (t - from) / (end - from).max(1e-6);
                    core::array::from_fn(|j| (f32::from(a[j]) + (f32::from(b[j]) - f32::from(a[j])) * m + 0.5) as u8)
                }
                _ => a,
            };
            to.push(glass([c[0], c[1], c[2]], c[3]));
        }
    }
}

impl Photo {
    /// Un'immagine che può essere trasparente, sciolta due volte: sul nero e sul bianco. Dove le due sono diverse si vede
    /// attraverso, e quanto lo dice la differenza.
    pub fn new(width: usize, height: usize, on_black: Vec<u16>, on_white: &[u16]) -> Self {
        let green = |c: u16| u32::from(c >> 5 & 63);
        let part = |(b, w): (&u16, &u16)| 255 - (green(*w).saturating_sub(green(*b)) * 255 / 63) as u8;
        let veil = if on_black == on_white { Vec::new() } else { on_black.iter().zip(on_white).map(part).collect() };
        Self { width, height, pixels: on_black, veil }
    }

    fn dot(&self, x: usize, y: usize) -> Glass {
        let i = y * self.width + x;
        let c = from_565(self.pixels[i]);
        match self.veil.get(i) {
            None | Some(255) => c,
            // Un colore più pieno di quanto è coperto non esiste: lo dà l'arrotondamento.
            Some(a) => {
                let [r, g, b, _] = c.to_le_bytes();
                u32::from_le_bytes([r.min(*a), g.min(*a), b.min(*a), *a])
            }
        }
    }

    /// I colori di `n` punti in fila, mescolando i quattro più vicini.
    fn sample(&self, start: P, step: P, n: usize, tile: bool, to: &mut Vec<Glass>) {
        let fix = |v: f32| (v * 256.0) as i32;
        let (mut x, mut y) = (fix(start[0] - 0.5), fix(start[1] - 0.5));
        let (dx, dy) = (fix(step[0]), fix(step[1]));
        let side = |v: i32, size: usize| {
            let v = v >> 8;
            if tile { v.rem_euclid(size as i32) as usize } else { v.clamp(0, size as i32 - 1) as usize }
        };
        // I passi in virgola fissa si allontanano dal vero: ogni tanto si ricomincia.
        for i in 0..n {
            if i % 64 == 0 && i > 0 {
                (x, y) = (fix(start[0] - 0.5 + step[0] * i as f32), fix(start[1] - 0.5 + step[1] * i as f32));
            }
            let (x0, y0, x1, y1) = (side(x, self.width), side(y, self.height), side(x + 256, self.width), side(y + 256, self.height));
            let (fx, fy) = ((x & 255) as u32, (y & 255) as u32);
            to.push(mix(mix(self.dot(x0, y0), self.dot(x1, y0), fx), mix(self.dot(x0, y1), self.dot(x1, y1), fx), fy));
            (x, y) = (x + dx, y + dy);
        }
    }
}

/// Da `a` a `b`, `k` parti su 256.
fn mix(a: Glass, b: Glass, k: u32) -> Glass {
    if a == b || k == 0 {
        return a;
    }
    const TWO: u32 = 0x00FF_00FF;
    let two = |a: u32, b: u32| (((a & TWO) * (256 - k) + (b & TWO) * k) >> 8) & TWO;
    two(a, b) | two(a >> 8, b >> 8) << 8
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    struct One(Photo);
    impl Photos for One {
        fn photo(&self, n: u32) -> Option<&Photo> {
            (n == 0).then_some(&self.0)
        }
    }

    fn square(x: f32, y: f32, s: f32) -> Vec<El> {
        vec![El::Move([x, y]), El::Line([x + s, y]), El::Line([x + s, y + s]), El::Line([x, y + s]), El::Close]
    }

    fn scene(marks: Vec<Mark>) -> Scene {
        let under = Arc::new(Under { back: Ink::Flat([255; 4]), marks: Vec::new() });
        Scene { size: [40.0, 30.0], under, back: None, nodes: vec![0..marks.len()], marks, things: Vec::new(), spots: Vec::new() }
    }

    const VIEW: View = View { scale: 1.0, left: 0.0, top: 0.0 };

    fn draw(s: &Scene, photos: &dyn Photos, rows: usize) -> Vec<u16> {
        let mut px = vec![0u16; 40 * 30];
        for (i, band) in px.chunks_mut(40 * rows).enumerate() {
            let y = (i * rows) as i32;
            let area = Area::new(0, y, 40, y + (band.len() / 40) as i32);
            s.paint(VIEW, area, band, &mut Tools::default(), &Faces::new(), photos, Choice::default());
        }
        px
    }

    #[test]
    fn things_cover_each_other_in_order() {
        let fill = |els, c| Mark::new(Move::STILL, What::Fill(els, Ink::Flat(c)));
        let s = scene(vec![fill(square(5.0, 5.0, 10.0), [255, 0, 0, 255]), fill(square(10.0, 10.0, 10.0), [0, 0, 255, 128])]);
        let px = draw(&s, &NoPhotos, 30);
        let at = |x: usize, y: usize| px[y * 40 + x];
        assert_eq!((at(0, 0), at(6, 6), at(39, 29)), (0xFFFF, 0xF800, 0xFFFF));
        let both = from_565(at(12, 12)).to_le_bytes();
        assert!(both[0].abs_diff(127) < 9 && both[2].abs_diff(128) < 9 && both[1] < 9, "{both:?}");
        // A fasce è lo stesso.
        for rows in [1, 7, 16] {
            assert!(draw(&s, &NoPhotos, rows) == px, "{rows}");
        }
    }

    #[test]
    fn ramps_and_photos_fill_shapes() {
        let ramp = Ramp { stops: vec![(0.0, [0, 0, 0, 255]), (1.0, [255, 255, 255, 255])], way: Way::Line([1.0 / 40.0, 0.0, 0.0]) };
        let big = vec![El::Move([0.0, 0.0]), El::Line([40.0, 0.0]), El::Line([40.0, 30.0]), El::Line([0.0, 30.0]), El::Close];
        let px = draw(&scene(vec![Mark::new(Move::STILL, What::Fill(big.clone(), Ink::Ramp(ramp)))]), &NoPhotos, 30);
        let light = |x: usize| (0..30).map(|y| u32::from(from_565(px[y * 40 + x]).to_le_bytes()[1])).sum::<u32>() / 30;
        assert!(light(1) < 20 && light(20).abs_diff(130) < 10 && light(38) > 235, "{} {} {}", light(1), light(20), light(38));
        // Una fotografia a metà trasparente, messa di traverso e a misura.
        let photo = One(Photo { width: 40, height: 30, pixels: (0..1200).map(|i| if i % 40 < 20 { 0xF800 } else { 0 }).collect(), veil: (0..1200).map(|i| if i % 40 < 20 { 255 } else { 0 }).collect() });
        let print = |to| Ink::Photo(Print { photo: 0, to: Move::from_parts(to), alpha: 255, tile: false, tone: Tone::Same });
        let s = scene(vec![Mark::new(Move::STILL, What::Fill(big, print([40.0, 0.0, 0.0, 30.0, 0.0, 0.0])))]);
        let px = draw(&s, &photo, 30);
        assert_eq!((px[5 * 40 + 5], px[5 * 40 + 35]), (0xF800, 0xFFFF));
        assert_eq!(s.photos(2.0), [(0, 80, 60)]);
        assert!(draw(&s, &photo, 7) == px);
    }

    #[test]
    fn the_top_thing_is_touched_first() {
        let mut s = scene(Vec::new());
        let thing = |x: f32, w: f32| Thing { to: Move::from_parts([1.0, 0.0, 0.0, 1.0, x, 0.0]), size: [w, 10.0], placed: true };
        s.things = vec![thing(0.0, 20.0), thing(10.0, 20.0), thing(35.0, 0.0)];
        assert_eq!((s.hit([5.0, 5.0], 2.0), s.hit([15.0, 5.0], 2.0), s.hit([34.0, 5.0], 2.0), s.hit([5.0, 20.0], 2.0)), (Some(0), Some(1), Some(2), None));
    }
}
