//! I disegni di Rustis, tutti fatti all'avvio: lo sfondo intero con i pannelli, i blocchi lucidi in tre grandezze, il logo.
//! Nel quadro si copiano e basta.

use crate::game::{COLS, HIDDEN, ROWS};
use alloc::{vec, vec::Vec};
use libm::expf;
use rusty_fx::math::{floorf, sqrtf};
use rusty_fx::{Mask, Picture, Writer, color::hex, dithered, hash};

pub const W: usize = 1024;
pub const H: usize = 600;
pub const CELL: i32 = 24;
pub const BOARD_W: i32 = CELL * COLS as i32;
pub const BOARD_H: i32 = CELL * (ROWS - HIDDEN) as i32;
pub const BOARD_X: i32 = (W as i32 - BOARD_W) / 2;
pub const BOARD_Y: i32 = 16;
/// I due pannelli ai lati.
pub const LEFT: Rect = Rect { x: 56, y: BOARD_Y, w: 270, h: BOARD_H };
pub const RIGHT: Rect = Rect { x: W as i32 - 56 - 270, y: BOARD_Y, w: 270, h: BOARD_H };
/// La barra in fondo, sotto a tutto, larga come una barra spaziatrice: fa cadere il pezzo.
pub const BAR: Rect = Rect { x: LEFT.x, y: BOARD_Y + BOARD_H + 18, w: RIGHT.x + RIGHT.w - LEFT.x, h: 64 };
/// Dove sta il pezzo da parte: toccarlo lo scambia.
pub const HOLD: Rect = Rect { x: LEFT.x + 16, y: LEFT.y + 40, w: LEFT.w - 32, h: 96 };
pub const NEXT: Rect = Rect { x: RIGHT.x + 16, y: RIGHT.y + 40, w: RIGHT.w - 32, h: 262 };
/// Il tasto della pausa, in alto nel pannello di destra.
pub const PAUSE: Rect = Rect { x: RIGHT.x + RIGHT.w - 104, y: RIGHT.y + 8, w: 92, h: 30 };
/// Il tasto per tornare al tablet, a gioco fermo: lo stesso in tutti i giochi.
pub const EXIT: Rect = {
    let a = rusty_fx::exit::AREA;
    Rect { x: a.x, y: a.y, w: a.w, h: a.h }
};
/// Dove stanno i numeri: punti, livello e righe a sinistra, il record a destra sotto i prossimi (la riga di base
/// dell'etichetta). Sotto, i tasti.
pub const STATS: [(i32, i32); 4] = [(LEFT.x + 16, 166), (LEFT.x + 16, 240), (LEFT.x + 146, 240), (RIGHT.x + 16, 330)];

/// I tasti a schermo: tre tondi per lato, e la barra in fondo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Left,
    Right,
    SpinLeft,
    SpinRight,
    /// Scende veloce finché lo si tiene.
    Down,
    /// Cade tutto d'un colpo: la barra.
    Drop,
}

/// Raggio dei tasti tondi.
pub const KEY_R: i32 = 36;
/// Le due righe di tasti tondi, in fondo ai pannelli.
const LOW: i32 = BOARD_Y + BOARD_H - 52;
const HIGH: i32 = LOW - 84;
/// Il centro di ogni tasto tondo e che cosa fa. Sotto, da tutte e due le parti: sinistra, scende veloce, destra; sopra al
/// tasto che sposta verso l'esterno, quello che gira dalla stessa parte.
pub const KEYS: [(i32, i32, Key); 8] = [
    (LEFT.x + 50, LOW, Key::Left),
    (LEFT.x + 135, LOW, Key::Down),
    (LEFT.x + 220, LOW, Key::Right),
    (LEFT.x + 50, HIGH, Key::SpinLeft),
    (RIGHT.x + 50, LOW, Key::Left),
    (RIGHT.x + 135, LOW, Key::Down),
    (RIGHT.x + 220, LOW, Key::Right),
    (RIGHT.x + 220, HIGH, Key::SpinRight),
];
/// Quanti tasti in tutto: i tondi, e la barra per ultima.
pub const KEY_COUNT: usize = KEYS.len() + 1;

