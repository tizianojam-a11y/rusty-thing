//! I conti in virgola che il chip fa da sé, per tutte le app e le librerie. `libm` li fa tutti in software, anche dove
//! il processore ha l'istruzione: sul RISC-V dell'ESP32-P4 la radice quadrata è `fsqrt.s`, e la parte intera si trova
//! con le conversioni. Dove il chip non c'è (il PC delle prove) si torna a `libm`, con gli stessi risultati: `fsqrt.s` è
//! corretta all'ultima cifra come quella.
//!
//! Solo precisione singola: il P4 ha la F e non la D, e i conti in doppia (il foglio di calcolo) restano a `libm`.

#![no_std]

// Il Rust stabile non dice se c'è l'unità in virgola (`target_feature = "f"` non si vede): si riconosce da `zicsr`, che
// la F porta con sé e che fra i nostri bersagli RISC-V ha solo `riscv32imafc`. Su un chip senza, l'istruzione qui sotto
// non si compila: non si sbaglia in silenzio.

/// La radice quadrata.
#[inline(always)]
pub fn sqrtf(x: f32) -> f32 {
    #[cfg(all(target_arch = "riscv32", target_feature = "zicsr"))]
    {
        let r: f32;
        // SAFETY: `fsqrt.s` legge e scrive solo registri in virgola; non tocca memoria, pila né altri registri.
        unsafe { core::arch::asm!("fsqrt.s {r}, {x}", r = lateout(freg) r, x = in(freg) x, options(pure, nomem, nostack)) };
        r
    }
    #[cfg(not(all(target_arch = "riscv32", target_feature = "zicsr")))]
    {
        libm::sqrtf(x)
    }
}

/// L'intero più grande che non supera `x`.
#[inline(always)]
pub fn floorf(x: f32) -> f32 {
    // Oltre 2^23 ogni numero in virgola è già intero; così anche infiniti e NaN tornano come sono.
    if !(x.abs() < 8_388_608.0) {
        return x;
    }
    let t = x as i32 as f32;
    // Gli interi tornano come sono, così anche lo zero negativo.
    if t == x { x } else if t > x { t - 1.0 } else { t }
}

/// Il seno, con un polinomio: errore sotto due milionesimi fino a qualche migliaio di radianti, una decina di
/// moltiplicazioni e nessun salto. `libm` riduce l'angolo in doppia precisione, che questo chip fa in software.
#[inline]
pub fn sinf(x: f32) -> f32 {
    // Lontano dallo zero (e per infiniti e NaN) la riduzione in quattro pezzi non basta più: lì pensa `libm`.
    if !(x.abs() < FAR) {
        return libm::sinf(x);
    }
    let k = rint(x * core::f32::consts::FRAC_1_PI);
    let p = sin_near(reduce(x, k));
    // sin(kπ + r) = (-1)^k sin r
    if (k as i32) & 1 == 0 { p } else { -p }
}

/// Il coseno: con x = (m + ½)π + r, cos x = (-1)^(m+1) sin r.
#[inline]
pub fn cosf(x: f32) -> f32 {
    if !(x.abs() < FAR) {
        return libm::cosf(x);
    }
    let m = rint(x * core::f32::consts::FRAC_1_PI - 0.5);
    let p = sin_near(reduce(x, m + 0.5));
    if (m as i32) & 1 == 0 { -p } else { p }
}

/// x - kπ, con π in quattro pezzi (Cody e Waite): i primi hanno poche cifre, perché i prodotti con k siano esatti.
#[inline(always)]
fn reduce(x: f32, k: f32) -> f32 {
    const A: f32 = 3.140625;
    const B: f32 = 9.670257568359375e-4;
    const C: f32 = 6.277114152908325e-7;
    const D: f32 = 1.2154201256553421e-10;
    (((x - k * A) - k * B) - k * C) - k * D
}

/// sin r per |r| ≤ π/2: Taylor fino a r^11, che a π/2 sbaglia di (π/2)^13 / 13! ≈ 6·10⁻⁸.
#[inline(always)]
fn sin_near(r: f32) -> f32 {
    let r2 = r * r;
    r * (1.0 + r2 * (-1.0 / 6.0 + r2 * (1.0 / 120.0 + r2 * (-1.0 / 5040.0 + r2 * (1.0 / 362_880.0 + r2 * (-1.0 / 39_916_800.0))))))
}

