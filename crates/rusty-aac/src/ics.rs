//! Un canale (`individual_channel_stream`, 14496-3 4.6): sezioni, fattori di scala, impulsi, TNS e spettro.

use crate::{Error, bits::Bits, huffman::Books, tables};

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

/// `|q|^(4/3)` per i valori fino a 8191, e `2^(i/4)` per i quattro resti.
pub struct Quant {
    pow43: alloc::vec::Vec<f32>,
}

impl Quant {
    pub fn new() -> Self {
        Self { pow43: (0..8192).map(|i| libm::powf(i as f32, 4.0 / 3.0)).collect() }
    }
}

/// Il guadagno di un fattore di scala: `2^((sf - 100)/4)`.
#[inline]
fn gain(sf: i32) -> f32 {
    const QUARTER: [f32; 4] = [1.0, 1.189_207_1, 1.414_213_5, 1.681_792_8];
    let e = sf - 100;
    let (whole, part) = (e.div_euclid(4), e.rem_euclid(4));
    QUARTER[part as usize] * libm::ldexpf(1.0, whole)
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
            self.read_tns(b)?;
        }
        if b.bit()? {
            // Controllo del guadagno: solo nel profilo SSR.
            return Err(Error::Unsupported);
        }
        self.pulses = n_pulses as u8;
        self.spectrum(b, books, quant, bands, &pulses[..n_pulses], noise)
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
                        position += books.scale.read(b)? as i32 - 60;
                        position
                    }
                    NOISE_HCB => {
                        if first_noise {
                            first_noise = false;
                            energy += b.read(9)? as i32 - 256;
                        } else {
                            energy += books.scale.read(b)? as i32 - 60;
                        }
                        energy
                    }
                    _ => {
                        sf += books.scale.read(b)? as i32 - 60;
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

    fn read_tns(&mut self, b: &mut Bits) -> Result<(), Error> {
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
                    // I coefficienti a riflessione (14496-3 4.6.9.3), poi in forma di predizione.
                    let iq = ((1 << (res - 1)) as f32 - 0.5) / core::f32::consts::FRAC_PI_2;
                    let iq_m = ((1 << (res - 1)) as f32 + 0.5) / core::f32::consts::FRAC_PI_2;
                    let mut parcor = [0f32; TNS_MAX_ORDER_LONG];
                    for p in parcor.iter_mut().take(order) {
                        let raw = b.read(bits)? as i32;
                        let c = (raw << (32 - bits)) >> (32 - bits);
                        *p = libm::sinf(c as f32 / if c >= 0 { iq } else { iq_m });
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

    /// Lo spettro in una passata: per ogni banda i valori, gli impulsi che ci cadono, e subito i coefficienti (o il
    /// rumore, o zero). Sopra l'ultima banda, zero.
    #[inline(never)]
    fn spectrum(&mut self, b: &mut Bits, books: &Books, quant: &Quant, bands: &[u16], pulses: &[(usize, i32)], noise: &mut u32) -> Result<(), Error> {
        let info = self.info;
        let (windows_all, size) = if info.short() { (8, 128) } else { (1, 1024) };
        let top = bands[info.max_sfb] as usize;
        let mut q = [0i32; 128];
        let mut w0 = 0;
        for g in 0..info.n_groups {
            let windows = info.groups[g] as usize;
            for k in 0..info.max_sfb {
                let (start, end) = (bands[k] as usize, bands[k + 1] as usize);
                let cb = self.cb[g][k];
                for w in w0..w0 + windows {
                    let at = w * size;
                    let out = &mut self.spec[at + start..at + end];
                    match cb {
                        ZERO_HCB | INTENSITY_HCB | INTENSITY_HCB2 => out.fill(0.0),
                        NOISE_HCB => fill_noise(out, self.sf[g][k], noise),
                        _ => {
                            // Le bande lunghe arrivano fino a 128 valori (a 8 kHz al più 80): a pezzi da 128 per sicurezza.
                            for part in (start..end).step_by(128) {
                                let n = (end - part).min(128);
                                let q = &mut q[..n];
                                read_values(b, books, cb, q)?;
                                for &(p, amp) in pulses {
                                    if (part..part + n).contains(&p) {
                                        let v = &mut q[p - part];
                                        *v += if *v > 0 { amp } else { -amp };
                                    }
                                }
                                let s = gain(self.sf[g][k]);
                                for (o, &v) in self.spec[at + part..at + part + n].iter_mut().zip(q.iter()) {
                                    let m = *quant.pow43.get(v.unsigned_abs() as usize).ok_or(Error::Broken)?;
                                    *o = if v < 0 { -m * s } else { m * s };
                                }
                            }
                        }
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
                // Il filtro tutto-poli: le uscite già fatte, sul posto, sono il suo stato (zero prima di `start`).
                let x = &mut self.spec[w * size + start..w * size + end];
                let lpc = &filter.lpc[1..=filter.order];
                if filter.down {
                    for i in (0..x.len()).rev() {
                        let past = &x[i + 1..(i + 1 + lpc.len()).min(x.len())];
                        let y = x[i] - lpc.iter().zip(past).map(|(a, p)| a * p).sum::<f32>();
                        x[i] = y;
                    }
                } else {
                    for i in 0..x.len() {
                        let past = &x[i.saturating_sub(lpc.len())..i];
                        let y = x[i] - lpc.iter().zip(past.iter().rev()).map(|(a, p)| a * p).sum::<f32>();
                        x[i] = y;
                    }
                }
            }
        }
    }
}

/// I valori di una banda di una finestra: a quattro o a due, col segno e con le fughe del libro 11.
fn read_values(b: &mut Bits, books: &Books, cb: u8, out: &mut [i32]) -> Result<(), Error> {
    let book = &books.spectrum[cb as usize - 1];
    match cb {
        1 | 2 => {
            for q in out.chunks_exact_mut(4) {
                let s = book.read(b)? as i32;
                q.copy_from_slice(&[s / 27 - 1, s / 9 % 3 - 1, s / 3 % 3 - 1, s % 3 - 1]);
            }
        }
        3 | 4 => {
            for q in out.chunks_exact_mut(4) {
                let s = book.read(b)? as i32;
                q.copy_from_slice(&[s / 27, s / 9 % 3, s / 3 % 3, s % 3]);
                signs(b, q)?;
            }
        }
        5 | 6 => {
            for q in out.chunks_exact_mut(2) {
                let s = book.read(b)? as i32;
                q.copy_from_slice(&[s / 9 - 4, s % 9 - 4]);
            }
        }
        7..=10 => {
            let m = if cb <= 8 { 8 } else { 13 };
            for q in out.chunks_exact_mut(2) {
                let s = book.read(b)? as i32;
                q.copy_from_slice(&[s / m, s % m]);
                signs(b, q)?;
            }
        }
        11 => {
            for q in out.chunks_exact_mut(2) {
                let s = book.read(b)? as i32;
                q.copy_from_slice(&[s / 17, s % 17]);
                signs(b, q)?;
                for v in q.iter_mut() {
                    if v.abs() == 16 {
                        // Fuga: N uni e uno zero, poi N + 4 bit.
                        let mut n = 0;
                        while b.bit()? {
                            n += 1;
                            if n > 8 {
                                return Err(Error::Broken);
                            }
                        }
                        let w = (1 << (n + 4)) + b.read(n + 4)? as i32;
                        *v = if *v < 0 { -w } else { w };
                    }
                }
            }
        }
        _ => return Err(Error::Broken),
    }
    Ok(())
}

fn signs(b: &mut Bits, q: &mut [i32]) -> Result<(), Error> {
    for v in q.iter_mut().filter(|v| **v != 0) {
        if b.bit()? {
            *v = -*v;
        }
    }
    Ok(())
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
