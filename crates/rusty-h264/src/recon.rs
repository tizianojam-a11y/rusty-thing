//! Ricostruzione: scala e trasformate inverse (8.5.10–8.5.12) e predizione intra (8.3.1–8.3.4).

use crate::tables::NORM;

#[inline]
pub fn clip(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Trasformata inversa 4x4 (8.5.12.2) sommata alla predizione già in `dst`.
pub fn idct_add(d: &[i32; 16], dst: &mut [u8], at: usize, stride: usize) {
    let mut h = [0i32; 16];
    for i in 0..4 {
        let r = &d[i * 4..i * 4 + 4];
        let e = [r[0] + r[2], r[0] - r[2], (r[1] >> 1) - r[3], r[1] + (r[3] >> 1)];
        h[i * 4] = e[0] + e[3];
        h[i * 4 + 1] = e[1] + e[2];
        h[i * 4 + 2] = e[1] - e[2];
        h[i * 4 + 3] = e[0] - e[3];
    }
    for j in 0..4 {
        let f = [h[j], h[4 + j], h[8 + j], h[12 + j]];
        let g = [f[0] + f[2], f[0] - f[2], (f[1] >> 1) - f[3], f[1] + (f[3] >> 1)];
        let r = [g[0] + g[3], g[1] + g[2], g[1] - g[2], g[0] - g[3]];
        for i in 0..4 {
            let p = &mut dst[at + i * stride + j];
            *p = clip(*p as i32 + ((r[i] + 32) >> 6));
        }
    }
}

/// Come [`idct_add`] per un blocco col solo coefficiente DC `dc`: la trasformata dà `(dc + 32) >> 6` in tutti i 16
/// punti (8.5.12.2, con le altre righe e colonne a zero), uguale bit per bit.
pub fn dc_add(dc: i32, dst: &mut [u8], at: usize, stride: usize) {
    let v = (dc + 32) >> 6;
    if v == 0 {
        return;
    }
    for i in 0..4 {
        for p in &mut dst[at + i * stride..at + i * stride + 4] {
            *p = clip(*p as i32 + v);
        }
    }
}

/// DC della luma di un Intra_16x16 (8.5.10): `c` in ordine di riga, il risultato pure (blocco alla riga i, colonna j).
pub fn luma_dc(c: &[i32; 16], qp: i32) -> [i32; 16] {
    let mut t = [0i32; 16];
    for i in 0..4 {
        let r = &c[i * 4..i * 4 + 4];
        t[i * 4] = r[0] + r[1] + r[2] + r[3];
        t[i * 4 + 1] = r[0] + r[1] - r[2] - r[3];
        t[i * 4 + 2] = r[0] - r[1] - r[2] + r[3];
        t[i * 4 + 3] = r[0] - r[1] + r[2] - r[3];
    }
    let ls = 16 * NORM[(qp % 6) as usize][0];
    let mut out = [0i32; 16];
    for j in 0..4 {
        let f = [t[j], t[4 + j], t[8 + j], t[12 + j]];
        let g = [f[0] + f[1] + f[2] + f[3], f[0] + f[1] - f[2] - f[3], f[0] - f[1] - f[2] + f[3], f[0] - f[1] + f[2] - f[3]];
        for i in 0..4 {
            out[i * 4 + j] = if qp >= 36 { (g[i] * ls) << (qp / 6 - 6) } else { (g[i] * ls + (1 << (5 - qp / 6))) >> (6 - qp / 6) };
        }
    }
    out
}

/// DC della croma 4:2:0 (8.5.11): quattro valori in ordine di blocco.
pub fn chroma_dc(c: &[i32; 4], qp: i32) -> [i32; 4] {
    let f = [c[0] + c[1] + c[2] + c[3], c[0] - c[1] + c[2] - c[3], c[0] + c[1] - c[2] - c[3], c[0] - c[1] - c[2] + c[3]];
    let ls = 16 * NORM[(qp % 6) as usize][0];
    f.map(|f| ((f * ls) << (qp / 6)) >> 5)
}

/// I vicini di un blocco intra: `edge[4]` è p[-1,-1], `edge[5 + x]` è p[x,-1] (x fino a 15, per la croma e il 16x16),
/// `edge[3 - y]`... per il 4x4 la colonna sinistra sta in `left`.
pub struct Near {
    pub top: [u8; 16],
    pub left: [u8; 16],
    pub corner: u8,
    pub has_top: bool,
    pub has_left: bool,
}

/// Predizione Intra_4x4 (8.3.1.2) in `dst`. `near.top` ha 8 valori (quelli a destra già sostituiti se mancano).
pub fn intra4x4(mode: u8, near: &Near, dst: &mut [u8], at: usize, stride: usize) {
    // a[4] = p[-1,-1], a[5 + x] = p[x,-1], a[3 - y] = p[-1,y].
    let mut a = [0i32; 13];
    for x in 0..8 {
        a[5 + x] = near.top[x] as i32;
    }
    for y in 0..4 {
        a[3 - y] = near.left[y] as i32;
    }
    a[4] = near.corner as i32;
    let t = |x: i32| a[(5 + x) as usize];
    let l = |y: i32| a[(3 - y) as usize];
    let mut put = |x: usize, y: usize, v: i32| dst[at + y * stride + x] = v as u8;
    for y in 0..4i32 {
        for x in 0..4i32 {
            let v = match mode {
                0 => t(x),
                1 => l(y),
                2 => {
                    let st: i32 = (0..4).map(t).sum();
                    let sl: i32 = (0..4).map(l).sum();
                    match (near.has_top, near.has_left) {
                        (true, true) => (st + sl + 4) >> 3,
                        (false, true) => (sl + 2) >> 2,
                        (true, false) => (st + 2) >> 2,
                        _ => 128,
                    }
                }
                3 => {
                    if x == 3 && y == 3 {
                        (t(6) + 3 * t(7) + 2) >> 2
                    } else {
                        (t(x + y) + 2 * t(x + y + 1) + t(x + y + 2) + 2) >> 2
                    }
                }
                4 => {
                    let k = (4 + x - y) as usize;
                    (a[k - 1] + 2 * a[k] + a[k + 1] + 2) >> 2
                }
                5 => {
                    let z = 2 * x - y;
                    let x2 = x - (y >> 1);
                    if z >= 0 && z % 2 == 0 {
                        (t(x2 - 1) + t(x2) + 1) >> 1
                    } else if z > 0 {
                        (t(x2 - 2) + 2 * t(x2 - 1) + t(x2) + 2) >> 2
                    } else if z == -1 {
                        (l(0) + 2 * l(-1) + t(0) + 2) >> 2
                    } else {
                        (l(y - 1) + 2 * l(y - 2) + l(y - 3) + 2) >> 2
                    }
                }
                6 => {
                    let z = 2 * y - x;
                    let y2 = y - (x >> 1);
                    if z >= 0 && z % 2 == 0 {
                        (l(y2 - 1) + l(y2) + 1) >> 1
                    } else if z > 0 {
                        (l(y2 - 2) + 2 * l(y2 - 1) + l(y2) + 2) >> 2
                    } else if z == -1 {
                        (l(0) + 2 * l(-1) + t(0) + 2) >> 2
                    } else {
                        (t(x - 1) + 2 * t(x - 2) + t(x - 3) + 2) >> 2
                    }
                }
                7 => {
                    let x2 = x + (y >> 1);
                    if y % 2 == 0 { (t(x2) + t(x2 + 1) + 1) >> 1 } else { (t(x2) + 2 * t(x2 + 1) + t(x2 + 2) + 2) >> 2 }
                }
                _ => {
                    let z = x + 2 * y;
                    let y2 = y + (x >> 1);
                    if z > 5 {
                        l(3)
                    } else if z == 5 {
                        (l(2) + 3 * l(3) + 2) >> 2
                    } else if z % 2 == 0 {
                        (l(y2) + l(y2 + 1) + 1) >> 1
                    } else {
                        (l(y2) + 2 * l(y2 + 1) + l(y2 + 2) + 2) >> 2
                    }
                }
            };
            put(x as usize, y as usize, v);
        }
    }
}

/// Predizione Intra_16x16 (8.3.3).
pub fn intra16(mode: u8, near: &Near, dst: &mut [u8], at: usize, stride: usize) {
    let (t, l) = (&near.top, &near.left);
    match mode {
        0 => (0..16).for_each(|y| dst[at + y * stride..at + y * stride + 16].copy_from_slice(t)),
        1 => (0..16).for_each(|y| dst[at + y * stride..at + y * stride + 16].fill(l[y])),
        2 => {
            let st: i32 = t.iter().map(|&v| v as i32).sum();
            let sl: i32 = l.iter().map(|&v| v as i32).sum();
            let v = match (near.has_top, near.has_left) {
                (true, true) => (st + sl + 16) >> 5,
                (false, true) => (sl + 8) >> 4,
                (true, false) => (st + 8) >> 4,
                _ => 128,
            };
            (0..16).for_each(|y| dst[at + y * stride..at + y * stride + 16].fill(v as u8));
        }
        _ => plane(near, 16, 5, dst, at, stride),
    }
}

/// Piano (8.3.3.4 e 8.3.4.4) per un lato di `n` (16 la luma, 8 la croma 4:2:0, che usa 34 al posto di 5 * 4... qui
/// `k`: 5 per la luma con `>> 6` dopo `* 5`, 34 per la croma).
fn plane(near: &Near, n: usize, k: i32, dst: &mut [u8], at: usize, stride: usize) {
    let h_ = n as i32 / 2;
    let top = |x: i32| if x < 0 { near.corner as i32 } else { near.top[x as usize] as i32 };
    let left = |y: i32| if y < 0 { near.corner as i32 } else { near.left[y as usize] as i32 };
    let (mut hh, mut vv) = (0, 0);
    for i in 0..h_ {
        hh += (i + 1) * (top(h_ + i) - top(h_ - 2 - i));
        vv += (i + 1) * (left(h_ + i) - left(h_ - 2 - i));
    }
    let a = 16 * (left(n as i32 - 1) + top(n as i32 - 1));
    let (b, c) = ((k * hh + 32) >> 6, (k * vv + 32) >> 6);
    for y in 0..n {
        for x in 0..n {
            dst[at + y * stride + x] = clip((a + b * (x as i32 - h_ + 1) + c * (y as i32 - h_ + 1) + 16) >> 5);
        }
    }
}

/// Predizione della croma 4:2:0 (8.3.4), un blocco 8x8.
pub fn intra_chroma(mode: u8, near: &Near, dst: &mut [u8], at: usize, stride: usize) {
    match mode {
        0 => {
            for (bx, by) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
                let st: i32 = near.top[bx..bx + 4].iter().map(|&v| v as i32).sum();
                let sl: i32 = near.left[by..by + 4].iter().map(|&v| v as i32).sum();
                let (t, l) = (near.has_top, near.has_left);
                let both = (st + sl + 4) >> 3;
                let (top, left) = ((st + 2) >> 2, (sl + 2) >> 2);
                let v = if (bx, by) == (4, 0) {
                    if t { top } else if l { left } else { 128 }
                } else if (bx, by) == (0, 4) {
                    if l { left } else if t { top } else { 128 }
                } else if t && l {
                    both
                } else if l {
                    left
                } else if t {
                    top
                } else {
                    128
                };
                for y in 0..4 {
                    dst[at + (by + y) * stride + bx..at + (by + y) * stride + bx + 4].fill(v as u8);
                }
            }
        }
        1 => (0..8).for_each(|y| dst[at + y * stride..at + y * stride + 8].fill(near.left[y])),
        2 => (0..8).for_each(|y| dst[at + y * stride..at + y * stride + 8].copy_from_slice(&near.top[..8])),
        _ => plane(near, 8, 34, dst, at, stride),
    }
}

