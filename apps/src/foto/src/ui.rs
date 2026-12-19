//! Ciò che le schermate di Foto hanno in comune: misure, forme lisce, icone, tasti di vetro, il fondo e il dito.

use alloc::{vec, vec::Vec};
use libm::atan2f;
use rusty_math::sqrtf;
use rusty_fx::{Picture as Sprite, color, dithered};
use rusty_sdk::{TouchState, now};

pub const W: usize = 1024;
pub const H: usize = 600;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// Le righe che tocca, con un margine.
    pub fn rows(&self, more: i32) -> (i32, i32) {
        (self.y - more, self.y + self.h + more)
    }
}

/// Distanza con segno da un rettangolo dagli spigoli tondi: negativa dentro.
pub fn rounded(x: f32, y: f32, r: &Rect, corner: f32) -> f32 {
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    let (qx, qy) = ((x - cx).abs() - (r.w as f32 / 2.0 - corner), (y - cy).abs() - (r.h as f32 / 2.0 - corner));
    sqrtf(qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)) + qx.max(qy).min(0.0) - corner
}

/// Distanza da un segmento.
pub fn segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py, dx, dy) = (p.0 - a.0, p.1 - a.1, b.0 - a.0, b.1 - a.1);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    sqrtf((px - t * dx) * (px - t * dx) + (py - t * dy) * (py - t * dy))
}

/// Distanza con segno da un poligono convesso, negativa dentro: basta per triangoli e frecce.
pub fn convex(p: (f32, f32), pts: &[(f32, f32)]) -> f32 {
    let n = pts.len();
    let area: f32 = (0..n).map(|i| pts[i].0 * pts[(i + 1) % n].1 - pts[(i + 1) % n].0 * pts[i].1).sum();
    let sign = if area > 0.0 { -1.0 } else { 1.0 };
    (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            sign * ((p.0 - a.0) * ey - (p.1 - a.1) * ex) / sqrtf(ex * ex + ey * ey)
        })
        .fold(f32::MIN, f32::max)
}

/// Copertura di un punto a distanza `d` (negativa dentro) dal bordo.
pub fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// Mette sopra `px[i]` il colore `c` quanto `d` copre il punto.
pub fn ink(px: &mut [u16], i: usize, d: f32, c: u16, strength: f32) {
    let a = (cover(d) * strength * 32.0) as u32;
    if a > 0 {
        px[i] = color::mix(px[i], c, a);
    }
}

/// Ciò che il quadro non tocca mai: lavori in corso e file aperti, che usa solo il primo filo. Così chi li contiene si può
/// dare da disegnare anche al secondo.
pub struct Only<T>(pub T);

// SAFETY: nessun `paint` legge dentro un `Only`: lo fa solo il primo filo, fuori dal quadro.
unsafe impl<T> Sync for Only<T> {}

pub const WHITE: u16 = 0xFFFF;
pub const ACCENT: u32 = 0xFFB347;
pub const RED: u32 = 0xFF3B30;
pub const SOFT: u16 = color::rgb(196, 200, 216);
pub const DIM: u16 = color::rgb(128, 132, 150);

/// Il fondo comune: grafite che si scurisce verso il basso, con una luce larga in alto.
pub fn backdrop() -> Vec<u16> {
    let mut px = vec![0u16; W * H];
    for y in 0..H {
        let t = y as f32 / H as f32;
        for x in 0..W {
            let (dx, dy) = ((x as f32 - W as f32 / 2.0) / W as f32, (y as f32 + 120.0) / H as f32);
            let glow = (1.0 - sqrtf(dx * dx * 1.4 + dy * dy) * 1.2).max(0.0);
            let base = 20.0 - 13.0 * t;
            px[y * W + x] = dithered(base + glow * 16.0, base + 1.0 + glow * 17.0, base + 7.0 + glow * 24.0, x, y);
        }
    }
    px
}

/// Le icone, disegnate come forme lisce.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Back,
    Trash,
    Play,
    Pause,
    Camera,
    Film,
    Replay,
    Timer,
}