/// Che cosa fa il tasto numero `i`.
pub fn key_of(i: usize) -> Key {
    if i < KEYS.len() { KEYS[i].2 } else { Key::Drop }
}

/// Il tasto sotto il punto, con un po' di margine: il pollice non è preciso.
pub fn key_at(x: i32, y: i32) -> Option<usize> {
    let round = KEYS.iter().position(|&(kx, ky, _)| (x - kx) * (x - kx) + (y - ky) * (y - ky) <= (KEY_R + 10) * (KEY_R + 10));
    let bar = Rect { x: BAR.x - 8, y: BAR.y - 8, w: BAR.w + 16, h: BAR.h + 16 };
    round.or(bar.contains(x, y).then_some(KEYS.len()))
}

/// Le tinte dei sette pezzi, nell'ordine di [`crate::game::KINDS`], e il grigio della fine.
pub const TINTS: [u32; 8] = [0x2CD8F0, 0xFFC93C, 0xB06CFF, 0x52E07E, 0xFF4560, 0x3E86FF, 0xFF7A1F, 0x6E7486];
pub const ACCENT: u32 = 0xFF7A1F;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Distanza con segno da un riquadro arrotondato: negativa dentro.
fn rounded(x: f32, y: f32, r: &Rect, corner: f32) -> f32 {
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    let (hx, hy) = (r.w as f32 / 2.0 - corner, r.h as f32 / 2.0 - corner);
    let (qx, qy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
    sqrtf(qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)) + qx.max(qy).min(0.0) - corner
}

