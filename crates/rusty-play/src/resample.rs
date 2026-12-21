//! Il cambio di frequenza (per esempio da 44,1 a 48 kHz), stereo, con un filtro polifase.
//!
//! In teoria: si mettono `up - 1` zeri fra un campione e l'altro, si filtra con un passa-basso, e si tiene un campione
//! ogni `down` (`up/down` = 160/147 da 44,1 a 48 kHz). In pratica, per ogni campione in uscita si fanno solo le
//! moltiplicazioni che non toccano zeri: [`TAPS`] prese di una delle `up` fasi del filtro.
//!
//! Il filtro è un seno cardinale con la finestra di Kaiser (β = 8, circa 80 dB di attenuazione), taglio a 20 kHz e
//! transizione larga circa 7 kHz: piatto fin oltre i 16 kHz, dove l'AAC dei video di solito taglia già.
//!
//! I conti sono interi: prese a 16 bit e somme a 32. Sulla scheda le 32 moltiplicazioni di un canale si fanno con
//! quattro istruzioni vettoriali (PIE, `esp.vmulas.s16.xacc`: otto prodotti sommati nell'accumulatore a 40 bit); in
//! Rust semplice costavano 13 cicli a presa, 1,18 ms per 23,2 ms di suono (misurato il 21/12). Per questo i due canali
//! stanno in due piani separati, allineati a 16 byte: l'accumulatore somma tutte le corsie insieme.

use alloc::vec::Vec;

/// Prese per fase.
pub const TAPS: usize = 32;

/// Otto campioni (o prese) allineati a 16 byte, come li legge l'unità vettoriale.
#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Block([i16; 8]);

/// I campioni di una fila di blocchi.
fn samples(v: &[Block]) -> &[i16] {
    // SAFETY: `Block` è `repr(C)` di `[i16; 8]`: 16 byte senza buchi.
    unsafe { core::slice::from_raw_parts(v.as_ptr().cast(), v.len() * 8) }
}

fn samples_mut(v: &mut [Block]) -> &mut [i16] {
    // SAFETY: come `samples`, e il prestito è esclusivo.
    unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), v.len() * 8) }
}

