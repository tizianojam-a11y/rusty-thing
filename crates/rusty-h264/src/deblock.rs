//! Filtro dei bordi dei blocchi (8.7), su un'immagine intera già decodificata, macroblocco per macroblocco.

use crate::mb::Mb;
use crate::recon::clip;
use crate::slice::Picture;
use crate::tables::{ALPHA, BETA, TC0, qpc};

/// Forza del bordo (8.7.2.1) fra il blocco `p` (macroblocco `mp`, blocco 4x4 `bp`) e `q`.
fn strength(mp: &Mb, bp: usize, mq: &Mb, bq: usize, mb_edge: bool) -> u8 {
    if mp.intra != 0 || mq.intra != 0 {
        return if mb_edge { 4 } else { 3 };
    }
    if mp.cbf >> bp & 1 == 1 || mq.cbf >> bq & 1 == 1 {
        return 2;
    }
    let (kp, kq) = ((bp / 4 / 2) * 2 + (bp % 4) / 2, (bq / 4 / 2) * 2 + (bq % 4) / 2);
    let refs = |m: &Mb, k: usize| [if m.refi[0][k] >= 0 { m.refid[0][k] } else { u32::MAX }, if m.refi[1][k] >= 0 { m.refid[1][k] } else { u32::MAX }];
    let (rp, rq) = (refs(mp, kp), refs(mq, kq));
    let count = |r: [u32; 2]| r.iter().filter(|&&x| x != u32::MAX).count();
    if count(rp) != count(rq) {
        return 1;
    }
    let far = |a: [i16; 2], b: [i16; 2]| (a[0] as i32 - b[0] as i32).abs() >= 4 || (a[1] as i32 - b[1] as i32).abs() >= 4;
    let (mvp, mvq) = (mp.mv, mq.mv);
    if count(rp) == 1 {
        let lp = if rp[0] != u32::MAX { 0 } else { 1 };
        let lq = if rq[0] != u32::MAX { 0 } else { 1 };
        return (rp[lp] != rq[lq] || far(mvp[lp][bp], mvq[lq][bq])) as u8;
    }
    // Due vettori ciascuno.
    let same_set = (rp[0] == rq[0] && rp[1] == rq[1]) || (rp[0] == rq[1] && rp[1] == rq[0]);
    if !same_set {
        return 1;
    }
    if rp[0] != rp[1] {
        if rp[0] == rq[0] {
            (far(mvp[0][bp], mvq[0][bq]) || far(mvp[1][bp], mvq[1][bq])) as u8
        } else {
            (far(mvp[0][bp], mvq[1][bq]) || far(mvp[1][bp], mvq[0][bq])) as u8
        }
    } else {
        let straight = far(mvp[0][bp], mvq[0][bq]) || far(mvp[1][bp], mvq[1][bq]);
        let crossed = far(mvp[0][bp], mvq[1][bq]) || far(mvp[1][bp], mvq[0][bq]);
        (straight && crossed) as u8
    }
}

