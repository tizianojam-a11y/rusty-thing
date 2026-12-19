//! Prendere un oggetto col dito: spostarlo, allargarlo, girarlo. Tutto in punti della diapositiva.

use alloc::vec::Vec;
use rusty_pen::P;
use rusty_show::stage::Frame;

/// Che cosa si è preso.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grab {
    Move,
    /// Un lato o un angolo: -1, 0 o 1 per verso, dal centro.
    Side(i8, i8),
    /// Un capo di una linea: il primo, o l'ultimo.
    End(bool),
    Turn,
}

/// Il più piccolo che si può fare.
const LEAST: f32 = 8.0;

fn rotate([x, y]: P, degrees: f32) -> P {
    let (s, c) = rusty_math::sincosf(degrees.to_radians());
    [x * c - y * s, x * s + y * c]
}

fn middle(f: &Frame) -> P {
    [f.off[0] + f.size[0] / 2.0, f.off[1] + f.size[1] / 2.0]
}

/// Dove sta un posto del riquadro, girato come lui.
fn place(f: &Frame, hx: f32, hy: f32) -> P {
    let (c, d) = (middle(f), rotate([hx * f.size[0] / 2.0, hy * f.size[1] / 2.0], f.turn));
    [c[0] + d[0], c[1] + d[1]]
}

/// I due capi di una linea.
pub fn ends(f: &Frame) -> [P; 2] {
    let (x, y) = (if f.flip[0] { 1.0 } else { -1.0 }, if f.flip[1] { 1.0 } else { -1.0 });
    [place(f, x, y), place(f, -x, -y)]
}

pub fn corners(f: &Frame) -> [P; 4] {
    [place(f, -1.0, -1.0), place(f, 1.0, -1.0), place(f, 1.0, 1.0), place(f, -1.0, 1.0)]
}

/// I pomelli. `room` è quanto devono stare lontani l'uno dall'altro perché un dito li distingua.
pub fn knobs(f: &Frame, line: bool, room: f32) -> Vec<(Grab, P)> {
    if line {
        let [a, b] = ends(f);
        return [(Grab::End(true), a), (Grab::End(false), b)].into();
    }
    let mut all: Vec<(Grab, P)> = [(1, 1), (-1, -1), (1, -1), (-1, 1)].iter().map(|&(x, y)| (Grab::Side(x, y), place(f, x.into(), y.into()))).collect();
    if f.size[0] < room && f.size[1] < room {
        all.truncate(1);
    }
    if f.size[0] >= room * 2.0 {
        all.extend([-1i8, 1].map(|y| (Grab::Side(0, y), place(f, 0.0, y.into()))));
    }
    if f.size[1] >= room * 2.0 {
        all.extend([-1i8, 1].map(|x| (Grab::Side(x, 0), place(f, x.into(), 0.0))));
    }
    // Quello per girare sta fuori, sopra; se non c'è posto, sotto.
    let up = place(f, 0.0, -1.0);
    let c = middle(f);
    let out = |p: P, k: f32| {
        let d = rotate([0.0, -k], f.turn);
        [p[0] + d[0], p[1] + d[1]]
    };
    let high = out(up, room * 1.2);
    let turn = if high[1] > room * 0.3 { high } else { out(place(f, 0.0, 1.0), -room * 1.2) };
    // Una forma già tutta fuori non si gira.
    if c[1] > 0.0 {
        all.push((Grab::Turn, turn));
    }
    all
}

