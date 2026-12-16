//! I contorni di `kurbo`, che sono in doppia precisione, come li vuole `rusty-pen`.

use kurbo::{Affine, PathEl};
use rusty_pen::{Cap, El, Join, Move, P};

pub fn point(p: kurbo::Point) -> P {
    [p.x as f32, p.y as f32]
}

pub fn moved(a: Affine) -> Move {
    Move::from_parts(a.as_coeffs().map(|v| v as f32))
}

pub fn els(path: &[PathEl]) -> impl Iterator<Item = El> {
    path.iter().map(|e| match *e {
        PathEl::MoveTo(a) => El::Move(point(a)),
        PathEl::LineTo(a) => El::Line(point(a)),
        PathEl::QuadTo(a, b) => El::Quad(point(a), point(b)),
        PathEl::CurveTo(a, b, c) => El::Cubic(point(a), point(b), point(c)),
        PathEl::ClosePath => El::Close,
    })
}

pub fn cap(c: kurbo::Cap) -> Cap {
    match c {
        kurbo::Cap::Butt => Cap::Butt,
        kurbo::Cap::Square => Cap::Square,
        kurbo::Cap::Round => Cap::Round,
    }
}

pub fn join(j: kurbo::Join) -> Join {
    match j {
        kurbo::Join::Bevel => Join::Bevel,
        kurbo::Join::Miter => Join::Miter,
        kurbo::Join::Round => Join::Round,
    }
}
