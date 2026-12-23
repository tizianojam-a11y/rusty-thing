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

/// Otto denti: il contorno è una spezzata, il foro un cerchio.
fn gear(p: P) -> bool {
    let at = |r: f32, deg: f32| (16.0 + r * (deg * PI / 180.0).cos(), 16.0 + r * (deg * PI / 180.0).sin());
    let tooth = |i: usize| [(8.9, -13.5), (12.4, -8.5), (12.4, 8.5), (8.9, 13.5)].map(|(r, a)| at(r, 45.0 * i as f32 + a));
    let edge: Vec<P> = (0..9).flat_map(tooth).collect();
    let hole = ((p.0 - 16.0).hypot(p.1 - 16.0) - 3.9).abs();
    polyline(p, &edge).min(hole) < PEN - 0.1
}

/// Il corpo è l'unione di un riquadro e delle due impugnature: se ne disegna solo il contorno.
fn gamepad(p: P) -> bool {
    let grip = |x: f32| segment(p, (x, 14.5), (if x < 16.0 { 6.6 } else { 25.4 }, 21.4)) - 3.6;
    let body = block(p, (16.0, 13.6), (11.6, 6.4), 5.6).min(grip(9.0)).min(grip(23.0));
    let cross = segment(p, (8.4, 13.4), (13.6, 13.4)).min(segment(p, (11.0, 10.8), (11.0, 16.0)));
    let dot = |x: f32, y: f32| (p.0 - x).hypot(p.1 - y) < 1.55;
    body.abs() < PEN - 0.25 || cross < 1.0 || dot(19.4, 14.8) || dot(22.8, 12.0)
}

fn clock(p: P) -> bool {
    ring(p, (16.0, 16.0), 11.2).min(polyline(p, &[(16.0, 9.5), (16.0, 16.0), (20.6, 18.8)])) < PEN - 0.1
}

fn speaker(p: P) -> bool {
    let cone = polyline(p, &[(4.5, 12.5), (9.0, 12.5), (15.5, 7.0), (15.5, 25.0), (9.0, 19.5), (4.5, 19.5), (4.5, 12.5)]);
    cone.min(arc(p, (15.5, 16.0), 5.2, -45.0, 45.0)).min(arc(p, (15.5, 16.0), 10.2, -45.0, 45.0)) < PEN - 0.1
}

/// Le cuffie: l'archetto e i due padiglioni.
fn headphones(p: P) -> bool {
    let band = arc(p, (16.0, 17.0), 10.5, 180.0, 360.0).min(segment(p, (5.5, 17.0), (5.5, 21.0))).min(segment(p, (26.5, 17.0), (26.5, 21.0)));
    let cup = |x: f32| block(p, (x, 21.5), (2.8, 4.8), 2.2);
    band < PEN - 0.1 || cup(8.3).min(cup(23.7)) < 0.0
}

/// Il microfono dell'interfaccia: la capsula, la forcella, l'asta e la base, a tratto come le altre.
fn mic(p: P) -> bool {
    let capsule = block(p, (16.0, 11.0), (3.8, 6.8), 3.8).abs();
    let fork = arc(p, (16.0, 14.5), 8.0, 0.0, 180.0);
    let stand = segment(p, (16.0, 22.5), (16.0, 27.0)).min(segment(p, (11.5, 27.0), (20.5, 27.0)));
    capsule.min(fork).min(stand) < PEN - 0.1
}

/// Il campanello degli avvisi: la cupola, i fianchi che si allargano, l'orlo e il batacchio.
fn bell(p: P) -> bool {
    let body = arc(p, (16.0, 13.0), 6.2, 180.0, 360.0)
        .min(polyline(p, &[(9.8, 13.0), (9.2, 19.0), (6.5, 22.0)]))
        .min(polyline(p, &[(22.2, 13.0), (22.8, 19.0), (25.5, 22.0)]))
        .min(segment(p, (6.5, 22.0), (25.5, 22.0)))
        .min(segment(p, (16.0, 4.6), (16.0, 6.8)));
    body < PEN - 0.1 || (p.0 - 16.0).hypot(p.1 - 25.6) < 2.1
}

fn camera(p: P) -> bool {
    let body = polyline(p, &[(4.5, 10.5), (10.5, 10.5), (12.8, 6.8), (19.2, 6.8), (21.5, 10.5), (27.5, 10.5), (27.5, 25.0), (4.5, 25.0), (4.5, 10.5)]);
    body.min(ring(p, (16.0, 17.2), 4.4)) < PEN - 0.1
}

fn battery(p: P) -> bool {
    block(p, (14.5, 16.0), (10.5, 6.3), 2.4).abs() < PEN - 0.1 || segment(p, (28.0, 14.0), (28.0, 18.0)) < PEN - 0.1 || block(p, (10.5, 16.0), (3.2, 3.0), 0.6) < 0.0
}

/// Una presa di rete: il connettore coi suoi contatti.
fn cable(p: P) -> bool {
    let edge = [(5.0, 24.5), (5.0, 8.0), (27.0, 8.0), (27.0, 24.5), (21.0, 24.5), (21.0, 27.5), (11.0, 27.5), (11.0, 24.5), (5.0, 24.5)];
    let pins = [10.5, 14.2, 17.8, 21.5].iter().map(|&x| segment(p, (x, 11.5), (x, 16.0))).fold(f32::MAX, f32::min);
    polyline(p, &edge) < PEN - 0.1 || pins < 1.0
}