/// L'intero più vicino (a metà, quello pari).
#[inline(always)]
fn rint(x: f32) -> f32 {
    // Sommare e togliere 1,5·2^23 lascia la virgola dove arrotonda il chip.
    const MAGIC: f32 = 12_582_912.0;
    if !(x.abs() < 4_194_304.0) {
        return x;
    }
    (x + MAGIC) - MAGIC
}

/// Fin dove [`sinf`] e [`cosf`] fanno da sé, in radianti.
const FAR: f32 = 4096.0;

/// Seno e coseno insieme.
#[inline]
pub fn sincosf(x: f32) -> (f32, f32) {
    (sinf(x), cosf(x))
}

/// L'intero più piccolo che non è sotto `x`.
#[inline(always)]
pub fn ceilf(x: f32) -> f32 {
    -floorf(-x)
}

/// La parte intera, verso lo zero.
#[inline(always)]
pub fn truncf(x: f32) -> f32 {
    if !(x.abs() < 8_388_608.0) {
        return x;
    }
    let t = x as i32 as f32;
    // Lo zero tiene il segno di `x`, come in `libm`.
    if t == 0.0 { 0.0f32.copysign(x) } else { t }
}

/// L'intero più vicino; a metà, quello più lontano dallo zero.
#[inline(always)]
pub fn roundf(x: f32) -> f32 {
    let t = truncf(x);
    // Sotto 2^23 la differenza è esatta.
    if (x - t).abs() >= 0.5 { t + 1.0f32.copysign(x) } else { t }
}

/// Il valore assoluto.
#[inline(always)]
pub fn fabsf(x: f32) -> f32 {
    x.abs()
}

/// La lunghezza di (x, y). Senza la cura di `libm` per i numeri oltre 10^19, che nei disegni non ci sono.
#[inline(always)]
pub fn hypotf(x: f32, y: f32) -> f32 {
    sqrtf(x * x + y * y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn come_libm() {
        for i in -20_000..20_000 {
            let x = i as f32 * 0.37 + 0.001 * (i % 7) as f32;
            assert_eq!(floorf(x), libm::floorf(x), "{x}");
            if x >= 0.0 {
                assert_eq!(sqrtf(x), libm::sqrtf(x), "{x}");
            }
        }
        for x in [0.0, -0.0, 0.5, -0.5, 8_388_607.5, -8_388_607.5, 1e30, -1e30, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(floorf(x).to_bits(), libm::floorf(x).to_bits(), "{x}");
        }
        assert!(floorf(f32::NAN).is_nan());
    }

    #[test]
    fn seno_e_coseno_vicini_a_libm() {
        let mut worst = 0.0f32;
        for i in -400_000..400_000 {
            let x = i as f32 * 0.0123;
            worst = worst.max((sinf(x) - libm::sinf(x)).abs()).max((cosf(x) - libm::cosf(x)).abs());
        }
        assert!(worst < 2e-6, "{worst}");
    }

    #[test]
    fn interi_come_libm() {
        for i in -40_000..40_000 {
            let x = i as f32 * 0.25 + 0.001 * (i % 5) as f32;
            assert_eq!(ceilf(x).to_bits(), libm::ceilf(x).to_bits(), "{x}");
            assert_eq!(truncf(x).to_bits(), libm::truncf(x).to_bits(), "{x}");
            assert_eq!(roundf(x).to_bits(), libm::roundf(x).to_bits(), "{x}");
        }
        for x in [0.0, -0.0, 0.5, -0.5, 0.49999997, -0.49999997, 2.5, -2.5, 8_388_607.5, -8_388_607.5, 1e30, -1e30, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(ceilf(x).to_bits(), libm::ceilf(x).to_bits(), "{x}");
            assert_eq!(truncf(x).to_bits(), libm::truncf(x).to_bits(), "{x}");
            assert_eq!(roundf(x).to_bits(), libm::roundf(x).to_bits(), "{x}");
        }
        assert!(roundf(f32::NAN).is_nan() && ceilf(f32::NAN).is_nan());
    }

    #[test]
    fn lontano_dallo_zero_pensa_libm() {
        for x in [1e5f32, -3e7, 1e30, f32::INFINITY] {
            assert_eq!(sinf(x).to_bits(), libm::sinf(x).to_bits());
            assert_eq!(cosf(x).to_bits(), libm::cosf(x).to_bits());
        }
        assert!(sinf(f32::NAN).is_nan());
    }
}
