//! Le finestre e la sovrapposizione (14496-3 4.6.11.3.2): seno o Kaiser-Bessel (KBD), lunghe 2048 o corte 256.
//!
//! La trasformata dà solo la metà di mezzo `h` dei suoi valori (il resto è lo specchio): nella sovrapposizione di due
//! blocchi, il campione `k` e il suo specchio nascono dagli stessi due valori, uno della coda del blocco prima e uno
//! della testa di questo. Nel caso comune, due finestre lunghe di fila, la rotazione finale della trasformata, la
//! finestra, la somma e l'arrotondamento a 16 bit sono un giro solo.

use crate::ics::{EIGHT_SHORT, Info, LONG_START, LONG_STOP};
use crate::imdct::{Imdct, cross};
use crate::math::to_i16;
use alloc::{boxed::Box, vec::Vec};

/// La metà che sale di una finestra da `n` punti: seno, o KBD con `alpha`. A coppie: il punto `k` e il suo specchio
/// `n/2 - 1 - k`, per `k` da 0 a `n/4`.
fn rising(n: usize, kbd: Option<f64>) -> Vec<[f32; 2]> {
    let half = n / 2;
    let w: Vec<f32> = match kbd {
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
    };
    (0..half / 2).map(|k| [w[k], w[half - 1 - k]]).collect()
}

pub struct Bank {
    long: [Vec<[f32; 2]>; 2],
    short: [Vec<[f32; 2]>; 2],
    imdct_long: Imdct<512>,
    imdct_short: Imdct<64>,
    /// La metà di mezzo della trasformata (o delle otto corte), e i campioni pronti: 1024 di questo blocco e 448 del
    /// prossimo.
    half: Box<[f32; 1024]>,
    line: Box<[f32; 1472]>,
}

/// Quello che un canale si porta da un blocco all'altro.
pub struct Carry {
    /// Il terzo quarto dell'ultima trasformata, ancora senza finestra. Dopo finestre corte (`long` spento) i primi 448
    /// valori sono invece campioni già fatti, e la finestra, corta, tocca solo agli ultimi 64.
    tail: [f32; 512],
    long: bool,
    shape: u8,
}

impl Default for Carry {
    fn default() -> Self {
        Self { tail: [0.0; 512], long: true, shape: 0 }
    }
}

/// La coda `tail` del blocco prima, che scende, e la testa `head` di questo, che sale: `n` valori l'una, `2n` campioni.
fn overlap(tail: &[f32], head: &[f32], window: &[[f32; 2]], out: &mut [f32]) {
    let (first, last) = out.split_at_mut(tail.len());
    for ((((t, h), w), a), b) in tail.iter().zip(head.iter().rev()).zip(window).zip(first).zip(last.iter_mut().rev()) {
        (*a, *b) = cross(*t, w[1], *h, w[0]);
    }
}

impl Bank {
    pub fn new() -> Self {
        Self {
            long: [rising(2048, None), rising(2048, Some(4.0))],
            short: [rising(256, None), rising(256, Some(6.0))],
            imdct_long: Imdct::new(),
            imdct_short: Imdct::new(),
            half: Box::new([0.0; 1024]),
            line: Box::new([0.0; 1472]),
        }
    }

    /// Dai coefficienti ai 1024 campioni del blocco, sommati alla coda del blocco prima.
    pub fn synth(&mut self, info: &Info, spec: &[f32; 1024], carry: &mut Carry, out: &mut [i16; 1024]) {
        let previous = core::mem::replace(&mut carry.shape, info.shape) as usize;
        let after_long = core::mem::replace(&mut carry.long, info.sequence != LONG_START && info.sequence != EIGHT_SHORT);
        if after_long && info.sequence != EIGHT_SHORT && info.sequence != LONG_STOP {
            Self::all_long(&mut self.imdct_long, spec, &self.long[previous], &mut carry.tail, out);
        } else {
            self.with_short(info, spec, previous, &mut carry.tail);
            for (o, v) in out.iter_mut().zip(self.line.iter()) {
                *o = to_i16(*v);
            }
        }
    }

    /// Il caso comune: la finestra è lunga fra il blocco prima e questo.
    #[inline(never)]
    fn all_long(imdct: &mut Imdct<512>, spec: &[f32; 1024], window: &[[f32; 2]], tail: &mut [f32; 512], out: &mut [i16; 1024]) {
        let window = &window[..512];
        imdct.run(spec, |k, [h0, h1, t0, t1]| {
            // `k` arriva a 255: la maschera lo dice al compilatore.
            let k = 2 * (k & 255);
            let (w0, w1) = (window[k], window[k + 1]);
            let (a0, b0) = cross(tail[k], w0[1], h0, w0[0]);
            let (a1, b1) = cross(tail[k + 1], w1[1], h1, w1[0]);
            (tail[k], tail[k + 1]) = (t0, t1);
            (out[k], out[k + 1]) = (to_i16(a0), to_i16(a1));
            (out[1023 - k], out[1022 - k]) = (to_i16(b0), to_i16(b1));
        });
    }