/// La trasformata inversa di 8 valori (8.5.13.2, equazioni da 8-358 a 8-381).
#[inline(always)]
fn idct8([d0, d1, d2, d3, d4, d5, d6, d7]: [i32; 8]) -> [i32; 8] {
    let e = [d0 + d4, d5 - d3 - d7 - (d7 >> 1), d0 - d4, d1 + d7 - d3 - (d3 >> 1), (d2 >> 1) - d6, d7 - d1 + d5 + (d5 >> 1), d2 + (d6 >> 1), d3 + d5 + d1 + (d1 >> 1)];
    let f = [e[0] + e[6], e[1] + (e[7] >> 2), e[2] + e[4], e[3] + (e[5] >> 2), e[2] - e[4], (e[3] >> 2) - e[5], e[0] - e[6], e[7] - (e[1] >> 2)];
    [f[0] + f[7], f[2] + f[5], f[4] + f[3], f[6] + f[1], f[6] - f[1], f[4] - f[3], f[2] - f[5], f[0] - f[7]]
}

/// Trasformata inversa 8x8 sommata alla predizione già in `dst`. `rows`: un bit per ogni riga di `d` che non è tutta zero.
pub fn idct8_add(d: &[i32; 64], rows: u32, dst: &mut [u8], at: usize, stride: usize) {
    let mut h = [0i32; 64];
    for i in (0..8).filter(|i| rows >> i & 1 == 1) {
        h[i * 8..i * 8 + 8].copy_from_slice(&idct8(core::array::from_fn(|j| d[i * 8 + j])));
    }
    let mut r = [0i32; 64];
    for j in 0..8 {
        for (i, v) in idct8(core::array::from_fn(|i| h[i * 8 + j])).into_iter().enumerate() {
            r[i * 8 + j] = v;
        }
    }
    for (i, r) in r.chunks_exact(8).enumerate() {
        for (p, r) in dst[at + i * stride..at + i * stride + 8].iter_mut().zip(r) {
            *p = clip(*p as i32 + ((r + 32) >> 6));
        }
    }
}

