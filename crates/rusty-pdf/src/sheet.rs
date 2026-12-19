//! Il foglio su cui [`hayro_interpret`] disegna una pagina, o un suo pezzo.
//!
//! In fondo c'è la pagina, in RGB565 e mai trasparente. Sopra, un vetro per ogni gruppo trasparente aperto, grande quanto
//! ciò che se ne vede: alla fine si posa su quello sotto. Le coordinate sono le stesse per tutti.

use crate::{
    fills::{Axis, Ink, Shade, Tile},
    image::{Album, Bitmap, Columns, Dots, Grid},
    ink::{CLEAR, Flat, Glass, dim, from_565, glass, lay, mix, times, to_565},
    outline::{self, els, moved},
};
use alloc::{rc::Rc, vec, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    mem::take,
    sync::atomic::{AtomicBool, Ordering},
};
use hashbrown::HashMap;
use hayro_interpret::{
    BlendMode, CacheKey, ClipPath, Device, DrawMode, DrawProps, FillRule, Image, ImageDrawProps, MaskType, Paint, SoftMask, StrokeProps,
    font::{Glyph, GlyphRun, OutlineGlyph},
    pattern::{Pattern, TilingPattern},
};
use kurbo::{Affine, BezPath, Join, PathEl, Rect};
use rusty_pen::{
    Area, Cells, Move, P, Pen,
    pen::{bounds, fill, stroke},
};
use rustc_hash::FxBuildHasher;

/// Ciò che resta da un pezzo di pagina all'altro.
#[derive(Default)]
pub struct Tools {
    glyphs: RefCell<Glyphs>,
    album: RefCell<Album>,
    /// Un'immagine non si è potuta mostrare.
    pub missed: Cell<bool>,
}

/// Lettere già disegnate: in una pagina sono sempre le stesse.
#[derive(Default)]
struct Glyphs {
    map: HashMap<(u128, [u32; 4], u8), Rc<Mask>, FxBuildHasher>,
    bytes: usize,
}

/// Quanto tengono, prima di buttarle tutte.
const GLYPHS: usize = 384 << 10;
/// Lettere più alte si disegnano ogni volta: sono poche.
const TALL: f32 = 90.0;

/// Quanto passa, pixel per pixel. Anche una lettera è così, con le coordinate dalla sua origine.
struct Mask {
    area: Area,
    data: Vec<u8>,
}

impl Mask {
    /// Ciò che c'è in `cells`.
    fn of(cells: &mut Cells, even_odd: bool) -> Self {
        let area = cells.area();
        let mut data = vec![0; area.width() * area.height()];
        cells.sweep(even_odd, |y, x, n, a| {
            let at = (y - area.y0) as usize * area.width() + (x - area.x0) as usize;
            data[at..at + n as usize].fill(a);
        });
        Self { area, data }
    }

    fn at(&self, x: i32, y: i32) -> u8 {
        if x < self.area.x0 || x >= self.area.x1 || y < self.area.y0 || y >= self.area.y1 {
            return 0;
        }
        self.data[(y - self.area.y0) as usize * self.area.width() + (x - self.area.x0) as usize]
    }
}

#[derive(Clone)]
struct Clip {
    area: Area,
    mask: Option<Rc<Mask>>,
}

enum Dye<'p> {
    Page(&'p mut [u16]),
    Glass(Vec<Glass>),
}

struct Layer<'p> {
    area: Area,
    dye: Dye<'p>,
}

/// Un gruppo aperto: come si poserà. `None`: non serve un vetro, si disegna direttamente sotto.
type Group = Option<(f32, Brush)>;

struct Brush {
    mode: BlendMode,
    soft: Option<Rc<Mask>>,
}

pub struct Sheet<'p> {
    tools: &'p Tools,
    /// Chi guarda è andato altrove: si finisce in fretta senza disegnare.
    stop: &'p AtomicBool,
    layers: Vec<Layer<'p>>,
    groups: Vec<Group>,
    clips: Vec<Clip>,
    cells: Cells,
    row: Vec<Glass>,
    /// Le maschere già fatte, finché dura il foglio.
    masks: HashMap<u128, Rc<Mask>, FxBuildHasher>,
    in_pattern: bool,
}

