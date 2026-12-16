//! Numeri e denaro.

use super::{Eval, Num, power};
use crate::{func::Func, value::Fault, value::Value, value::fixed};

/// Arrotonda a `places` cifre, come si fa a mano.
pub fn round(v: f64, places: f64) -> f64 {
    let places = libm::trunc(places).clamp(-300.0, 300.0) as i32;
    if libm::fabs(v) >= 1e15 && places >= 0 || places > 20 {
        return v;
    }
    let n: f64 = fixed(v, places).parse().unwrap_or(v);
    if v < 0.0 { -n } else { n }
}

/// Verso lo zero o lontano dallo zero, perdonando l'ultima cifra del calcolatore.
fn cut(v: f64, places: f64, up: bool) -> f64 {
    let near = round(v, places);
    let scale = libm::pow(10.0, -libm::trunc(places));
    if super::alike(v, near) {
        return near;
    }
    let (a, n) = (libm::fabs(v), libm::fabs(near));
    let out = if up && n < a {
        n + scale
    } else if !up && n > a {
        n - scale
    } else {
        n
    };
    round(if v < 0.0 { -out } else { out }, places)
}

fn fact(n: f64) -> Num {
    let n = libm::floor(n);
    if n < 0.0 || n > 170.0 {
        return Err(Fault::Num);
    }
    Ok((2..=n as u32).fold(1.0, |a, k| a * k as f64))
}

