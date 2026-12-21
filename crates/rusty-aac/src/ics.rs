//! Un canale (`individual_channel_stream`, 14496-3 4.6): sezioni, fattori di scala, impulsi, TNS e spettro.

use crate::{
    Error,
    bits::Bits,
    huffman::{Book, Books, ESCAPE, size, symbol},
    math::fnma,
    tables,
};

#[allow(dead_code)]
pub const ONLY_LONG: u8 = 0;
pub const LONG_START: u8 = 1;
pub const EIGHT_SHORT: u8 = 2;
pub const LONG_STOP: u8 = 3;

pub const ZERO_HCB: u8 = 0;
pub const NOISE_HCB: u8 = 13;
pub const INTENSITY_HCB2: u8 = 14;
pub const INTENSITY_HCB: u8 = 15;

/// Oltre questo ordine il filtro TNS dell'AAC-LC non va (14496-3 tabella 4.139).
const TNS_MAX_ORDER_LONG: usize = 12;
const TNS_MAX_ORDER_SHORT: usize = 7;

/// `ics_info`: forma e gruppi delle finestre.
#[derive(Clone, Copy, Default)]
pub struct Info {
    pub sequence: u8,
    pub shape: u8,
    pub max_sfb: usize,
    /// Quante finestre in ogni gruppo.
    pub groups: [u8; 8],
    pub n_groups: usize,
}

impl Info {
    pub fn read(b: &mut Bits) -> Result<Self, Error> {
        b.skip(1)?; // ics_reserved_bit
        let sequence = b.read(2)? as u8;
        let shape = b.read(1)? as u8;
        let mut i = Info { sequence, shape, ..Self::default() };
        if sequence == EIGHT_SHORT {
            i.max_sfb = b.read(4)? as usize;
            let grouping = b.read(7)?;
            i.groups[0] = 1;
            i.n_groups = 1;
            for w in 0..7 {
                if grouping & (1 << (6 - w)) != 0 {
                    i.groups[i.n_groups - 1] += 1;
                } else {
                    i.groups[i.n_groups] = 1;
                    i.n_groups += 1;
                }
            }
        } else {
            i.max_sfb = b.read(6)? as usize;
            if b.bit()? {
                // Predizione: c'è solo nei profili MAIN e LTP.
                return Err(Error::Unsupported);
            }
            i.groups[0] = 1;
            i.n_groups = 1;
        }
        Ok(i)
    }

    pub fn short(&self) -> bool {
        self.sequence == EIGHT_SHORT
    }

    pub fn bands(&self, rate: usize) -> &'static [u16] {
        let (long, short) = tables::BANDS[rate];
        if self.short() { short } else { long }
    }
}

#[derive(Clone, Copy, Default)]
struct Filter {
    /// Bande coperte, ordine, verso (`true` = dall'alto in basso) e coefficienti già in forma di predizione.
    length: usize,
    order: usize,
    down: bool,
    lpc: [f32; TNS_MAX_ORDER_LONG + 1],
}

/// Il canale letto, pronto per la sintesi.
pub struct Ics {
    pub info: Info,
    pub global_gain: u8,
    /// Libro di ogni banda, per gruppo.
    pub cb: [[u8; 64]; 8],
    /// Fattore di scala, posizione dell'intensità o energia del rumore, per gruppo e banda.
    pub sf: [[i32; 64]; 8],
    /// I coefficienti, finestra per finestra (8 × 128 nelle finestre corte).
    pub spec: [f32; 1024],
    tns: [[Filter; 4]; 8],
    tns_count: [u8; 8],
    pulses: u8,
}

impl Default for Ics {
    fn default() -> Self {
        Self {
            info: Info::default(),
            global_gain: 0,
            cb: [[0; 64]; 8],
            sf: [[0; 64]; 8],
            spec: [0.0; 1024],
            tns: [[Filter::default(); 4]; 8],
            tns_count: [0; 8],
            pulses: 0,
        }
    }
}