fn rgbf(c: u32) -> (f32, f32, f32) {
    ((c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32)
}

/// Le parole che stanno nello sfondo.
pub struct Labels {
    pub hold: &'static str,
    pub next: &'static str,
    pub stats: [&'static str; 4],
    pub pause: &'static str,
}

pub const ITALIAN: Labels = Labels { hold: "DA PARTE", next: "PROSSIMI", stats: ["PUNTI", "LIVELLO", "RIGHE", "RECORD"], pause: "Pausa" };
pub const ENGLISH: Labels = Labels { hold: "HOLD", next: "NEXT", stats: ["SCORE", "LEVEL", "LINES", "BEST"], pause: "Pause" };

/// Lo sfondo intero: cielo, bagliori, griglia, pannelli di vetro, pozzo, scritte fisse.
fn backdrop(words: &Labels, writer: &mut Writer) -> Vec<u16> {
    let mut px = vec![0u16; W * H];
    let board = Rect { x: BOARD_X - 6, y: BOARD_Y - 6, w: BOARD_W + 12, h: BOARD_H + 12 };
    let glows: [(f32, f32, f32, u32, f32); 4] =
        [(150.0, 560.0, 300.0, 0xFF6A1A, 0.55), (900.0, 60.0, 330.0, 0x1AB8C8, 0.42), (520.0, 300.0, 420.0, 0x6A2CC8, 0.22), (1000.0, 560.0, 200.0, 0xC8285A, 0.3)];
    let horizon = 360.0;
    for y in 0..H {
        for x in 0..W {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let t = fy / H as f32;
            // Il cielo: blu notte in alto, viola in basso.
            let (mut r, mut g, mut b) = (10.0 + 22.0 * t, 10.0 + 4.0 * t, 30.0 + 18.0 * t);
            for &(gx, gy, gr, c, k) in &glows {
                let d2 = ((fx - gx) * (fx - gx) + (fy - gy) * (fy - gy)) / (gr * gr);
                let e = k * expf(-d2 * 2.2);
                let (cr, cg, cb) = rgbf(c);
                (r, g, b) = (r + cr * e, g + cg * e, b + cb * e);
            }
            // Una griglia in prospettiva sotto l'orizzonte, che sfuma lontano.
            if fy > horizon {
                let rows = H as f32 - horizon;
                let depth = ((fy - horizon) / rows).max(0.01);
                let z = 1.0 / depth;
                // Colonne ogni 64 punti vicino, righe ogni quarto di profondità; lo spessore è sempre di un punto.
                let focal = 64.0;
                let wx = (fx - W as f32 / 2.0) * z / focal;
                let line_x = 1.0 - ((wx - rusty_math::roundf(wx)).abs() * focal / z).min(1.0);
                let wz = z * 4.0;
                let line_z = 1.0 - ((wz - rusty_math::roundf(wz)).abs() / (4.0 * z * z / rows)).min(1.0);
                let k = (line_x + line_z).min(1.0) * depth * depth * 0.9;
                (r, g, b) = (r + 255.0 * k * 0.55, g + 110.0 * k * 0.55, b + 60.0 * k * 0.55);
            }
            // Polvere di stelle.
            let h = hash(x as u32, y as u32);
            if h % 1400 == 0 && fy < horizon {
                let s = 60.0 + (h >> 20 & 127) as f32;
                (r, g, b) = (r + s, g + s, b + s * 1.1);
            }
            // Angoli più scuri.
            let (vx, vy) = (fx / W as f32 - 0.5, fy / H as f32 - 0.5);
            let v = 1.0 - (vx * vx + vy * vy) * 1.3;
            (r, g, b) = (r * v, g * v, b * v);
            // Pannelli di vetro: scuriscono, tingono, e hanno un filo di luce sul bordo.
            for p in [&LEFT, &RIGHT] {
                let d = rounded(fx, fy, p, 18.0);
                if d < 0.0 {
                    (r, g, b) = (r * 0.42 + 12.0, g * 0.42 + 14.0, b * 0.42 + 26.0);
                    let top = 1.0 - ((fy - p.y as f32) / 120.0).clamp(0.0, 1.0);
                    (r, g, b) = (r + 10.0 * top, g + 12.0 * top, b + 18.0 * top);
                }
                let edge = (1.0 - (d + 0.5).abs()).clamp(0.0, 1.0);
                let light = 0.10 + 0.22 * (1.0 - ((fy - p.y as f32) / p.h as f32).clamp(0.0, 1.0));
                (r, g, b) = (r + 255.0 * edge * light, g + 255.0 * edge * light, b + 255.0 * edge * light);
            }
            // Il pozzo: quasi nero, con un alone arancio intorno.
            let d = rounded(fx, fy, &board, 10.0);
            if d < 0.0 {
                let inner = Rect { x: BOARD_X, y: BOARD_Y, w: BOARD_W, h: BOARD_H };
                (r, g, b) = (r * 0.18 + 6.0, g * 0.18 + 6.0, b * 0.18 + 12.0);
                if inner.contains(x as i32, y as i32) {
                    let (cx, cy) = ((x as i32 - BOARD_X) % CELL, (y as i32 - BOARD_Y) % CELL);
                    // Un puntino a ogni incrocio e righe appena visibili.
                    let cross = (cx == 0 || cx == CELL - 1) && (cy == 0 || cy == CELL - 1);
                    let grid = cx == 0 || cy == 0;
                    let k = if cross { 26.0 } else if grid { 7.0 } else { 0.0 };
                    (r, g, b) = (r + k, g + k, b + k * 1.4);
                }
            } else {
                let e = expf(-d / 9.0) * 0.55;
                (r, g, b) = (r + 255.0 * e, g + 110.0 * e, b + 40.0 * e);
            }
            let rim = (1.4 - (d + 1.0).abs()).clamp(0.0, 1.0);
            (r, g, b) = (r + 255.0 * rim * 0.8, g + 150.0 * rim * 0.8, b + 80.0 * rim * 0.8);
            px[y * W + x] = dithered(r, g, b, x, y);
        }
    }
    // Le scritte fisse dei pannelli.
    let mut put = |m: &Mask, x: i32, y: i32, c: u16| m.paint(&mut px, W, 0, x, y, |_| c);
    let dim = hex(0x8C93B8);
    put(&writer.text(19, true, 2, words.hold), HOLD.x, LEFT.y + 10, dim);
    put(&writer.text(19, true, 2, words.next), NEXT.x, RIGHT.y + 10, dim);
    for (i, s) in words.stats.iter().enumerate() {
        put(&writer.text(17, true, 2, s), STATS[i].0, STATS[i].1, dim);
    }
    let word = writer.text(18, true, 1, words.pause);
    // Il tasto della pausa: due sbarre e la parola.
    glass(&mut px, &PAUSE, 12.0, 0x2A2F52, 0.0);
    let x0 = PAUSE.x + (PAUSE.w - 16 - word.w as i32) / 2;
    for bar in [x0, x0 + 7] {
        for y in PAUSE.y + 9..PAUSE.y + 21 {
            for x in bar..bar + 4 {
                px[y as usize * W + x as usize] = hex(0xE8EAF6);
            }
        }
    }
    word.paint(&mut px, W, 0, x0 + 16, PAUSE.y + (PAUSE.h - word.h as i32) / 2, |_| hex(0xE8EAF6));
    // I tasti tondi.
    let bar = (BAR.x + BAR.w / 2, BAR.y + BAR.h / 2, Key::Drop);
    for &(kx, ky, key) in KEYS.iter().chain([&bar]) {
        let drop = key == Key::Drop;
        let r = if drop { BAR } else { Rect { x: kx - KEY_R, y: ky - KEY_R, w: 2 * KEY_R, h: 2 * KEY_R } };
        let tint = match key {
            Key::Drop => 0x5A2A18,
            Key::Down => 0x3A2C46,
            _ => 0x262B4A,
        };
        glass(&mut px, &r, if drop { BAR.h as f32 / 2.0 } else { KEY_R as f32 }, tint, if drop { 0.5 } else { 0.25 });
        let ink = if drop { (255.0, 196.0, 150.0) } else { (232.0, 234.0, 246.0) };
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let d = icon(key, x as f32 + 0.5 - kx as f32, y as f32 + 0.5 - ky as f32);
                let a = (0.5 - d).clamp(0.0, 1.0);
                if a > 0.0 {
                    let i = y as usize * W + x as usize;
                    px[i] = rusty_fx::color::mix(px[i], dithered(ink.0, ink.1, ink.2, x as usize, y as usize), (a * 32.0) as u32);
                }
            }
        }
    }
    px
}