/// Come [`dc_add`] per un blocco 8x8.
pub fn dc8_add(dc: i32, dst: &mut [u8], at: usize, stride: usize) {
    let v = (dc + 32) >> 6;
    if v == 0 {
        return;
    }
    for i in 0..8 {
        for p in &mut dst[at + i * stride..at + i * stride + 8] {
            *p = clip(*p as i32 + v);
        }
    }
}

/// Predizione Intra_8x8 (8.3.2.2) in `dst`. `near.top` ha 16 valori se c'è (quelli a destra già sostituiti se mancano);
/// `corner` dice se c'è anche l'angolo.
pub fn intra8x8(mode: u8, near: &Near, corner: bool, dst: &mut [u8], at: usize, stride: usize) {
    // I vicini in fila: a[7 - y] = p[-1, y], a[8] = p[-1, -1], a[9 + x] = p[x, -1]; `raw` prima del filtro (8.3.2.2.1).
    let mut raw = [0i32; 25];
    for (r, &l) in raw[..8].iter_mut().rev().zip(&near.left) {
        *r = l as i32;
    }
    raw[8] = near.corner as i32;
    for (r, &t) in raw[9..].iter_mut().zip(&near.top) {
        *r = t as i32;
    }
    let mut a = [0i32; 25];
    let (first, last) = (if near.has_left { 0 } else if corner { 8 } else { 9 }, if near.has_top { 24 } else if corner { 8 } else { 7 });
    for k in 0..25 {
        // Chi non c'è lo sostituisce il campione stesso: ai due capi, e attorno all'angolo quando manca.
        let there = |i: usize| (first..=last).contains(&i) && (corner || i != 8);
        let (b, f) = (if k > 0 && there(k - 1) { raw[k - 1] } else { raw[k] }, if k < 24 && there(k + 1) { raw[k + 1] } else { raw[k] });
        a[k] = (b + 2 * raw[k] + f + 2) >> 2;
    }
    let t = |x: usize| a[9 + x];
    let l = |y: usize| a[7 - y];
    let two = |i: usize| (a[i] + a[i + 1] + 1) >> 1;
    let three = |i: usize| (a[i] + 2 * a[i + 1] + a[i + 2] + 2) >> 2;
    let dc = {
        let (st, sl): (i32, i32) = ((0..8).map(t).sum(), (0..8).map(l).sum());
        match (near.has_top, near.has_left) {
            (true, true) => (st + sl + 8) >> 4,
            (false, true) => (sl + 4) >> 3,
            (true, false) => (st + 4) >> 3,
            _ => 128,
        }
    };
    for y in 0..8usize {
        let row = &mut dst[at + y * stride..at + y * stride + 8];
        for (x, p) in row.iter_mut().enumerate() {
            *p = match mode {
                0 => t(x),
                1 => l(y),
                2 => dc,
                3 if x + y == 14 => (t(14) + 3 * t(15) + 2) >> 2,
                3 => three(9 + x + y),
                // In diagonale: i tre vicini centrati sull'angolo, spostati di x - y.
                4 => three(7 + x - y),
                5 => match 2 * x as i32 - y as i32 {
                    z if z >= 0 && z % 2 == 0 => two(8 + x - y / 2),
                    -1 => three(7),
                    z if z > 0 => three(7 + x - y / 2),
                    // p[-1, y - 2x - 1], p[-1, y - 2x - 2], p[-1, y - 2x - 3].
                    _ => three(8 - (y - 2 * x)),
                },
                6 => match 2 * y as i32 - x as i32 {
                    z if z >= 0 && z % 2 == 0 => two(7 - (y - x / 2)),
                    z if z > 0 => three(7 - (y - x / 2)),
                    -1 => three(7),
                    // p[x - 2y - 1, -1], p[x - 2y - 2, -1], p[x - 2y - 3, -1].
                    _ => three(9 + x - 2 * y - 3),
                },
                7 if y % 2 == 0 => two(9 + x + y / 2),
                7 => three(9 + x + y / 2),
                _ => match x + 2 * y {
                    z if z > 13 => l(7),
                    13 => (l(6) + 3 * l(7) + 2) >> 2,
                    z if z % 2 == 0 => two(7 - (y + x / 2) - 1),
                    _ => three(7 - (y + x / 2) - 2),
                },
            } as u8;
        }
    }
}
