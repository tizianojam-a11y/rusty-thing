//! La trasformata inversa (IMDCT, 14496-3 4.6.11.3.1), con una FFT complessa da `M` = N/4 punti in base 8.
//!
//! `y[n] = 2/N · Σ_k X[k] · cos(2π/N · (n + n0) · (k + 1/2))`, `n0 = (N/2 + 1)/2`, N = 2048 (finestre lunghe) o 256.
//!
//! Dei N valori se ne calcolano la metà, `h[i] = y[N/4 + i]`: gli altri sono gli stessi allo specchio,
//! `y[k] = -h[N/4 - 1 - k]` nel primo quarto e `y[N - 1 - k] = h[N/4 + k]` nell'ultimo. Le finestre (`window.rs`) lo
//! sanno.
//!
//! In base 8 la FFT da 512 punti fa tre passate sulla memoria invece di nove; la prima fa anche la rotazione iniziale.

use crate::math::{fma, fms, fnma, fnms};
use alloc::vec::Vec;

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct C {
    re: f32,
    im: f32,
}

fn turn(angle: f64, scale: f64) -> C {
    C { re: (libm::cos(angle) * scale) as f32, im: (libm::sin(angle) * scale) as f32 }
}

/// Due prodotti complessi insieme: quattro moltiplicazioni e quattro `fmadd`, in fila senza attese.
#[inline(always)]
fn mul2(a: C, u: C, b: C, v: C) -> (C, C) {
    let (p, q) = (a.re * u.re, a.re * u.im);
    let (r, s) = (b.re * v.re, b.re * v.im);
    let (p, q) = (fnma(a.im, u.im, p), fma(a.im, u.re, q));
    let (r, s) = (fnma(b.im, v.im, r), fma(b.im, v.re, s));
    (C { re: p, im: q }, C { re: r, im: s })
}

#[inline(always)]
fn sum(a: C, b: C) -> C {
    C { re: a.re + b.re, im: a.im + b.im }
}
#[inline(always)]
fn dif(a: C, b: C) -> C {
    C { re: a.re - b.re, im: a.im - b.im }
}
/// `a + i·b` e `a - i·b`.
#[inline(always)]
fn sum_i(a: C, b: C) -> C {
    C { re: a.re - b.im, im: a.im + b.re }
}
#[inline(always)]
fn dif_i(a: C, b: C) -> C {
    C { re: a.re + b.im, im: a.im - b.re }
}

/// La trasformata da 8 punti, col segno `+`: `X[p] = Σ_m v[m]·w^{mp}`, `w = e^{iπ/4}`.
#[inline(always)]
fn eight(v: [C; 8]) -> [C; 8] {
    const H: f32 = core::f32::consts::FRAC_1_SQRT_2;
    let (s0, d0) = (sum(v[0], v[4]), dif(v[0], v[4]));
    let (s2, d2) = (sum(v[2], v[6]), dif(v[2], v[6]));
    let (s1, d1) = (sum(v[1], v[5]), dif(v[1], v[5]));
    let (s3, d3) = (sum(v[3], v[7]), dif(v[3], v[7]));
    // I pari: una trasformata da quattro.
    let (e0, e1) = (sum(s0, s2), dif(s0, s2));
    let (o0, o1) = (sum(s1, s3), dif(s1, s3));
    // I dispari: d0 ± i·d2 e d1 ± i·d3, questi girati di 45 e di 135 gradi.
    let (f0, f1) = (sum_i(d0, d2), dif_i(d0, d2));
    let (g0, g1) = (sum_i(d1, d3), dif_i(d1, d3));
    let (m0, p0) = (g0.re - g0.im, g0.re + g0.im);
    let (m1, p1) = (g1.re - g1.im, g1.re + g1.im);
    [
        sum(e0, o0),
        C { re: fma(m0, H, f0.re), im: fma(p0, H, f0.im) },
        sum_i(e1, o1),
        C { re: fnma(p1, H, f1.re), im: fma(m1, H, f1.im) },
        dif(e0, o0),
        C { re: fnma(m0, H, f0.re), im: fnma(p0, H, f0.im) },
        dif_i(e1, o1),
        C { re: fma(p1, H, f1.re), im: fnma(m1, H, f1.im) },
    ]
}

pub struct Imdct<const M: usize> {
    /// Quale ottetto d'ingresso va in ogni ottetto della FFT (le cifre in base 8 rovesciate), e la sua rotazione.
    rev: Vec<u8>,
    pre: Vec<[C; 8]>,
    /// Le radici dell'unità delle passate da 8 a 64 punti e da 64 a 512, nell'ordine in cui servono.
    roots8: Vec<[C; 7]>,
    roots64: Vec<[C; 7]>,
    /// La rotazione finale: per ogni passo, quella del punto sotto il centro e quella del punto sopra.
    post: Vec<[C; 2]>,
    z: Vec<C>,
}