/// Un vetro arrotondato più chiaro di ciò che c'è sotto, col bordo di luce; `glow` lo accende un po' dall'interno.
fn glass(px: &mut [u16], r: &Rect, corner: f32, tint: u32, glow: f32) {
    for y in r.y - 2..r.y + r.h + 2 {
        for x in r.x - 2..r.x + r.w + 2 {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = rounded(fx, fy, r, corner);
            let i = y as usize * W + x as usize;
            if d < 0.0 {
                let top = 1.0 - (fy - r.y as f32) / r.h as f32;
                let (tr, tg, tb) = rgbf(tint);
                let k = 0.75 + 0.5 * top + glow * (1.0 + d / r.h as f32 * 2.0).max(0.0);
                px[i] = rusty_fx::color::mix(px[i], dithered(tr * k, tg * k, tb * k, x as usize, y as usize), 26);
            }
            let edge = (1.0 - (d + 0.6).abs()).clamp(0.0, 1.0);
            if edge > 0.0 {
                let light = 0.25 + 0.5 * (1.0 - ((fy - r.y as f32) / r.h as f32).clamp(0.0, 1.0));
                px[i] = rusty_fx::color::mix(px[i], 0xFFFF, (edge * light * 32.0) as u32);
            }
        }
    }
}

fn segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py, dx, dy) = (p.0 - a.0, p.1 - a.1, b.0 - a.0, b.1 - a.1);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    sqrtf((px - t * dx) * (px - t * dx) + (py - t * dy) * (py - t * dy))
}