/// Le tabelle dei conti: dai valori interi ai coefficienti.
pub struct Quant {
    /// `|q|^(4/3)` per i valori fino a 8191.
    pow43: alloc::vec::Vec<f32>,
    /// Il guadagno di un fattore di scala da 0 a 255: `2^((sf - 100)/4)`.
    gain: [f32; 256],
    /// I coefficienti a riflessione del TNS (14496-3 4.6.9.3), con 3 e con 4 bit: da -8 a 7.
    reflection: [[f32; 16]; 2],
}

impl Quant {
    pub fn new() -> Self {
        let pow43: alloc::vec::Vec<f32> = (0..8192).map(|i| libm::pow(i as f64, 4.0 / 3.0) as f32).collect();
        let reflection = core::array::from_fn(|res| {
            core::array::from_fn(|c| {
                let (c, half) = (c as f64 - 8.0, (4 << res) as f64);
                libm::sin(c * core::f64::consts::FRAC_PI_2 / if c >= 0.0 { half - 0.5 } else { half + 0.5 }) as f32
            })
        });
        Self { pow43, gain: core::array::from_fn(|sf| libm::exp2((sf as f64 - 100.0) / 4.0) as f32), reflection }
    }
}

impl Ics {
    /// Legge il canale. Con `common` le finestre le ha già dette l'elemento a coppie.
    pub fn read(&mut self, b: &mut Bits, books: &Books, quant: &Quant, rate: usize, common: Option<Info>, noise: &mut u32) -> Result<(), Error> {
        self.global_gain = b.read(8)? as u8;
        self.info = match common {
            Some(i) => i,
            None => Info::read(b)?,
        };
        let info = self.info;
        let bands = info.bands(rate);
        if info.max_sfb > bands.len() - 1 {
            return Err(Error::Broken);
        }
        self.sections(b)?;
        self.scales(b, books)?;
        // Impulsi: solo nelle finestre lunghe.
        let mut pulses = [(0usize, 0i32); 4];
        let mut n_pulses = 0;
        if b.bit()? {
            if info.short() {
                return Err(Error::Broken);
            }
            n_pulses = b.read(2)? as usize + 1;
            let start = b.read(6)? as usize;
            let mut k = *bands.get(start).ok_or(Error::Broken)? as usize;
            for p in pulses.iter_mut().take(n_pulses) {
                k += b.read(5)? as usize;
                *p = (k, b.read(4)? as i32);
            }
        }
        self.tns_count = [0; 8];
        if b.bit()? {
            self.read_tns(b, quant)?;
        }
        if b.bit()? {
            // Controllo del guadagno: solo nel profilo SSR.
            return Err(Error::Unsupported);
        }
        self.pulses = n_pulses as u8;
        self.spectrum(b, books, quant, bands, noise)?;
        for &(p, amp) in &pulses[..n_pulses] {
            // La banda in cui cade; in quelle senza valori (zero, rumore, intensità) l'impulso non c'è.
            let k = bands.iter().position(|&s| s as usize > p).unwrap_or(0).wrapping_sub(1);
            if k < info.max_sfb && (1..=11).contains(&self.cb[0][k]) {
                self.spec[p] = quant.pulse(self.spec[p], self.sf[0][k], amp)?;
            }
        }
        Ok(())
    }

    pub fn count(&self, t: &mut crate::Tools) {
        t.short_blocks += self.info.short() as u32;
        t.tns_filters += self.tns_count.iter().map(|&n| n as u32).sum::<u32>();
        t.pulses += self.pulses as u32;
        for g in 0..self.info.n_groups {
            t.noise_bands += self.cb[g][..self.info.max_sfb].iter().filter(|&&c| c == NOISE_HCB).count() as u32;
        }
    }

