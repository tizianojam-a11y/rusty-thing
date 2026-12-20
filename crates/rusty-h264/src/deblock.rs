//! Filtro dei bordi dei blocchi (8.7), macroblocco per macroblocco, a file: la slice filtra la fila sopra appena ha finito
//! una fila ([`rows`]), quando i punti e i macroblocchi sono ancora in cache; alla fine dell'immagine [`filter`] fa il resto.
//! Filtrata tutta dopo, l'immagine (360p: 353 KB di punti e 246 KB di macroblocchi) non stava più nella cache da 256 KB e il
//! filtro passava due terzi del tempo ad aspettare la PSRAM (profilatore, 2026-12-20).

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

/// Filtra le fila di campioni attraverso il bordo: p0 = s[at - step], q0 = s[at], e così via.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn line(s: &mut [u8], at: usize, step: usize, bs: u8, alpha: i32, beta: i32, tc0: i32, chroma: bool) {
    let (ip0, iq0, ip1, iq1) = (at - step, at, at - 2 * step, at + step);
    let (p0, q0, p1, q1) = (s[ip0] as i32, s[iq0] as i32, s[ip1] as i32, s[iq1] as i32);
    if (p0 - q0).abs() >= alpha || (p1 - p0).abs() >= beta || (q1 - q0).abs() >= beta {
        return;
    }
    if chroma {
        if bs < 4 {
            let tc = tc0 + 1;
            let d = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
            s[ip0] = clip(p0 + d);
            s[iq0] = clip(q0 - d);
        } else {
            s[ip0] = ((2 * p1 + p0 + q1 + 2) >> 2) as u8;
            s[iq0] = ((2 * q1 + q0 + p1 + 2) >> 2) as u8;
        }
        return;
    }
    let (ip2, iq2) = (at - 3 * step, at + 2 * step);
    let (p2, q2) = (s[ip2] as i32, s[iq2] as i32);
    let (ap, aq) = ((p2 - p0).abs(), (q2 - q0).abs());
    if bs < 4 {
        let tc = tc0 + (ap < beta) as i32 + (aq < beta) as i32;
        let d = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
        s[ip0] = clip(p0 + d);
        s[iq0] = clip(q0 - d);
        if ap < beta {
            s[ip1] = (p1 + ((p2 + ((p0 + q0 + 1) >> 1) - (p1 << 1)) >> 1).clamp(-tc0, tc0)) as u8;
        }
        if aq < beta {
            s[iq1] = (q1 + ((q2 + ((p0 + q0 + 1) >> 1) - (q1 << 1)) >> 1).clamp(-tc0, tc0)) as u8;
        }
    } else {
        let strong = (p0 - q0).abs() < ((alpha >> 2) + 2);
        if ap < beta && strong {
            let p3 = s[at - 4 * step] as i32;
            s[ip0] = ((p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3) as u8;
            s[ip1] = ((p2 + p1 + p0 + q0 + 2) >> 2) as u8;
            s[ip2] = ((2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3) as u8;
        } else {
            s[ip0] = ((2 * p1 + p0 + q1 + 2) >> 2) as u8;
        }
        if aq < beta && strong {
            let q3 = s[at + 3 * step] as i32;
            s[iq0] = ((p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3) as u8;
            s[iq1] = ((p0 + q0 + q1 + q2 + 2) >> 2) as u8;
            s[iq2] = ((2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3) as u8;
        } else {
            s[iq0] = ((2 * q1 + q0 + p1 + 2) >> 2) as u8;
        }
    }
}

fn luma_qp(m: &Mb) -> i32 {
    if m.intra == 3 { 0 } else { m.qp as i32 }
}

fn chroma_qp(m: &Mb, cc: usize, offset: [i32; 2]) -> i32 {
    if m.intra == 3 { qpc(offset[cc]) } else { m.qpc[cc] as i32 }
}

/// Dentro il macroblocco tutti i bordi hanno forza 0: inter, nessun coefficiente nella luma, un moto solo.
fn calm(m: &Mb) -> bool {
    m.intra == 0
        && m.cbf & 0xFFFF == 0
        && m.refi.iter().all(|r| r.iter().all(|&x| x == r[0]))
        && m.mv.iter().all(|l| l.iter().all(|&v| v == l[0]))
}

/// Filtra il resto dell'immagine e finisce la copia nel formato del PPA.
pub fn filter(pic: &mut Picture, chroma_offset: [i32; 2], mut mover: Option<&mut crate::packed::Mover>) {
    rows(pic, chroma_offset, pic.h, mover.as_deref_mut());
    let Picture { planes, h, packed, copied, .. } = pic;
    if let Some(k) = packed {
        k.rows(planes, *copied, 8 * *h, mover.as_deref_mut());
        *copied = 8 * *h;
        if let Some(m) = mover {
            m.wait();
        }
    }
}

/// Filtra le file di macroblocchi da `pic.filtered` a `to` esclusa. Vanno filtrate quando la fila sotto è decodificata:
/// la sua predizione intra legge i punti di sopra non ancora filtrati.
pub fn rows(pic: &mut Picture, chroma_offset: [i32; 2], to: usize, mut mover: Option<&mut crate::packed::Mover>) {
    crate::skip!(1);
    let from = pic.filtered;
    if to <= from {
        return;
    }
    pic.filtered = to;
    let Picture { planes, mbs, w, filter, base, packed, copied, .. } = pic;
    let (w, base) = (*w, *base);
    for addr in from * w..to * w {
        // Finita una fila di macroblocchi, la prossima cambia al più 3 righe della luma sopra al bordo (e una della croma):
        // le altre sono finite, e ancora in cache. Si copiano nel formato del PPA.
        if addr % w == 0
            && addr > from * w
            && let Some(k) = packed
        {
            let end = 8 * (addr / w) - 2;
            k.rows(planes, *copied, end, mover.as_deref_mut());
            *copied = end;
        }
        let [luma, cb, cr] = &mut *planes;
        let mut chroma = [cb, cr];
        let q = &mbs[addr];
        if q.slice <= base {
            continue;
        }
        let (disable, off_a, off_b) = filter[(q.slice - base) as usize - 1];
        if disable == 1 {
            continue;
        }
        let (mx, my) = (addr % w, addr / w);
        let inner = !calm(q);
        for dir in 0..2 {
            // dir 0: bordi verticali (p a sinistra), 1: orizzontali (p sopra).
            let has_mb_edge = if dir == 0 { mx > 0 } else { my > 0 };
            let nb = if dir == 0 { addr.wrapping_sub(1) } else { addr.wrapping_sub(w) };
            let mb_edge_ok = has_mb_edge && !(disable == 2 && mbs[nb].slice != q.slice);
            for e in 0..4 {
                if (e == 0 && !mb_edge_ok) || (e > 0 && !inner) {
                    continue;
                }
                let p_mb = if e == 0 { &mbs[nb] } else { q };
                let mut bs = [0u8; 4];
                for (k, b) in bs.iter_mut().enumerate() {
                    let (bq, bp) = if dir == 0 { (k * 4 + e, if e == 0 { k * 4 + 3 } else { k * 4 + e - 1 }) } else { (e * 4 + k, if e == 0 { 12 + k } else { (e - 1) * 4 + k }) };
                    *b = strength(p_mb, bp, q, bq, e == 0);
                }
                if bs == [0; 4] {
                    continue;
                }
                // Luma.
                let qav = (luma_qp(p_mb) + luma_qp(q) + 1) >> 1;
                let ia = (qav + off_a).clamp(0, 51) as usize;
                let ib = (qav + off_b).clamp(0, 51) as usize;
                let (alpha, beta) = (ALPHA[ia] as i32, BETA[ib] as i32);
                if alpha != 0 && beta != 0 {
                    let stride = luma.width;
                    let step = if dir == 0 { 1 } else { stride };
                    let along = if dir == 0 { stride } else { 1 };
                    for (k, &b) in bs.iter().enumerate() {
                        if b == 0 {
                            continue;
                        }
                        let tc0 = if b < 4 { TC0[b as usize - 1][ia] as i32 } else { 0 };
                        let (x, y) = if dir == 0 { (mx * 16 + e * 4, my * 16 + k * 4) } else { (mx * 16 + k * 4, my * 16 + e * 4) };
                        let at = y * stride + x;
                        for i in 0..4 {
                            line(&mut luma.data, at + i * along, step, b, alpha, beta, tc0, false);
                        }
                    }
                }
                // Croma: i bordi 0 e 2 della luma, ogni campione col bS della luma accanto.
                if e % 2 == 1 {
                    continue;
                }
                for (cc, pl) in chroma.iter_mut().enumerate() {
                    let qav = (chroma_qp(p_mb, cc, chroma_offset) + chroma_qp(q, cc, chroma_offset) + 1) >> 1;
                    let ia = (qav + off_a).clamp(0, 51) as usize;
                    let ib = (qav + off_b).clamp(0, 51) as usize;
                    let (alpha, beta) = (ALPHA[ia] as i32, BETA[ib] as i32);
                    if alpha == 0 || beta == 0 {
                        continue;
                    }
                    let stride = pl.width;
                    let step = if dir == 0 { 1 } else { stride };
                    let along = if dir == 0 { stride } else { 1 };
                    let (x, y) = if dir == 0 { (mx * 8 + e * 2, my * 8) } else { (mx * 8, my * 8 + e * 2) };
                    let at = y * stride + x;
                    for i in 0..8 {
                        let b = bs[i / 2];
                        if b == 0 {
                            continue;
                        }
                        let tc0 = if b < 4 { TC0[b as usize - 1][ia] as i32 } else { 0 };
                        line(&mut pl.data, at + i * along, step, b, alpha, beta, tc0, true);
                    }
                }
            }
        }
    }
    if let Some(k) = packed {
        let end = 8 * to - 2;
        k.rows(planes, *copied, end, mover.as_deref_mut());
        *copied = end;
    }
}
