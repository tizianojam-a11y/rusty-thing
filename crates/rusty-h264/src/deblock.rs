//! Filtro dei bordi dei blocchi (8.7), macroblocco per macroblocco, a file: la slice filtra la fila sopra appena ha finito
//! una fila ([`rows`]), quando i punti e i macroblocchi sono ancora in cache; alla fine dell'immagine [`filter`] fa il resto.
//! Filtrata tutta dopo, l'immagine (360p: 353 KB di punti e 246 KB di macroblocchi) non stava più nella cache da 256 KB e il
//! filtro passava due terzi del tempo ad aspettare la PSRAM (profilatore, 2026-12-20).

use crate::edges::{self, Row, Work, four, turn_in, turn_out};
use crate::inter::Plane;
use crate::mb::Mb;
use crate::recon::clip;
use crate::slice::Picture;
use crate::tables::{ALPHA, BETA, TC0, qpc};

/// Il moto cambia fra il blocco 4x4 `bp` di `mp` e `bq` di `mq` (8.7.2.1): altri quadri di riferimento, o vettori lontani
/// un campione intero.
fn moved(mp: &Mb, bp: usize, mq: &Mb, bq: usize) -> bool {
    let (kp, kq) = ((bp / 4 / 2) * 2 + (bp % 4) / 2, (bq / 4 / 2) * 2 + (bq % 4) / 2);
    let refs = |m: &Mb, k: usize| [if m.refi[0][k] >= 0 { m.refid[0][k] } else { u32::MAX }, if m.refi[1][k] >= 0 { m.refid[1][k] } else { u32::MAX }];
    let (rp, rq) = (refs(mp, kp), refs(mq, kq));
    let far = |a: [i16; 2], b: [i16; 2]| (a[0] as i32 - b[0] as i32 + 3) as u32 > 6 || (a[1] as i32 - b[1] as i32 + 3) as u32 > 6;
    let (p, q) = ([mp.mv[0][bp], mp.mv[1][bp]], [mq.mv[0][bq], mq.mv[1][bq]]);
    // Una lista che non si usa non ha un vettore da confrontare.
    let apart = |lp: usize, lq: usize| rp[lp] != u32::MAX && far(p[lp], q[lq]);
    let straight = rp == rq;
    let crossed = rp[0] == rq[1] && rp[1] == rq[0];
    match (straight, crossed) {
        (false, false) => true,
        (true, false) => apart(0, 0) || apart(1, 1),
        (false, true) => apart(0, 1) || apart(1, 0),
        (true, true) => (apart(0, 0) || apart(1, 1)) && (apart(0, 1) || apart(1, 0)),
    }
}

/// Un moto solo per tutto il macroblocco inter.
fn one_motion(m: &Mb) -> bool {
    m.intra == 0 && m.refi.iter().all(|r| r.iter().all(|&x| x == r[0])) && m.mv.iter().all(|l| l.iter().all(|&v| v == l[0]))
}

/// Le forze dei quattro pezzi del bordo `e` di `q`, verticale (`dir` 0) o orizzontale; `p` è il macroblocco dall'altra
/// parte, che per i bordi interni è `q`.
#[inline(always)]
fn strengths(p: &Mb, q: &Mb, dir: usize, e: usize) -> [u8; 4] {
    if p.intra != 0 || q.intra != 0 {
        return [if e == 0 { 4 } else { 3 }; 4];
    }
    let blocks = |k: usize| {
        let (bq, bp) = if dir == 0 { (k * 4 + e, k * 4 + e.wrapping_sub(1) % 4) } else { (e * 4 + k, e.wrapping_sub(1) % 4 * 4 + k) };
        (bp, bq)
    };
    // Con un moto solo di qua e di là, la risposta è la stessa per tutto il bordo; dentro il macroblocco è no.
    let whole = if e > 0 { q.one.then_some(false) } else { (p.one && q.one).then(|| moved(p, blocks(0).0, q, blocks(0).1)) };
    core::array::from_fn(|k| {
        let (bp, bq) = blocks(k);
        if (p.cbf >> bp | q.cbf >> bq) & 1 == 1 { 2 } else { whole.unwrap_or_else(|| moved(p, bp, q, bq)) as u8 }
    })
}

/// Filtra le fila di campioni attraverso il bordo: p0 = s[at - step], q0 = s[at], e così via.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn line(s: &mut [u8], at: usize, step: usize, bs: u8, alpha: i32, beta: i32, tc0: i32, chroma: bool) {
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