/// Com'era, più quanto si è mosso il dito. `keep`: le proporzioni restano, tirando un angolo. `near`: da quanto lontano si
/// va da soli al posto giusto.
pub fn pull(grab: Grab, f: &Frame, from: P, to: P, keep: bool, page: P, near: f32) -> Frame {
    let d = [to[0] - from[0], to[1] - from[1]];
    let mut new = *f;
    match grab {
        Grab::Move => {
            for i in 0..2 {
                new.off[i] += d[i];
                let free = page[i] / 2.0 - new.off[i] - f.size[i] / 2.0;
                if free.abs() < near {
                    new.off[i] += free;
                }
            }
        }
        Grab::Side(hx, hy) => {
            let d = rotate(d, -f.turn);
            let (hx, hy) = (f32::from(hx), f32::from(hy));
            let mut size = [(f.size[0] + hx * d[0]).max(LEAST), (f.size[1] + hy * d[1]).max(LEAST)];
            if keep && hx != 0.0 && hy != 0.0 && f.size[0] > 0.0 && f.size[1] > 0.0 {
                let k = (size[0] / f.size[0]).max(size[1] / f.size[1]);
                size = [f.size[0] * k, f.size[1] * k];
            }
            // Il lato di fronte non si muove.
            let shift = rotate([hx * (size[0] - f.size[0]) / 2.0, hy * (size[1] - f.size[1]) / 2.0], f.turn);
            let c = middle(f);
            new.size = size;
            new.off = [c[0] + shift[0] - size[0] / 2.0, c[1] + shift[1] - size[1] / 2.0];
        }
        Grab::End(first) => {
            let [a, b] = ends(f);
            let still = if first { b } else { a };
            let was = if first { a } else { b };
            let mut p = [was[0] + d[0], was[1] + d[1]];
            // Dritta, quando lo è quasi.
            for i in 0..2 {
                if (p[i] - still[i]).abs() < near {
                    p[i] = still[i];
                }
            }
            let (a, b) = if first { (p, still) } else { (still, p) };
            new = Frame { off: [a[0].min(b[0]), a[1].min(b[1])], size: [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()], turn: 0.0, flip: [a[0] > b[0], a[1] > b[1]] };
        }
        Grab::Turn => {
            let c = middle(f);
            let angle = |p: P| libm::atan2f(p[1] - c[1], p[0] - c[0]).to_degrees();
            let turn = f.turn + angle(to) - angle(from);
            let turn = turn - rusty_math::floorf(turn / 360.0) * 360.0;
            let round = rusty_math::roundf(turn / 15.0) * 15.0;
            new.turn = if (turn - round).abs() < 4.0 { round } else { rusty_math::roundf(turn) } % 360.0;
        }
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: P = [960.0, 540.0];

    fn at(x: f32, y: f32, w: f32, h: f32, turn: f32) -> Frame {
        Frame { off: [x, y], size: [w, h], turn, flip: [false; 2] }
    }

    fn close(a: P, b: P) -> bool {
        (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
    }

    #[test]
    fn the_other_side_stays_still() {
        for turn in [0.0, 30.0, 90.0, 200.0] {
            let f = at(100.0, 100.0, 200.0, 80.0, turn);
            let n = pull(Grab::Side(1, 1), &f, [0.0, 0.0], [31.0, -12.0], false, PAGE, 5.0);
            assert!(close(place(&f, -1.0, -1.0), place(&n, -1.0, -1.0)), "{turn}");
            let n = pull(Grab::Side(-1, 0), &f, [0.0, 0.0], [900.0, 0.0], false, PAGE, 5.0);
            assert!(close(place(&f, 1.0, 0.0), place(&n, 1.0, 0.0)) && n.size[1] == 80.0 && n.size[0] >= LEAST);
        }
        let n = pull(Grab::Side(1, 1), &at(0.0, 0.0, 200.0, 100.0, 0.0), [0.0, 0.0], [100.0, 0.0], true, PAGE, 5.0);
        assert_eq!(n.size, [300.0, 150.0]);
    }

    #[test]
    fn it_snaps_and_turns() {
        let f = at(100.0, 100.0, 200.0, 80.0, 0.0);
        let n = pull(Grab::Move, &f, [0.0, 0.0], [283.0, 10.0], false, PAGE, 5.0);
        assert_eq!(n.off, [380.0, 110.0]);
        let n = pull(Grab::Turn, &f, [200.0, 0.0], [340.0, 139.0], false, PAGE, 5.0);
        assert_eq!(n.turn, 90.0);
        let n = pull(Grab::Turn, &f, [200.0, 0.0], [60.0, 140.0], false, PAGE, 5.0);
        assert_eq!(n.turn, 270.0);
    }

    #[test]
    fn a_line_is_pulled_by_its_ends() {
        let f = at(100.0, 100.0, 50.0, 0.0, 0.0);
        let n = pull(Grab::End(false), &f, [150.0, 100.0], [60.0, 40.0], false, PAGE, 5.0);
        assert_eq!((n.off, n.size, n.flip), ([60.0, 40.0], [40.0, 60.0], [true, true]));
        let [a, b] = ends(&n);
        assert!(close(a, [100.0, 100.0]) && close(b, [60.0, 40.0]));
        assert_eq!(pull(Grab::End(false), &f, [150.0, 100.0], [200.0, 103.0], false, PAGE, 5.0).size, [100.0, 0.0]);
        assert_eq!(knobs(&f, true, 30.0).len(), 2);
        assert_eq!(knobs(&at(0.0, 200.0, 20.0, 20.0, 0.0), false, 30.0).len(), 2);
    }
}