/// Distanza dal disegno del tasto, col centro in (0, 0): negativa dentro.
fn icon(key: Key, x: f32, y: f32) -> f32 {
    let pen = 3.2;
    match key {
        Key::Left | Key::Right => {
            let x = if key == Key::Right { -x } else { x };
            segment((x, y), (7.0, -14.0), (-7.0, 0.0)).min(segment((x, y), (-7.0, 0.0), (7.0, 14.0))) - pen
        }
        Key::SpinLeft | Key::SpinRight => {
            let x = if key == Key::SpinRight { -x } else { x };
            // Un cerchio aperto in alto a sinistra; la punta, in cima, va verso l'apertura.
            let (r, ang) = (sqrtf(x * x + y * y), libm::atan2f(y, x));
            let gap = -2.36;
            let (pi, tau) = (core::f32::consts::PI, core::f32::consts::TAU);
            let v = ang - gap + pi;
            let off = v - tau * floorf(v / tau) - pi;
            let ring = if off.abs() > 0.6 { (r - 13.0).abs() } else { f32::MAX };
            let end = gap + 0.6;
            let (c, s) = (rusty_fx::math::cosf(end), rusty_fx::math::sinf(end));
            let tangent = (s, -c);
            let tip = (13.0 * c + 4.0 * tangent.0, 13.0 * s + 4.0 * tangent.1);
            let barb = |turn: f32| {
                let (bc, bs) = (rusty_fx::math::cosf(turn), rusty_fx::math::sinf(turn));
                let back = (-tangent.0 * bc + tangent.1 * bs, -tangent.0 * bs - tangent.1 * bc);
                segment((x, y), tip, (tip.0 + 10.0 * back.0, tip.1 + 10.0 * back.1))
            };
            ring.min(barb(0.75)).min(barb(-0.75)) - pen
        }
        Key::Down => {
            // Due punte verso il basso: scende, ma non cade tutto.
            let tip = |y0: f32| segment((x, y), (-10.0, y0 - 6.0), (0.0, y0 + 4.0)).min(segment((x, y), (10.0, y0 - 6.0), (0.0, y0 + 4.0)));
            tip(-6.0).min(tip(6.0)) - pen
        }
        Key::Drop => {
            let stem = segment((x, y), (0.0, -15.0), (0.0, 6.0));
            let head = segment((x, y), (-10.0, -3.0), (0.0, 7.0)).min(segment((x, y), (10.0, -3.0), (0.0, 7.0)));
            let bar = segment((x, y), (-13.0, 15.0), (13.0, 15.0));
            stem.min(head).min(bar) - pen
        }
    }
}

/// Un blocco lucido di lato `side`, nella tinta `c`: smussi chiari in alto a sinistra, scuri in basso a destra, un riflesso.
fn block(side: usize, c: u32) -> Picture {
    let mut p = Picture::new(side, side);
    let (cr, cg, cb) = rgbf(c);
    let s = side as f32;
    let r = Rect { x: 0, y: 0, w: side as i32, h: side as i32 };
    let corner = s * 0.18;
    let bevel = (s * 0.11).max(2.0);
    for y in 0..side {
        for x in 0..side {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = rounded(fx, fy, &Rect { x: 1, y: 1, w: r.w - 2, h: r.h - 2 }, corner);
            let cover = (0.5 - d).clamp(0.0, 1.0);
            if cover == 0.0 {
                continue;
            }
            // Il fronte: più chiaro in alto.
            let mut k = 1.12 - 0.3 * fy / s;
            let inside = -d;
            if inside < bevel {
                // Lo smusso: chiaro sopra e a sinistra, scuro sotto e a destra.
                let (u, v) = (fx / s - 0.5, fy / s - 0.5);
                let light = if -u - v > 0.0 { 1.45 } else { 0.62 };
                let edge = 1.0 - inside / bevel;
                k = k * (1.0 - edge) + light * edge;
            }
            let (mut rr, mut gg, mut bb) = (cr * k, cg * k, cb * k);
            // Il riflesso: un'ellisse chiara nella metà alta.
            let (ex, ey) = ((fx - s * 0.42) / (s * 0.36), (fy - s * 0.3) / (s * 0.17));
            let shine = (1.0 - (ex * ex + ey * ey)).clamp(0.0, 1.0) * 0.38;
            (rr, gg, bb) = (rr + (255.0 - rr) * shine, gg + (255.0 - gg) * shine, bb + (255.0 - bb) * shine);
            // Il filo scuro del bordo.
            if inside < 1.0 {
                (rr, gg, bb) = (rr * 0.55, gg * 0.55, bb * 0.55);
            }
            p.px[y * side + x] = dithered(rr, gg, bb, x, y);
            p.alpha[y * side + x] = (cover * 32.0 + 0.5) as u8;
        }
    }
    p
}