/// Le soglie di un bordo: alpha, beta e l'indice in [`TC0`].
fn limits(qp: i32, off_a: i32, off_b: i32) -> (u8, u8, usize) {
    let ia = (qp + off_a).clamp(0, 51) as usize;
    (ALPHA[ia], BETA[(qp + off_b).clamp(0, 51) as usize], ia)
}

/// I bordi della luma di un macroblocco in una direzione. `limits[0]` è per il bordo del macroblocco, `[1]` per gli altri.
#[inline(always)]
fn luma_edges(pl: &mut Plane, (x, y): (usize, usize), dir: usize, bs: &[[u8; 4]; 4], limits: [(u8, u8, usize); 2], work: &mut Work) {
    let stride = pl.width;
    let at = y * stride + x;
    let s = &mut pl.data[..];
    // I bordi verticali si filtrano su una copia girata: 4 colonne prima del macroblocco e le sue 16. Il gruppo `g`
    // comincia alla colonna `4g - 4`, e serve ai bordi `g` e `g - 1`.
    let Work { edge, turned, .. } = work;
    let on = |e: usize| e < 4 && bs[e] != [0; 4] && limits[(e > 0) as usize].0 != 0 && limits[(e > 0) as usize].1 != 0;
    let used = |g: usize| on(g) || g > 0 && on(g - 1);
    let from = |g: usize| move |r: usize| at + r * stride + 4 * g - 4;
    if dir == 0 {
        for g in (0..5).filter(|&g| used(g)) {
            turn_in(s, from(g), &mut turned[g]);
        }
    }
    for e in (0..4).filter(|&e| on(e)) {
        let (alpha, beta, ia) = limits[(e > 0) as usize];
        // Il primo campione di q0, il passo fra le righe, e tutto ciò che il filtro tocca.
        let (s, at, step) = if dir == 1 {
            (&mut *s, at + 4 * e * stride, stride)
        } else {
            // SAFETY: `Row` sono 16 byte senza buchi, e gli array si toccano: 20 righe da 16.
            (unsafe { core::slice::from_raw_parts_mut(turned.as_mut_ptr().cast::<u8>(), 320) }, (4 + 4 * e) * 16, 16)
        };
        if bs[e][0] == 4 {
            for i in 0..16 {
                line(s, at + i, step, 4, alpha as i32, beta as i32, 0, false);
            }
            continue;
        }
        for (k, &b) in bs[e].iter().enumerate() {
            four(&mut edge.alpha, k, alpha);
            four(&mut edge.beta, k, beta);
            four(&mut edge.on, k, if b > 0 { 255 } else { 0 });
            four(&mut edge.tc, k, if b > 0 { TC0[b as usize - 1][ia] } else { 0 });
        }
        let rows = &mut s[at - 3 * step..at + 2 * step + 16];
        // SAFETY: le sei righe attorno al bordo stanno in `rows`; cominciano a un multiplo di 16, perché i piani cominciano
        // lì (`inter::Bytes`) e hanno righe di macroblocchi interi, e la copia girata è di `Row`.
        unsafe { edges::luma(rows.as_mut_ptr(), step, edge) };
    }
    if dir == 0 {
        for g in (0..5).filter(|&g| used(g)) {
            turn_out(s, from(g), &turned[g]);
        }
    }
}

