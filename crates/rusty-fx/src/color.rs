//! Conti sui colori RGB565, a canali allargati in una parola da 32 bit: verde in alto, rosso e blu in basso, con lo spazio
//! perché una moltiplicazione per 32 non sconfini nel canale vicino.

/// Da 8 bit per canale a RGB565.
#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

/// Da `0xRRGGBB`.
pub const fn hex(c: u32) -> u16 {
    rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

const SPREAD: u32 = 0x07E0_F81F;

#[inline]
fn spread(c: u16) -> u32 {
    let c = c as u32;
    (c | c << 16) & SPREAD
}

#[inline]
fn pack(v: u32) -> u16 {
    let v = v & SPREAD;
    (v | v >> 16) as u16
}

/// `bg` coperto da `fg` per `a` trentaduesimi.
#[inline]
pub fn mix(bg: u16, fg: u16, a: u32) -> u16 {
    let (b, f) = (spread(bg), spread(fg));
    pack((b * (32 - a) + f * a) >> 5)
}

/// Il colore scurito a `a` trentaduesimi.
#[inline]
pub fn scale(c: u16, a: u32) -> u16 {
    pack(spread(c) * a >> 5)
}

/// Scurisce una fila di punti a `a` trentaduesimi, il velo sotto le scritte e le pause. Come [`scale`], ma due punti alla
/// volta: le sei componenti di due punti stanno in due parole con lo spazio per il prodotto, e bastano due moltiplicazioni.
pub fn dim(row: &mut [u16], a: u32) {
    const ONE: u32 = 0x07E0_F81F;
    // SAFETY: ogni coppia di `u16` è un `u32` buono, e `align_to_mut` pensa all'allineamento.
    let (first, pairs, last) = unsafe { row.align_to_mut::<u32>() };
    for p in pairs {
        *p = ((*p & ONE) * a >> 5) & ONE | ((*p >> 5) & (!ONE >> 5)) * a & !ONE;
    }
    for p in first.iter_mut().chain(last) {
        *p = scale(*p, a);
    }
}

/// La somma di due luci: ogni canale si ferma al massimo.
#[inline]
pub fn add(a: u16, b: u16) -> u16 {
    let r = ((a >> 11) + (b >> 11)).min(31);
    let g = ((a >> 5 & 63) + (b >> 5 & 63)).min(63);
    let bl = ((a & 31) + (b & 31)).min(31);
    r << 11 | g << 5 | bl
}

/// Somma la luce `light` alla fila `line`, punto per punto, fermando ogni canale al massimo. Due punti alla volta in una
/// parola da 32 bit: è il ciclo delle luci grandi, che toccano decine di migliaia di punti a quadro.
#[inline]
pub fn add_row(line: &mut [u16], light: &[u16]) {
    let n = line.len().min(light.len());
    let (line, light) = (&mut line[..n], &light[..n]);
    // SAFETY: due u16 qualsiasi formano un u32 valido, e viceversa.
    let (before, words, after) = unsafe { line.align_to_mut::<u32>() };
    let (head, rest) = light.split_at(before.len());
    for (p, &l) in before.iter_mut().zip(head) {
        *p = add(*p, l);
    }
    let (pairs, tail) = rest.split_at(words.len() * 2);
    for (w, l) in words.iter_mut().zip(pairs.chunks_exact(2)) {
        *w = add2(*w, u32::from_ne_bytes(pack2(l[0], l[1])));
    }
    for (p, &l) in after.iter_mut().zip(tail) {
        *p = add(*p, l);
    }
}

/// Somma la stessa luce `c` a tutta la fila, come [`add_row`].
#[inline]
pub fn add_all(line: &mut [u16], c: u16) {
    // SAFETY: due u16 qualsiasi formano un u32 valido, e viceversa.
    let (before, words, after) = unsafe { line.align_to_mut::<u32>() };
    for p in before.iter_mut().chain(after.iter_mut()) {
        *p = add(*p, c);
    }
    let pair = u32::from_ne_bytes(pack2(c, c));
    for w in words {
        *w = add2(*w, pair);
    }
}

/// Due u16 nell'ordine in cui stanno in memoria, come i byte di un u32.
#[inline(always)]
fn pack2(a: u16, b: u16) -> [u8; 4] {
    let (a, b) = (a.to_ne_bytes(), b.to_ne_bytes());
    [a[0], a[1], b[0], b[1]]
}

/// [`add`] su due punti in una parola. Si sommano i canali senza il bit alto, poi il bit alto a parte; dove un canale
/// trabocca si riempie tutto di uni.
#[inline(always)]
fn add2(a: u32, b: u32) -> u32 {
    const TOP: u32 = 0x8410_8410;
    let s = (a & !TOP) + (b & !TOP);
    let x = (a ^ b) & TOP;
    let carry = ((a & b) | (x & s)) & TOP;
    let full = ((carry & 0x8010_8010) >> 4) * 31 | ((carry & 0x0400_0400) >> 5) * 63;
    (s ^ x) | full
}

/// I tre canali in 0..255.
#[inline]
pub fn split(c: u16) -> (u32, u32, u32) {
    let (r, g, b) = ((c >> 11) as u32, (c >> 5 & 63) as u32, (c & 31) as u32);
    (r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mescolare_agli_estremi_da_i_due_colori() {
        let (a, b) = (hex(0x123456), hex(0xFEDCBA));
        assert_eq!(mix(a, b, 0), a);
        assert_eq!(mix(a, b, 32), b);
        assert_eq!(scale(0xFFFF, 32), 0xFFFF);
        assert_eq!(scale(0xFFFF, 0), 0);
        assert_eq!(add(0xFFFF, 0xFFFF), 0xFFFF);
        assert_eq!(add(hex(0x100000), hex(0x001000)), hex(0x101000));
    }

    #[test]
    fn la_somma_a_coppie_e_quella_punto_per_punto() {
        let mut seed = 0x1234_5678u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u16
        };
        for offset in 0..2 {
            let line: [u16; 67] = core::array::from_fn(|_| next());
            let light: [u16; 67] = core::array::from_fn(|i| if i % 5 == 0 { 0xFFFF } else { next() });
            let mut buf = [0u16; 68];
            buf[offset..offset + 67].copy_from_slice(&line);
            add_row(&mut buf[offset..offset + 67], &light);
            for i in 0..67 {
                assert_eq!(buf[offset + i], add(line[i], light[i]), "{i}");
            }
            buf[offset..offset + 67].copy_from_slice(&line);
            add_all(&mut buf[offset..offset + 67], 0x9A3C);
            for i in 0..67 {
                assert_eq!(buf[offset + i], add(line[i], 0x9A3C), "{i}");
            }
        }
    }

    #[test]
    fn una_fila_scurita_e_ogni_punto_scurito() {
        let all: std::vec::Vec<u16> = (0..=u16::MAX).collect();
        for a in 0..=32 {
            // Anche da un indirizzo dispari, e accoppiati in altro modo.
            for from in 0..2 {
                let mut row = all.clone();
                dim(&mut row[from..], a);
                assert!(row[from..].iter().zip(&all[from..]).all(|(r, &p)| *r == scale(p, a)), "{a}");
            }
        }
    }
}