    fn sections(&mut self, b: &mut Bits) -> Result<(), Error> {
        let info = self.info;
        let bits = if info.short() { 3 } else { 5 };
        let esc = (1 << bits) - 1;
        for g in 0..info.n_groups {
            let mut k = 0;
            while k < info.max_sfb {
                let cb = b.read(4)? as u8;
                if cb == 12 {
                    return Err(Error::Broken);
                }
                let mut len = 0;
                loop {
                    let inc = b.read(bits)? as usize;
                    len += inc;
                    if inc != esc {
                        break;
                    }
                }
                if k + len > info.max_sfb {
                    return Err(Error::Broken);
                }
                self.cb[g][k..k + len].fill(cb);
                k += len;
            }
            self.cb[g][info.max_sfb..].fill(ZERO_HCB);
        }
        Ok(())
    }

    fn scales(&mut self, b: &mut Bits, books: &Books) -> Result<(), Error> {
        let info = self.info;
        let (mut sf, mut position, mut energy) = (self.global_gain as i32, 0i32, self.global_gain as i32 - 90);
        let mut first_noise = true;
        for g in 0..info.n_groups {
            for k in 0..info.max_sfb {
                self.sf[g][k] = match self.cb[g][k] {
                    ZERO_HCB => 0,
                    INTENSITY_HCB | INTENSITY_HCB2 => {
                        position += books.scale.scale(b)? - 60;
                        position
                    }
                    NOISE_HCB => {
                        if first_noise {
                            first_noise = false;
                            energy += b.read(9)? as i32 - 256;
                        } else {
                            energy += books.scale.scale(b)? - 60;
                        }
                        energy
                    }
                    _ => {
                        sf += books.scale.scale(b)? - 60;
                        if !(0..=255).contains(&sf) {
                            return Err(Error::Broken);
                        }
                        sf
                    }
                };
            }
        }
        Ok(())
    }

    fn read_tns(&mut self, b: &mut Bits, quant: &Quant) -> Result<(), Error> {
        let short = self.info.short();
        let windows = if short { 8 } else { 1 };
        let (n_bits, len_bits, order_bits) = if short { (1, 4, 3) } else { (2, 6, 5) };
        let most = if short { TNS_MAX_ORDER_SHORT } else { TNS_MAX_ORDER_LONG };
        for w in 0..windows {
            let n = b.read(n_bits)? as usize;
            self.tns_count[w] = n as u8;
            if n == 0 {
                continue;
            }
            let res = b.read(1)? + 3;
            for f in 0..n {
                let length = b.read(len_bits)? as usize;
                let order = b.read(order_bits)? as usize;
                let mut filter = Filter { length, order, ..Filter::default() };
                if order > 0 {
                    if order > most {
                        return Err(Error::Broken);
                    }
                    filter.down = b.bit()?;
                    let compress = b.read(1)?;
                    let bits = res - compress;
                    // I coefficienti a riflessione, poi in forma di predizione.
                    let reflection = &quant.reflection[res as usize - 3];
                    let mut parcor = [0f32; TNS_MAX_ORDER_LONG];
                    for p in parcor.iter_mut().take(order) {
                        let raw = b.read(bits)? as i32;
                        let c = (raw << (32 - bits)) >> (32 - bits);
                        *p = reflection[(c + 8) as usize & 15];
                    }
                    let mut a = [0f32; TNS_MAX_ORDER_LONG + 1];
                    a[0] = 1.0;
                    for m in 1..=order {
                        let mut next = a;
                        for i in 1..m {
                            next[i] = a[i] + parcor[m - 1] * a[m - i];
                        }
                        next[m] = parcor[m - 1];
                        a = next;
                    }
                    filter.lpc = a;
                }
                self.tns[w][f] = filter;
            }
        }
        Ok(())
    }