/// Filtra una fila di campioni attraverso il bordo: `s[at - k * step]` è p_k-1... qui p0 = s[at - step], q0 = s[at].
#[inline]
#[allow(clippy::too_many_arguments)]
fn line(s: &mut [u8], at: usize, step: usize, bs: u8, alpha: i32, beta: i32, tc0: i32, chroma: bool) {
    let g = |s: &[u8], k: isize| s[(at as isize + k * step as isize) as usize] as i32;
    let (p0, p1, q0, q1) = (g(s, -1), g(s, -2), g(s, 0), g(s, 1));
    if (p0 - q0).abs() >= alpha || (p1 - p0).abs() >= beta || (q1 - q0).abs() >= beta {
        return;
    }
    let set = |s: &mut [u8], k: isize, v: i32| s[(at as isize + k * step as isize) as usize] = v as u8;
    if chroma {
        if bs < 4 {
            let tc = tc0 + 1;
            let d = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
            set(s, -1, clip(p0 + d) as i32);
            set(s, 0, clip(q0 - d) as i32);
        } else {
            set(s, -1, (2 * p1 + p0 + q1 + 2) >> 2);
            set(s, 0, (2 * q1 + q0 + p1 + 2) >> 2);
        }
        return;
    }
    let (p2, q2) = (g(s, -3), g(s, 2));
    let (ap, aq) = ((p2 - p0).abs(), (q2 - q0).abs());
    if bs < 4 {
        let tc = tc0 + (ap < beta) as i32 + (aq < beta) as i32;
        let d = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
        set(s, -1, clip(p0 + d) as i32);
        set(s, 0, clip(q0 - d) as i32);
        if ap < beta {
            set(s, -2, p1 + ((p2 + ((p0 + q0 + 1) >> 1) - (p1 << 1)) >> 1).clamp(-tc0, tc0));
        }
        if aq < beta {
            set(s, 1, q1 + ((q2 + ((p0 + q0 + 1) >> 1) - (q1 << 1)) >> 1).clamp(-tc0, tc0));
        }
    } else {
        let (p3, q3) = (g(s, -4), g(s, 3));
        let strong = (p0 - q0).abs() < ((alpha >> 2) + 2);
        if ap < beta && strong {
            set(s, -1, (p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3);
            set(s, -2, (p2 + p1 + p0 + q0 + 2) >> 2);
            set(s, -3, (2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3);
        } else {
            set(s, -1, (2 * p1 + p0 + q1 + 2) >> 2);
        }
        if aq < beta && strong {
            set(s, 0, (p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3);
            set(s, 1, (p0 + q0 + q1 + q2 + 2) >> 2);
            set(s, 2, (2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3);
        } else {
            set(s, 0, (2 * q1 + q0 + p1 + 2) >> 2);
        }
    }
}

fn luma_qp(m: &Mb) -> i32 {
    if m.intra == 3 { 0 } else { m.qp as i32 }
}

fn chroma_qp(m: &Mb, cc: usize, offset: [i32; 2]) -> i32 {
    if m.intra == 3 { qpc(offset[cc]) } else { m.qpc[cc] as i32 }
}

pub fn filter(pic: &mut Picture, chroma_offset: [i32; 2]) {
    let (w, h) = (pic.w, pic.h);
    for addr in 0..w * h {
        let q = pic.mbs[addr];
        if q.slice == 0 {
            continue;
        }
        let (disable, off_a, off_b) = pic.filter[q.slice as usize - 1];
        if disable == 1 {
            continue;
        }
        let (mx, my) = (addr % w, addr / w);
        for dir in 0..2 {
            // dir 0: bordi verticali (p a sinistra), 1: orizzontali (p sopra).
            let has_mb_edge = if dir == 0 { mx > 0 } else { my > 0 };
            let nb = if dir == 0 { addr.wrapping_sub(1) } else { addr.wrapping_sub(w) };
            let mb_edge_ok = has_mb_edge && !(disable == 2 && pic.mbs[nb].slice != q.slice);
            for e in 0..4 {
                if e == 0 && !mb_edge_ok {
                    continue;
                }
                let p_mb = if e == 0 { pic.mbs[nb] } else { q };
                let mut bs = [0u8; 4];
                for (k, b) in bs.iter_mut().enumerate() {
                    let (bq, bp) = if dir == 0 { (k * 4 + e, if e == 0 { k * 4 + 3 } else { k * 4 + e - 1 }) } else { (e * 4 + k, if e == 0 { 12 + k } else { (e - 1) * 4 + k }) };
                    *b = strength(&p_mb, bp, &q, bq, e == 0);
                }
                if bs == [0; 4] {
                    continue;
                }
                // Luma.
                let qav = (luma_qp(&p_mb) + luma_qp(&q) + 1) >> 1;
                let ia = (qav + off_a).clamp(0, 51) as usize;
                let ib = (qav + off_b).clamp(0, 51) as usize;
                let (alpha, beta) = (ALPHA[ia] as i32, BETA[ib] as i32);
                if alpha != 0 && beta != 0 {
                    let pl = &mut pic.planes[0];
                    let stride = pl.width;
                    for (k, &b) in bs.iter().enumerate() {
                        if b == 0 {
                            continue;
                        }
                        let tc0 = if b < 4 { TC0[b as usize - 1][ia] as i32 } else { 0 };
                        for i in 0..4 {
                            let (x, y) = if dir == 0 { (mx * 16 + e * 4, my * 16 + k * 4 + i) } else { (mx * 16 + k * 4 + i, my * 16 + e * 4) };
                            let step = if dir == 0 { 1 } else { stride };
                            line(&mut pl.data, y * stride + x, step, b, alpha, beta, tc0, false);
                        }
                    }
                }
                // Croma: i bordi 0 e 2 della luma, ogni campione col bS della luma accanto.
                if e % 2 == 1 {
                    continue;
                }
                for cc in 0..2 {
                    let qav = (chroma_qp(&p_mb, cc, chroma_offset) + chroma_qp(&q, cc, chroma_offset) + 1) >> 1;
                    let ia = (qav + off_a).clamp(0, 51) as usize;
                    let ib = (qav + off_b).clamp(0, 51) as usize;
                    let (alpha, beta) = (ALPHA[ia] as i32, BETA[ib] as i32);
                    if alpha == 0 || beta == 0 {
                        continue;
                    }
                    let pl = &mut pic.planes[1 + cc];
                    let stride = pl.width;
                    for i in 0..8 {
                        let b = bs[i / 2];
                        if b == 0 {
                            continue;
                        }
                        let tc0 = if b < 4 { TC0[b as usize - 1][ia] as i32 } else { 0 };
                        let (x, y) = if dir == 0 { (mx * 8 + e * 2, my * 8 + i) } else { (mx * 8 + i, my * 8 + e * 2) };
                        let step = if dir == 0 { 1 } else { stride };
                        line(&mut pl.data, y * stride + x, step, b, alpha, beta, tc0, true);
                    }
                }
            }
        }
    }
}