impl Eval<'_> {
    /// L'argomento `i`, o `def` se non c'è.
    pub(super) fn arg(&self, v: &[Value], i: usize, def: f64) -> Num {
        v.get(i).map_or(Ok(def), |v| self.num(v))
    }

    pub(super) fn dice(&self) -> f64 {
        let mut x = self.book.seed.get();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.book.seed.set(x);
        x as f64 / 4_294_967_296.0
    }

    #[inline(never)]
    pub(super) fn math(&self, f: Func, v: &[Value]) -> Num {
        use Func::*;
        let x = self.arg(v, 0, 0.0)?;
        let y = self.arg(v, 1, 0.0)?;
        let steps = |up: bool| {
            if x == 0.0 || y == 0.0 {
                return if y == 0.0 && x != 0.0 && !up { Err(Fault::Div) } else { Ok(0.0) };
            }
            if x > 0.0 && y < 0.0 {
                return Err(Fault::Num);
            }
            let q = x / y;
            let near = libm::round(q);
            // Coi segni diversi `su` è verso lo zero.
            let n = if super::alike(q, near) {
                near
            } else if up {
                libm::ceil(q)
            } else {
                libm::floor(q)
            };
            Ok(n * y)
        };
        let whole = |n: f64, odd: f64| {
            let a = libm::ceil(libm::fabs(n));
            let a = if libm::fmod(a, 2.0) == odd { a } else { a + 1.0 };
            if n < 0.0 { -a } else { a }
        };
        Ok(match f {
            Abs => libm::fabs(x),
            Int => {
                let near = libm::round(x);
                if super::alike(x, near) { near } else { libm::floor(x) }
            }
            Round => round(x, y),
            RoundUp => cut(x, y, true),
            RoundDown | Trunc => cut(x, y, false),
            MRound if y == 0.0 => 0.0,
            MRound if x * y < 0.0 => return Err(Fault::Num),
            MRound => libm::floor(libm::fabs(x / y) + 0.5 + 1e-12) * y * if x * y < 0.0 { -1.0 } else { 1.0 },
            Ceiling => steps(true)?,
            Floor => steps(false)?,
            Even => whole(x, 0.0),
            Odd => whole(x, 1.0),
            Mod if y == 0.0 => return Err(Fault::Div),
            Mod => super::snap(x, x - y * libm::floor(x / y)),
            Quotient if y == 0.0 => return Err(Fault::Div),
            Quotient => libm::trunc(x / y),
            Power => return power(x, y),
            Sqrt if x < 0.0 => return Err(Fault::Num),
            Sqrt => libm::sqrt(x),
            Exp => libm::exp(x),
            Ln | Log10 | Log if x <= 0.0 => return Err(Fault::Num),
            Ln => libm::log(x),
            Log10 => libm::log10(x),
            Log => match self.arg(v, 1, 10.0)? {
                b if b <= 0.0 => return Err(Fault::Num),
                1.0 => return Err(Fault::Div),
                10.0 => libm::log10(x),
                2.0 => libm::log2(x),
                b => libm::log(x) / libm::log(b),
            },
            Pi => core::f64::consts::PI,
            Sin => libm::sin(x),
            Cos => libm::cos(x),
            Tan => libm::tan(x),
            Asin => libm::asin(x),
            Acos => libm::acos(x),
            Atan => libm::atan(x),
            Atan2 if x == 0.0 && y == 0.0 => return Err(Fault::Div),
            Atan2 => libm::atan2(y, x),
            Sinh => libm::sinh(x),
            Cosh => libm::cosh(x),
            Tanh => libm::tanh(x),
            Degrees => x * 180.0 / core::f64::consts::PI,
            Radians => x * core::f64::consts::PI / 180.0,
            Sign => {
                if x == 0.0 {
                    0.0
                } else {
                    libm::copysign(1.0, x)
                }
            }
            Fact => fact(x)?,
            Combin | Permut => {
                let (n, k) = (libm::trunc(x), libm::trunc(y));
                if n < 0.0 || k < 0.0 || k > n || k > 1e5 {
                    return Err(Fault::Num);
                }
                let k = if f == Combin { k.min(n - k) } else { k };
                let mut r = 1.0;
                for i in 1..=k as u32 {
                    r *= if f == Combin { (n - k + i as f64) / i as f64 } else { n - k + i as f64 };
                }
                libm::round(r)
            }
            Rand => self.dice(),
            _ => {
                let (a, b) = (libm::ceil(x), libm::floor(y));
                if a > b {
                    return Err(Fault::Num);
                }
                a + libm::floor(self.dice() * (b - a + 1.0))
            }
        })
    }

    #[inline(never)]
    pub(super) fn money(&self, f: Func, v: &[Value]) -> Num {
        use Func::*;
        let a = |i: usize| self.arg(v, i, 0.0);
        // Il valore futuro di un capitale `pv` e di `n` rate.
        let grow = |r: f64, n: f64, pmt: f64, pv: f64, first: f64| if r == 0.0 { -(pv + pmt * n) } else { -(pv * libm::pow(1.0 + r, n) + pmt * (1.0 + r * first) * (libm::pow(1.0 + r, n) - 1.0) / r) };
        let rate = |r: f64, n: f64, pv: f64, fv: f64, first: f64| {
            if n == 0.0 {
                return Err(Fault::Num);
            }
            Ok(if r == 0.0 {
                -(pv + fv) / n
            } else {
                let q = libm::pow(1.0 + r, n);
                -(pv * q + fv) * r / ((1.0 + r * first) * (q - 1.0))
            })
        };
        let begin = |i: usize| a(i).map(|t| (t != 0.0) as u8 as f64);
        Ok(match f {
            Pmt => rate(a(0)?, a(1)?, a(2)?, a(3)?, begin(4)?)?,
            Fv => grow(a(0)?, a(1)?, a(2)?, a(3)?, begin(4)?),
            Pv => {
                let (r, n, pmt, fv, first) = (a(0)?, a(1)?, a(2)?, a(3)?, begin(4)?);
                if r == 0.0 {
                    -(fv + pmt * n)
                } else {
                    let q = libm::pow(1.0 + r, n);
                    -(fv + pmt * (1.0 + r * first) * (q - 1.0) / r) / q
                }
            }
            NPer => {
                let (r, pmt, pv, fv, first) = (a(0)?, a(1)?, a(2)?, a(3)?, begin(4)?);
                if r == 0.0 {
                    if pmt == 0.0 {
                        return Err(Fault::Num);
                    }
                    -(pv + fv) / pmt
                } else {
                    let k = pmt * (1.0 + r * first) / r;
                    let q = (k - fv) / (pv + k);
                    if q <= 0.0 || r <= -1.0 {
                        return Err(Fault::Num);
                    }
                    libm::log(q) / libm::log(1.0 + r)
                }
            }
            Ipmt | Ppmt => {
                let (r, per, n, pv, fv, first) = (a(0)?, a(1)?, a(2)?, a(3)?, a(4)?, begin(5)?);
                if per < 1.0 || per >= n + 1.0 {
                    return Err(Fault::Num);
                }
                let pmt = rate(r, n, pv, fv, first)?;
                let interest = if first == 1.0 && per == 1.0 { 0.0 } else { (grow(r, per - 1.0 - first, pmt, pv, first) - pmt * first) * r };
                if f == Ipmt { interest } else { pmt - interest }
            }
            Rate => {
                let (n, pmt, pv, fv, first, guess) = (a(0)?, a(1)?, a(2)?, a(3)?, begin(4)?, self.arg(v, 5, 0.1)?);
                root(guess, &|r| grow(r, n, pmt, pv, first) - fv)?
            }
            _ => {
                let life = a(2)?;
                if life == 0.0 {
                    return Err(Fault::Div);
                }
                (a(0)? - a(1)?) / life
            }
        })
    }
}

/// Dove una funzione fa zero, per secanti da un primo tentativo.
pub fn root(guess: f64, f: &dyn Fn(f64) -> f64) -> Num {
    let (mut a, mut b) = (guess, guess + if guess > 0.5 { -0.01 } else { 0.01 });
    let (mut fa, mut fb) = (f(a), f(b));
    for _ in 0..100 {
        if libm::fabs(fb) < 1e-11 || libm::fabs(b - a) < 1e-14 {
            return if b > -1.0 { Ok(b) } else { Err(Fault::Num) };
        }
        let flat = fb - fa;
        if flat == 0.0 || !flat.is_finite() {
            return Err(Fault::Num);
        }
        let mut c = b - fb * (b - a) / flat;
        // Un tasso non scende sotto -100%.
        if c <= -1.0 {
            c = (b - 1.0) / 2.0;
        }
        (a, fa, b) = (b, fb, c);
        fb = f(b);
    }
    Err(Fault::Num)
}
