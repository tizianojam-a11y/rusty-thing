//! Le pagine una sotto l'altra: dove si è, quanto sono grandi, e le tessere già pronte.
//!
//! Ogni pagina si divide in tessere. Finché quelle giuste non arrivano si vedono quelle di prima, ingrandite alla meglio:
//! così allargare con due dita non aspetta nessuno.

use crate::press::{Key, Tile};
use alloc::{vec, vec::Vec};
use rusty_pdf::Area;
use rusty_ui::{Bands, Painter, Rect, input::Gesture, widgets::SLOP};

/// Dove si vedono.
pub const VIEW: Rect = Rect::new(96, 0, 928, 600);
/// Attorno alle pagine, e tra l'una e l'altra.
const EDGE: i32 = 8;
const GAP: i32 = 14;
/// Una tessera non supera queste misure: due terzi di mega.
const TILE: (i32, i32) = (1024, 320);
/// Quante volte la larghezza dello schermo può essere larga una pagina.
const MOST: f32 = 6.0;
const STEPS: [f32; 6] = [1.0, 1.25, 1.5, 2.0, 3.0, 4.5];

/// Costante di tempo dell'inerzia, e le velocità a cui si ferma o non va oltre, in pixel al millisecondo. Come gli elenchi.
const GLIDE_MS: f32 = 350.0;
const STILL: f32 = 0.02;
const FASTEST: f32 = 6.0;
const FLING_US: u64 = 60_000;
/// Entro quanto un secondo tocco fa coppia col primo.
const DOUBLE_US: u64 = 320_000;

struct Finger {
    x: i32,
    y: i32,
    drag: Option<Axes>,
    /// Ha fermato le pagine in corsa: non è un tocco.
    brake: bool,
}

#[derive(Clone, Copy)]
struct Axes {
    x: bool,
}

/// Un punto di una pagina, in punti tipografici.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub page: usize,
    pub x: f32,
    pub y: f32,
}

pub struct Pages {
    sizes: Vec<(f32, f32)>,
    /// Pixel per punto: adesso, e quando la pagina più larga riempie lo schermo.
    scale: f32,
    full: f32,
    /// Da dove comincia ogni pagina, e alla fine quanto è alto tutto.
    tops: Vec<i32>,
    width: i32,
    /// L'angolo in alto a sinistra di ciò che si vede.
    x: i32,
    y: i32,
    speed: (f32, f32),
    rest: (f32, f32),
    finger: Option<Finger>,
    tapped: Option<(u64, i32, i32)>,
    moved_at: u64,
    /// Due dita: quanto erano lontane, l'ingrandimento di allora, e il punto che tengono.
    pinch: Option<(f32, f32, Spot)>,
    down: bool,
    tiles: Vec<Tile>,
    /// Quanti byte di tessere si possono tenere.
    room: usize,
    /// È cambiato ciò che serve.
    stale: bool,
}

impl Pages {
    pub fn new(sizes: Vec<(f32, f32)>, room: usize) -> Self {
        let widest = sizes.iter().map(|s| s.0).fold(1.0, f32::max);
        let full = (VIEW.w - 2 * EDGE) as f32 / widest;
        let mut p = Self {
            sizes,
            scale: full,
            full,
            tops: Vec::new(),
            width: 0,
            x: 0,
            y: 0,
            speed: (0.0, 0.0),
            rest: (0.0, 0.0),
            finger: None,
            tapped: None,
            moved_at: 0,
            pinch: None,
            down: true,
            tiles: Vec::new(),
            room,
            stale: true,
        };
        p.measure();
        p
    }

    fn pixels(&self, page: usize) -> (i32, i32) {
        let (w, h) = self.sizes[page];
        (((w * self.scale + 0.5) as i32).max(1), ((h * self.scale + 0.5) as i32).max(1))
    }

    fn measure(&mut self) {
        self.tops.clear();
        let (mut y, mut width) = (EDGE, 0);
        for page in 0..self.sizes.len() {
            let (w, h) = self.pixels(page);
            self.tops.push(y);
            y += h + GAP;
            width = width.max(w);
        }
        self.tops.push(y - GAP + EDGE);
        self.width = width + 2 * EDGE;
    }