fn folder_small(p: P) -> bool {
    polyline(p, &[(4.5, 25.0), (4.5, 8.0), (12.5, 8.0), (15.5, 11.5), (27.5, 11.5), (27.5, 25.0), (4.5, 25.0)]) < PEN
}

/// Un foglio con l'angolo piegato e due righe.
fn page(p: P) -> bool {
    let edge = polyline(p, &[(7.5, 4.5), (18.5, 4.5), (24.5, 10.5), (24.5, 27.5), (7.5, 27.5), (7.5, 4.5)]);
    let fold = polyline(p, &[(18.5, 4.5), (18.5, 10.5), (24.5, 10.5)]);
    edge.min(fold) < PEN - 0.1 || segment(p, (12.0, 17.0), (20.0, 17.0)).min(segment(p, (12.0, 21.8), (20.0, 21.8))) < 1.0
}

/// Una cornice con due monti e il sole.
fn picture(p: P) -> bool {
    let edge = block(p, (16.0, 16.0), (12.0, 10.0), 2.4).abs();
    let hills = polyline(p, &[(5.0, 22.5), (12.0, 15.0), (17.0, 20.5), (20.5, 17.0), (27.0, 23.5)]);
    edge.min(hills) < PEN - 0.1 || (p.0 - 20.8).hypot(p.1 - 11.2) < 2.0
}

/// Due fogli: quello davanti copre quello dietro.
fn copy(p: P) -> bool {
    let (front, behind) = (block(p, (19.0, 19.0), (8.0, 8.5), 2.2), block(p, (13.0, 13.0), (8.0, 8.5), 2.2));
    front.abs() < PEN - 0.1 || behind.abs() < PEN - 0.1 && front > 0.0
}

/// Una freccia che entra in un riquadro.
fn carry(p: P) -> bool {
    let edge = polyline(p, &[(15.5, 5.5), (26.5, 5.5), (26.5, 26.5), (15.5, 26.5)]);
    let arrow = segment(p, (4.5, 16.0), (19.0, 16.0)).min(polyline(p, &[(13.5, 10.5), (19.0, 16.0), (13.5, 21.5)]));
    edge.min(arrow) < PEN
}

fn pen(p: P) -> bool {
    let body = [(20.8, 5.5), (26.5, 11.2), (11.2, 26.5), (5.0, 27.0), (5.5, 20.8), (20.8, 5.5)];
    polyline(p, &body).min(segment(p, (17.0, 9.3), (22.7, 15.0))) < PEN - 0.1
}

fn trash(p: P) -> bool {
    let bin = polyline(p, &[(7.8, 9.5), (9.2, 27.0), (22.8, 27.0), (24.2, 9.5)]);
    let lid = segment(p, (5.0, 9.5), (27.0, 9.5)).min(polyline(p, &[(12.0, 9.5), (12.0, 5.0), (20.0, 5.0), (20.0, 9.5)]));
    let ribs = segment(p, (13.6, 14.0), (14.0, 22.5)).min(segment(p, (18.4, 14.0), (18.0, 22.5)));
    bin.min(lid) < PEN - 0.1 || ribs < 1.0
}

fn mail(p: P) -> bool {
    block(p, (16.0, 16.0), (12.0, 8.8), 2.2).abs().min(polyline(p, &[(5.0, 9.0), (16.0, 18.0), (27.0, 9.0)])) < PEN - 0.1
}

/// Una freccia che torna indietro, girando.
fn reply(p: P) -> bool {
    let head = polyline(p, &[(11.5, 5.5), (5.0, 12.0), (11.5, 18.5)]);
    let way = segment(p, (5.0, 12.0), (19.5, 12.0)).min(arc(p, (19.5, 19.0), 7.0, -90.0, 0.0)).min(segment(p, (26.5, 19.0), (26.5, 25.5)));
    head.min(way) < PEN
}

fn forward(p: P) -> bool {
    reply((SIZE as f32 - p.0, p.1))
}

/// Un aeroplano di carta.
fn send(p: P) -> bool {
    let edge = [(4.5, 15.0), (27.5, 4.5), (20.5, 27.5), (14.5, 18.0), (4.5, 15.0)];
    polyline(p, &edge).min(segment(p, (14.5, 18.0), (27.5, 4.5))) < PEN - 0.1
}

/// Una graffetta, di traverso.
fn clip(p: P) -> bool {
    let (x, y) = (p.0 - 16.0, p.1 - 16.0);
    let p = ((x + y) * 0.7071 + 16.0, (y - x) * 0.7071 + 16.0);
    let outer = segment(p, (10.5, 24.0), (10.5, 9.0)).min(arc(p, (16.0, 9.0), 5.5, 180.0, 360.0)).min(segment(p, (21.5, 9.0), (21.5, 21.5)));
    let inner = arc(p, (18.0, 21.5), 3.5, 0.0, 180.0).min(segment(p, (14.5, 21.5), (14.5, 11.5)));
    outer.min(inner) < PEN - 0.15
}

fn plus(p: P) -> bool {
    segment(p, (16.0, 6.5), (16.0, 25.5)).min(segment(p, (6.5, 16.0), (25.5, 16.0))) < PEN + 0.1
}