pub struct Resampler {
    up: usize,
    down: usize,
    /// `up` fasi da [`TAPS`] prese (quattro blocchi), già girate per scorrere i campioni in avanti, in unità di
    /// `2^-shift`.
    coef: Vec<Block>,
    shift: u32,
    /// I due canali: gli ultimi `len` campioni in ingresso, e la finestra del filtro comincia da `at`. In fondo resta
    /// sempre almeno un blocco in più, che la lettura vettoriale può toccare.
    left: Vec<Block>,
    right: Vec<Block>,
    len: usize,
    at: usize,
    phase: usize,
    /// Le istruzioni vettoriali danno gli stessi numeri di Rust (provato a ogni avvio): si usano.
    pub vector: bool,
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// I0 di Bessel, per serie, finché i termini contano. In precisione semplice, che la scheda fa in hardware: le prese hanno
/// 16 bit.
fn bessel0(x: f32) -> f32 {
    let (mut sum, mut term, mut k) = (1.0f32, 1.0f32, 1.0f32);
    while term * term > sum * 1e-9 {
        term *= x / 2.0 / k;
        sum += term * term;
        k += 1.0;
    }
    sum
}

/// Sinistro e destro in una parola (sinistro nei 16 bit bassi): in memoria, su un processore little-endian come la
/// scheda e il PC, sono i due campioni alternati.
#[inline(always)]
pub fn pair(left: i16, right: i16) -> u32 {
    left as u16 as u32 | (right as u16 as u32) << 16
}

/// Le due somme di una finestra, in Rust.
#[inline(always)]
fn dot(c: &[Block], l: &[i16], r: &[i16]) -> (i32, i32) {
    let c = samples(c);
    let (mut a, mut b) = (0i32, 0i32);
    for ((k, x), y) in c[..TAPS].iter().zip(&l[..TAPS]).zip(&r[..TAPS]) {
        a += *k as i32 * *x as i32;
        b += *k as i32 * *y as i32;
    }
    (a, b)
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let g = gcd(from as usize, to as usize);
        let (up, down) = (to as usize / g, from as usize / g);
        let n = up * TAPS;
        // Taglio, in frazioni della frequenza dopo gli zeri (`from × up`).
        let cut = 20_000f64.min(0.45 * from.min(to) as f64) / (from as f64 * up as f64);
        let middle = (n - 1) as f64 / 2.0;
        let beta = 8.0f32;
        let top = bessel0(beta) as f64;
        // Il filtro è simmetrico: se ne calcola metà.
        let mut h: Vec<f64> = (0..n.div_ceil(2))
            .map(|i| {
                let x = i as f64 - middle;
                let sinc = if x == 0.0 { 2.0 * cut } else { libm::sin(2.0 * core::f64::consts::PI * cut * x) / (core::f64::consts::PI * x) };
                let r = x / (middle + 1.0);
                sinc * bessel0(beta * libm::sqrtf((1.0 - r * r).max(0.0) as f32)) as f64 / top
            })
            .collect();
        for i in h.len()..n {
            h.push(h[n - 1 - i]);
        }
        // Ogni fase deve sommare a 1: niente ondulazione del volume da un campione all'altro.
        let phases: Vec<Vec<f64>> = (0..up)
            .map(|p| {
                let sum: f64 = (0..TAPS).map(|k| h[k * up + p]).sum();
                (0..TAPS).map(|t| h[(TAPS - 1 - t) * up + p] / sum).collect()
            })
            .collect();
        // La scala più fine per cui nessuna somma esce dai 32 bit: con ingressi a ±32768 serve Σ|presa| · 2^shift ·
        // 32768 < 2^31, e ogni presa deve stare in 16 bit. (L'accumulatore vettoriale ha 40 bit, ma se ne leggono 32.)
        let worst = phases.iter().map(|ph| ph.iter().map(|c| c.abs()).sum::<f64>()).fold(0.0, f64::max);
        let biggest = phases.iter().flatten().map(|c| c.abs()).fold(0.0, f64::max);
        let mut shift = 15;
        while worst * (1u64 << shift) as f64 * 32768.0 >= (1u64 << 31) as f64 || biggest * (1u64 << shift) as f64 > 32767.0 {
            shift -= 1;
        }
        let mut coef = alloc::vec![Block::default(); up * TAPS / 8];
        for (c, v) in samples_mut(&mut coef).iter_mut().zip(phases.iter().flatten()) {
            *c = libm::round(v * (1u64 << shift) as f64) as i16;
        }
        let blocks = (TAPS - 1 + 8).div_ceil(8) + 1;
        let mut r = Self {
            up,
            down,
            coef,
            shift,
            left: alloc::vec![Block::default(); blocks],
            right: alloc::vec![Block::default(); blocks],
            len: TAPS - 1,
            at: 0,
            phase: 0,
            vector: false,
        };
        r.vector = r.check(512) == 0;
        r
    }

    /// Il ritardo del filtro, in campioni d'ingresso: metà della sua lunghezza a frequenza alta.
    pub fn delay(&self) -> f64 {
        (self.up * TAPS - 1) as f64 / (2 * self.up) as f64
    }

    /// Le due somme della finestra che comincia a `at`, per la fase `phase`.
    #[inline(always)]
    fn sums(&self, phase: usize, at: usize) -> (i32, i32) {
        let c = &self.coef[phase * TAPS / 8..(phase + 1) * TAPS / 8];
        #[cfg(all(target_arch = "riscv32", feature = "pie"))]
        if self.vector {
            // SAFETY: `at + TAPS` campioni, più il blocco allineato che contiene l'ultimo e quello dopo, stanno nei due
            // piani (ce n'è sempre uno in più in fondo); i coefficienti sono quattro blocchi allineati.
            return unsafe { pie::sums(c.as_ptr().cast(), samples(&self.left).as_ptr().add(at), samples(&self.right).as_ptr().add(at)) };
        }
        dot(c, &samples(&self.left)[at..], &samples(&self.right)[at..])
    }