impl<const M: usize> Imdct<M> {
    pub fn new() -> Self {
        const { assert!(M == 64 || M == 512) };
        let tau = 2.0 * core::f64::consts::PI;
        // `-e^{2πi(k + 1/8)/N}`, metà della scala 2/N prima e metà dopo.
        let spin = |k: usize| turn(tau * (k as f64 + 0.125) / (4 * M) as f64, -libm::sqrt(2.0 / (4 * M) as f64));
        let rev: Vec<u8> = (0..M / 8).map(|b| if M == 512 { (b % 8 * 8 + b / 8) as u8 } else { b as u8 }).collect();
        let roots = |half: usize| (0..half).map(|k| core::array::from_fn(|m| turn(tau * ((m + 1) * k) as f64 / (8 * half) as f64, 1.0))).collect();
        Self {
            pre: rev.iter().map(|&j| core::array::from_fn(|m| spin(j as usize + M / 8 * m))).collect(),
            rev,
            roots8: roots(8),
            roots64: if M == 512 { roots(64) } else { Vec::new() },
            post: (0..M / 2).map(|k| [spin(M / 2 - 1 - k), spin(M / 2 + k)]).collect(),
            z: alloc::vec![C::default(); M],
        }
    }

    /// Una passata: da `8·L` punti in otto trasformate da `L` a una sola.
    #[inline(always)]
    fn pass<const L: usize>(z: &mut [C], roots: &[[C; 7]]) {
        for z in z.chunks_exact_mut(8 * L) {
            for (k, w) in roots.iter().enumerate().take(L) {
                let (a1, a2) = mul2(z[k + L], w[0], z[k + 2 * L], w[1]);
                let (a3, a4) = mul2(z[k + 3 * L], w[2], z[k + 4 * L], w[3]);
                let (a5, a6) = mul2(z[k + 5 * L], w[4], z[k + 6 * L], w[5]);
                let (a7, a0) = {
                    let (a, u) = (z[k + 7 * L], w[6]);
                    let (p, q) = (a.re * u.re, a.re * u.im);
                    (C { re: fnma(a.im, u.im, p), im: fma(a.im, u.re, q) }, z[k])
                };
                let x = eight([a0, a1, a2, a3, a4, a5, a6, a7]);
                for (p, x) in x.into_iter().enumerate() {
                    z[k + p * L] = x;
                }
            }
        }
    }

    /// Da `input` (2M coefficienti) alla metà di mezzo dell'uscita, dal centro verso i due capi: per ogni `k` da 0 a M/2
    /// `put` riceve `k` e `[h[M-1-2k], h[M-2-2k], h[M+2k], h[M+2k+1]]`.
    #[inline(always)]
    pub fn run(&mut self, input: &[f32], mut put: impl FnMut(usize, [f32; 4])) {
        let input = &input[..2 * M];
        let z = &mut self.z[..M];
        // La rotazione iniziale di (X[2M-1-2k], X[2k]) e la prima passata, da 8 punti.
        for ((z, w), &j) in z.as_chunks_mut::<8>().0.iter_mut().zip(&self.pre).zip(&self.rev) {
            let j = j as usize & (M / 8 - 1);
            let x = |m: usize| {
                let k = j + M / 8 * m;
                C { re: input[2 * M - 1 - 2 * k], im: input[2 * k] }
            };
            let (a0, a1) = mul2(x(0), w[0], x(1), w[1]);
            let (a2, a3) = mul2(x(2), w[2], x(3), w[3]);
            let (a4, a5) = mul2(x(4), w[4], x(5), w[5]);
            let (a6, a7) = mul2(x(6), w[6], x(7), w[7]);
            *z = eight([a0, a1, a2, a3, a4, a5, a6, a7]);
        }
        Self::pass::<8>(z, &self.roots8);
        if M == 512 {
            Self::pass::<64>(z, &self.roots64);
        }
        // La rotazione finale, dal centro.
        let (low, high) = z.split_at(M / 2);
        for (k, ((a, b), [u, v])) in low.iter().rev().zip(high).zip(&self.post).enumerate() {
            let (p, q) = (a.re * u.re, a.re * u.im);
            let (r, s) = (b.re * v.re, b.re * v.im);
            let (r0, m1) = (fnma(a.im, u.im, p), fnms(a.im, u.re, q));
            let (r1, m0) = (fnma(b.im, v.im, r), fnms(b.im, v.re, s));
            put(k, [m0, r0, r1, m1]);
        }
    }
}

/// `a·b - c·d` e `c·b + a·d` insieme: due campioni della finestra dai due valori che si sovrappongono.
#[inline(always)]
pub fn cross(a: f32, b: f32, c: f32, d: f32) -> (f32, f32) {
    let (p, q) = (c * d, a * d);
    (fms(a, b, p), fma(c, b, q))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// La formula, com'è scritta.
    pub fn direct(x: &[f32]) -> Vec<f32> {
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

    pub fn random(n: usize, seed: &mut u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (*seed >> 8) as f32 / (1 << 24) as f32 - 0.5
            })
            .collect()
    }

    fn check<const M: usize>() {
        let x = random(2 * M, &mut 12345);
        let want = direct(&x);
        let mut h = alloc::vec![0.0; 2 * M];
        Imdct::<M>::new().run(&x, |k, [a, b, c, d]| {
            (h[M - 1 - 2 * k], h[M - 2 - 2 * k], h[M + 2 * k], h[M + 2 * k + 1]) = (a, b, c, d);
        });
        for i in 0..4 * M {
            let got = match i / M {
                0 => -h[M - 1 - i],
                3 => h[5 * M - 1 - i],
                _ => h[i - M],
            };
            assert!((got - want[i]).abs() < 1e-6, "N = {}, campione {i}: {got} contro {}", 4 * M, want[i]);
        }
    }

    #[test]
    fn uguale_alla_formula() {
        check::<64>();
        check::<512>();
    }
}