    fn height(&self) -> i32 {
        *self.tops.last().expect("c'è sempre il fondo")
    }

    /// Quanto manca a riempire lo schermo, se le pagine sono meno.
    fn offset(&self) -> (i32, i32) {
        ((VIEW.w - self.width).max(0) / 2, (VIEW.h - self.height()).max(0) / 2)
    }

    fn go(&mut self, x: i32, y: i32, dirty: &mut Bands) -> (bool, bool) {
        let to = (x.clamp(0, (self.width - VIEW.w).max(0)), y.clamp(0, (self.height() - VIEW.h).max(0)));
        if to != (self.x, self.y) {
            if to.1 != self.y {
                self.down = to.1 > self.y;
            }
            (self.x, self.y) = to;
            self.stale = true;
            dirty.mark(VIEW);
        }
        (to.0 != x, to.1 != y)
    }

    /// Dove sta una pagina sullo schermo.
    fn rect(&self, page: usize) -> Rect {
        let ((w, h), (ox, oy)) = (self.pixels(page), self.offset());
        Rect::new(VIEW.x + ox - self.x + (self.width - w) / 2, VIEW.y + oy - self.y + self.tops[page], w, h)
    }

    /// Le pagine che si vedono.
    fn seen(&self) -> core::ops::Range<usize> {
        let count = self.sizes.len();
        let (top, bottom) = (self.y - self.offset().1, self.y - self.offset().1 + VIEW.h);
        let first = self.tops[1..count].partition_point(|t| t - GAP <= top);
        first..self.tops[..count].partition_point(|t| *t < bottom).max(first + 1)
    }

    pub fn count(&self) -> usize {
        self.sizes.len()
    }

    /// La pagina che si sta leggendo: quella a un terzo dello schermo.
    pub fn page(&self) -> usize {
        self.seen().rev().find(|p| self.rect(*p).y <= VIEW.h / 3).unwrap_or(self.seen().start)
    }

    /// Che cosa c'è sotto un punto dello schermo. Fuori dalle pagine, i numeri continuano.
    fn spot(&self, x: i32, y: i32) -> Spot {
        let page = self.seen().rev().find(|p| self.rect(*p).y <= y).unwrap_or(self.seen().start);
        let r = self.rect(page);
        Spot { page, x: (x - r.x) as f32 / self.scale, y: (y - r.y) as f32 / self.scale }
    }

    /// Porta quel punto di una pagina in questo punto dello schermo, se si può.
    fn hold(&mut self, s: Spot, x: i32, y: i32, dirty: &mut Bands) {
        let r = self.rect(s.page);
        let to = (self.x + r.x + (s.x * self.scale) as i32 - x, self.y + r.y + (s.y * self.scale) as i32 - y);
        self.go(to.0, to.1, dirty);
    }

    /// Ciò che sta in cima, per ritrovarlo.
    pub fn place(&self) -> Spot {
        self.spot(VIEW.x, VIEW.y)
    }

    pub fn jump(&mut self, s: Spot, dirty: &mut Bands) {
        self.speed = (0.0, 0.0);
        let page = s.page.min(self.count() - 1);
        self.hold(Spot { page, ..s }, VIEW.x, VIEW.y, dirty);
    }

    /// Va all'inizio di una pagina.
    pub fn turn(&mut self, page: usize, dirty: &mut Bands) {
        self.speed = (0.0, 0.0);
        self.go(self.x, self.tops[page.min(self.count() - 1)] - EDGE, dirty);
    }

    /// L'ingrandimento: uno quando la pagina più larga riempie lo schermo.
    pub fn zoom(&self) -> f32 {
        self.scale / self.full
    }

    /// Cambia ingrandimento tenendo fermo un punto dello schermo.
    pub fn set_zoom(&mut self, zoom: f32, (x, y): (i32, i32), dirty: &mut Bands) {
        let spot = self.spot(x, y);
        self.stretch(zoom, spot, (x, y), dirty);
    }