fn minus(p: P) -> bool {
    segment(p, (6.5, 16.0), (25.5, 16.0)) < PEN + 0.1
}

/// Due frecce che toccano i lati: la pagina larga quanto lo schermo.
fn fit(p: P) -> bool {
    let sides = segment(p, (4.0, 6.5), (4.0, 25.5)).min(segment(p, (28.0, 6.5), (28.0, 25.5)));
    let heads = polyline(p, &[(13.0, 11.5), (8.5, 16.0), (13.0, 20.5)]).min(polyline(p, &[(19.0, 11.5), (23.5, 16.0), (19.0, 20.5)]));
    sides.min(heads).min(segment(p, (9.0, 16.0), (23.0, 16.0))) < PEN - 0.1
}

/// Una busta aperta, o meglio: il pallino di ciò che non si è ancora letto.
fn unread(p: P) -> bool {
    mail(p) && (p.0 - 25.5).hypot(p.1 - 8.5) > 6.5 || (p.0 - 25.5).hypot(p.1 - 8.5) < 4.2
}

fn person(p: P) -> bool {
    ring(p, (16.0, 11.0), 5.2).min(arc(p, (16.0, 27.5), 9.8, 180.0, 360.0)).min(segment(p, (6.2, 27.5), (25.8, 27.5))) < PEN - 0.1
}

/// Il dischetto: lo conoscono tutti, anche chi non ne ha mai visto uno.
fn save(p: P) -> bool {
    let body = [(6.0, 6.0), (21.5, 6.0), (26.0, 10.5), (26.0, 26.0), (6.0, 26.0), (6.0, 6.0)];
    polyline(p, &body) < 1.3 || polyline(p, &[(10.5, 26.0), (10.5, 17.5), (21.5, 17.5), (21.5, 26.0)]) < 1.1 || polyline(p, &[(11.0, 6.0), (11.0, 11.5), (19.0, 11.5), (19.0, 6.0)]) < 1.1
}

fn undo(p: P) -> bool {
    arc(p, (16.0, 18.5), 7.5, 180.0, 385.0) < PEN || polyline(p, &[(4.0, 13.5), (8.5, 18.5), (13.5, 14.5)]) < PEN
}

fn redo(p: P) -> bool {
    undo((32.0 - p.0, p.1))
}

/// Quattro righe di testo, ognuna da qui a qui.
fn lines(p: P, rows: [(f32, f32); 4]) -> bool {
    rows.iter().enumerate().any(|(i, r)| segment(p, (r.0, 7.0 + 6.0 * i as f32), (r.1, 7.0 + 6.0 * i as f32)) < 1.3)
}

fn left(p: P) -> bool {
    lines(p, [(5.0, 27.0), (5.0, 19.0), (5.0, 25.0), (5.0, 15.0)])
}

fn center(p: P) -> bool {
    lines(p, [(5.0, 27.0), (9.0, 23.0), (6.0, 26.0), (11.0, 21.0)])
}

fn right(p: P) -> bool {
    left((32.0 - p.0, p.1))
}

fn both(p: P) -> bool {
    lines(p, [(5.0, 27.0); 4])
}

fn bullets(p: P) -> bool {
    [8.0, 16.0, 24.0].iter().any(|y| segment(p, (13.0, *y), (27.0, *y)) < 1.3 || block(p, (6.5, *y), (2.0, 2.0), 2.0) < 0.0)
}

fn numbers(p: P) -> bool {
    let rows = [8.0, 16.0, 24.0].iter().any(|y| segment(p, (14.0, *y), (27.0, *y)) < 1.3);
    let one = polyline(p, &[(5.2, 6.6), (7.0, 5.2), (7.0, 11.4)]);
    let two = polyline(p, &[(4.8, 14.2), (6.6, 13.2), (8.4, 14.6), (4.8, 19.0), (8.8, 19.0)]);
    let three = polyline(p, &[(4.8, 21.4), (8.2, 21.4), (6.4, 23.8), (8.4, 25.4), (6.6, 27.2), (4.6, 26.6)]);
    rows || one.min(two).min(three) < 0.85
}

fn indent(p: P) -> bool {
    let rows = segment(p, (5.0, 7.0), (27.0, 7.0)).min(segment(p, (15.0, 13.0), (27.0, 13.0))).min(segment(p, (15.0, 19.0), (27.0, 19.0))).min(segment(p, (5.0, 25.0), (27.0, 25.0)));
    rows < 1.3 || polyline(p, &[(6.0, 12.0), (10.0, 16.0), (6.0, 20.0)]) < PEN
}

fn outdent(p: P) -> bool {
    indent((if p.1 > 10.0 && p.1 < 22.0 && p.0 < 13.0 { 16.0 - p.0 } else { p.0 }, p.1))
}

fn cut(p: P) -> bool {
    let rings = ((p.0 - 10.0).hypot(p.1 - 23.5) - 3.4).abs().min(((p.0 - 22.0).hypot(p.1 - 23.5) - 3.4).abs());
    rings < 1.2 || segment(p, (12.0, 20.6), (21.5, 5.5)) < PEN || segment(p, (20.0, 20.6), (10.5, 5.5)) < PEN
}

