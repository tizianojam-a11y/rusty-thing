//! Predizione inter: campioni frazionari (8.4.2.2) e predizione pesata (8.4.2.3).

use crate::recon::clip;

/// Un piano di un'immagine: righe di `width` byte.
#[derive(Clone)]
pub struct Plane {
    pub data: alloc::vec::Vec<u8>,
    pub width: usize,
    pub height: usize,
}

impl Plane {
    pub fn new(width: usize, height: usize) -> Self {
        Self { data: alloc::vec![0; width * height], width, height }
    }

    #[inline(always)]
    fn at(&self, x: i32, y: i32) -> i32 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        self.data[y * self.width + x] as i32
    }

    /// Il blocco tutto dentro, con i 6 campioni del filtro attorno.
    #[inline(always)]
    fn inside(&self, x: i32, y: i32, w: usize, h: usize, margin: i32) -> bool {
        x - margin >= 0 && y - margin >= 0 && x + w as i32 + margin < self.width as i32 && y + h as i32 + margin < self.height as i32
    }
}

#[inline(always)]
fn tap(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32) -> i32 {
    a - 5 * b + 20 * c + 20 * d - 5 * e + f
}

/// Luma (8.4.2.2.1): un blocco `w`x`h` dal piano `r` con il vettore `mv` in quarti di pixel, a partire da (x, y).
pub fn luma(r: &Plane, x: i32, y: i32, mv: [i16; 2], w: usize, h: usize, out: &mut [u8; 256]) {
    let (xi, yi) = (x + (mv[0] as i32 >> 2), y + (mv[1] as i32 >> 2));
    let (fx, fy) = ((mv[0] & 3) as i32, (mv[1] & 3) as i32);
    if fx == 0 && fy == 0 {
        if r.inside(xi, yi, w, h, 0) {
            for row in 0..h {
                let s = (yi as usize + row) * r.width + xi as usize;
                out[row * 16..row * 16 + w].copy_from_slice(&r.data[s..s + w]);
            }
        } else {
            for row in 0..h {
                for col in 0..w {
                    out[row * 16 + col] = r.at(xi + col as i32, yi + row as i32) as u8;
                }
            }
        }
        return;
    }
    let g = |x: i32, y: i32| r.at(x, y);
    let b1 = |x: i32, y: i32| tap(g(x - 2, y), g(x - 1, y), g(x, y), g(x + 1, y), g(x + 2, y), g(x + 3, y));
    let h1 = |x: i32, y: i32| tap(g(x, y - 2), g(x, y - 1), g(x, y), g(x, y + 1), g(x, y + 2), g(x, y + 3));
    let b = |x: i32, y: i32| clip((b1(x, y) + 16) >> 5) as i32;
    let hh = |x: i32, y: i32| clip((h1(x, y) + 16) >> 5) as i32;
    let j = |x: i32, y: i32| clip((tap(b1(x, y - 2), b1(x, y - 1), b1(x, y), b1(x, y + 1), b1(x, y + 2), b1(x, y + 3)) + 512) >> 10) as i32;
    let avg = |a: i32, b: i32| (a + b + 1) >> 1;
    for row in 0..h {
        for col in 0..w {
            let (px, py) = (xi + col as i32, yi + row as i32);
            let v = match (fx, fy) {
                (0, 1) => avg(g(px, py), hh(px, py)),
                (0, 2) => hh(px, py),
                (0, 3) => avg(g(px, py + 1), hh(px, py)),
                (1, 0) => avg(g(px, py), b(px, py)),
                (1, 1) => avg(b(px, py), hh(px, py)),
                (1, 2) => avg(hh(px, py), j(px, py)),
                (1, 3) => avg(hh(px, py), b(px, py + 1)),
                (2, 0) => b(px, py),
                (2, 1) => avg(b(px, py), j(px, py)),
                (2, 2) => j(px, py),
                (2, 3) => avg(j(px, py), b(px, py + 1)),
                (3, 0) => avg(g(px + 1, py), b(px, py)),
                (3, 1) => avg(b(px, py), hh(px + 1, py)),
                (3, 2) => avg(j(px, py), hh(px + 1, py)),
                _ => avg(hh(px + 1, py), b(px, py + 1)),
            };
            out[row * 16 + col] = v as u8;
        }
    }
}

/// Croma 4:2:0 (8.4.2.2.2): vettore in ottavi di campione croma, blocco `w`x`h` da (x, y) in campioni croma.
pub fn chroma(r: &Plane, x: i32, y: i32, mv: [i16; 2], w: usize, h: usize, out: &mut [u8; 256]) {
    let (xi, yi) = (x + (mv[0] as i32 >> 3), y + (mv[1] as i32 >> 3));
    let (fx, fy) = ((mv[0] & 7) as i32, (mv[1] & 7) as i32);
    let (wa, wb, wc, wd) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
    for row in 0..h {
        for col in 0..w {
            let (px, py) = (xi + col as i32, yi + row as i32);
            let v = wa * r.at(px, py) + wb * r.at(px + 1, py) + wc * r.at(px, py + 1) + wd * r.at(px + 1, py + 1);
            out[row * 16 + col] = ((v + 32) >> 6) as u8;
        }
    }
}

/// Come si mescolano le predizioni.
#[derive(Clone, Copy, Debug)]
pub enum Mix {
    /// Senza pesi (8.4.2.3.1).
    Plain,
    /// Pesi (8.4.2.3.2): logWD, w0, w1, o0, o1.
    Weighted { log_wd: i32, w: [i32; 2], o: [i32; 2] },
}

#[allow(clippy::too_many_arguments)]
/// Mette in `dst` la predizione da una lista (`b` vuoto) o da due.
pub fn mix(m: Mix, a: Option<&[u8; 256]>, b: Option<&[u8; 256]>, w: usize, h: usize, dst: &mut [u8], at: usize, stride: usize) {
    for row in 0..h {
        for col in 0..w {
            let k = row * 16 + col;
            let v = match (m, a, b) {
                (Mix::Plain, Some(a), Some(b)) => (a[k] as i32 + b[k] as i32 + 1) >> 1,
                (Mix::Plain, Some(a), None) => a[k] as i32,
                (Mix::Plain, None, Some(b)) => b[k] as i32,
                (Mix::Weighted { log_wd, w, o }, Some(a), Some(b)) => {
                    ((a[k] as i32 * w[0] + b[k] as i32 * w[1] + (1 << log_wd)) >> (log_wd + 1)) + ((o[0] + o[1] + 1) >> 1)
                }
                (Mix::Weighted { log_wd, w, o }, a, b) => {
                    let (p, w, o) = if let Some(a) = a { (a[k] as i32, w[0], o[0]) } else { (b.unwrap()[k] as i32, w[1], o[1]) };
                    if log_wd >= 1 { ((p * w + (1 << (log_wd - 1))) >> log_wd) + o } else { p * w + o }
                }
                _ => 0,
            };
            dst[at + row * stride + col] = clip(v);
        }
    }
}