    fn stretch(&mut self, zoom: f32, spot: Spot, (x, y): (i32, i32), dirty: &mut Bands) {
        let scale = zoom.clamp(self.whole().min(1.0), MOST) * self.full;
        if scale != self.scale {
            self.scale = scale;
            self.measure();
            self.stale = true;
            dirty.mark(VIEW);
        }
        self.speed = (0.0, 0.0);
        self.hold(spot, x, y, dirty);
    }

    /// L'ingrandimento con cui si vede tutta la pagina.
    pub fn whole(&self) -> f32 {
        let (w, h) = self.sizes[self.page()];
        ((VIEW.h - 2 * EDGE) as f32 / h).min((VIEW.w - 2 * EDGE) as f32 / w) / self.full
    }

    /// Il passo dopo, o quello prima.
    pub fn step(&mut self, up: bool, dirty: &mut Bands) {
        let (now, whole) = (self.zoom(), self.whole());
        let steps = core::iter::once(whole).chain(STEPS);
        let to = if up { steps.filter(|s| *s > now * 1.02).fold(f32::MAX, f32::min).min(STEPS[5]) } else { steps.filter(|s| *s < now * 0.98).fold(whole.min(1.0), f32::max) };
        self.set_zoom(to, (VIEW.x + VIEW.w / 2, VIEW.h / 2), dirty);
    }

    /// Dalla larghezza dello schermo alla pagina intera, e viceversa.
    pub fn fit(&mut self, dirty: &mut Bands) {
        let page = self.page();
        if (self.zoom() - 1.0).abs() < 0.01 {
            self.set_zoom(self.whole(), (VIEW.x, 0), dirty);
            // In mezzo allo schermo.
            let r = self.rect(page);
            self.go(self.x, self.y + r.y + (r.h - VIEW.h) / 2, dirty);
        } else {
            self.set_zoom(1.0, (VIEW.x + VIEW.w / 2, VIEW.h / 3), dirty);
        }
    }

    pub fn touch(&mut self, g: Gesture, now: u64, dirty: &mut Bands) {
        match g {
            Gesture::Down { x, y } => {
                if VIEW.contains(x, y) {
                    let brake = core::mem::take(&mut self.speed) != (0.0, 0.0);
                    (self.finger, self.moved_at) = (Some(Finger { x, y, drag: None, brake }), now);
                }
            }
            Gesture::Move { x, y } => {
                let Some(f) = &mut self.finger else { return };
                let (dx, dy) = (f.x - x, f.y - y);
                let fresh = f.drag.is_none();
                if fresh && dx.abs().max(dy.abs()) < SLOP {
                    return;
                }
                // Chi scorre in giù non vuole scivolare di lato.
                let axes = *f.drag.get_or_insert(Axes { x: dy.abs() < 2 * dx.abs() });
                (f.x, f.y) = (x, y);
                let dx = if axes.x { dx } else { 0 };
                let ms = now.saturating_sub(self.moved_at).clamp(1_000, 100_000) as f32 / 1_000.0;
                self.moved_at = now;
                // La soglia iniziale non è velocità: si entra nel trascinamento da fermi.
                let blend = |old: f32, d: i32| if fresh { 0.0 } else { (old * 0.25 + d as f32 / ms * 0.75).clamp(-FASTEST, FASTEST) };
                self.speed = (blend(self.speed.0, dx), blend(self.speed.1, dy));
                self.go(self.x + dx, self.y + dy, dirty);
            }
            Gesture::Up => {
                let Some(f) = self.finger.take() else { return };
                if f.drag.is_some() {
                    if now.saturating_sub(self.moved_at) > FLING_US {
                        self.speed = (0.0, 0.0);
                    }
                    (self.moved_at, self.rest, self.tapped) = (now, (0.0, 0.0), None);
                } else if !f.brake {
                    match self.tapped.take() {
                        Some((at, x, y)) if now < at + DOUBLE_US && (x - f.x).abs().max((y - f.y).abs()) < 40 => {
                            let to = if self.zoom() > 1.02 { 1.0 } else { 2.0 };
                            self.set_zoom(to, (f.x, f.y), dirty);
                        }
                        _ => self.tapped = Some((now, f.x, f.y)),
                    }
                }
            }
        }
    }