fn paste(p: P) -> bool {
    block(p, (16.0, 17.0), (9.5, 10.5), 2.5).abs() < 1.2 || block(p, (16.0, 6.5), (4.8, 2.8), 1.2) < 0.0
}

fn search(p: P) -> bool {
    ((p.0 - 14.0).hypot(p.1 - 14.0) - 8.0).abs() < PEN || segment(p, (19.9, 19.9), (26.5, 26.5)) < 1.8
}

fn keyboard(p: P) -> bool {
    let frame = block(p, (16.0, 16.0), (12.5, 8.5), 2.5).abs() < 1.2;
    let keys = [(9.0, 12.5), (13.7, 12.5), (18.3, 12.5), (23.0, 12.5), (9.0, 16.2), (13.7, 16.2), (18.3, 16.2), (23.0, 16.2)];
    frame || keys.iter().any(|k| block(p, *k, (1.2, 1.1), 0.5) < 0.0) || segment(p, (11.5, 20.3), (20.5, 20.3)) < 1.1
}

fn start(p: P) -> bool {
    inside(p, &[(10.0, 6.0), (25.5, 16.0), (10.0, 26.0)])
}

fn grid(p: P) -> bool {
    let frame = block(p, (16.0, 16.0), (11.0, 10.0), 1.5).abs();
    frame < 1.2 || segment(p, (5.0, 13.0), (27.0, 13.0)) < 1.0 || segment(p, (5.0, 19.5), (27.0, 19.5)) < 1.0 || segment(p, (13.0, 6.0), (13.0, 26.0)) < 1.0
}

/// La tastiera che se ne va: una freccia in giù sotto a una riga di tasti.
fn hide(p: P) -> bool {
    let keys = [8.0, 13.3, 18.7, 24.0].iter().any(|x| block(p, (*x, 8.5), (1.5, 1.5), 0.6) < 0.0) || segment(p, (10.0, 14.0), (22.0, 14.0)) < 1.2;
    keys || polyline(p, &[(9.5, 19.0), (16.0, 25.5), (22.5, 19.0)]) < PEN
}

/// Righe sempre più lunghe, e dalla parte di chi legge una freccia.
fn steps(p: P, rows: [f32; 4]) -> bool {
    rows.iter().enumerate().any(|(i, w)| segment(p, (5.0, 7.0 + 6.0 * i as f32), (5.0 + w, 7.0 + 6.0 * i as f32)) < 1.3)
}

fn up_sort(p: P) -> bool {
    steps(p, [4.0, 7.0, 10.0, 13.0]) || segment(p, (25.0, 6.0), (25.0, 26.0)).min(polyline(p, &[(21.0, 21.5), (25.0, 26.0), (29.0, 21.5)])) < 1.3
}

fn down_sort(p: P) -> bool {
    steps(p, [13.0, 10.0, 7.0, 4.0]) || segment(p, (25.0, 6.0), (25.0, 26.0)).min(polyline(p, &[(21.0, 21.5), (25.0, 26.0), (29.0, 21.5)])) < 1.3
}

fn wrap(p: P) -> bool {
    let turn = segment(p, (5.0, 16.0), (22.5, 16.0)).min(arc(p, (22.5, 20.0), 4.0, 270.0, 450.0)).min(segment(p, (22.5, 24.0), (16.0, 24.0)));
    segment(p, (5.0, 8.0), (27.0, 8.0)).min(segment(p, (5.0, 24.0), (10.0, 24.0))).min(turn).min(polyline(p, &[(19.0, 20.8), (15.6, 24.0), (19.0, 27.2)])) < 1.3
}

/// Due frecce che si vengono incontro dentro a un riquadro.
fn merge(p: P) -> bool {
    let frame = block(p, (16.0, 16.0), (12.0, 8.5), 1.5).abs();
    let arrows = segment(p, (7.0, 16.0), (13.5, 16.0)).min(polyline(p, &[(10.8, 13.0), (13.8, 16.0), (10.8, 19.0)]));
    let others = segment(p, (25.0, 16.0), (18.5, 16.0)).min(polyline(p, &[(21.2, 13.0), (18.2, 16.0), (21.2, 19.0)]));
    frame.min(arrows).min(others) < 1.2
}

/// Le righe di una griglia: quelle che contano sono piene, le altre a puntini.
fn borders(p: P, full: [bool; 6]) -> bool {
    let rows = [(0, (5.0, 5.0), (27.0, 5.0)), (1, (27.0, 5.0), (27.0, 27.0)), (2, (5.0, 27.0), (27.0, 27.0)), (3, (5.0, 5.0), (5.0, 27.0)), (4, (5.0, 16.0), (27.0, 16.0)), (5, (16.0, 5.0), (16.0, 27.0))];
    let dots = (0..7).flat_map(|i| (0..7).map(move |j| (i, j))).filter(|(i, j)| i % 3 == 0 || j % 3 == 0);
    let dotted = dots.map(|(i, j)| (p.0 - 5.0 - 22.0 / 6.0 * i as f32).hypot(p.1 - 5.0 - 22.0 / 6.0 * j as f32)).fold(f32::MAX, f32::min) < 0.8;
    dotted || rows.iter().any(|(i, a, b)| full[*i] && segment(p, *a, *b) < 1.4)
}

fn edges(p: P) -> bool {
    borders(p, [true; 6])
}