    /// Prova le istruzioni vettoriali contro Rust su `rounds` finestre a caso, a ogni allineamento: quante sono diverse.
    /// Senza l'unità vettoriale, zero.
    pub fn check(&mut self, rounds: usize) -> usize {
        #[cfg(not(all(target_arch = "riscv32", feature = "pie")))]
        let _ = rounds;
        #[cfg(all(target_arch = "riscv32", feature = "pie"))]
        {
            let keep = (self.left.clone(), self.right.clone());
            let mut seed = 0x1234_5678u32;
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as i16
            };
            let mut bad = 0;
            for k in 0..rounds {
                for v in samples_mut(&mut self.left).iter_mut().chain(samples_mut(&mut self.right).iter_mut()) {
                    *v = if k % 7 == 0 { i16::MIN + (next() & 1) } else { next() };
                }
                let (phase, at) = (k % self.up, k % 8);
                self.vector = true;
                let fast = self.sums(phase, at);
                self.vector = false;
                bad += (fast != self.sums(phase, at)) as usize;
            }
            (self.left, self.right) = keep;
            return bad;
        }
        #[allow(unreachable_code)]
        0
    }

    /// Dà i campioni dei due canali (tanti uguali) e mette in fondo a `out` le coppie ([`pair`]) che ne escono.
    #[inline(never)]
    pub fn run(&mut self, left: &[i16], right: &[i16], out: &mut Vec<u32>) {
        // In fondo ai piani, e un blocco in più.
        let new = left.len().min(right.len());
        let blocks = (self.len + new).div_ceil(8) + 1;
        if self.left.len() < blocks {
            self.left.resize(blocks, Block::default());
            self.right.resize(blocks, Block::default());
        }
        samples_mut(&mut self.left)[self.len..self.len + new].copy_from_slice(&left[..new]);
        samples_mut(&mut self.right)[self.len..self.len + new].copy_from_slice(&right[..new]);
        self.len += new;
        // Variabili locali e un pezzo d'uscita sulla pila, copiato a blocchi.
        let (shift, up, down) = (self.shift, self.up, self.down);
        let half = 1i32 << (shift - 1);
        let (mut at, mut phase) = (self.at, self.phase);
        let mut chunk = [0u32; 128];
        let mut n = 0;
        while at + TAPS <= self.len {
            let (a, b) = self.sums(phase, at);
            chunk[n] = pair(((a + half) >> shift).clamp(-32768, 32767) as i16, ((b + half) >> shift).clamp(-32768, 32767) as i16);
            n += 1;
            if n == chunk.len() {
                out.extend_from_slice(&chunk);
                n = 0;
            }
            // Senza divisioni: alzando la frequenza si avanza di 0 o 1, abbassandola di qualche campione.
            phase += down;
            while phase >= up {
                phase -= up;
                at += 1;
            }
        }
        out.extend_from_slice(&chunk[..n]);
        // Quello che serve ancora torna all'inizio dei piani.
        let len = self.len;
        samples_mut(&mut self.left).copy_within(at..len, 0);
        samples_mut(&mut self.right).copy_within(at..len, 0);
        (self.len, self.at, self.phase) = (len - at, 0, phase);
    }
}

/// Le istruzioni vettoriali, come parole già codificate (vedi `rusty_ppu::pie` e `rusty_h264::pie`, stesse fonti:
/// `llvm/test/MC/RISCV/xespv2p2-valid.s`, ramo `release/esp_22.x` di github.com/espressif/llvm-project). Di
/// `vmulas.s16.xacc` e `movx.r.xacc.l` c'è un esempio solo: i campi dei registri sono quelli delle istruzioni della
/// stessa famiglia già provate sulla scheda, e [`Resampler::check`] confronta a ogni avvio il risultato con Rust.
#[cfg_attr(not(all(target_arch = "riscv32", feature = "pie")), allow(dead_code))]
mod pie {
    /// Registri ammessi come operandi: x8-x15, nei tre bit del campo.
    const fn gpr(x: u32) -> u32 {
        assert!(x >= 8 && x <= 15, "registro non ammesso");
        (x & 7) << 15
    }
    const fn gpr2(x: u32) -> u32 {
        assert!(x >= 8 && x <= 15, "registro non ammesso");
        (x & 7) << 20
    }
    pub const A0: u32 = 10;
    pub const A1: u32 = 11;
    pub const A2: u32 = 12;
    pub const A3: u32 = 13;
    pub const A4: u32 = 14;
    pub const A5: u32 = 15;