    /// Lo spettro in una passata: per ogni banda i coefficienti dai codici (o il rumore, o zero). Sopra l'ultima banda,
    /// zero.
    #[inline(never)]
    fn spectrum(&mut self, b: &mut Bits, books: &Books, quant: &Quant, bands: &[u16], noise: &mut u32) -> Result<(), Error> {
        let info = self.info;
        let (windows_all, size) = if info.short() { (8, 128) } else { (1, 1024) };
        let top = bands[info.max_sfb] as usize;
        let mut w0 = 0;
        for g in 0..info.n_groups {
            let windows = info.groups[g] as usize;
            for k in 0..info.max_sfb {
                let (start, end) = (bands[k] as usize, bands[k + 1] as usize);
                let (cb, sf) = (self.cb[g][k], self.sf[g][k]);
                for w in w0..w0 + windows {
                    let out = &mut self.spec[w * size + start..w * size + end];
                    match cb {
                        ZERO_HCB | INTENSITY_HCB | INTENSITY_HCB2 => out.fill(0.0),
                        NOISE_HCB => fill_noise(out, sf, noise),
                        _ => read_band(b, books, cb, quant, sf, out)?,
                    }
                }
            }
            w0 += windows;
        }
        for w in 0..windows_all {
            self.spec[w * size + top..(w + 1) * size].fill(0.0);
        }
        Ok(())
    }

    /// Il filtro TNS sui coefficienti (14496-3 4.6.9.3).
    pub fn apply_tns(&mut self, rate: usize) {
        let info = self.info;
        let bands = info.bands(rate);
        let (windows, size, top_band) =
            if info.short() { (8, 128, tables::TNS_MAX_SHORT[rate] as usize) } else { (1, 1024, tables::TNS_MAX_LONG[rate] as usize) };
        let last = bands.len() - 1;
        for w in 0..windows {
            let mut bottom = last;
            for f in 0..self.tns_count[w] as usize {
                let filter = self.tns[w][f];
                let top = bottom;
                bottom = top.saturating_sub(filter.length);
                if filter.order == 0 {
                    continue;
                }
                let lim = |b: usize| bands[b.min(top_band).min(info.max_sfb)] as usize;
                let (start, end) = (lim(bottom), lim(top));
                if end <= start {
                    continue;
                }
                let x = &mut self.spec[w * size + start..w * size + end];
                let a = &filter.lpc[1..];
                match filter.order {
                    0..=4 => poles::<4>(x, a, filter.down),
                    5..=8 => poles::<8>(x, a, filter.down),
                    _ => poles::<12>(x, a, filter.down),
                }
            }
        }
    }
}

/// Il filtro tutto-poli, sul posto: `y[i] = x[i] - Σ_j a[j]·y[i-1-j]`, dal basso o dall'alto (`down`), da fermo.
///
/// Nella forma trasposta: ogni uscita aggiorna subito le somme di cui avranno bisogno le `N` dopo. Le somme si
/// aggiornano senza aspettarsi, e coefficienti e somme stanno tutti nei registri.
fn poles<const N: usize>(x: &mut [f32], a: &[f32], down: bool) {
    let a: [f32; N] = core::array::from_fn(|j| a[j]);
    let mut s = [0f32; N];
    let mut step = |x: &mut f32| {
        let y = *x + s[0];
        for j in 0..N - 1 {
            s[j] = fnma(a[j], y, s[j + 1]);
        }
        s[N - 1] = -(a[N - 1] * y);
        *x = y;
    };
    if down {
        x.iter_mut().rev().for_each(&mut step);
    } else {
        x.iter_mut().for_each(&mut step);
    }
}

/// I coefficienti di una banda di una finestra. Ogni simbolo si legge con un solo accesso ai bit: il codice (al più 16)
/// e i segni (al più 4) stanno nei 25 di [`Bits::window`].
///
/// Ogni famiglia di libri ha il suo giro, in una funzione a sé: così le variabili stanno tutte nei registri. La fine dei
/// dati si guarda dopo la banda: oltre, si leggono zeri.
#[inline(always)]
fn read_band(b: &mut Bits, books: &Books, cb: u8, quant: &Quant, sf: i32, out: &mut [f32]) -> Result<(), Error> {
    let gain = quant.gain[(sf & 255) as usize];
    let book = books.spectrum.get((cb as usize).wrapping_sub(1)).ok_or(Error::Broken)?;
    match cb {
        1 | 2 => fours(b, book, gain, out),
        3 | 4 => fours_signs(b, book, gain, out),
        5 | 6 => twos(b, book, gain, out),
        7..=10 => twos_signs(b, book, gain, out),
        _ => return twos_escapes(b, book, quant, gain, out),
    }
    b.check()
}