fn outline(p: P) -> bool {
    borders(p, [true, true, true, true, false, false])
}

fn below(p: P) -> bool {
    borders(p, [false, false, true, false, false, false])
}

fn bare(p: P) -> bool {
    borders(p, [false; 6])
}

/// Una griglia con la prima riga e la prima colonna ferme.
fn freeze(p: P) -> bool {
    let frame = block(p, (16.0, 16.0), (11.0, 10.5), 1.5);
    frame.abs() < 1.2 || frame < 0.0 && (p.0 < 12.5 || p.1 < 12.5) && (p.0 + p.1).rem_euclid(3.6) < 1.5 || (frame < 0.0 && ((p.0 - 12.5).abs() < 0.9 && p.1 > 12.0 || (p.1 - 12.5).abs() < 0.9 && p.0 > 12.0))
}

/// Due righe, e una che si aggiunge in mezzo.
fn add_line(p: P) -> bool {
    let rows = block(p, (16.0, 7.5), (11.0, 2.8), 1.0).abs().min(block(p, (16.0, 24.5), (11.0, 2.8), 1.0).abs());
    rows < 1.1 || segment(p, (11.0, 16.0), (21.0, 16.0)).min(segment(p, (16.0, 12.8), (16.0, 19.2))) < 1.2
}

fn drop_line(p: P) -> bool {
    let rows = block(p, (16.0, 7.5), (11.0, 2.8), 1.0).abs().min(block(p, (16.0, 24.5), (11.0, 2.8), 1.0).abs());
    rows < 1.1 || segment(p, (12.8, 13.2), (19.2, 18.8)).min(segment(p, (19.2, 13.2), (12.8, 18.8))) < 1.2
}

/// Una somma: la sigma maiuscola.
fn formula(p: P) -> bool {
    polyline(p, &[(23.5, 9.5), (23.5, 6.0), (8.5, 6.0), (16.5, 16.0), (8.5, 26.0), (23.5, 26.0), (23.5, 22.5)]) < PEN
}

/// Una casella di testo: la T fra i suoi angoli.
fn letter_t(p: P) -> bool {
    let side = |p: P| polyline(p, &[(5.5, 10.0), (5.5, 5.5), (10.0, 5.5)]).min(polyline(p, &[(5.5, 22.0), (5.5, 26.5), (10.0, 26.5)]));
    let corners = side(p).min(side((SIZE as f32 - p.0, p.1)));
    corners < 1.0 || segment(p, (11.0, 11.0), (21.0, 11.0)).min(segment(p, (16.0, 11.0), (16.0, 21.5))) < PEN
}

fn square(p: P) -> bool {
    block(p, (16.0, 16.0), (11.0, 8.5), 1.5).abs() < PEN - 0.1
}

fn oval(p: P) -> bool {
    ring(p, (16.0, 16.0), 10.5) < PEN - 0.1
}

fn arrow_shape(p: P) -> bool {
    polyline(p, &[(4.5, 12.5), (16.5, 12.5), (16.5, 6.5), (27.5, 16.0), (16.5, 25.5), (16.5, 19.5), (4.5, 19.5), (4.5, 12.5)]) < PEN - 0.1
}

fn stroke_line(p: P) -> bool {
    segment(p, (6.5, 25.5), (25.5, 6.5)) < PEN
}

/// Due fogli: quello pieno sta sopra.
fn raise(p: P) -> bool {
    let (over, under) = (block(p, (12.5, 12.5), (7.5, 7.5), 1.5), block(p, (20.0, 20.0), (7.5, 7.5), 1.5));
    over < 0.0 || over > 1.8 && under.abs() < PEN - 0.2
}

/// Quello pieno sta sotto.
fn lower(p: P) -> bool {
    let (over, under) = (block(p, (12.5, 12.5), (7.5, 7.5), 1.5), block(p, (20.0, 20.0), (7.5, 7.5), 1.5));
    over.abs() < PEN - 0.2 || over > 1.8 && under < 0.0
}

/// La trasmissione: il tablet, coricato, e due onde che partono dal suo lato.
fn cast(p: P) -> bool {
    let tablet = block(p, (10.0, 16.0), (6.0, 9.0), 2.0).abs();
    let waves = arc(p, (16.0, 16.0), 5.6, -40.0, 40.0).min(arc(p, (16.0, 16.0), 10.6, -40.0, 40.0));
    tablet < PEN - 0.1 || waves < PEN - 0.1 || (p.0 - 10.0).hypot(p.1 - 21.6) < 1.3
}

fn draw(shape: fn(P) -> bool, size: usize) -> Image {
    let cover = |i: usize| {
        let at = |k: usize, s: usize| (k as f32 + (s as f32 + 0.5) / SAMPLES as f32) * SIZE as f32 / size as f32;
        let hits = (0..SAMPLES * SAMPLES)
            .filter(|s| shape((at(i % size, s % SAMPLES), at(i / size, s / SAMPLES))))
            .count();
        ((hits * 15 + SAMPLES * SAMPLES / 2) / (SAMPLES * SAMPLES)) as u8
    };
    Image { w: size, h: size, px: (0..size * size).map(cover).collect() }
}