/// I bordi dei due colori: quelli 0 e 2 della luma, ogni campione con la forza della luma accanto. Blu e rosso si filtrano
/// insieme, otto campioni l'uno, sempre su una copia.
#[inline(always)]
fn chroma_edges(planes: &mut [&mut Plane; 2], (x, y): (usize, usize), dir: usize, bs: &[[u8; 4]; 4], limits: [[(u8, u8, usize); 2]; 2], work: &mut Work) {
    let Work { edge, rows, both, .. } = work;
    let stride = planes[0].width;
    let at = y * stride + x;
    for e in [0, 2] {
        let k = (e > 0) as usize;
        let l = [limits[0][k], limits[1][k]];
        if bs[e] == [0; 4] || l.iter().all(|l| l.0 == 0 || l.1 == 0) {
            continue;
        }
        let strong = bs[e][0] == 4;
        for (part, l) in l.iter().enumerate() {
            for half in 0..2 {
                four(&mut edge.alpha, 2 * part + half, l.0);
                four(&mut edge.beta, 2 * part + half, l.1);
            }
            for (j, &b) in bs[e].iter().enumerate() {
                let i = 8 * part + 2 * j;
                edge.on.0[i..i + 2].fill(if b > 0 { 255 } else { 0 });
                edge.tc.0[i..i + 2].fill(if b > 0 && !strong { TC0[b as usize - 1][l.2] + 1 } else { 0 });
            }
        }
        let filter = if strong { edges::chroma_strong } else { edges::chroma };
        if dir == 0 {
            // Le 4 colonne prima e le 4 dopo il bordo; le righe del rosso dopo quelle del blu.
            let q0 = at + 2 * e;
            let (before, after) = rows.split_at_mut(4);
            let (before, after): (&mut [Row; 4], &mut [Row; 4]) = (before.try_into().unwrap(), after.try_into().unwrap());
            // SAFETY: `Row` sono 16 byte senza buchi.
            let both = unsafe { core::slice::from_raw_parts_mut(both.as_mut_ptr().cast::<u8>(), 128) };
            for (c, pl) in planes.iter().enumerate() {
                for r in 0..8 {
                    both[(8 * c + r) * 8..][..8].copy_from_slice(&pl.data[q0 + r * stride - 4..][..8]);
                }
            }
            turn_in(both, |r| r * 8, before);
            turn_in(both, |r| r * 8 + 4, after);
            // SAFETY: le righe da 2 a 5 di `rows`.
            unsafe { filter(rows.as_mut_ptr().add(2).cast(), 16, edge) };
            for (c, pl) in planes.iter_mut().enumerate() {
                for r in 0..8 {
                    let i = q0 + r * stride;
                    (pl.data[i - 1], pl.data[i]) = (rows[3].0[8 * c + r], rows[4].0[8 * c + r]);
                }
            }
        } else {
            let p1 = at + 2 * e * stride - 2 * stride;
            for (c, pl) in planes.iter().enumerate() {
                for r in 0..4 {
                    rows[r].0[8 * c..8 * c + 8].copy_from_slice(&pl.data[p1 + r * stride..][..8]);
                }
            }
            // SAFETY: le prime 4 righe di `rows`.
            unsafe { filter(rows.as_mut_ptr().cast(), 16, edge) };
            for (c, pl) in planes.iter_mut().enumerate() {
                for r in 1..3 {
                    pl.data[p1 + r * stride..][..8].copy_from_slice(&rows[r].0[8 * c..8 * c + 8]);
                }
            }
        }
    }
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
    let work = &mut Work::new();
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
        if mbs[addr].slice <= base {
            continue;
        }
        mbs[addr].one = one_motion(&mbs[addr]);
        let q = &mbs[addr];
        let (disable, off_a, off_b) = filter[(q.slice - base) as usize - 1];
        if disable == 1 {
            continue;
        }
        let (mx, my) = (addr % w, addr / w);
        for dir in 0..2 {
            // dir 0: bordi verticali (p a sinistra), 1: orizzontali (p sopra).
            let has_mb_edge = if dir == 0 { mx > 0 } else { my > 0 };
            let nb = if dir == 0 { addr.wrapping_sub(1) } else { addr.wrapping_sub(w) };
            let mb_edge_ok = has_mb_edge && !(disable == 2 && mbs[nb].slice != q.slice);
            let p = if mb_edge_ok { &mbs[nb] } else { q };
            let bs: [[u8; 4]; 4] = core::array::from_fn(|e| match e {
                0 if !mb_edge_ok => [0; 4],
                0 => strengths(p, q, dir, 0),
                _ if q.one && q.cbf & 0xFFFF == 0 => [0; 4],
                _ => strengths(q, q, dir, e),
            });
            if bs == [[0; 4]; 4] {
                continue;
            }
            // Le soglie del bordo del macroblocco e di quelli dentro, per la luma e i due colori.
            let limit = |a: i32, b: i32| limits((a + b + 1) >> 1, off_a, off_b);
            let both = |f: &dyn Fn(&Mb) -> i32| [limit(f(p), f(q)), limit(f(q), f(q))];
            luma_edges(luma, (mx * 16, my * 16), dir, &bs, both(&luma_qp), work);
            let k = [both(&|m| chroma_qp(m, 0, chroma_offset)), both(&|m| chroma_qp(m, 1, chroma_offset))];
            chroma_edges(&mut chroma, (mx * 8, my * 8), dir, &bs, k, work);
        }
    }
    if let Some(k) = packed {
        let end = 8 * to - 2;
        k.rows(planes, *copied, end, mover.as_deref_mut());
        *copied = end;
    }
}