/// Il guadagno col segno che sta in testa a `w`.
#[inline(always)]
fn sign(gain: f32, w: u32) -> f32 {
    f32::from_bits(gain.to_bits() ^ (w & 1 << 31))
}

#[inline(never)]
fn fours(bits: &mut Bits, book: &Book, gain: f32, out: &mut [f32]) {
    let mut b = *bits;
    for q in out.as_chunks_mut::<4>().0 {
        let e = book.find(b.window());
        b.advance(size(e));
        let v = book.four(e);
        *q = [v[0] * gain, v[1] * gain, v[2] * gain, v[3] * gain];
    }
    *bits = b;
}

#[inline(never)]
fn fours_signs(bits: &mut Bits, book: &Book, gain: f32, out: &mut [f32]) {
    let mut b = *bits;
    for q in out.as_chunks_mut::<4>().0 {
        let w = b.window();
        let e = book.find(w);
        b.advance(size(e));
        let v = book.four(e);
        // Il segno di una cifra diversa da zero è il prossimo bit; lo zero non ne ha.
        let w0 = w << (e & 31);
        let w1 = w0 << (e >> 5 & 1);
        let w2 = w1 << (e >> 6 & 1);
        let w3 = w2 << (e >> 7 & 1);
        *q = [v[0] * sign(gain, w0), v[1] * sign(gain, w1), v[2] * sign(gain, w2), v[3] * sign(gain, w3)];
    }
    *bits = b;
}

#[inline(never)]
fn twos(bits: &mut Bits, book: &Book, gain: f32, out: &mut [f32]) {
    let mut b = *bits;
    for q in out.as_chunks_mut::<2>().0 {
        let e = book.find(b.window());
        b.advance(size(e));
        let v = book.two(e);
        *q = [v[0] * gain, v[1] * gain];
    }
    *bits = b;
}

/// Una coppia coi segni; dà la voce, per le fughe.
#[inline(always)]
fn two_signs(b: &mut Bits, book: &Book, gain: f32, q: &mut [f32; 2]) -> u32 {
    let w = b.window();
    let e = book.find(w);
    b.advance(size(e));
    let v = book.two(e);
    let w0 = w << (e & 31);
    let w1 = w0 << (e >> 5 & 1);
    *q = [v[0] * sign(gain, w0), v[1] * sign(gain, w1)];
    e
}

#[inline(never)]
fn twos_signs(bits: &mut Bits, book: &Book, gain: f32, out: &mut [f32]) {
    let mut b = *bits;
    for q in out.as_chunks_mut::<2>().0 {
        two_signs(&mut b, book, gain, q);
    }
    *bits = b;
}

#[inline(never)]
fn twos_escapes(b: &mut Bits, book: &Book, quant: &Quant, gain: f32, out: &mut [f32]) -> Result<(), Error> {
    for q in out.as_chunks_mut::<2>().0 {
        let e = two_signs(b, book, gain, q);
        if e & ESCAPE != 0 {
            escapes(b, symbol(e), quant, gain, q)?;
        }
    }
    b.check()
}

