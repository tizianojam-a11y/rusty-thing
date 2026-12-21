//! Le finestre e la sovrapposizione (14496-3 4.6.11.3.2): seno o Kaiser-Bessel (KBD), lunghe 2048 o corte 256.

use crate::ics::{EIGHT_SHORT, Info, LONG_START, LONG_STOP};
use crate::imdct::Imdct;
use alloc::vec::Vec;

/// La metà che sale di una finestra da `n` punti: seno (forma 0) o KBD con `alpha` (forma 1).
fn rising(n: usize, kbd: Option<f64>) -> Vec<f32> {
    let half = n / 2;
    match kbd {
        None => (0..half).map(|i| libm::sin(core::f64::consts::PI / n as f64 * (i as f64 + 0.5)) as f32).collect(),
        Some(alpha) => {
            // I0 di Bessel, per serie.
            let i0 = |x: f64| {
                let (mut sum, mut term) = (1.0, 1.0);
                for k in 1..50 {
                    term *= (x / 2.0) / k as f64;
                    sum += term * term;
                }
                sum
            };
            let q = (n / 4) as f64;
            let kaiser: Vec<f64> = (0..=half)
                .map(|p| {
                    let r = (p as f64 - q) / q;
                    i0(core::f64::consts::PI * alpha * libm::sqrt((1.0 - r * r).max(0.0)))
                })
                .collect();
            let total: f64 = kaiser.iter().sum();
            let mut acc = 0.0;
            (0..half)
                .map(|i| {
                    acc += kaiser[i];
                    libm::sqrt(acc / total) as f32
                })
                .collect()
        }
    }
}

pub struct Bank {
    long: [Vec<f32>; 2],
    short: [Vec<f32>; 2],
    imdct_long: Imdct,
    imdct_short: Imdct,
    buf: Vec<f32>,
    tmp: Vec<f32>,
}

/// Quello che un canale si porta da un blocco all'altro.
pub struct Carry {
    pub overlap: [f32; 1024],
    pub shape: u8,
}

impl Default for Carry {
    fn default() -> Self {
        Self { overlap: [0.0; 1024], shape: 0 }
    }
}

impl Bank {
    pub fn new() -> Self {
        Self {
            long: [rising(2048, None), rising(2048, Some(4.0))],
            short: [rising(256, None), rising(256, Some(6.0))],
            imdct_long: Imdct::new(2048),
            imdct_short: Imdct::new(256),
            buf: alloc::vec![0.0; 2048],
            tmp: alloc::vec![0.0; 256],
        }
    }

    /// Dai coefficienti ai 1024 campioni del blocco, sommati alla coda del blocco prima.
    pub fn synth(&mut self, info: &Info, spec: &[f32; 1024], carry: &mut Carry, out: &mut [f32; 1024]) {
        let (prev, cur) = (carry.shape as usize, info.shape as usize);
        let buf = &mut self.buf[..];
        if info.sequence == EIGHT_SHORT {
            buf.fill(0.0);
            for w in 0..8 {
                self.imdct_short.run(&spec[w * 128..(w + 1) * 128], &mut self.tmp);
                let left = &self.short[if w == 0 { prev } else { cur }];
                let right = &self.short[cur];
                let at = 448 + 128 * w;
                let (lo, hi) = buf[at..at + 256].split_at_mut(128);
                for ((b, t), w) in lo.iter_mut().zip(&self.tmp[..128]).zip(left.iter()) {
                    *b += t * w;
                }
                for ((b, t), w) in hi.iter_mut().zip(&self.tmp[128..]).zip(right.iter().rev()) {
                    *b += t * w;
                }
            }
        } else {
            self.imdct_long.run(spec, buf);
            if info.sequence == LONG_STOP {
                buf[..448].fill(0.0);
                for (b, w) in buf[448..576].iter_mut().zip(self.short[prev].iter()) {
                    *b *= w;
                }
            } else {
                for (b, w) in buf[..1024].iter_mut().zip(&self.long[prev]) {
                    *b *= w;
                }
            }
            if info.sequence == LONG_START {
                for (b, w) in buf[1472..1600].iter_mut().zip(self.short[cur].iter().rev()) {
                    *b *= w;
                }
                buf[1600..].fill(0.0);
            } else {
                for (b, w) in buf[1024..].iter_mut().zip(self.long[cur].iter().rev()) {
                    *b *= w;
                }
            }
        }
        for ((o, b), c) in out.iter_mut().zip(&buf[..1024]).zip(carry.overlap.iter()) {
            *o = b + c;
        }
        carry.overlap.copy_from_slice(&buf[1024..]);
        carry.shape = info.shape;
    }
}