/// Nell'ordine di `rusty_ui::Icon`.
pub fn all() -> Vec<Image> {
    let shapes: [fn(P) -> bool; 82] = [
        lock, check, back, refresh, wifi, eye, eye_off, shift, shift_on, caps, backspace, next, sun, globe, bluetooth, gamepad, clock, card, chip, speaker, camera, battery, cable, code, folder_small, page, picture, copy, carry, pen, trash, mail, reply, forward, send, clip, plus, unread,
        person, minus, fit, save, undo, redo, left, center, right, both, bullets, numbers, indent, outdent, cut, paste, search, keyboard, start, grid,
        hide, up_sort, down_sort, wrap, merge, edges, outline, below, bare, freeze, add_line, drop_line, formula,
        letter_t, square, oval, arrow_shape, stroke_line, raise, lower, cast, headphones, mic, bell,
    ];
    shapes.map(|s| draw(s, SIZE)).into()
}

fn ring(p: P, c: P, r: f32) -> f32 {
    ((p.0 - c.0).hypot(p.1 - c.1) - r).abs()
}

/// Il peso dei tratti nelle icone grandi, un po' più sottile.
const THIN: f32 = 1.2;

/// Il processore, con i suoi piedini.
fn chip(p: P) -> bool {
    let pin = |at: f32| {
        let side = |p: P| segment(p, (at, 4.5), (at, 8.5)).min(segment(p, (at, 23.5), (at, 27.5)));
        side(p).min(side((p.1, p.0)))
    };
    let pins = [11.5, 16.0, 20.5].map(pin).into_iter().fold(f32::MAX, f32::min);
    block(p, (16.0, 16.0), (7.5, 7.5), 2.0).abs().min(pins) < THIN || block(p, (16.0, 16.0), (2.6, 2.6), 0.8) < 0.0
}

fn house(p: P) -> bool {
    let walls = polyline(p, &[(7.5, 14.5), (7.5, 26.5), (24.5, 26.5), (24.5, 14.5)]);
    let roof = polyline(p, &[(4.5, 16.5), (16.0, 5.5), (27.5, 16.5)]);
    // Un nodo con tre rami: la casa è una rete.
    let net = segment(p, (16.0, 26.5), (16.0, 17.0)).min(polyline(p, &[(12.0, 18.5), (16.0, 22.5), (20.0, 20.5)]));
    walls.min(roof) < THIN || net < 0.9 || [(16.0, 15.6), (11.4, 17.9), (20.6, 20.2)].iter().any(|&(x, y)| (p.0 - x).hypot(p.1 - y) < 1.9)
}

fn screen(p: P) -> bool {
    block(p, (16.0, 16.0), (12.0, 8.8), 3.4).abs() < THIN || inside(p, &[(13.3, 11.8), (20.6, 16.0), (13.3, 20.2)])
}

fn code(p: P) -> bool {
    polyline(p, &[(10.5, 9.5), (4.5, 16.0), (10.5, 22.5)]).min(polyline(p, &[(21.5, 9.5), (27.5, 16.0), (21.5, 22.5)])).min(segment(p, (18.4, 7.5), (13.6, 24.5))) < THIN
}

fn play(p: P) -> bool {
    polyline(p, &[(10.5, 6.5), (25.5, 16.0), (10.5, 25.5), (10.5, 6.5)]) < THIN + 0.2
}

fn bulb(p: P) -> bool {
    let glass = arc(p, (16.0, 12.8), 7.8, 125.0, 415.0);
    let neck = polyline(p, &[(11.5, 19.2), (12.6, 22.4), (19.4, 22.4), (20.5, 19.2)]);
    glass.min(neck).min(segment(p, (13.4, 26.2), (18.6, 26.2))) < THIN
}

fn thermometer(p: P) -> bool {
    let tube = block(p, (16.0, 12.5), (3.6, 8.5), 3.6).min((p.0 - 16.0).hypot(p.1 - 22.5) - 5.4);
    tube.abs() < THIN || (p.0 - 16.0).hypot(p.1 - 22.5) < 2.6 || segment(p, (16.0, 12.0), (16.0, 22.0)) < 1.0
}

fn pulse(p: P) -> bool {
    polyline(p, &[(4.0, 17.0), (10.0, 17.0), (13.0, 7.5), (18.5, 25.5), (21.5, 17.0), (28.0, 17.0)]) < THIN
}

fn parachute(p: P) -> bool {
    let dome = arc(p, (16.0, 14.0), 10.5, 180.0, 360.0);
    let hem = arc(p, (9.0, 14.4), 3.5, 187.0, 353.0).min(arc(p, (16.0, 14.4), 3.5, 187.0, 353.0)).min(arc(p, (23.0, 14.4), 3.5, 187.0, 353.0));
    let lines = segment(p, (5.5, 14.0), (16.0, 24.5)).min(segment(p, (26.5, 14.0), (16.0, 24.5)));
    dome.min(hem) < THIN || lines < 0.8 || (p.0 - 16.0).hypot(p.1 - 25.5) < 2.7
}

fn cat(p: P) -> bool {
    let head = [(6.5, 5.5), (12.0, 9.6), (20.0, 9.6), (25.5, 5.5), (26.5, 17.0), (22.5, 24.0), (16.0, 26.5), (9.5, 24.0), (5.5, 17.0), (6.5, 5.5)];
    let eye = |x: f32| ((p.0 - x) / 1.3).hypot((p.1 - 16.0) / 2.4) < 1.0;
    polyline(p, &head) < THIN || eye(11.8) || eye(20.2) || inside(p, &[(14.4, 20.2), (17.6, 20.2), (16.0, 22.2)])
}