/// Le fughe del libro 11, dopo i segni: per ogni cifra 16, `n` uni e uno zero, poi `n + 4` bit.
#[inline(never)]
fn escapes(b: &mut Bits, symbol: usize, quant: &Quant, gain: f32, q: &mut [f32; 2]) -> Result<(), Error> {
    for (v, digit) in q.iter_mut().zip([symbol / 17, symbol % 17]) {
        if digit == 16 {
            let n = b.window().leading_ones();
            if n > 8 {
                return Err(Error::Broken);
            }
            b.advance(n as usize + 1);
            let m = (1 << (n + 4)) + b.read(n + 4)?;
            *v = (quant.pow43[m as usize & 8191] * gain).copysign(*v);
        }
    }
    Ok(())
}

impl Quant {
    /// Un impulso su un coefficiente già fatto: torna al valore intero, gli somma `amp` allontanandolo da zero (lo zero
    /// va in giù) e rifà il coefficiente.
    fn pulse(&self, v: f32, sf: i32, amp: i32) -> Result<f32, Error> {
        let gain = self.gain[(sf & 255) as usize];
        let q = libm::roundf(libm::powf((v / gain).abs(), 0.75)) as usize;
        let c = *self.pow43.get(q + amp as usize).ok_or(Error::Broken)? * gain;
        Ok(if v > 0.0 { c } else { -c })
    }
}