/// Distanza con segno da un rettangolo di centro `(cx, cy)`, mezzi lati `hw` e `hh`, spigoli di raggio `r`.
fn boxd(u: f32, v: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let (qx, qy) = ((u - cx).abs() - (hw - r), (v - cy).abs() - (hh - r));
    sqrtf(qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Distanza con segno dall'icona, con `(u, v)` attorno al centro e il lato utile 2 (da -1 a 1).
fn icon_distance(icon: Icon, u: f32, v: f32) -> f32 {
    let p = (u, v);
    let stroke = |d: f32, w: f32| d - w;
    match icon {
        Icon::Back => stroke(segment(p, (0.25, -0.55), (-0.3, 0.0)).min(segment(p, (-0.3, 0.0), (0.25, 0.55))), 0.11),
        Icon::Trash => {
            let body = boxd(u, v, 0.0, 0.22, 0.46, 0.54, 0.08);
            let hollow = boxd(u, v, 0.0, 0.2, 0.28, 0.38, 0.02);
            let lid = stroke(segment(p, (-0.62, -0.5), (0.62, -0.5)), 0.09);
            let handle = stroke(segment(p, (-0.2, -0.66), (0.2, -0.66)), 0.08);
            let lines = stroke(segment(p, (0.0, -0.05), (0.0, 0.48)), 0.06);
            body.max(-hollow).min(lid).min(handle).min(lines)
        }
        Icon::Play => convex(p, &[(-0.38, -0.62), (0.62, 0.0), (-0.38, 0.62)]) - 0.04,
        Icon::Pause => {
            let bar = |cx: f32| boxd(u, v, cx, 0.0, 0.17, 0.6, 0.06);
            bar(-0.3).min(bar(0.3))
        }
        Icon::Camera => {
            let body = boxd(u, v, 0.0, 0.12, 0.72, 0.42, 0.12).min(boxd(u, v, 0.0, -0.36, 0.24, 0.14, 0.05));
            let r = sqrtf(u * u + (v - 0.12) * (v - 0.12));
            // Il corpo bucato dall'obiettivo, e dentro l'obiettivo una lente.
            body.max(-(r - 0.36)).min(r - 0.2)
        }
        Icon::Film => {
            let body = boxd(u, v, -0.14, 0.0, 0.58, 0.48, 0.12);
            let lens = convex(p, &[(0.42, -0.08), (0.84, -0.38), (0.84, 0.38), (0.42, 0.08)]) - 0.03;
            body.min(lens)
        }
        Icon::Replay => {
            let r = sqrtf(u * u + v * v);
            let a = atan2f(v, u);
            let ring = (r - 0.5).abs() - 0.1;
            // Un giro quasi intero: aperto in alto a destra, dove sta la punta.
            let open = if a > -1.45 && a < -0.35 { 1.0 } else { -1.0 };
            let arc = ring.max(open * 0.2);
            let head = convex(p, &[(0.08, -0.82), (0.5, -0.5), (0.06, -0.2)]);
            arc.min(head)
        }
        Icon::Timer => {
            let r = sqrtf(u * u + (v - 0.08) * (v - 0.08));
            let ring = (r - 0.56).abs() - 0.09;
            let hand = stroke(segment(p, (0.0, 0.08), (0.0, -0.3)), 0.08).min(stroke(segment(p, (0.0, 0.08), (0.24, 0.2)), 0.08));
            let knob = stroke(segment(p, (-0.16, -0.78), (0.16, -0.78)), 0.08);
            ring.min(hand).min(knob)
        }
    }
}

/// L'icona sola, `side` × `side`, bianca e opaca dove c'è.
pub fn icon(icon: Icon, side: usize) -> Sprite {
    let mut s = Sprite::new(side, side);
    let half = side as f32 / 2.0;
    for y in 0..side {
        for x in 0..side {
            let (u, v) = ((x as f32 + 0.5 - half) / half, (y as f32 + 0.5 - half) / half);
            let d = icon_distance(icon, u, v) * half;
            let i = y * side + x;
            s.px[i] = WHITE;
            s.alpha[i] = (cover(d) * 32.0) as u8;
        }
    }
    s
}

/// Un tasto tondo di vetro scuro, raggio `r`, con l'icona dentro: sta bene sopra qualunque cosa.
pub fn button(kind: Icon, r: i32, tint: Option<u16>) -> Sprite {
    let side = (2 * r + 4) as usize;
    let mut s = Sprite::new(side, side);
    let c = side as f32 / 2.0;
    let glyph = r as f32 * 0.5;
    for y in 0..side {
        for x in 0..side {
            let (fx, fy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let d = sqrtf(fx * fx + fy * fy) - r as f32;
            let i = y * side + x;
            let top = 1.0 - (fy / r as f32 + 1.0) / 2.0;
            let glass = tint.unwrap_or(color::rgb((26.0 + 14.0 * top) as u8, (28.0 + 14.0 * top) as u8, (38.0 + 16.0 * top) as u8));
            let rim = cover(d.abs() - 0.7) * 0.55;
            let g = icon_distance(kind, fx / glyph, fy / glyph) * glyph;
            let mark = cover(g);
            let body = cover(d);
            let mut px = glass;
            px = color::mix(px, color::rgb(150, 156, 180), (rim * 32.0) as u32);
            px = color::mix(px, WHITE, (mark * 32.0) as u32);
            s.px[i] = px;
            let a = (body * 0.78).max(rim).max(mark * body);
            s.alpha[i] = (a * 32.0) as u8;
        }
    }
    s
}

/// Mette un'immagine `w` × `h` in un rettangolo, rimpicciolita o ingrandita, tagliando ciò che esce (come una
/// copertina). Solo le righe della fascia.
pub fn cover_blit(rows: &mut [u16], y0: usize, pixels: &[u16], w: usize, h: usize, to: &Rect, corner: f32) {
    let n = rows.len() / W;
    if w == 0 || h == 0 || to.w <= 0 || to.h <= 0 {
        return;
    }
    // Quanto ingrandire perché copra tutto.
    let k = (to.w as f32 / w as f32).max(to.h as f32 / h as f32);
    let (sw, sh) = (to.w as f32 / k, to.h as f32 / k);
    let (ox, oy) = ((w as f32 - sw) / 2.0, (h as f32 - sh) / 2.0);
    let step = ((1.0 / k) * 65536.0) as u32;
    let x_from = to.x.max(0);
    let x_to = (to.x + to.w).min(W as i32);
    for y in to.y.max(y0 as i32)..(to.y + to.h).min((y0 + n) as i32) {
        let sy = ((oy + (y - to.y) as f32 / k) as usize).min(h - 1);
        let src = &pixels[sy * w..][..w];
        let row = &mut rows[(y as usize - y0) * W..][..W];
        let mut u = ((ox + (x_from - to.x) as f32 / k) * 65536.0) as u32;
        let edge = corner > 0.0 && (y - to.y < corner as i32 || to.y + to.h - y <= corner as i32);
        for x in x_from..x_to {
            let p = src[((u >> 16) as usize).min(w - 1)];
            if edge {
                let d = rounded(x as f32 + 0.5, y as f32 + 0.5, to, corner);
                let a = (cover(d) * 32.0) as u32;
                row[x as usize] = color::mix(row[x as usize], p, a);
            } else {
                row[x as usize] = p;
            }
            u += step;
        }
    }
}

/// Scurisce un rettangolo verso il bordo `top` (o il fondo): per leggere bianco sopra una foto.
pub fn shade(rows: &mut [u16], y0: usize, from: i32, to: i32, top: bool, most: u32) {
    let n = rows.len() / W;
    let span = (to - from).max(1);
    for y in from.max(y0 as i32)..to.min((y0 + n) as i32) {
        let t = (y - from) as f32 / span as f32;
        let k = if top { 1.0 - t } else { t };
        let a = (k * k * most as f32) as u32;
        if a == 0 {
            continue;
        }
        for p in &mut rows[(y as usize - y0) * W..][..W] {
            *p = color::mix(*p, 0, a);
        }
    }
}

/// Ciò che fa un dito.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gesture {
    /// Toccato e lasciato senza muoversi.
    Tap { x: i32, y: i32 },
    /// Due tocchi vicini in poco tempo.
    DoubleTap { x: i32, y: i32 },
    /// Si appoggia: dove.
    Down { x: i32, y: i32 },
    /// Si muove: di quanto dall'ultima volta, e dove è adesso.
    Drag { dx: f32, dy: f32, x: i32, y: i32 },
    /// Si stacca dopo essersi mosso: a che velocità, in punti a quadro.
    Release { vx: f32, vy: f32 },
    /// Due dita: di quanto è cambiata la distanza dall'ultima volta, e il punto in mezzo.
    Pinch { ratio: f32, x: f32, y: f32 },
}

/// Segue le dita da un quadro all'altro e dice che cosa fanno.
#[derive(Default)]
pub struct Touch {
    down: Option<(i32, i32, u64)>,
    last: (f32, f32),
    speed: (f32, f32),
    moved: bool,
    two: Option<f32>,
    /// L'ultimo tocco: dove e quando, per il doppio.
    tapped: Option<(i32, i32, u64)>,
    /// Le dita che c'erano quando la schermata è cominciata non contano finché non si staccano.
    pub armed: bool,
}

const SLOP: f32 = 18.0;

impl Touch {
    pub fn read(&mut self, touch: &TouchState, out: &mut Vec<Gesture>) {
        let t = now();
        let pts = touch.active();
        if !self.armed {
            self.armed = pts.is_empty();
            return;
        }
        if pts.len() >= 2 {
            let (a, b) = (pts[0], pts[1]);
            let (dx, dy) = (a.x as f32 - b.x as f32, a.y as f32 - b.y as f32);
            let dist = sqrtf(dx * dx + dy * dy).max(1.0);
            let mid = ((a.x as f32 + b.x as f32) / 2.0, (a.y as f32 + b.y as f32) / 2.0);
            if let Some(before) = self.two {
                out.push(Gesture::Pinch { ratio: dist / before, x: mid.0, y: mid.1 });
                let (mx, my) = (mid.0 - self.last.0, mid.1 - self.last.1);
                if mx != 0.0 || my != 0.0 {
                    out.push(Gesture::Drag { dx: mx, dy: my, x: mid.0 as i32, y: mid.1 as i32 });
                }
            }
            self.two = Some(dist);
            self.last = mid;
            self.moved = true;
            self.speed = (0.0, 0.0);
            return;
        }
        match (pts.first(), self.down) {
            (Some(p), None) => {
                let (x, y) = (p.x as i32, p.y as i32);
                self.down = Some((x, y, t));
                (self.last, self.speed, self.moved, self.two) = ((x as f32, y as f32), (0.0, 0.0), false, None);
                out.push(Gesture::Down { x, y });
            }
            (Some(p), Some((x0, y0, _))) => {
                let (x, y) = (p.x as f32, p.y as f32);
                if self.two.take().is_some() {
                    // Da due dita a una: si riparte da qui, senza salti.
                    self.last = (x, y);
                }
                if !self.moved && ((x - x0 as f32).abs() > SLOP || (y - y0 as f32).abs() > SLOP) {
                    self.moved = true;
                }
                if self.moved {
                    let (dx, dy) = (x - self.last.0, y - self.last.1);
                    self.speed = (self.speed.0 * 0.4 + dx * 0.6, self.speed.1 * 0.4 + dy * 0.6);
                    if dx != 0.0 || dy != 0.0 {
                        out.push(Gesture::Drag { dx, dy, x: x as i32, y: y as i32 });
                    }
                    self.last = (x, y);
                }
            }
            (None, Some((x, y, since))) => {
                self.down = None;
                self.two = None;
                if self.moved {
                    out.push(Gesture::Release { vx: self.speed.0, vy: self.speed.1 });
                } else if t - since < 600_000 {
                    let double = self.tapped.is_some_and(|(px, py, pt)| t - pt < 350_000 && (px - x).abs() < 50 && (py - y).abs() < 50);
                    if double {
                        self.tapped = None;
                        out.push(Gesture::DoubleTap { x, y });
                    } else {
                        self.tapped = Some((x, y, t));
                        out.push(Gesture::Tap { x, y });
                    }
                } else {
                    out.push(Gesture::Release { vx: 0.0, vy: 0.0 });
                }
            }
            (None, None) => {}
        }
    }

    /// Si comincia una schermata nuova: il dito che c'è adesso non vale.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Vicino a un tasto tondo, con un po' di margine per il dito.
pub fn near(x: i32, y: i32, (cx, cy): (i32, i32), r: i32) -> bool {
    let r = r + 14;
    (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r
}

/// Mette uno sprite col centro in `(cx, cy)`.
pub fn put(rows: &mut [u16], y0: usize, s: &Sprite, (cx, cy): (i32, i32)) {
    s.paint(rows, W, y0, cx - s.w as i32 / 2, cy - s.h as i32 / 2);
}
