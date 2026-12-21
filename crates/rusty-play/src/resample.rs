//! Il cambio di frequenza (per esempio da 44,1 a 48 kHz), stereo, con un filtro polifase.
//!
//! In teoria: si mettono `up - 1` zeri fra un campione e l'altro, si filtra con un passa-basso, e si tiene un campione
//! ogni `down` (`up/down` = 160/147 da 44,1 a 48 kHz). In pratica, per ogni campione in uscita si fanno solo le
//! moltiplicazioni che non toccano zeri: [`TAPS`] prese di una delle `up` fasi del filtro.
//!
//! Il filtro è un seno cardinale con la finestra di Kaiser (β = 8, circa 80 dB di attenuazione), taglio a 20 kHz e
//! transizione larga circa 7 kHz: piatto fin oltre i 16 kHz, dove l'AAC dei video di solito taglia già.
//!
//! I conti sono interi: prese a 16 bit e somme a 32. In virgola mobile la somma di 32 prodotti è una catena di
//! addizioni che aspettano l'una l'altra, e sulla scheda il ricampionatore prendeva il 23% del core 0 (misurato col
//! profilatore il 21/12).

use alloc::vec::Vec;

/// Prese per fase.
pub const TAPS: usize = 32;

pub struct Resampler {
    up: usize,
    down: usize,
    /// `up` fasi da [`TAPS`] prese, già girate per scorrere i campioni in avanti, in unità di `2^-shift`.
    coef: Vec<i16>,
    shift: u32,
    /// Gli ultimi campioni in ingresso, una coppia per parola ([`pair`]): la finestra del filtro comincia da `at`.
    buf: Vec<u32>,
    at: usize,
    phase: usize,
}

/// Sinistro e destro in una parola (sinistro nei 16 bit bassi): in memoria, su un processore little-endian come la
/// scheda e il PC, sono i due campioni alternati. Una scrittura sola invece di due, e in PSRAM ogni scrittura conta.
#[inline(always)]
pub fn pair(left: i16, right: i16) -> u32 {
    left as u16 as u32 | (right as u16 as u32) << 16
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// I0 di Bessel, per serie.
fn bessel0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..60 {
        term *= x / 2.0 / k as f64;
        sum += term * term;
    }
    sum
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let g = gcd(from as usize, to as usize);
        let (up, down) = (to as usize / g, from as usize / g);
        let n = up * TAPS;
        // Taglio, in frazioni della frequenza dopo gli zeri (`from × up`).
        let cut = 20_000f64.min(0.45 * from.min(to) as f64) / (from as f64 * up as f64);
        let middle = (n - 1) as f64 / 2.0;
        let beta = 8.0;
        let h: Vec<f64> = (0..n)
            .map(|i| {
                let x = i as f64 - middle;
                let sinc = if x == 0.0 { 2.0 * cut } else { libm::sin(2.0 * core::f64::consts::PI * cut * x) / (core::f64::consts::PI * x) };
                let r = x / (middle + 1.0);
                sinc * bessel0(beta * libm::sqrt((1.0 - r * r).max(0.0))) / bessel0(beta)
            })
            .collect();
        // Ogni fase deve sommare a 1: niente ondulazione del volume da un campione all'altro.
        let phases: Vec<Vec<f64>> = (0..up)
            .map(|p| {
                let sum: f64 = (0..TAPS).map(|k| h[k * up + p]).sum();
                (0..TAPS).map(|t| h[(TAPS - 1 - t) * up + p] / sum).collect()
            })
            .collect();
        // La scala più fine per cui nessuna somma esce dai 32 bit: con ingressi a ±32768 serve Σ|presa| · 2^shift ·
        // 32768 < 2^31, e ogni presa deve stare in 16 bit.
        let worst = phases.iter().map(|ph| ph.iter().map(|c| c.abs()).sum::<f64>()).fold(0.0, f64::max);
        let biggest = phases.iter().flatten().map(|c| c.abs()).fold(0.0, f64::max);
        let mut shift = 15;
        while worst * (1u64 << shift) as f64 * 32768.0 >= (1u64 << 31) as f64 || biggest * (1u64 << shift) as f64 > 32767.0 {
            shift -= 1;
        }
        let coef = phases.iter().flatten().map(|c| libm::round(c * (1u64 << shift) as f64) as i16).collect();
        Self { up, down, coef, shift, buf: alloc::vec![0; TAPS - 1], at: 0, phase: 0 }
    }

    /// Il ritardo del filtro, in campioni d'ingresso: metà della sua lunghezza a frequenza alta.
    pub fn delay(&self) -> f64 {
        (self.up * TAPS - 1) as f64 / (2 * self.up) as f64
    }

    /// Dà le coppie `input` ([`pair`]) e mette in fondo a `out` quelle che ne escono.
    #[inline(never)]
    pub fn run(&mut self, input: &[u32], out: &mut Vec<u32>) {
        self.buf.extend_from_slice(input);
        // Tutto in variabili locali e un pezzo d'uscita sulla pila, copiato a blocchi: scrivendo a ogni campione nella
        // lista e nei campi, il compilatore rileggeva e riscriveva la memoria a ogni giro (misurato sulla scheda: i
        // campioni del profilatore cadevano lì, non nelle moltiplicazioni).
        let (shift, up, down) = (self.shift, self.up, self.down);
        let half = 1i32 << (shift - 1);
        let (mut at, mut phase) = (self.at, self.phase);
        let (buf, coef) = (&self.buf[..], &self.coef[..]);
        let mut chunk = [0u32; 128];
        let mut n = 0;
        while at + TAPS <= buf.len() {
            let c = &coef[phase * TAPS..(phase + 1) * TAPS];
            let w = &buf[at..at + TAPS];
            let (mut l, mut r) = (half, half);
            for (k, &s) in c.iter().zip(w) {
                l += *k as i32 * s as i16 as i32;
                r += *k as i32 * (s >> 16) as i16 as i32;
            }
            chunk[n] = pair((l >> shift).clamp(-32768, 32767) as i16, (r >> shift).clamp(-32768, 32767) as i16);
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
        (self.at, self.phase) = (at, phase);
        self.buf.drain(..self.at);
        self.at = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un seno a 1 kHz da 44,1 a 48 kHz: esce un seno a 1 kHz, con lo scarto sotto i -80 dB.
    #[test]
    fn seno_pulito() {
        let mut r = Resampler::new(44_100, 48_000);
        let input: Vec<u32> = (0..44_100)
            .map(|i| {
                let v = (libm::sin(2.0 * core::f64::consts::PI * 1000.0 * i as f64 / 44_100.0) * 16_000.0) as i16;
                pair(v, -v)
            })
            .collect();
        let mut pairs = Vec::new();
        for block in input.chunks(1024) {
            r.run(block, &mut pairs);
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
        std::eprintln!("ricampionatore: SNR {snr:.1} dB");
        std::eprintln!("ricampionatore: scala 2^-{}", r.shift);
        assert!(snr > 80.0, "SNR {snr:.1} dB");
    }
}
