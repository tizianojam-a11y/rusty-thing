//! La trasformata inversa (IMDCT, 14496-3 4.6.11.3.1), con una FFT complessa da N/4 punti.
//!
//! `y[n] = 2/N · Σ_k X[k] · cos(2π/N · (n + n0) · (k + 1/2))`, `n0 = (N/2 + 1)/2`, N = 2048 (finestre lunghe) o 256.

use alloc::vec::Vec;
use libm::{cosf, sinf};

#[derive(Clone, Copy, Default)]
struct C {
    re: f32,
    im: f32,
}

pub struct Imdct {
    n: usize,
    /// Rotazione prima e dopo la FFT: `-cos`/`-sin` di `2π(i + 1/8)/N`, già per la scala 2/N.
    turn: Vec<(f32, f32)>,
    /// Le radici dell'unità della FFT, e l'ordine a bit rovesciati.
    roots: Vec<C>,
    rev: Vec<u16>,
    z: Vec<C>,
}

impl Imdct {
    pub fn new(n: usize) -> Self {
        let n4 = n / 4;
        let scale = libm::sqrtf(2.0 / n as f32);
        let turn = (0..n4)
            .map(|i| {
                let a = 2.0 * core::f32::consts::PI * (i as f32 + 0.125) / n as f32;
                (-cosf(a) * scale, -sinf(a) * scale)
            })
            .collect();
        let bits = n4.trailing_zeros();
        let rev = (0..n4).map(|i| ((i as u32).reverse_bits() >> (32 - bits)) as u16).collect();
        let roots = (0..n4 / 2)
            .map(|i| {
                let a = 2.0 * core::f32::consts::PI * i as f32 / n4 as f32;
                C { re: cosf(a), im: sinf(a) }
            })
            .collect();
        Self { n, turn, roots, rev, z: alloc::vec![C::default(); n4] }
    }

    /// FFT sul posto, col segno `+` (`e^{+2πi/N}`), da ingresso in ordine naturale.
    fn fft(&mut self) {
        let n = self.z.len();
        for i in 0..n {
            let j = self.rev[i] as usize;
            if j > i {
                self.z.swap(i, j);
            }
        }
        // Le prime due tappe insieme: le radici sono 1 e i, quindi solo somme e scambi (segno `+`: e^{+iπ/2} = i).
        for q in self.z.chunks_exact_mut(4) {
            let (a, b, c, d) = (q[0], q[1], q[2], q[3]);
            let (s0, d0) = (C { re: a.re + b.re, im: a.im + b.im }, C { re: a.re - b.re, im: a.im - b.im });
            let (s1, d1) = (C { re: c.re + d.re, im: c.im + d.im }, C { re: c.re - d.re, im: c.im - d.im });
            // d1 per i: (re, im) -> (-im, re).
            let d1i = C { re: -d1.im, im: d1.re };
            q[0] = C { re: s0.re + s1.re, im: s0.im + s1.im };
            q[2] = C { re: s0.re - s1.re, im: s0.im - s1.im };
            q[1] = C { re: d0.re + d1i.re, im: d0.im + d1i.im };
            q[3] = C { re: d0.re - d1i.re, im: d0.im - d1i.im };
        }
        let mut half = 4;
        while half < n {
            let step = n / (2 * half);
            for start in (0..n).step_by(2 * half) {
                for k in 0..half {
                    let w = self.roots[k * step];
                    let (a, b) = (self.z[start + k], self.z[start + k + half]);
                    let t = C { re: b.re * w.re - b.im * w.im, im: b.re * w.im + b.im * w.re };
                    self.z[start + k] = C { re: a.re + t.re, im: a.im + t.im };
                    self.z[start + k + half] = C { re: a.re - t.re, im: a.im - t.im };
                }
            }
            half *= 2;
        }
    }

    /// `input`: N/2 coefficienti; `out`: N campioni.
    #[inline(never)]
    pub fn run(&mut self, input: &[f32], out: &mut [f32]) {
        let (n, n2, n4, n8) = (self.n, self.n / 2, self.n / 4, self.n / 8);
        debug_assert!(input.len() == n2 && out.len() == n);
        for k in 0..n4 {
            let (c, s) = self.turn[k];
            let (a, b) = (input[n2 - 1 - 2 * k], input[2 * k]);
            self.z[k] = C { re: a * c - b * s, im: a * s + b * c };
        }
        self.fft();
        // Dopo la FFT: rotazione, e i valori a coppie dai due capi verso il centro. La metà di mezzo dell'uscita.
        let half = &mut out[n4..n4 + n2];
        for k in 0..n8 {
            let (i0, i1) = (n8 - k - 1, n8 + k);
            let (a, b) = (self.z[i0], self.z[i1]);
            let (c0, s0) = self.turn[i0];
            let (c1, s1) = self.turn[i1];
            let r0 = a.re * c0 - a.im * s0;
            let m1 = -(a.im * c0 + a.re * s0);
            let r1 = b.re * c1 - b.im * s1;
            let m0 = -(b.im * c1 + b.re * s1);
            half[2 * i0] = r0;
            half[2 * i0 + 1] = m0;
            half[2 * i1] = r1;
            half[2 * i1 + 1] = m1;
        }
        // Le due quarte di fuori, per simmetria.
        for k in 0..n4 {
            out[k] = -out[n2 - 1 - k];
            out[n - 1 - k] = out[n2 + k];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(x: &[f32]) -> Vec<f32> {
        let n = 2 * x.len();
        let n0 = (n as f64 / 2.0 + 1.0) / 2.0;
        (0..n)
            .map(|i| {
                let s: f64 = x
                    .iter()
                    .enumerate()
                    .map(|(k, &v)| v as f64 * (2.0 * core::f64::consts::PI / n as f64 * (i as f64 + n0) * (k as f64 + 0.5)).cos())
                    .sum();
                (2.0 / n as f64 * s) as f32
            })
            .collect()
    }

    #[test]
    fn uguale_alla_formula() {
        for n in [256, 2048] {
            let mut seed = 12345u32;
            let x: Vec<f32> = (0..n / 2)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 8) as f32 / (1 << 24) as f32 - 0.5
                })
                .collect();
            let want = direct(&x);
            let mut got = alloc::vec![0.0; n];
            Imdct::new(n).run(&x, &mut got);
            let worst = want.iter().zip(&got).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 1e-5, "N = {n}: scarto {worst}, primi {:?} contro {:?}", &got[..4], &want[..4]);
        }
    }
}