/// Il fantasma: dove cadrà il pezzo. Un bordo nella tinta e un velo appena visibile.
fn ghost(side: usize, c: u32) -> Picture {
    let mut p = Picture::new(side, side);
    let (cr, cg, cb) = rgbf(c);
    let r = Rect { x: 2, y: 2, w: side as i32 - 4, h: side as i32 - 4 };
    for y in 0..side {
        for x in 0..side {
            let d = rounded(x as f32 + 0.5, y as f32 + 0.5, &r, 4.0);
            let edge = (1.0 - (d + 1.0).abs() / 1.2).clamp(0.0, 1.0);
            let fill = if d < 0.0 { 0.16 } else { 0.0 };
            let a = edge.max(fill) * if edge > fill { 0.8 } else { 1.0 };
            p.px[y * side + x] = dithered(cr, cg, cb, x, y);
            p.alpha[y * side + x] = (a * 32.0) as u8;
        }
    }
    p
}

/// Tutti i disegni.
pub struct Art {
    pub back: Vec<u16>,
    /// Blocchi del pozzo, delle anteprime e del pezzo da parte, per tinta.
    pub big: Vec<Picture>,
    pub mid: Vec<Picture>,
    pub small: Vec<Picture>,
    pub ghost: Vec<Picture>,
    /// L'alone dietro il pezzo che cade.
    pub halo: Mask,
    pub logo: Mask,
    pub logo_glow: Mask,
    /// La luce di un tasto sotto il dito.
    pub key_glow: Mask,
    /// La luce della barra sotto il dito.
    pub bar_glow: Mask,
    /// Il tasto per uscire, uguale in tutti i giochi.
    pub exit: rusty_fx::Exit,
    pub tints: [u16; 8],
}

pub const MID: i32 = 22;
pub const SMALL: i32 = 17;

impl Art {
    pub fn new(english: bool, writer: &mut Writer) -> Self {
        let words = if english { &ENGLISH } else { &ITALIAN };
        // Prima il pezzo grande, finché la memoria è tutta libera e in un blocco solo.
        let back = backdrop(words, writer);
        let set = |side: usize, f: fn(usize, u32) -> Picture| TINTS.iter().map(|&c| f(side, c)).collect::<Vec<_>>();
        let square = Mask::shape(CELL as usize, CELL as usize, |_, _| 1.0);
        let logo = writer.text(112, true, 4, "RUSTIS");
        let logo_glow = logo.padded(28).blur(10).boost(1.6);
        Self {
            back,
            big: set(CELL as usize, block),
            mid: set(MID as usize, block),
            small: set(SMALL as usize, block),
            ghost: set(CELL as usize, ghost),
            halo: square.padded(12).blur(5),
            logo,
            logo_glow,
            key_glow: Mask::shape(2 * KEY_R as usize, 2 * KEY_R as usize, |x, y| {
                let (dx, dy) = (x - KEY_R as f32, y - KEY_R as f32);
                KEY_R as f32 - sqrtf(dx * dx + dy * dy)
            })
            .padded(16)
            .blur(7)
            .boost(1.2),
            bar_glow: Mask::shape(BAR.w as usize, BAR.h as usize, |x, y| {
                -rounded(x, y, &Rect { x: 0, y: 0, w: BAR.w, h: BAR.h }, BAR.h as f32 / 2.0)
            })
            .padded(16)
            .blur(7)
            .boost(1.2),
            exit: rusty_fx::Exit::new(if english { "Exit" } else { "Esci" }, writer),
            tints: TINTS.map(hex),
        }
    }
}