    /// `esp.vld.128.ip q, rs1, 16`, come `rusty_ppu::pie::vld`.
    pub const fn vld16(q: u32, rs1: u32) -> u32 {
        0x0310_001F | q << 10 | gpr(rs1) | 1 << 7
    }
    /// `esp.ld.128.usar.xp q, rs1, rs2`, come `rusty_h264::pie::usar_xp`: i 16 byte allineati che contengono `rs1`,
    /// `SAR_BYTE = rs1 & 15`, `rs1 += rs2`.
    pub const fn usar_xp(q: u32, rs1: u32, rs2: u32) -> u32 {
        0x4000_601B | q << 10 | gpr(rs1) | gpr2(rs2)
    }
    /// `esp.src.q z, w, y`, come `rusty_h264::pie::src_q`: `z = {y:w} >> (SAR_BYTE · 8)`.
    pub const fn src_q(z: u32, w: u32, y: u32) -> u32 {
        0x8000_401B | z << 7 | y << 26 | (w >> 2) << 19 | (w & 3) << 24
    }
    /// `esp.vmulas.s16.xacc x, y`: i prodotti delle otto corsie, con segno, sommati all'accumulatore. I registri nei bit
    /// 29 e 26 come in `vmul.s16`; il bit 16 è il segno (spento in `vmulas.u16.xacc`), il 15 la saturazione.
    pub const fn vmulas(x: u32, y: u32) -> u32 {
        0x02A3_201B | x << 29 | y << 26
    }
    /// `esp.zero.xacc`
    pub const ZERO_XACC: u32 = 0x0000_001B;
    /// `esp.movx.r.xacc.l rd`: i 32 bit bassi dell'accumulatore. `rd` nei bit 7-9 (x8-x15).
    pub const fn xacc_low(rd: u32) -> u32 {
        assert!(rd >= 8 && rd <= 15, "registro non ammesso");
        0x84C0_201B | (rd & 7) << 7
    }

