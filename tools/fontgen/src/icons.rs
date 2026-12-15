//! Le icone, disegnate come distanze da segmenti, archi e riquadri: nessuna immagine altrui.
//! Coordinate in pixel, con l'origine in alto a sinistra di un quadrato di [`SIZE`].

use crate::Image;
use std::f32::consts::PI;

pub const SIZE: usize = 32;
/// Metà dello spessore dei tratti: lo stesso peso visivo del testo da 27,5 px.
const PEN: f32 = 1.45;
/// Campioni per lato di ogni pixel.
const SAMPLES: usize = 16;

type P = (f32, f32);

fn segment(p: P, a: P, b: P) -> f32 {
    let (px, py, dx, dy) = (p.0 - a.0, p.1 - a.1, b.0 - a.0, b.1 - a.1);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - t * dx).hypot(py - t * dy)
}

fn polyline(p: P, points: &[P]) -> f32 {
    points.windows(2).map(|w| segment(p, w[0], w[1])).fold(f32::MAX, f32::min)
}

/// Arco di centro `c` tra due angoli in gradi (senso orario sullo schermo, 0 = destra).
fn arc(p: P, c: P, r: f32, from: f32, to: f32) -> f32 {
    let at = |deg: f32| (c.0 + r * (deg * PI / 180.0).cos(), c.1 + r * (deg * PI / 180.0).sin());
    let a = (p.1 - c.1).atan2(p.0 - c.0) * 180.0 / PI;
    if (a - from).rem_euclid(360.0) <= to - from {
        ((p.0 - c.0).hypot(p.1 - c.1) - r).abs()
    } else {
        let (s, e) = (at(from), at(to));
        (p.0 - s.0).hypot(p.1 - s.1).min((p.0 - e.0).hypot(p.1 - e.1))
    }
}

/// Distanza con segno da un riquadro di centro `c`, semilati `h` e raggio `r`.
fn block(p: P, c: P, h: P, r: f32) -> f32 {
    let q = ((p.0 - c.0).abs() - h.0 + r, (p.1 - c.1).abs() - h.1 + r);
    q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - r
}

fn inside(p: P, poly: &[P]) -> bool {
    let mut odd = false;
    for (i, &(x1, y1)) in poly.iter().enumerate() {
        let (x0, y0) = poly[(i + poly.len() - 1) % poly.len()];
        if (y0 > p.1) != (y1 > p.1) && p.0 < (x1 - x0) * (p.1 - y0) / (y1 - y0) + x0 {
            odd = !odd;
        }
    }
    odd
}

fn lock(p: P) -> bool {
    let shackle = arc(p, (16.0, 11.5), 4.6, 180.0, 360.0).min(segment(p, (11.4, 11.5), (11.4, 15.0))).min(segment(p, (20.6, 11.5), (20.6, 15.0)));
    block(p, (16.0, 20.0), (8.0, 6.0), 2.0) < 0.0 || shackle < 1.3
}

const ARROW: [P; 8] = [(16.0, 5.5), (26.5, 16.5), (20.5, 16.5), (20.5, 24.5), (11.5, 24.5), (11.5, 16.5), (5.5, 16.5), (16.0, 5.5)];

fn shift(p: P) -> bool {
    polyline(p, &ARROW) < PEN
}

fn shift_on(p: P) -> bool {
    inside(p, &ARROW) || shift(p)
}

fn caps(p: P) -> bool {
    shift_on((p.0, p.1 + 2.5)) || segment(p, (11.5, 28.0), (20.5, 28.0)) < PEN
}

fn backspace(p: P) -> bool {
    let edge = [(11.0, 7.5), (28.0, 7.5), (28.0, 24.5), (11.0, 24.5), (3.5, 16.0), (11.0, 7.5)];
    let cross = segment(p, (15.5, 12.5), (22.5, 19.5)).min(segment(p, (22.5, 12.5), (15.5, 19.5)));
    polyline(p, &edge).min(cross) < PEN
}