impl<'p> Sheet<'p> {
    /// Disegna su `page`, che mostra `area`.
    pub fn new(page: &'p mut [u16], area: Area, tools: &'p Tools, stop: &'p AtomicBool) -> Self {
        assert_eq!(page.len(), area.width() * area.height());
        Self::on(Layer { area, dye: Dye::Page(page) }, tools, stop)
    }

    fn on(layer: Layer<'p>, tools: &'p Tools, stop: &'p AtomicBool) -> Self {
        let clips = vec![Clip { area: layer.area, mask: None }];
        let masks = HashMap::default();
        Self { tools, stop, layers: vec![layer], groups: Vec::new(), clips, cells: Cells::default(), row: Vec::new(), masks, in_pattern: false }
    }

    /// Un foglio trasparente, per ciò che si prepara a parte.
    fn child(&self, area: Area) -> Self {
        Self::on(Layer { area, dye: Dye::Glass(vec![CLEAR; area.width() * area.height()]) }, self.tools, self.stop)
    }

    fn into_glass(mut self) -> Vec<Glass> {
        // Un gruppo rimasto aperto si chiude: i file sbagliati esistono.
        while let Some(group) = self.groups.pop() {
            self.end_group(group);
        }
        match self.layers.pop().map(|l| l.dye) {
            Some(Dye::Glass(g)) => g,
            _ => Vec::new(),
        }
    }