/// Rumore al posto dei coefficienti (PNS, 14496-3 4.6.13): valori a caso con l'energia `2^(energia/4)`.
fn fill_noise(out: &mut [f32], energy: i32, seed: &mut u32) {
    let mut sum = 0.0;
    for o in out.iter_mut() {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *o = *seed as i32 as f32;
        sum += *o * *o;
    }
    let scale = libm::powf(2.0, 0.25 * energy as f32) / libm::sqrtf(sum.max(1e-30));
    out.iter_mut().for_each(|o| *o *= scale);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::Input;
    use std::vec::Vec;

    /// Scrive bit, dal più alto.
    #[derive(Default)]
    struct Pen(Vec<u8>, u32);
    impl Pen {
        fn put(&mut self, v: u32, n: u32) {
            for i in (0..n).rev() {
                if self.1 % 8 == 0 {
                    self.0.push(0);
                }
                *self.0.last_mut().unwrap() |= ((v >> i & 1) as u8) << (7 - self.1 % 8);
                self.1 += 1;
            }
        }
    }

    /// Ogni simbolo di ogni libro, con ogni combinazione di segni e, nel libro 11, fughe di ogni lunghezza: escono i
    /// coefficienti della definizione, `segno · |q|^(4/3) · 2^((sf - 100)/4)`, e si legge fino all'ultimo bit.
    #[test]
    fn ogni_simbolo_di_ogni_libro() {
        use tables::*;
        let all: [(&[u32], &[u8], u32, i32); 11] = [
            (&BOOK1_CODES, &BOOK1_LENS, 3, 1),
            (&BOOK2_CODES, &BOOK2_LENS, 3, 1),
            (&BOOK3_CODES, &BOOK3_LENS, 3, 0),
            (&BOOK4_CODES, &BOOK4_LENS, 3, 0),
            (&BOOK5_CODES, &BOOK5_LENS, 9, 4),
            (&BOOK6_CODES, &BOOK6_LENS, 9, 4),
            (&BOOK7_CODES, &BOOK7_LENS, 8, 0),
            (&BOOK8_CODES, &BOOK8_LENS, 8, 0),
            (&BOOK9_CODES, &BOOK9_LENS, 13, 0),
            (&BOOK10_CODES, &BOOK10_LENS, 13, 0),
            (&BOOK11_CODES, &BOOK11_LENS, 17, 0),
        ];
        let (books, quant) = (Books::new(), Quant::new());
        for (n, (codes, lens, base, less)) in all.into_iter().enumerate() {
            let dims = if n < 4 { 4 } else { 2 };
            let (mut pen, mut want) = (Pen::default(), Vec::new());
            for (sym, (&code, &len)) in codes.iter().zip(lens).enumerate() {
                for signs in 0..if less == 0 { 1 << dims } else { 1 } {
                    let mut q: Vec<i32> = (0..dims).map(|i| (sym as u32 / base.pow(dims - 1 - i) % base) as i32 - less).collect();
                    pen.put(code, len as u32);
                    if less == 0 {
                        for (i, v) in q.iter_mut().enumerate().filter(|(_, v)| **v != 0) {
                            pen.put(signs >> i & 1, 1);
                            *v *= 1 - 2 * (signs >> i & 1) as i32;
                        }
                    }
                    if n == 10 {
                        for (i, v) in q.iter_mut().enumerate().filter(|(_, v)| v.abs() == 16) {
                            let extra = (sym as u32 + signs + i as u32) % 9;
                            let low = (sym as u32 * 2_654_435 + signs) & ((1 << (extra + 4)) - 1);
                            pen.put((1 << (extra + 1)) - 2, extra + 1);
                            pen.put(low, extra + 4);
                            *v = v.signum() * ((1 << (extra + 4)) + low) as i32;
                        }
                    }
                    want.extend(q);
                }
            }
            for sf in [0, 100, 151, 255] {
                let mut got = std::vec![0f32; want.len()];
                let mut input = Input::default();
                let mut b = input.load(&pen.0);
                read_band(&mut b, &books, n as u8 + 1, &quant, sf, &mut got).unwrap();
                assert!(b.left() < 8, "libro {}: restano {} bit", n + 1, b.left());
                for (g, &q) in got.iter().zip(&want) {
                    let w = (q as f64).abs().powf(4.0 / 3.0) * (q.signum() as f64) * ((sf as f64 - 100.0) / 4.0).exp2();
                    assert!((*g as f64 - w).abs() <= w.abs() * 1e-6, "libro {}, valore {q}: {g} contro {w}", n + 1);
                }
            }
            // Tagliato prima della fine: errore, non panico.
            let mut got = std::vec![0f32; want.len()];
            assert!(read_band(&mut Input::default().load(&pen.0[..pen.0.len() - 2]), &books, n as u8 + 1, &quant, 100, &mut got).is_err());
        }
    }

    /// Gli impulsi, contro il conto sugli interi.
    #[test]
    fn impulsi() {
        let quant = Quant::new();
        for sf in [60, 100, 133, 180] {
            for q in -8176i32..=8176 {
                let v = quant.pow43[q.unsigned_abs() as usize] * quant.gain[sf as usize] * q.signum() as f32;
                let amp = q.rem_euclid(16);
                let want = if q > 0 { q + amp } else { q - amp };
                let w = quant.pow43[want.unsigned_abs() as usize] * quant.gain[sf as usize] * if q > 0 { 1.0 } else { -1.0 };
                assert_eq!(quant.pulse(v, sf, amp).unwrap(), w, "{q} + {amp}");
            }
        }
    }

    /// Il filtro TNS contro la definizione, nei due versi e con ogni ordine.
    #[test]
    fn tutto_poli() {
        let mut seed = 99;
        for order in 1..=12 {
            let x = crate::imdct::tests::random(200, &mut seed);
            let mut a: Vec<f32> = crate::imdct::tests::random(order, &mut seed).iter().map(|v| v * 0.3).collect();
            a.resize(12, 0.0);
            for down in [false, true] {
                let mut want: Vec<f32> = if down { x.iter().rev().copied().collect() } else { x.clone() };
                for i in 0..want.len() {
                    want[i] -= (0..order.min(i)).map(|j| a[j] * want[i - 1 - j]).sum::<f32>();
                }
                if down {
                    want.reverse();
                }
                let mut got = x.clone();
                match order {
                    0..=4 => poles::<4>(&mut got, &a, down),
                    5..=8 => poles::<8>(&mut got, &a, down),
                    _ => poles::<12>(&mut got, &a, down),
                }
                for (g, w) in got.iter().zip(&want) {
                    assert!((g - w).abs() < 1e-5, "ordine {order}: {g} contro {w}");
                }
            }
        }
    }
}