    /// Due dita in questi punti, o non più.
    pub fn pinch(&mut self, two: Option<[(i32, i32); 2]>, dirty: &mut Bands) {
        let Some([(ax, ay), (bx, by)]) = two else {
            if self.pinch.take().is_some() {
                self.stale = true;
            }
            return;
        };
        (self.finger, self.tapped) = (None, None);
        let apart = rusty_math::hypotf((ax - bx) as f32, (ay - by) as f32).max(40.0);
        let middle = ((ax + bx) / 2, (ay + by) / 2);
        let (first, zoom, spot) = *self.pinch.get_or_insert((apart, self.scale / self.full, Spot { page: 0, x: f32::NAN, y: 0.0 }));
        if spot.x.is_nan() {
            let spot = self.spot(middle.0, middle.1);
            self.pinch = Some((first, zoom, spot));
            return;
        }
        self.stretch(zoom * apart / first, spot, middle, dirty);
    }

    pub fn gliding(&self) -> bool {
        self.finger.is_none() && self.speed != (0.0, 0.0)
    }

    pub fn tick(&mut self, now: u64, dirty: &mut Bands) {
        if !self.gliding() {
            return;
        }
        let ms = now.saturating_sub(self.moved_at).min(50_000) as f32 / 1_000.0;
        if ms < 1.0 {
            return;
        }
        self.moved_at = now;
        let (fx, fy) = (self.speed.0 * ms + self.rest.0, self.speed.1 * ms + self.rest.1);
        let (dx, dy) = (fx as i32, fy as i32);
        self.rest = (fx - dx as f32, fy - dy as f32);
        let slow = |v: f32| {
            let v = v * (1.0 - ms / GLIDE_MS);
            if v.abs() < STILL { 0.0 } else { v }
        };
        self.speed = (slow(self.speed.0), slow(self.speed.1));
        let (x, y) = self.go(self.x + dx, self.y + dy, dirty);
        if x {
            self.speed.0 = 0.0;
        }
        if y {
            self.speed.1 = 0.0;
        }
    }

    /// Una tessera è arrivata.
    pub fn add(&mut self, tile: Tile, dirty: &mut Bands) {
        let k = tile.key;
        if k.page < self.count() && k.scale == self.scale {
            let r = self.rect(k.page);
            dirty.mark(Rect::new(r.x + k.area.x0, r.y + k.area.y0, k.area.width() as i32, k.area.height() as i32));
        }
        self.tiles.push(tile);
        self.stale = true;
    }

    /// Le tessere di una pagina che toccano le righe tra `top` e `bottom` dello schermo.
    fn cut(&self, page: usize, (top, bottom): (i32, i32), to: &mut Vec<Key>) {
        let r = self.rect(page);
        let side = |long: i32, most: i32| {
            let n = (long + most - 1) / most;
            (long + n - 1) / n
        };
        let (w, h) = (side(r.w, TILE.0), side(r.h, TILE.1));
        let reach = |from: i32, to: i32, start: i32, long: i32, size: i32| ((from - start).clamp(0, long) / size, ((to - start).clamp(0, long) + size - 1) / size);
        let ((i0, i1), (j0, j1)) = (reach(VIEW.x, VIEW.right(), r.x, r.w, w), reach(top, bottom, r.y, r.h, h));
        for (j, i) in (j0..j1).flat_map(|j| (i0..i1).map(move |i| (j, i))) {
            let area = Area::new(i * w, j * h, ((i + 1) * w).min(r.w), ((j + 1) * h).min(r.h));
            to.push(Key { page, scale: self.scale, area });
        }
    }