    fn gone(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn clip(&self) -> &Clip {
        self.clips.last().expect("il primo non si toglie mai")
    }

    /// Posa un tratto di un colore solo, coperto per `a`.
    fn flat(&mut self, brush: &Brush, f: &Flat, y: i32, x: i32, n: i32, a: u8) {
        if brush.mode != BlendMode::Normal || brush.soft.is_some() || self.clip().mask.is_some() {
            let mut row = take(&mut self.row);
            row.clear();
            row.resize(n as usize, glass(f.rgb, f.alpha));
            self.dots(brush, y, x, &row, a);
            self.row = row;
            return;
        }
        let layer = self.layers.last_mut().expect("c'è sempre");
        let at = (y - layer.area.y0) as usize * layer.area.width() + (x - layer.area.x0) as usize;
        let a = times(a, f.alpha);
        match &mut layer.dye {
            Dye::Page(page) => {
                let to = &mut page[at..at + n as usize];
                if a == 255 { to.fill(f.solid) } else { to.iter_mut().for_each(|d| *d = f.on(*d, a)) }
            }
            Dye::Glass(g) => {
                let c = glass(f.rgb, a);
                let to = &mut g[at..at + n as usize];
                if a == 255 { to.fill(c) } else { to.iter_mut().for_each(|d| *d = lay(*d, c)) }
            }
        }
    }

    /// Posa dei colori uno accanto all'altro, coperti per `a`.
    fn dots(&mut self, brush: &Brush, y: i32, x: i32, colors: &[Glass], a: u8) {
        let Self { layers, clips, .. } = self;
        let (layer, clip) = (layers.last_mut().expect("c'è sempre"), clips.last().expect("il primo non si toglie mai"));
        let at = (y - layer.area.y0) as usize * layer.area.width() + (x - layer.area.x0) as usize;
        let cover = |i: usize| {
            let x = x + i as i32;
            let a = clip.mask.as_ref().map_or(a, |m| times(a, m.at(x, y)));
            brush.soft.as_ref().map_or(a, |m| times(a, m.at(x, y)))
        };
        let over = |under: Glass, c: Glass, a: u8| {
            let c = if a == 255 { c } else { dim(c, a) };
            if brush.mode == BlendMode::Normal { lay(under, c) } else { mix(brush.mode, under, c) }
        };
        for (i, &c) in colors.iter().enumerate() {
            let a = cover(i);
            if a == 0 || c == CLEAR {
                continue;
            }
            match &mut layer.dye {
                Dye::Page(page) => page[at + i] = to_565(over(from_565(page[at + i]), c, a)),
                Dye::Glass(g) => g[at + i] = over(g[at + i], c, a),
            }
        }
    }

    /// Riempie ciò che c'è in `cells`.
    fn pour(&mut self, cells: &mut Cells, even_odd: bool, ink: &mut Ink, brush: &Brush) {
        let mut row = Vec::new();
        cells.sweep(even_odd, |y, x, n, a| match &mut *ink {
            Ink::Flat(f) => self.flat(brush, f, y, x, n, a),
            ink => {
                ink.colors(y, x, n, &mut row);
                self.dots(brush, y, x, &row, a);
            }
        });
    }

    /// Riempie un'area intera.
    fn flood(&mut self, area: Area, ink: &mut Ink, brush: &Brush) {
        let area = area.meet(self.clip().area);
        if area.is_empty() {
            return;
        }
        let (n, mut row) = (area.x1 - area.x0, Vec::new());
        for y in area.y0..area.y1 {
            match &mut *ink {
                Ink::Flat(f) => self.flat(brush, f, y, area.x0, n, 255),
                ink => {
                    ink.colors(y, area.x0, n, &mut row);
                    self.dots(brush, y, area.x0, &row, 255);
                }
            }
        }
    }

    /// Ciò che di una forma si può vedere. `None`: niente.
    fn seen(&self, b: Option<[f32; 4]>, extra: f32) -> Option<Area> {
        let b = b?;
        let area = Area::around(b[0] - extra, b[1] - extra, b[2] + extra, b[3] + extra).meet(self.clip().area);
        (!area.is_empty() && !self.gone()).then_some(area)
    }

    fn brush(&mut self, mode: BlendMode, soft: &Option<SoftMask<'_>>) -> Brush {
        Brush { mode, soft: soft.as_ref().map(|m| self.soft(m)) }
    }

    /// Prepara ciò con cui si riempie `area`. Alcune sfumature hanno un contorno loro: torna anche quello.
    fn ink(&mut self, paint: &Paint<'_>, area: Area) -> (Ink, Option<BezPath>) {
        match paint {
            Paint::Color(c) => (Ink::Flat(Flat::new(c.to_rgba().to_rgba8())), None),
            Paint::Pattern(p) => match &**p {
                Pattern::Shading(s) => (Ink::Shade(Shade::new(s.encode(), area)), s.shading.clip_path.clone()),
                Pattern::Tiling(t) => (self.tile(t, area).map_or(Ink::Flat(Flat::new([0; 4])), Ink::Tile), None),
            },
        }
    }

    /// Disegna una piastrella una volta sola, a misura di pixel.
    fn tile(&mut self, t: &TilingPattern<'_>, area: Area) -> Option<Tile> {
        let (sx, sy) = moved(t.matrix).sides();
        let view = t.matrix.inverse().transform_rect_bbox(Rect::new(area.x0.into(), area.y0.into(), area.x1.into(), area.y1.into()));
        let x = Axis::new(sx, (t.bbox.x0, t.bbox.x1), t.x_step, (view.x0, view.x1));
        let y = Axis::new(sy, (t.bbox.y0, t.bbox.y1), t.y_step, (view.y0, view.y1));
        if x.size as usize * y.size as usize > 1 << 20 || x.count() * y.count() > 4096 {
            return None;
        }
        let to_tile = Affine::scale_non_uniform(x.scale.into(), y.scale.into()) * Affine::translate((-x.start, -y.start));
        let mut child = self.child(Area::new(0, 0, x.size, y.size));
        child.in_pattern = true;
        for j in y.copies.0..=y.copies.1 {
            for i in x.copies.0..=x.copies.1 {
                t.interpret(&mut child, to_tile * Affine::translate((f64::from(i) * x.step, f64::from(j) * y.step)));
            }
        }
        let dots = child.into_glass();
        let back = moved(to_tile * t.matrix.inverse());
        Some(Tile { dots, width: x.size, height: y.size, repeat: (x.repeat, y.repeat), back, alpha: (t.opacity * 255.0 + 0.5) as u8 })
    }

    /// Disegna una maschera, per la parte che serve adesso.
    fn soft(&mut self, m: &SoftMask<'_>) -> Rc<Mask> {
        let (key, area) = (m.cache_key(), self.clip().area);
        if let Some(mask) = self.masks.get(&key).filter(|k| k.area.holds(area)) {
            return mask.clone();
        }
        let mut child = self.child(area);
        m.interpret(&mut child);
        let dots = child.into_glass();
        let light = |r: u8, g: u8, b: u8| ((u32::from(r) * 77 + u32::from(g) * 151 + u32::from(b) * 28) >> 8) as u8;
        let mut data: Vec<u8> = match m.mask_type() {
            MaskType::Alpha => dots.iter().map(|c| (c >> 24) as u8).collect(),
            MaskType::Luminosity => {
                let [r, g, b, _] = m.background_color().to_rgba().to_rgba8();
                let back = light(r, g, b);
                let whole = |c: &Glass| {
                    let [r, g, b, a] = c.to_le_bytes();
                    light(r, g, b).saturating_add(times(back, 255 - a))
                };
                dots.iter().map(whole).collect()
            }
        };
        if let Some(f) = m.transfer_function() {
            f.apply_to(&mut data);
        }
        let mask = Rc::new(Mask { area, data });
        self.masks.insert(key, mask.clone());
        mask
    }

    fn fill_path(&mut self, path: &[PathEl], t: Move, even_odd: bool, paint: &Paint<'_>, brush: &Brush) {
        let Some(area) = self.seen(bounds(els(path), t), 0.0) else { return };
        let mut cells = take(&mut self.cells);
        cells.begin(area);
        fill(&mut cells, els(path), t);
        self.paint(&mut cells, even_odd, paint, brush);
        self.cells = cells;
    }

    fn paint(&mut self, cells: &mut Cells, even_odd: bool, paint: &Paint<'_>, brush: &Brush) {
        let (mut ink, cut) = self.ink(paint, cells.area());
        self.within(cut, |sheet| sheet.pour(cells, even_odd, &mut ink, brush));
    }

    /// Fa una cosa dentro un contorno, se c'è.
    fn within(&mut self, cut: Option<BezPath>, work: impl FnOnce(&mut Self)) {
        if let Some(cut) = &cut {
            self.push_path(cut.elements(), false);
        }
        // Se il contorno esclude tutto non c'è niente da fare: e `pour` non guarda i limiti.
        if cut.is_none() || !self.clip().area.is_empty() {
            work(self);
        }
        if cut.is_some() {
            self.clips.pop();
        }
    }

    fn stroke_path(&mut self, path: &[PathEl], t: Move, props: &StrokeProps, text: bool, paint: &Paint<'_>, brush: &Brush) {
        let scale = t.scale();
        if !(scale > 0.0 && scale.is_finite()) {
            return;
        }
        // Sotto un pixel una riga sbiadisce: la si tiene larga almeno così. Le lettere meno, o sembrano in grassetto.
        let least = match (self.in_pattern, text) {
            (true, _) => 0.01,
            (false, true) => 0.25,
            (false, false) => 1.0,
        };
        let width = props.line_width.max(least / scale);
        let wide = width * scale;
        let reach = wide * 0.5 * if props.line_join == Join::Miter { props.miter_limit.clamp(1.5, 20.0) } else { 1.5 };
        let Some(area) = self.seen(bounds(els(path), t), reach + 1.0) else { return };
        let pen = Pen { width, cap: outline::cap(props.line_cap), join: outline::join(props.line_join), miter: props.miter_limit, dash: &props.dash_array, phase: props.dash_offset };
        // Le righe dritte e sottili delle tabelle cadono su pixel interi: nitide e tutte uguali.
        if wide < 2.5 && pen.dash.is_empty() && !text && !self.in_pattern
            && let Some([x0, y0, x1, y1]) = straight(path, t)
        {
            let w = rusty_math::roundf(wide).max(1.0);
            let long = if props.line_cap == kurbo::Cap::Butt { 0.0 } else { wide * 0.5 };
            let near = |v: f32| rusty_math::roundf(v.clamp(-1e6, 1e6)) as i32;
            let start = |v: f32| near(v - w * 0.5);
            let line = if y0 == y1 {
                Area::new(near(x0 - long), start(y0), near(x1 + long), start(y0) + w as i32)
            } else {
                Area::new(start(x0), near(y0 - long), start(x0) + w as i32, near(y1 + long))
            };
            let line = line.meet(self.clip().area);
            let (mut ink, cut) = self.ink(paint, line);
            return self.within(cut, |sheet| sheet.flood(line, &mut ink, brush));
        }
        let mut cells = take(&mut self.cells);
        cells.begin(area);
        stroke(&mut cells, els(path), t, &pen);
        self.paint(&mut cells, false, paint, brush);
        self.cells = cells;
    }

    fn push_path(&mut self, path: &[PathEl], even_odd: bool) {
        let clip = self.clip().clone();
        let b = bounds(els(path), Move::STILL);
        let area = b.map_or(Area::default(), |b| Area::around(b[0], b[1], b[2], b[3])).meet(clip.area);
        if area.is_empty() {
            return self.clips.push(Clip { area, mask: None });
        }
        self.cells.begin(area);
        fill(&mut self.cells, els(path), Move::STILL);
        let mut mask = Mask::of(&mut self.cells, even_odd);
        if let Some(old) = &clip.mask {
            for (i, v) in mask.data.iter_mut().enumerate().filter(|(_, v)| **v > 0) {
                *v = times(*v, old.at(area.x0 + (i % area.width()) as i32, area.y0 + (i / area.width()) as i32));
            }
        }
        // Tutta piena: come un rettangolo.
        let mask = (!mask.data.iter().all(|v| *v == 255)).then(|| Rc::new(mask));
        self.clips.push(Clip { area, mask });
    }

    /// Una lettera già disegnata, o da disegnare adesso. `t` porta dai punti del carattere ai pixel; `shift` è il quarto di
    /// pixel in cui comincia.
    fn stamp(&self, glyph: &OutlineGlyph, t: [f32; 4], shift: u8) -> Rc<Mask> {
        let key = (glyph.identifier().glyph_key(), t.map(f32::to_bits), shift);
        if let Some(s) = self.tools.glyphs.borrow().map.get(&key) {
            return s.clone();
        }
        let outline = glyph.outline();
        let to = Move::from_parts([t[0], t[1], t[2], t[3], f32::from(shift) * 0.25, 0.0]);
        let mut cells = Cells::default();
        cells.begin(bounds(els(outline.elements()), to).map_or(Area::default(), |b| Area::around(b[0], b[1], b[2], b[3])));
        fill(&mut cells, els(outline.elements()), to);
        let stamp = Rc::new(Mask::of(&mut cells, false));
        let mut glyphs = self.tools.glyphs.borrow_mut();
        let cost = stamp.data.len() + 80;
        if glyphs.bytes + cost > GLYPHS {
            glyphs.map.clear();
            glyphs.bytes = 0;
        }
        glyphs.bytes += cost;
        glyphs.map.insert(key, stamp.clone());
        stamp
    }

    fn fill_glyph(&mut self, glyph: &OutlineGlyph, to: Affine, paint: &Paint<'_>, flat: Option<&Flat>, brush: &Brush) {
        let t = moved(to);
        let [a, b, c, d, x, y] = t.parts();
        // I caratteri sono disegnati su 1000 punti.
        let tall = 1000.0 * t.scale();
        let clip = self.clip().area;
        let reach = 2.0 * tall;
        if !(x + reach > clip.x0 as f32 && x - reach < clip.x1 as f32 && y + reach > clip.y0 as f32 && y - reach < clip.y1 as f32) {
            return;
        }
        let Some(flat) = flat.filter(|_| tall <= TALL) else {
            return self.fill_path(glyph.outline().elements(), t, false, paint, brush);
        };
        // Un quarto di pixel in orizzontale, e le righe di testo su pixel interi.
        let quarters = rusty_math::roundf(x * 4.0) as i32;
        let stamp = self.stamp(glyph, [a, b, c, d], quarters.rem_euclid(4) as u8);
        let (x, y) = (quarters.div_euclid(4), rusty_math::roundf(y) as i32);
        let s = stamp.area;
        let area = Area::new(s.x0 + x, s.y0 + y, s.x1 + x, s.y1 + y);
        let seen = area.meet(clip);
        if seen.is_empty() {
            return;
        }
        let plain = brush.mode == BlendMode::Normal && brush.soft.is_none() && self.clip().mask.is_none() && flat.alpha == 255;
        for row in seen.y0..seen.y1 {
            let from = (row - area.y0) as usize * area.width() + (seen.x0 - area.x0) as usize;
            let cover = &stamp.data[from..from + seen.width()];
            let layer = self.layers.last_mut().expect("c'è sempre");
            if let (true, Dye::Page(page)) = (plain, &mut layer.dye) {
                let at = (row - layer.area.y0) as usize * layer.area.width() + (seen.x0 - layer.area.x0) as usize;
                for (d, a) in page[at..at + cover.len()].iter_mut().zip(cover) {
                    match a {
                        0 => {}
                        255 => *d = flat.solid,
                        a => *d = flat.on(*d, *a),
                    }
                }
            } else {
                for (i, a) in cover.iter().enumerate().filter(|(_, a)| **a > 0) {
                    self.flat(brush, flat, row, seen.x0 + i as i32, 1, *a);
                }
            }
        }
    }

    /// Posa un'immagine: `t` porta dal quadrato di lato 1 ai pixel, e `area` è dove si vede. Con un inchiostro è uno stampino.
    fn picture(&mut self, b: &Bitmap, t: Move, area: Area, mut ink: Option<Ink>, brush: &Brush) {
        let Some(back) = t.back() else { return };
        let [du, dv, ..] = back.parts();
        let sides = t.sides();
        let grid = Grid::new((b.width, b.height), sides);
        let plain = brush.mode == BlendMode::Normal && brush.soft.is_none() && self.clip().mask.is_none();
        // Quasi tutte sono così, e grandi: scansioni e foto. Le colonne valgono per ogni riga, e i colori vanno dritti al loro posto.
        if let (true, true, None, None) = (plain, dv == 0.0 && back.parts()[2] == 0.0, &b.alpha, &ink)
            && let Some(Layer { area: whole, dye: Dye::Page(page) }) = self.layers.last_mut()
        {
            let [u, v] = back.at([area.x0 as f32 + 0.5, area.y0 as f32 + 0.5]);
            let columns = Columns::new(grid, u, du, area.x1 - area.x0);
            for y in area.y0..area.y1 {
                let v = v + back.parts()[3] * (y - area.y0) as f32;
                if (0.0..1.0).contains(&v) {
                    let at = (y - whole.y0) as usize * whole.width() + (area.x0 + columns.from - whole.x0) as usize;
                    let to = &mut page[at..at + columns.len()];
                    columns.row(b, v, |i, c| to[i] = c);
                }
            }
            return;
        }
        let alpha = b.alpha.as_ref().map(|a| (Grid::new((a.width, a.height), sides), &a.data));
        let (mut row, mut under) = (Vec::new(), Vec::new());
        for y in area.y0..area.y1 {
            let mut from = None;
            row.clear();
            let [u0, v0] = back.at([area.x0 as f32 + 0.5, y as f32 + 0.5]);
            for i in 0..area.x1 - area.x0 {
                let (u, v) = (u0 + du * i as f32, v0 + dv * i as f32);
                // Conta il centro del pixel: due immagini accostate non lasciano fessure e non si sovrappongono.
                if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                    if from.is_some() {
                        break;
                    }
                    continue;
                }
                from.get_or_insert(area.x0 + i);
                let color = if ink.is_some() { u32::MAX } else { grid.look(u, v, |i| b.at(i)) };
                let a = alpha.as_ref().map_or(255, |(g, data)| (g.look(u, v, |i| u32::from(data[i])) & 255) as u8);
                row.push(dim(color, a));
            }
            let Some(x) = from else { continue };
            if let Some(ink) = &mut ink {
                ink.colors(y, x, row.len() as i32, &mut under);
                for (c, i) in row.iter_mut().zip(&under) {
                    *c = dim(*i, (*c >> 24) as u8);
                }
            }
            self.dots(brush, y, x, &row, 255);
        }
    }