/// Due archi che si toccano ai lati, più la pupilla piena.
fn eye(p: P) -> bool {
    let lid = arc(p, (16.0, 24.0), 15.5, 211.0, 329.0).min(arc(p, (16.0, 8.0), 15.5, 31.0, 149.0));
    lid < PEN || (p.0 - 16.0).hypot(p.1 - 16.0) < 3.6
}

fn eye_off(p: P) -> bool {
    let slash = segment(p, (6.5, 6.0), (25.5, 25.0));
    // Un margine vuoto accanto alla barra la stacca dall'occhio.
    let gap = segment(p, (8.5, 4.0), (27.5, 23.0));
    slash < PEN || (eye(p) && gap > PEN)
}

fn check(p: P) -> bool {
    polyline(p, &[(7.0, 17.0), (13.0, 23.0), (25.5, 9.5)]) < PEN + 0.2
}

fn back(p: P) -> bool {
    polyline(p, &[(18.5, 7.0), (9.5, 16.0), (18.5, 25.0)]) < PEN + 0.2
}

fn refresh(p: P) -> bool {
    // L'arco passa da sotto e da sopra, e finisce nell'angolo della freccia, in alto a destra.
    let ring = arc(p, (16.0, 16.5), 9.8, 15.0, 328.0);
    let head = polyline(p, &[(24.4, 5.0), (24.4, 11.4), (18.0, 11.4)]);
    ring.min(head) < PEN
}

fn wifi(p: P) -> bool {
    let c = (16.0, 25.0);
    let arcs = [6.6, 12.4, 18.2].map(|r| arc(p, c, r, 225.0, 315.0)).into_iter().fold(f32::MAX, f32::min);
    arcs < PEN + 0.1 || (p.0 - c.0).hypot(p.1 - c.1) < 2.3
}

fn next(p: P) -> bool {
    back((SIZE as f32 - p.0, p.1))
}

fn sun(p: P) -> bool {
    let ring = ((p.0 - 16.0).hypot(p.1 - 16.0) - 5.4).abs();
    let ray = |i: usize| {
        let (sin, cos) = (i as f32 * PI / 4.0).sin_cos();
        segment(p, (16.0 + 9.6 * cos, 16.0 + 9.6 * sin), (16.0 + 12.6 * cos, 16.0 + 12.6 * sin))
    };
    (0..8).map(ray).fold(ring, f32::min) < PEN
}

/// Il contorno, l'equatore e un meridiano: due archi che si incontrano ai poli.
fn globe(p: P) -> bool {
    let edge = ((p.0 - 16.0).hypot(p.1 - 16.0) - 11.5).abs();
    let side = |p: P| arc(p, (5.28, 16.0), 15.72, -47.0, 47.0);
    let meridian = side(p).min(side((SIZE as f32 - p.0, p.1)));
    edge.min(meridian).min(segment(p, (4.5, 16.0), (27.5, 16.0))) < PEN - 0.15
}

/// La runa: un'asta e due punte a destra, in un tratto solo.
fn bluetooth(p: P) -> bool {
    polyline(p, &[(9.5, 10.2), (22.0, 21.8), (16.0, 27.5), (16.0, 4.5), (22.0, 10.2), (9.5, 21.8)]) < PEN
}

/// Nell'ordine di `rusty_ui::Icon`.
pub fn all() -> Vec<Image> {
    let shapes: [fn(P) -> bool; 15] = [lock, check, back, refresh, wifi, eye, eye_off, shift, shift_on, caps, backspace, next, sun, globe, bluetooth];
    shapes
        .iter()
        .map(|shape| {
            let cover = |i: usize| {
                let at = |k: usize, s: usize| k as f32 + (s as f32 + 0.5) / SAMPLES as f32;
                let hits = (0..SAMPLES * SAMPLES)
                    .filter(|s| shape((at(i % SIZE, s % SAMPLES), at(i / SIZE, s / SAMPLES))))
                    .count();
                ((hits * 15 + SAMPLES * SAMPLES / 2) / (SAMPLES * SAMPLES)) as u8
            };
            Image { w: SIZE, h: SIZE, px: (0..SIZE * SIZE).map(cover).collect() }
        })
        .collect()
}