/// Una macchina fotografica: il corpo, la gobba, l'obiettivo e il lampo. Lo stesso disegno lo ha fatto la prima volta uno
/// script, con la stessa ricetta.
fn camera_body(p: P) -> bool {
    let rr = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let (cx, cy) = (p.0.clamp(x0 + r, x1 - r), p.1.clamp(y0 + r, y1 - r));
        (p.0 - cx) * (p.0 - cx) + (p.1 - cy) * (p.1 - cy) <= r * r
    };
    let body = rr(3.0, 9.0, 29.0, 27.0, 3.5) || rr(10.0, 5.5, 20.0, 10.0, 1.5);
    let d = ((p.0 - 16.0) * (p.0 - 16.0) + (p.1 - 17.5) * (p.1 - 17.5)).sqrt();
    body && !(4.2..6.3).contains(&d) && !rr(23.0, 11.5, 26.5, 14.0, 1.0)
}

/// Una foto: la cornice, il sole, due montagne.
fn photo(p: P) -> bool {
    let rr = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let (cx, cy) = (p.0.clamp(x0 + r, x1 - r), p.1.clamp(y0 + r, y1 - r));
        (p.0 - cx) * (p.0 - cx) + (p.1 - cy) * (p.1 - cy) <= r * r
    };
    let frame = rr(3.0, 6.0, 29.0, 26.0, 3.0) && !rr(5.5, 8.5, 26.5, 23.5, 1.5);
    let sun = (p.0 - 21.0) * (p.0 - 21.0) + (p.1 - 12.5) * (p.1 - 12.5) <= 2.6 * 2.6;
    let below = |x0: f32, top: f32, x1: f32| p.1 <= 23.5 && p.0 > x0 && p.0 < x1 && p.1 >= top + (p.0 - (x0 + x1) / 2.0).abs() * 2.0 * (23.5 - top) / (x1 - x0);
    frame || sun || below(5.5, 13.0, 21.0) || below(14.0, 16.5, 26.5)
}

/// Una cinepresa: il corpo e l'obiettivo a tromba.
fn movie_camera(p: P) -> bool {
    let rr = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let (cx, cy) = (p.0.clamp(x0 + r, x1 - r), p.1.clamp(y0 + r, y1 - r));
        (p.0 - cx) * (p.0 - cx) + (p.1 - cy) * (p.1 - cy) <= r * r
    };
    let body = rr(3.0, 10.0, 21.0, 25.0, 3.0);
    let t = ((p.0 - 21.0) / 8.0).clamp(0.0, 1.0);
    let half = 2.5 + 5.0 * t;
    let lens = p.0 >= 20.0 && p.0 <= 29.0 && (p.1 - 17.5).abs() <= half;
    let dot = (p.0 - 8.0) * (p.0 - 8.0) + (p.1 - 14.5) * (p.1 - 14.5) <= 1.8 * 1.8;
    (body || lens) && !dot
}

/// Un microfono da studio: la capsula, la forcella, l'asta e la base. Il Registratore.
fn microphone(p: P) -> bool {
    let capsule = segment(p, (16.0, 9.0), (16.0, 15.0)) <= 4.5;
    let grille = [10.5, 13.5].iter().any(|&y| (p.1 - y).abs() < 0.6 && (p.0 - 16.0).abs() < 3.0);
    let fork = (p.1 >= 13.0 && ring(p, (16.0, 13.0), 7.5) < THIN * 0.8) && p.1 <= 21.0;
    let stem = segment(p, (16.0, 20.5), (16.0, 25.5)) < THIN * 0.8;
    let base = segment(p, (11.0, 26.0), (21.0, 26.0)) < THIN * 0.8;
    (capsule && !grille) || fork || stem || base
}

/// Blocchi impilati e uno che cade: Rustis. Lo stesso disegno lo ha fatto la prima volta uno script, con la stessa ricetta.
fn blocks(p: P) -> bool {
    [(5.0, 19.0, true), (13.0, 19.0, true), (21.0, 19.0, true), (13.0, 11.0, true), (21.0, 3.0, false)].iter().any(|&(x, y, fill)| {
        let within = p.0 >= x && p.0 < x + 7.0 && p.1 >= y && p.1 < y + 7.0;
        let hollow = p.0 >= x + 1.5 && p.0 < x + 5.5 && p.1 >= y + 1.5 && p.1 < y + 5.5;
        within && (fill || !hollow)
    })
}

/// Una microSD, con lo spigolo tagliato e i contatti.
fn card(p: P) -> bool {
    let edge = [(8.0, 5.0), (19.5, 5.0), (24.5, 10.0), (24.5, 27.0), (8.0, 27.0), (8.0, 5.0)];
    let pins = [12.0, 15.4, 18.8].iter().map(|&x| segment(p, (x, 9.5), (x, 13.5))).fold(f32::MAX, f32::min);
    polyline(p, &edge) < THIN || pins < 1.0
}

fn folder(p: P) -> bool {
    polyline(p, &[(4.5, 25.0), (4.5, 8.0), (12.5, 8.0), (15.5, 11.5), (27.5, 11.5), (27.5, 25.0), (4.5, 25.0)]) < THIN
}