    fn end_group(&mut self, group: Group) {
        let Some((opacity, brush)) = group else { return };
        self.clips.pop();
        let Some(Layer { area, dye: Dye::Glass(dots) }) = self.layers.pop() else { return };
        if area.is_empty() || self.gone() {
            return;
        }
        let a = (opacity * 255.0 + 0.5) as u8;
        for (y, row) in (area.y0..).zip(dots.chunks_exact(area.width())) {
            self.dots(&brush, y, area.x0, row, a);
        }
    }
}

/// Una riga sola, orizzontale o verticale nei pixel: da dove a dove.
fn straight(path: &[PathEl], t: Move) -> Option<[f32; 4]> {
    let [PathEl::MoveTo(a), PathEl::LineTo(b)] = path else { return None };
    let ([x0, y0], [x1, y1]) = (t.at(outline::point(*a)), t.at(outline::point(*b)));
    if (y0 - y1).abs() < 0.05 && (x0 - x1).abs() >= 1.0 {
        Some([x0.min(x1), y0, x0.max(x1), y0])
    } else if (x0 - x1).abs() < 0.05 && (y0 - y1).abs() >= 1.0 {
        Some([x0, y0.min(y1), x0, y0.max(y1)])
    } else {
        None
    }
}

/// Un rettangolo che nei pixel resta dritto, messo su pixel interi: due accostati non lasciano fessure, e uno sottilissimo
/// si vede.
fn upright(r: &Rect, t: Move) -> Option<Area> {
    let [a, b, c, d, ..] = t.parts();
    if !(b == 0.0 && c == 0.0 || a == 0.0 && d == 0.0) {
        return None;
    }
    let (p, q): (P, P) = (t.at([r.x0 as f32, r.y0 as f32]), t.at([r.x1 as f32, r.y1 as f32]));
    let snap = |a: f32, b: f32| {
        let (a, b) = (a.min(b).clamp(-1e6, 1e6), a.max(b).clamp(-1e6, 1e6));
        // Le righe delle tabelle spesso sono rettangoli: devono venire tutte dello stesso spessore.
        match b - a {
            n if n < 1.0 => (rusty_math::floorf((a + b) * 0.5) as i32, rusty_math::floorf((a + b) * 0.5) as i32 + 1),
            n if n < 5.0 => (rusty_math::roundf(a) as i32, rusty_math::roundf(a) as i32 + rusty_math::roundf(n) as i32),
            _ => (rusty_math::roundf(a) as i32, rusty_math::roundf(b) as i32),
        }
    };
    let ((x0, x1), (y0, y1)) = (snap(p[0], q[0]), snap(p[1], q[1]));
    Some(Area::new(x0, y0, x1, y1))
}

