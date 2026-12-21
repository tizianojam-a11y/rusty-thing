//! Filtro dei bordi dei blocchi (8.7), macroblocco per macroblocco, a file: la slice filtra la fila sopra appena ha finito
//! una fila ([`rows`]), quando i punti e i macroblocchi sono ancora in cache; alla fine dell'immagine [`filter`] fa il resto.
//! Filtrata tutta dopo, l'immagine (360p: 353 KB di punti e 246 KB di macroblocchi) non stava più nella cache da 256 KB e il
//! filtro passava due terzi del tempo ad aspettare la PSRAM (profilatore, 2026-12-20).

use crate::edges::{self, Row, Work, turn_in, turn_out};
use crate::inter::Plane;
use crate::mb::Mb;
use crate::recon::clip;
use crate::slice::Picture;
use crate::tables::{ALPHA, BETA, TC0, qpc};

/// Le forze di un bordo, una per byte: il primo pezzo nel byte basso.
type Force = u32;

/// Un vettore come una parola sola: per vedere se due sono uguali basta un confronto.
#[inline(always)]
fn word(m: &Mb, list: usize, b: usize) -> u32 {
    const { assert!(core::mem::offset_of!(Mb, mv) % 4 == 0 && align_of::<Mb>() >= 4) };
    // SAFETY: `mv` sono 32 vettori da 4 byte in fila, allineati a 4 (qui sopra); l'indice sta fra 0 e 31.
    unsafe { m.mv.as_ptr().cast::<u32>().add((list & 1) * 16 + (b & 15)).read() }
}

/// Il moto cambia fra il blocco 4x4 `bp` di `mp` e `bq` di `mq` (8.7.2.1): altri quadri di riferimento, o vettori lontani
/// un campione intero.
#[inline(always)]
fn moved(mp: &Mb, bp: usize, mq: &Mb, bq: usize) -> bool {
    /// Il blocco 8x8 di ogni blocco 4x4.
    const K: [u8; 16] = [0, 0, 1, 1, 0, 0, 1, 1, 2, 2, 3, 3, 2, 2, 3, 3];
    let refs = |m: &Mb, b: usize| {
        let k = K[b & 15] as usize & 3;
        [m.refid[0][k], m.refid[1][k]]
    };
    let (rp, rq) = (refs(mp, bp), refs(mq, bq));
    let straight = rp == rq;
    if straight && word(mp, 0, bp) == word(mq, 0, bq) && word(mp, 1, bp) == word(mq, 1, bq) {
        return false;
    }
    let crossed = rp[0] == rq[1] && rp[1] == rq[0];
    let far = |a: u32, b: u32| {
        let (x, y) = (a as i16 as i32 - b as i16 as i32, (a as i32 >> 16) - (b as i32 >> 16));
        (x + 3) as u32 > 6 || (y + 3) as u32 > 6
    };
    // Una lista che non si usa non ha un vettore da confrontare.
    let apart = |lp: usize, lq: usize| rp[lp] != u32::MAX && far(word(mp, lp, bp), word(mq, lq, bq));
    match (straight, crossed) {
        (false, false) => true,
        (true, false) => apart(0, 0) || apart(1, 1),
        (false, true) => apart(0, 1) || apart(1, 0),
        (true, true) => (apart(0, 0) || apart(1, 1)) && (apart(0, 1) || apart(1, 0)),
    }
}

/// Un moto solo per tutto il macroblocco inter.
fn one_motion(m: &Mb) -> bool {
    m.intra == 0 && (0..2).all(|l| m.refi[l] == [m.refi[l][0]; 4] && (1..16).all(|b| word(m, l, b) == word(m, l, 0)))
}

/// Quali dei quattro blocchi lungo il bordo `e` hanno coefficienti: un bit l'uno.
#[inline(always)]
fn coded(cbf: u32, dir: usize, e: usize) -> u32 {
    if dir == 1 {
        return cbf >> (4 * e) & 15;
    }
    let t = cbf >> e & 0x1111;
    (t | t >> 3 | t >> 6 | t >> 9) & 15
}