    /// I casi con una finestra corta, in questo blocco o al confine col precedente: i campioni vanno in `line`.
    #[inline(never)]
    fn with_short(&mut self, info: &Info, spec: &[f32; 1024], previous: usize, tail: &mut [f32; 512]) {
        let (line, half) = (&mut self.line[..], &mut self.half[..]);
        let (before, now) = (&self.short[previous], &self.short[info.shape as usize]);
        line[..448].copy_from_slice(&tail[..448]);
        if info.sequence == EIGHT_SHORT {
            for (spec, h) in spec.chunks_exact(128).zip(half.chunks_exact_mut(128)) {
                self.imdct_short.run(spec, |k, [a, b, c, d]| (h[63 - 2 * k], h[62 - 2 * k], h[64 + 2 * k], h[65 + 2 * k]) = (a, b, c, d));
            }
            overlap(&tail[448..], &half[..64], before, &mut line[448..576]);
            for w in 1..8 {
                let at = 128 * w;
                overlap(&half[at - 64..at], &half[at..at + 64], now, &mut line[448 + at..576 + at]);
            }
            tail[..448].copy_from_slice(&line[1024..]);
            tail[448..].copy_from_slice(&half[960..]);
        } else {
            self.imdct_long.run(spec, |k, [a, b, c, d]| (half[511 - 2 * k], half[510 - 2 * k], half[512 + 2 * k], half[513 + 2 * k]) = (a, b, c, d));
            overlap(&tail[448..], &half[..64], before, &mut line[448..576]);
            line[576..1024].copy_from_slice(&half[64..512]);
            tail.copy_from_slice(&half[512..]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imdct::tests::{direct, random};

    /// La finestra intera di una sequenza (14496-3 4.6.11.3.2), con la forma del blocco prima a sinistra e la sua a destra.
    fn plain(sequence: u8, previous: u8, shape: u8, spec: &[f32]) -> Vec<f32> {
        let full = |n: usize, shape: u8| -> Vec<f32> {
            let pairs = rising(n, (shape == 1).then_some(if n == 2048 { 4.0 } else { 6.0 }));
            pairs.iter().map(|p| p[0]).chain(pairs.iter().rev().map(|p| p[1])).collect()
        };
        let mut y = alloc::vec![0.0; 2048];
        if sequence == EIGHT_SHORT {
            for w in 0..8 {
                let (left, right) = (full(256, if w == 0 { previous } else { shape }), full(256, shape));
                for (i, v) in direct(&spec[128 * w..128 * (w + 1)]).into_iter().enumerate() {
                    y[448 + 128 * w + i] += v * if i < 128 { left[i] } else { right[255 - i] };
                }
            }
            return y;
        }
        let (left, right) = (full(2048, previous), full(2048, shape));
        let (left_short, right_short) = (full(256, previous), full(256, shape));
        for (i, v) in direct(spec).into_iter().enumerate() {
            let w = match i {
                0..1024 if sequence == LONG_STOP => match i {
                    0..448 => 0.0,
                    448..576 => left_short[i - 448],
                    _ => 1.0,
                },
                0..1024 => left[i],
                _ if sequence == LONG_START => match i {
                    1024..1472 => 1.0,
                    1472..1600 => right_short[1599 - i],
                    _ => 0.0,
                },
                _ => right[2047 - i],
            };
            y[i] = v * w;
        }
        y
    }

    /// Tutti i passaggi fra lunghe e corte, con le due forme, contro la definizione: scarto 1 per l'arrotondamento.
    #[test]
    fn uguale_alla_definizione() {
        const LONG: u8 = 0;
        let order = [LONG, LONG, LONG_START, EIGHT_SHORT, EIGHT_SHORT, LONG_STOP, LONG, LONG_START, EIGHT_SHORT, LONG_STOP, LONG_START, EIGHT_SHORT, LONG_STOP, LONG];
        let shapes = [0, 1, 1, 0, 1, 1, 0, 0, 0, 1, 0, 1, 0, 0];
        let (mut bank, mut carry, mut seed) = (Bank::new(), Carry::default(), 7);
        let (mut before, mut previous) = (alloc::vec![0.0; 2048], 0);
        let mut out = [0i16; 1024];
        for (b, (&sequence, &shape)) in order.iter().zip(&shapes).enumerate() {
            let spec: Vec<f32> = random(1024, &mut seed).iter().map(|v| v * 400_000.0).collect();
            let y = plain(sequence, previous, shape, &spec);
            let info = Info { sequence, shape, ..Info::default() };
            bank.synth(&info, spec[..].try_into().unwrap(), &mut carry, &mut out);
            for i in 0..1024 {
                let want = (before[1024 + i] + y[i]).clamp(-32768.0, 32767.0);
                assert!((out[i] as f32 - want).abs() < 0.6, "blocco {b}, campione {i}: {} contro {want}", out[i]);
            }
            (before, previous) = (y, shape);
        }
    }
}