impl<'a> Device<'a> for Sheet<'_> {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        if self.gone() || self.clip().area.is_empty() {
            return;
        }
        let (t, brush) = (moved(props.transform), self.brush(props.blend_mode, &props.soft_mask));
        if let DrawMode::Fill(rule) | DrawMode::FillAndStroke(rule, _) = mode {
            self.fill_path(path.elements(), t, *rule == FillRule::EvenOdd, &props.paint, &brush);
        }
        if let DrawMode::Stroke(s) | DrawMode::FillAndStroke(_, s) = mode {
            self.stroke_path(path.elements(), t, s, false, &props.paint, &brush);
        }
    }

    fn draw_rect(&mut self, rect: &Rect, props: DrawProps<'a>, mode: &DrawMode) {
        let (DrawMode::Fill(_), Some(area)) = (mode, upright(rect, moved(props.transform))) else {
            return self.draw_path(&kurbo::Shape::to_path(rect, 0.1), props, mode);
        };
        let seen = area.meet(self.clip().area);
        if seen.is_empty() || self.gone() {
            return;
        }
        let brush = self.brush(props.blend_mode, &props.soft_mask);
        let (mut ink, cut) = self.ink(&props.paint, seen);
        self.within(cut, |sheet| sheet.flood(seen, &mut ink, &brush));
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        if self.gone() || matches!(mode, DrawMode::Invisible) || self.clip().area.is_empty() {
            return;
        }
        let brush = self.brush(props.blend_mode, &props.soft_mask);
        let flat = if let Paint::Color(c) = &props.paint { Some(Flat::new(c.to_rgba().to_rgba8())) } else { None };
        for glyph in run.glyphs() {
            match &**glyph {
                Glyph::Type3(g) => g.interpret(self, props.transform, glyph.transform(), &props.paint),
                Glyph::Outline(g) => {
                    if let DrawMode::Fill(_) | DrawMode::FillAndStroke(..) = mode {
                        self.fill_glyph(g, props.transform * glyph.transform(), &props.paint, flat.as_ref(), &brush);
                    }
                    if let DrawMode::Stroke(s) | DrawMode::FillAndStroke(_, s) = mode {
                        let path = glyph.transform() * g.outline();
                        self.stroke_path(path.elements(), moved(props.transform), s, true, &props.paint, &brush);
                    }
                }
            }
        }
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let t = moved(props.transform * Affine::scale_non_uniform(image.width().into(), image.height().into()));
        let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]].map(|p| t.at(p));
        let edge = |i: usize, f: fn(f32, f32) -> f32| corners.iter().map(|p| p[i]).reduce(f).unwrap_or(0.0);
        let Some(area) = self.seen(Some([edge(0, f32::min), edge(1, f32::min), edge(0, f32::max), edge(1, f32::max)]), 0.0) else { return };
        let brush = self.brush(props.blend_mode, &props.soft_mask);
        let tools = self.tools;
        let found = match &image {
            Image::Raster(r) => tools.album.borrow_mut().raster(r, t.sides()).map(|b| (b, None)),
            Image::Stencil(s) => {
                let bitmap = tools.album.borrow_mut().stencil(s, t.sides());
                let paint = s.paint().clone();
                bitmap.map(|b| (b, Some(self.ink(&paint, area).0)))
            }
        };
        if let Some((b, ink)) = found {
            self.picture(&b, t, area, ink, &brush);
        } else {
            tools.missed.set(true);
            let gray = Bitmap { width: 1, height: 1, dots: Dots::Gray(vec![0xD8]), alpha: None };
            self.picture(&gray, t, area, None, &brush);
        }
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        if self.gone() {
            let clip = self.clip().clone();
            return self.clips.push(clip);
        }
        self.push_path(clip.path.elements(), clip.fill == FillRule::EvenOdd);
    }

    fn push_clip_rect(&mut self, rect: &Rect) {
        let clip = self.clip().clone();
        let area = upright(rect, Move::STILL).unwrap_or_default().meet(clip.area);
        self.clips.push(Clip { area, ..clip });
    }

    fn pop_clip(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
    }

    fn push_transparency_group(&mut self, opacity: f32, mask: Option<SoftMask<'a>>, mode: BlendMode, isolated: bool, _knockout: bool) {
        let plain = opacity >= 0.999 && mask.is_none() && mode == BlendMode::Normal && !isolated;
        if plain || self.gone() {
            return self.groups.push(None);
        }
        let brush = self.brush(mode, &mask);
        let area = self.clip().area;
        self.layers.push(Layer { area, dye: Dye::Glass(vec![CLEAR; area.width() * area.height()]) });
        // Ciò che taglia il gruppo lo taglia tutto insieme, quando si posa.
        self.clips.push(Clip { area, mask: None });
        self.groups.push(Some((opacity, brush)));
    }

    fn pop_transparency_group(&mut self) {
        if let Some(group) = self.groups.pop() {
            self.end_group(group);
        }
    }
}