/// Le forze dei quattro pezzi del bordo `e` di `q`, verticale (`dir` 0) o orizzontale; `p` è il macroblocco dall'altra
/// parte, che per i bordi interni è `q`.
#[inline(always)]
fn strengths(p: &Mb, q: &Mb, dir: usize, e: usize) -> Force {
    if p.intra | q.intra != 0 {
        return if e == 0 { 0x0404_0404 } else { 0x0303_0303 };
    }
    let across = (e + 3) & 3;
    let blocks = |k: usize| if dir == 0 { (k * 4 + across, k * 4 + e) } else { (across * 4 + k, e * 4 + k) };
    let coded = coded(q.cbf, dir, e) | coded(p.cbf, dir, across);
    // Con un moto solo di qua e di là, la risposta è la stessa per tutto il bordo; dentro il macroblocco è no.
    let one = if e > 0 { q.one } else { p.one && q.one };
    let moves = if one && (e > 0 || !moved(p, blocks(0).0, q, blocks(0).1)) {
        0
    } else if one {
        15
    } else {
        (0..4).filter(|k| coded >> k & 1 == 0).fold(0, |all, k| all | (moved(p, blocks(k).0, q, blocks(k).1) as u32) << k)
    };
    // Un bit per byte.
    let spread = |bits: u32| (bits | bits << 7 | bits << 14 | bits << 21) & 0x0101_0101;
    spread(coded) * 2 | spread(moves & !coded)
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
type Limit = (u8, u8, usize);

#[inline(always)]
fn limits(qp: i32, off_a: i32, off_b: i32) -> Limit {
    let ia = (qp + off_a).clamp(0, 51) as usize;
    (ALPHA[ia], BETA[(qp + off_b).clamp(0, 51) as usize], ia)
}

/// Il tC0 per ogni forza da 0 a 3.
#[inline(always)]
fn tc0(ia: usize) -> [u8; 4] {
    [0, TC0[0][ia], TC0[1][ia], TC0[2][ia]]
}

/// I bordi della luma di un macroblocco in una direzione. `limits[0]` è per il bordo del macroblocco, `[1]` per gli altri.
#[inline(always)]
fn luma_edges(pl: &mut Plane, (x, y): (usize, usize), dir: usize, bs: &[Force; 4], limits: [Limit; 2], work: &mut Work) {
    let stride = pl.width;
    let at = y * stride + x;
    let s = &mut pl.data[..];
    // Dal macroblocco si esce, a sinistra e sopra, solo col bordo 0, che chi chiama accende se il vicino c'è.
    assert!(x + 16 <= stride && at + 15 * stride + 16 <= s.len() && x % 16 == 0 && stride % 16 == 0);
    assert!(bs[0] == 0 || if dir == 0 { x > 0 } else { y > 0 });
    let base = s.as_mut_ptr();
    // I bordi verticali si filtrano su una copia girata: 4 colonne prima del macroblocco e le sue 16. Il gruppo `g`
    // comincia alla colonna `4g - 4`, e serve ai bordi `g` e `g - 1`.
    let Work { edge, turned, .. } = work;
    let live = limits.map(|l| l.0 != 0 && l.1 != 0);
    let on = [bs[0] != 0 && live[0], bs[1] != 0 && live[1], bs[2] != 0 && live[1], bs[3] != 0 && live[1], false];
    let used = |g: usize| on[g] || g > 0 && on[g - 1];
    // SAFETY: la riga `r` del gruppo `g`: quattro byte del macroblocco, o (gruppo 0, usato solo col bordo 0) dei quattro
    // prima, che ci sono perché `x > 0`. Allineati a 4: i piani cominciano a un multiplo di 16 e così le loro righe.
    let cell = |g: usize, r: usize| unsafe { base.add(at + r * stride + 4 * g - 4).cast::<u32>() };
    if dir == 0 {
        for g in (0..5).filter(|&g| used(g)) {
            // SAFETY: vedi `cell`.
            turn_in(|r| unsafe { cell(g, r).read() }, &mut turned[g]);
        }
    }
    for part in 0..2 {
        if !live[part] {
            continue;
        }
        let (alpha, beta, ia) = limits[part];
        let tc = tc0(ia);
        let mut ready = false;
        for e in if part == 0 { 0..1 } else { 1..4 } {
            if !on[e] {
                continue;
            }
            // Il primo campione di q0, e il passo fra le righe.
            let (q0, step): (*mut u8, usize) = if dir == 1 {
                // SAFETY: riga `4e` del macroblocco.
                (unsafe { base.add(at + 4 * e * stride) }, stride)
            } else {
                // SAFETY: `turned` sono 20 righe da 16 byte che si toccano.
                (unsafe { turned.as_mut_ptr().cast::<Row>().add(4 + 4 * e).cast() }, 16)
            };
            if bs[e] == 0x0404_0404 {
                // SAFETY: le otto righe attorno al bordo del macroblocco: quattro sono del vicino, che c'è.
                let s = unsafe { core::slice::from_raw_parts_mut(q0.sub(4 * step), 7 * step + 16) };
                for i in 0..16 {
                    line(s, 4 * step + i, step, 4, alpha as i32, beta as i32, 0, false);
                }
                continue;
            }
            if !ready {
                edge.alpha.fill(alpha);
                edge.beta.fill(beta);
                ready = true;
            }
            for k in 0..4 {
                let b = bs[e] >> (8 * k) & 3;
                edge.on.put(k, if b > 0 { u32::MAX } else { 0 });
                edge.tc.put(k, tc[b as usize] as u32 * 0x0101_0101);
            }
            // SAFETY: le sei righe attorno al bordo: del macroblocco, e per il bordo 0 del vicino, che c'è. Cominciano a un
            // multiplo di 16, come la copia girata, che è di `Row`.
            unsafe { edges::luma(q0.sub(3 * step), step, edge) };
        }
    }
    if dir == 0 {
        for g in (0..5).filter(|&g| used(g)) {
            // SAFETY: vedi `cell`.
            turn_out(|r, v| unsafe { cell(g, r).write(v) }, &turned[g]);
        }
    }
}

/// Quattro byte da un indirizzo qualsiasi (vedi `inter::ld`).
///
/// # Safety
/// `p` ha quattro byte da leggere.
#[inline(always)]
unsafe fn get(p: *const u8) -> u32 {
    #[cfg(all(feature = "unaligned", target_arch = "riscv32"))]
    {
        let v: u32;
        // SAFETY: come promesso; con `unaligned` la CPU accetta indirizzi non allineati.
        unsafe { core::arch::asm!("lw {0}, 0({1})", out(reg) v, in(reg) p, options(pure, readonly, nostack, preserves_flags)) };
        v
    }
    #[cfg(not(all(feature = "unaligned", target_arch = "riscv32")))]
    // SAFETY: come promesso.
    unsafe {
        p.cast::<u32>().read_unaligned()
    }
}

/// Il contrario di [`get`].
///
/// # Safety
/// `p` ha quattro byte da scrivere.
#[inline(always)]
unsafe fn set(p: *mut u8, v: u32) {
    #[cfg(all(feature = "unaligned", target_arch = "riscv32"))]
    // SAFETY: come in `get`.
    unsafe {
        core::arch::asm!("sw {0}, 0({1})", in(reg) v, in(reg) p, options(nostack, preserves_flags))
    };
    #[cfg(not(all(feature = "unaligned", target_arch = "riscv32")))]
    // SAFETY: come promesso.
    unsafe {
        p.cast::<u32>().write_unaligned(v)
    }
}

/// I bordi dei due colori: quelli 0 e 2 della luma, ogni campione con la forza della luma accanto. Blu e rosso si filtrano
/// insieme, otto campioni l'uno, sempre su una copia: le due righe prima del bordo e le due dopo.
#[inline(always)]
fn chroma_edges(planes: &mut [&mut Plane; 2], (x, y): (usize, usize), dir: usize, bs: &[Force; 4], limits: [[Limit; 2]; 2], work: &mut Work) {
    let Work { edge, rows, .. } = work;
    let stride = planes[0].width;
    let at = y * stride + x;
    assert!(x + 8 <= stride && x % 8 == 0 && stride % 8 == 0 && planes.iter().all(|p| p.width == stride && at + 7 * stride + 8 <= p.data.len()));
    assert!(bs[0] == 0 || if dir == 0 { x > 0 } else { y > 0 });
    let base = planes.each_mut().map(|p| p.data.as_mut_ptr());
    for e in [0, 2] {
        let k = (e > 0) as usize;
        let l = [limits[0][k], limits[1][k]];
        if bs[e] == 0 || l.iter().all(|l| l.0 == 0 || l.1 == 0) {
            continue;
        }
        let strong = bs[e] == 0x0404_0404;
        for (part, l) in l.iter().enumerate() {
            let tc = tc0(l.2);
            for half in 0..2 {
                let (i, b) = (2 * part + half, bs[e] >> (16 * half));
                let (b0, b1) = (b & 7, b >> 8 & 7);
                edge.alpha.put(i, l.0 as u32 * 0x0101_0101);
                edge.beta.put(i, l.1 as u32 * 0x0101_0101);
                edge.on.put(i, if b0 > 0 { 0xFFFF } else { 0 } | if b1 > 0 { 0xFFFF_0000 } else { 0 });
                if !strong {
                    let t = |b: u32| if b > 0 { (tc[b as usize & 3] as u32 + 1) * 0x0101 } else { 0 };
                    edge.tc.put(i, t(b0) | t(b1) << 16);
                }
            }
        }
        let filter = if strong { edges::chroma_strong } else { edges::chroma };
        if dir == 0 {
            // Due colonne prima e due dopo il bordo, girate; le righe del rosso dopo quelle del blu.
            // SAFETY: otto righe del macroblocco per piano; due byte prima del bordo ci sono, perché il bordo 0 vuole `x > 0`.
            let cell = |r: usize| unsafe { base[r / 8].add(at + 2 * e + r % 8 * stride - 2) };
            // SAFETY: vedi `cell`.
            turn_in(|r| unsafe { get(cell(r)) }, rows);
            // SAFETY: `rows` sono 4 righe allineate da 16 byte.
            unsafe { filter(rows.as_mut_ptr().cast(), 16, edge) };
            // SAFETY: vedi `cell`.
            turn_out(|r, v| unsafe { set(cell(r), v) }, rows);
        } else {
            // SAFETY: la riga `r` delle quattro attorno al bordo, parola `w` di due, allineata a 4 (`x` e il passo sono
            // multipli di 8, i piani cominciano a un multiplo di 16); le due sopra ci sono, perché il bordo 0 vuole `y > 0`.
            let cell = |c: usize, r: usize, w: usize| unsafe { base[c].add(at + (2 * e + r) * stride - 2 * stride + 4 * w).cast::<u32>() };
            for (r, row) in rows.iter_mut().enumerate() {
                for i in 0..4 {
                    // SAFETY: vedi `cell`.
                    row.put(i, unsafe { cell(i / 2, r, i % 2).read() });
                }
            }
            // SAFETY: come sopra.
            unsafe { filter(rows.as_mut_ptr().cast(), 16, edge) };
            for r in 1..3 {
                for i in 0..4 {
                    // SAFETY: vedi `cell`.
                    unsafe { cell(i / 2, r, i % 2).write(rows[r].get(i)) };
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
    let Picture { planes, mbs, w, filter, base, packed, copied, light, .. } = pic;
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
        if *light || mbs[addr].slice <= base {
            continue;
        }
        mbs[addr].one = one_motion(&mbs[addr]);
        let q = &mbs[addr];
        let (disable, off_a, off_b) = filter[(q.slice - base) as usize - 1];
        if disable == 1 {
            continue;
        }
        let (mx, my) = (addr % w, addr / w);
        let still = q.one && q.cbf & 0xFFFF == 0;
        let (qp, qc) = (luma_qp(q), [chroma_qp(q, 0, chroma_offset), chroma_qp(q, 1, chroma_offset)]);
        for dir in 0..2 {
            // dir 0: bordi verticali (p a sinistra), 1: orizzontali (p sopra).
            let has_mb_edge = if dir == 0 { mx > 0 } else { my > 0 };
            let nb = if dir == 0 { addr.wrapping_sub(1) } else { addr.wrapping_sub(w) };
            let mb_edge_ok = has_mb_edge && !(disable == 2 && mbs[nb].slice != q.slice);
            let p = if mb_edge_ok { &mbs[nb] } else { q };
            let mut bs = [0; 4];
            if mb_edge_ok {
                bs[0] = strengths(p, q, dir, 0);
            }
            if !still {
                // Con la trasformata 8x8 dentro c'è solo il bordo di mezzo.
                for e in if q.t8 { 2..3 } else { 1..4 } {
                    bs[e] = strengths(q, q, dir, e);
                }
            }
            if bs == [0; 4] {
                continue;
            }
            // Le soglie del bordo del macroblocco e di quelli dentro, per la luma e i due colori.
            let both = |p: i32, q: i32| [limits((p + q + 1) >> 1, off_a, off_b), limits(q, off_a, off_b)];
            luma_edges(luma, (mx * 16, my * 16), dir, &bs, both(luma_qp(p), qp), work);
            if bs[0] | bs[2] != 0 {
                let k = [0, 1].map(|c| both(chroma_qp(p, c, chroma_offset), qc[c]));
                chroma_edges(&mut chroma, (mx * 8, my * 8), dir, &bs, k, work);
            }
        }
    }
    if let Some(k) = packed {
        let end = 8 * to - 2;
        k.rows(planes, *copied, end, mover.as_deref_mut());
        *copied = end;
    }
}