    /// Le due somme di 32 prodotti: prese da `c` (quattro blocchi allineati), campioni da `l` e da `r`.
    ///
    /// # Safety
    /// `c` è allineato a 16 e ha 32 prese; da `l` e da `r` si leggono i blocchi allineati che contengono i 32 campioni e
    /// quello dopo. Sull'ESP32-P4 dalla revisione 3.0, con l'unità vettoriale accesa (per le app la accende il sistema,
    /// che salva registri e accumulatore quando cambia task).
    #[cfg(all(target_arch = "riscv32", feature = "pie"))]
    #[inline(always)]
    pub unsafe fn sums(c: *const i16, l: *const i16, r: *const i16) -> (i32, i32) {
        let (a, b): (i32, i32);
        // SAFETY: legge solo quello che promette chi chiama; q0-q6 e l'accumulatore il compilatore non li conosce: il
        // blocco li carica da sé e non lascia niente al successivo.
        unsafe {
            core::arch::asm!(
                // q0-q3: le prese.
                ".4byte {c0}, {c1}, {c2}, {c3}",
                // Un canale: cinque blocchi allineati attorno alla finestra, ogni 16 byte con `src.q`, poi i prodotti.
                ".4byte {zero}",
                ".4byte {l4}, {l5}, {s45}, {m0}",
                ".4byte {l4}, {s54}, {m1}",
                ".4byte {l5}, {s45}, {m2}",
                ".4byte {l4}, {s54}, {m3}",
                ".4byte {ra}",
                ".4byte {zero}",
                ".4byte {r4}, {r5}, {s45}, {m0}",
                ".4byte {r4}, {s54}, {m1}",
                ".4byte {r5}, {s45}, {m2}",
                ".4byte {r4}, {s54}, {m3}",
                ".4byte {rb}",
                c0 = const vld16(0, A3), c1 = const vld16(1, A3), c2 = const vld16(2, A3), c3 = const vld16(3, A3),
                zero = const ZERO_XACC,
                l4 = const usar_xp(4, A0, A2), l5 = const usar_xp(5, A0, A2),
                r4 = const usar_xp(4, A1, A2), r5 = const usar_xp(5, A1, A2),
                s45 = const src_q(6, 4, 5), s54 = const src_q(6, 5, 4),
                m0 = const vmulas(6, 0), m1 = const vmulas(6, 1), m2 = const vmulas(6, 2), m3 = const vmulas(6, 3),
                ra = const xacc_low(A4), rb = const xacc_low(A5),
                inout("a0") l => _,
                inout("a1") r => _,
                in("a2") 16usize,
                inout("a3") c => _,
                out("a4") a,
                out("a5") b,
                options(nostack, readonly),
            );
        }
        (a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gli esempi di `xespv2p2-valid.s`.
    #[test]
    fn codifiche() {
        use pie::*;
        assert_eq!(vmulas(3, 1), u32::from_le_bytes([0x1b, 0x20, 0xa3, 0x66]));
        // Il gemello senza segno e con la saturazione: stessi campi dei registri, bit 16 spento e 15 acceso.
        assert_eq!(vmulas(5, 5) & !(1 << 16) | 1 << 15, u32::from_le_bytes([0x1b, 0xa0, 0xa2, 0xb6]));
        assert_eq!(ZERO_XACC, u32::from_le_bytes([0x1b, 0x00, 0x00, 0x00]));
        assert_eq!(xacc_low(A2), u32::from_le_bytes([0x1b, 0x22, 0xc0, 0x84]));
        assert_eq!(usar_xp(3, A4, A3), u32::from_le_bytes([0x1b, 0x6c, 0x53, 0x40]));
        assert_eq!(src_q(6, 3, 5), u32::from_le_bytes([0x1b, 0x43, 0x00, 0x97]));
        // `vld.128.ip q0, a3, 1920`: il passo da 1920 (120 blocchi) al posto del 16.
        assert_eq!(vld16(0, A3) & !(7 << 7 | 0x1F << 26) | (120 & 7) << 7 | (120 >> 3) << 26, u32::from_le_bytes([0x1f, 0x80, 0x12, 0x3f]));
    }

    /// Un seno a 1 kHz da 44,1 a 48 kHz: esce un seno a 1 kHz, con lo scarto sotto i -80 dB.
    #[test]
    fn seno_pulito() {
        let mut r = Resampler::new(44_100, 48_000);
        let left: Vec<i16> = (0..44_100).map(|i| (libm::sin(2.0 * core::f64::consts::PI * 1000.0 * i as f64 / 44_100.0) * 16_000.0) as i16).collect();
        let right: Vec<i16> = left.iter().map(|v| -v).collect();
        let mut pairs = Vec::new();
        for (l, right) in left.chunks(1024).zip(right.chunks(1024)) {
            r.run(l, right, &mut pairs);
        }
        let out: Vec<i16> = pairs.iter().flat_map(|&p| [p as i16, (p >> 16) as i16]).collect();
        let n = out.len() / 2;
        assert!((47_980..=48_000).contains(&n), "{n}");
        let delay = r.delay() / 44_100.0;
        let (mut err, mut sig) = (0.0, 0.0);
        for j in 1000..n - 1000 {
            let want = libm::sin(2.0 * core::f64::consts::PI * 1000.0 * (j as f64 / 48_000.0 - delay)) * 16_000.0;
            let got = out[2 * j] as f64;
            err += (got - want) * (got - want);
            sig += want * want;
            assert_eq!(out[2 * j + 1] as i32, -(out[2 * j] as i32), "il destro è il sinistro rovesciato");
        }
        let snr = 10.0 * libm::log10(sig / err);
        std::eprintln!("ricampionatore: SNR {snr:.1} dB, scala 2^-{}", r.shift);
        assert!(snr > 80.0, "SNR {snr:.1} dB");
    }
}