    /// Se è cambiato ciò che serve: le tessere da chiedere, dalla più urgente. Intanto butta quelle di troppo.
    pub fn plan(&mut self) -> Option<Vec<Key>> {
        // Finché due dita allargano, l'ingrandimento vero non si sa ancora.
        if !self.stale || self.pinch.is_some() {
            return None;
        }
        self.stale = false;
        let mut keep = Vec::new();
        for page in self.seen() {
            self.cut(page, (0, VIEW.h), &mut keep);
        }
        let seen = keep.len();
        // E ciò che si vedrà tra poco, se c'è posto: prima dalla parte dove si va.
        let ahead = [(VIEW.h, VIEW.h + TILE.1), (-TILE.1, 0)];
        for span in if self.down { ahead } else { [ahead[1], ahead[0]] } {
            let pages = self.seen();
            for page in pages.start.saturating_sub(1)..(pages.end + 1).min(self.count()) {
                let mut more = vec![];
                self.cut(page, span, &mut more);
                more.retain(|k| !keep.contains(k));
                keep.append(&mut more);
            }
        }
        let mut bytes = 0;
        let mut fits = 0;
        for (i, k) in keep.iter().enumerate() {
            bytes += k.bytes();
            if i >= seen && bytes > self.room {
                break;
            }
            fits = i + 1;
        }
        keep.truncate(fits);
        // Quelle di un altro ingrandimento servono solo finché ne manca una che si vede.
        let missing = keep[..seen].iter().any(|k| self.tiles.iter().all(|t| t.key != *k));
        let mut spare = self.room.saturating_sub(keep.iter().map(Key::bytes).sum());
        let shown = self.seen();
        let count = self.sizes.len();
        // Dalle più recenti: le ultime arrivate sono in fondo.
        let mut i = self.tiles.len();
        while i > 0 {
            i -= 1;
            let k = self.tiles[i].key;
            if keep.contains(&k) {
                continue;
            }
            let useful = k.page < count && (k.scale == self.scale || missing && shown.contains(&k.page)) && k.bytes() <= spare;
            if useful {
                spare -= k.bytes();
            } else {
                self.tiles.remove(i);
            }
        }
        keep.retain(|k| self.tiles.iter().all(|t| t.key != *k));
        Some(keep)
    }

    pub fn paint(&self, p: &mut Painter) {
        let p = &mut p.clipped(VIEW);
        for page in self.seen() {
            let r = self.rect(page);
            if !p.touches(r) {
                continue;
            }
            p.paint(r, 0xFFFF);
            let mine = || self.tiles.iter().filter(|t| t.key.page == page && !t.dots.is_empty());
            for t in mine().filter(|t| t.key.scale != self.scale) {
                stretched(p, r, t, self.scale);
            }
            for t in mine().filter(|t| t.key.scale == self.scale) {
                let (a, wide) = (t.key.area, t.key.area.width());
                p.rows(Rect::new(r.x + a.x0, r.y + a.y0, wide as i32, a.height() as i32), |y, x, row| {
                    let from = (y - r.y - a.y0) as usize * wide + (x - r.x - a.x0) as usize;
                    row.copy_from_slice(&t.dots[from..from + row.len()]);
                });
            }
        }
    }
}