/// Una cartella da lavoro.
fn case(p: P) -> bool {
    let body = block(p, (16.0, 18.0), (12.0, 8.6), 2.4).abs();
    let handle = polyline(p, &[(11.5, 9.4), (11.5, 5.5), (20.5, 5.5), (20.5, 9.4)]);
    let belt = segment(p, (4.6, 17.0), (13.4, 17.0)).min(segment(p, (18.6, 17.0), (27.4, 17.0)));
    body.min(handle).min(belt) < THIN || block(p, (16.0, 17.2), (2.0, 2.4), 0.6).abs() < 1.0
}

fn letter(p: P) -> bool {
    block(p, (16.0, 16.0), (12.0, 8.8), 2.2).abs().min(polyline(p, &[(5.0, 9.0), (16.0, 18.0), (27.0, 9.0)])) < THIN
}

/// Un libro aperto: il lettore.
fn book(p: P) -> bool {
    let side = |p: P| polyline(p, &[(16.0, 9.0), (12.0, 6.8), (4.5, 6.8), (4.5, 24.0), (12.0, 24.0), (16.0, 26.2)]);
    side(p).min(side((SIZE as f32 - p.0, p.1))).min(segment(p, (16.0, 9.0), (16.0, 26.2))) < THIN
}

/// Un foglio con le righe, l'ultima a metà.
fn writing(p: P) -> bool {
    let edge = polyline(p, &[(6.5, 4.5), (25.5, 4.5), (25.5, 27.5), (6.5, 27.5), (6.5, 4.5)]);
    let lines = [10.5, 14.8, 19.1].iter().map(|&y| segment(p, (11.0, y), (21.0, y))).fold(segment(p, (11.0, 23.0), (15.5, 23.0)), f32::min);
    edge < THIN || lines < 1.0
}

/// Una griglia, con una casella piena.
fn sheet(p: P) -> bool {
    let edge = block(p, (16.0, 16.0), (12.0, 10.5), 1.6).abs();
    let grid = [12.0, 19.0].iter().map(|&y| segment(p, (4.0, y), (28.0, y))).chain([12.5].iter().map(|&x| segment(p, (x, 5.5), (x, 26.5)))).fold(f32::MAX, f32::min);
    edge < THIN || grid < 0.9 || block(p, (20.2, 15.5), (6.2, 2.2), 0.4) < 0.0
}

/// Un telo con le colonne, sul suo piede.
fn slides(p: P) -> bool {
    let board = segment(p, (4.0, 5.5), (28.0, 5.5)).min(polyline(p, &[(6.0, 5.5), (6.0, 20.5), (26.0, 20.5), (26.0, 5.5)]));
    let foot = segment(p, (16.0, 20.5), (16.0, 23.5)).min(polyline(p, &[(10.5, 27.5), (16.0, 23.5), (21.5, 27.5)]));
    let bars = [(11.5, 14.0), (16.0, 11.5), (20.5, 9.5)].iter().map(|&(x, y)| segment(p, (x, y), (x, 16.5))).fold(f32::MAX, f32::min);
    board.min(foot) < THIN || bars < 1.3
}

/// Lato delle icone delle app: `rusty_bundle::ICON_SIDE`.
pub const APP_SIZE: usize = 64;

/// Le suite e le app di `apps/`: la cartella e l'icona.
pub fn apps() -> Vec<(&'static str, Image)> {
    let shapes: [(&'static str, fn(P) -> bool); 28] = [
        ("settings.suite", gear),
        ("settings.suite/wifi.app", wifi),
        ("settings.suite/bluetooth.app", bluetooth),
        ("settings.suite/screen.app", sun),
        ("settings.suite/language.app", globe),
        ("settings.suite/system.app", chip),
        ("settings.suite/camera.app", camera),
        ("settings.suite/storage.app", card),
        ("house.suite", house),
        ("house.suite/house.app", house),
        ("youtube.suite", screen),
        ("youtube.suite/tube.app", play),
        ("games.suite", gamepad),
        ("games.suite/troopers.app", parachute),
        ("games.suite/rusty-cat.app", cat),
        ("games.suite/rustis.app", blocks),
        ("sd.suite", card),
        ("sd.suite/files.app", folder),
        ("foto.suite", photo),
        ("foto.suite/foto.app", camera_body),
        ("foto.suite/video.app", movie_camera),
        ("foto.suite/rec.app", microphone),
        ("office.suite", case),
        ("office.suite/mail.app", letter),
        ("office.suite/pdf.app", book),
        ("office.suite/word.app", writing),
        ("office.suite/xcel.app", sheet),
        ("office.suite/prez.app", slides),
    ];
    shapes.map(|(folder, shape)| (folder, draw(shape, APP_SIZE))).into()
}

/// I disegni dentro le app, della stessa misura: il file, sotto `apps/src/`.
pub fn in_apps() -> Vec<(&'static str, Image)> {
    let shapes: [(&'static str, fn(P) -> bool); 3] = [("house/icons/bulb.bin", bulb), ("house/icons/thermometer.bin", thermometer), ("house/icons/pulse.bin", pulse)];
    shapes.map(|(file, shape)| (file, draw(shape, APP_SIZE))).into()
}