/// Una tessera di un altro ingrandimento, un pixel sì e uno no o ripetuti: dura un attimo.
fn stretched(p: &mut Painter, r: Rect, t: &Tile, scale: f32) {
    let (a, k) = (t.key.area, scale / t.key.scale);
    let to = |v: i32| (v as f32 * k) as i32;
    let (x0, y0) = (to(a.x0), to(a.y0));
    let wide = a.width();
    // Sedicesimi di bit: quanto si avanza nella tessera per ogni pixel dello schermo.
    let step = (65_536.0 / k) as u32;
    p.rows(Rect::new(r.x + x0, r.y + y0, to(a.x1) - x0, to(a.y1) - y0), |y, x, row| {
        let line = (((y - r.y - y0) as u64 * u64::from(step)) >> 16) as usize;
        let from = &t.dots[line.min(a.height() - 1) * wide..][..wide];
        let mut at = (x - r.x - x0) as u64 * u64::from(step);
        for px in row {
            *px = from[((at >> 16) as usize).min(wide - 1)];
            at += u64::from(step);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(n: usize) -> Pages {
        Pages::new(vec![(595.0, 842.0); n], 5 << 20)
    }

    fn fill(p: &mut Pages) -> usize {
        let mut n = 0;
        while let Some(keys) = p.plan().filter(|k| !k.is_empty()) {
            n += 1;
            let key = keys[0];
            p.add(Tile { key, dots: vec![0; key.bytes() / 2] }, &mut Bands::ALL.clone());
            assert!(n < 50, "non finisce mai");
        }
        n
    }

    fn bytes(p: &Pages) -> usize {
        p.tiles.iter().map(|t| t.key.bytes()).sum()
    }

    #[test]
    fn tiles_cover_what_is_seen_and_stay_within_the_room() {
        let mut p = pages(40);
        let d = &mut Bands::ALL.clone();
        assert!(fill(&mut p) >= 2);
        for zoom in [0.45, 1.0, 1.25, 2.0, 4.5, 6.0] {
            p.set_zoom(zoom, (500, 300), d);
            for page in [0, 17, 39] {
                p.turn(page, d);
                assert_eq!(p.page(), page, "ingrandimento {zoom}");
                fill(&mut p);
                assert!(bytes(&p) <= p.room, "{zoom}: {} byte", bytes(&p));
                // Ogni pixel di pagina che si vede è di una tessera.
                for (x, y) in [(100, 10), (540, 300), (1015, 590), (540, 1), (540, 599)] {
                    let on = p.seen().find(|n| p.rect(*n).contains(x, y));
                    let Some(n) = on else { continue };
                    let r = p.rect(n);
                    let here = |t: &&Tile| {
                        let a = t.key.area;
                        t.key.page == n && t.key.scale == p.scale && (a.x0..a.x1).contains(&(x - r.x)) && (a.y0..a.y1).contains(&(y - r.y))
                    };
                    assert_eq!(p.tiles.iter().filter(here).count(), 1, "pagina {n}, punto {x},{y}, ingrandimento {zoom}");
                }
            }
        }
    }

    #[test]
    fn zooming_keeps_the_point_under_the_finger() {
        let mut p = pages(5);
        let d = &mut Bands::ALL.clone();
        p.turn(2, d);
        p.go(p.x, p.y + 300, d);
        let before = p.spot(700, 200);
        p.set_zoom(2.0, (700, 200), d);
        let after = p.spot(700, 200);
        assert_eq!(before.page, after.page);
        assert!((before.x - after.x).abs() < 1.0 && (before.y - after.y).abs() < 1.0, "{before:?} {after:?}");
        let place = p.place();
        let mut q = pages(5);
        q.set_zoom(2.0, (0, 0), d);
        q.jump(place, d);
        assert!((q.y - p.y).abs() <= 1);
    }

    #[test]
    fn steps_go_up_and_come_back() {
        let mut p = pages(3);
        let d = &mut Bands::ALL.clone();
        let mut seen = vec![];
        for up in [true, true, true, true, true, true, false, false, false, false, false, false, false] {
            p.step(up, d);
            seen.push((p.zoom() * 100.0) as i32);
        }
        assert_eq!(seen[..6], [125, 150, 200, 300, 450, 450]);
        assert_eq!(seen[6..11], [300, 200, 150, 125, 100]);
        assert_eq!(seen[11], seen[12]);
        assert!(seen[11] < 60, "in fondo c'è la pagina intera: {}", seen[11]);
    }

    #[test]
    fn a_fling_runs_and_stops() {
        let mut p = pages(40);
        let d = &mut Bands::ALL.clone();
        p.touch(Gesture::Down { x: 500, y: 500 }, 0, d);
        for i in 1..=10 {
            p.touch(Gesture::Move { x: 500, y: 500 - 30 * i }, i as u64 * 10_000, d);
        }
        p.touch(Gesture::Up, 105_000, d);
        assert!(p.gliding());
        let mut t = 105_000;
        while p.gliding() {
            t += 8_000;
            p.tick(t, d);
            assert!(t < 10_000_000, "non si ferma");
        }
        assert!(p.y > 800, "{}", p.y);
    }

    #[test]
    fn small_documents_sit_in_the_middle() {
        let p = Pages::new(vec![(800.0, 200.0)], 5 << 20);
        let r = p.rect(0);
        assert!((r.y - (600 - r.bottom())).abs() <= 1 && r.x - VIEW.x == 1024 - r.right(), "{r:?}");
        assert_eq!(p.page(), 0);
    }
}
