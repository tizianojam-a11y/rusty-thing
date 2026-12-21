//! Le operazioni che sull'ESP32-P4 sono una sola istruzione e che Rust, da solo, non usa: moltiplica-e-somma (`fmadd`),
//! arrotondamento al più vicino (`fcvt.w.s … rne`), lettura di quattro byte a un indirizzo qualunque.
//!
//! Misurato sulla scheda il 21/12 (docs/bench): ogni operazione in virgola mobile parte in un ciclo, ma il risultato di
//! somme e prodotti arriva dopo 4 e quello di `fmadd` dopo 5. Per questo trasformata e finestre tengono in fila conti
//! che non si aspettano l'un l'altro.

macro_rules! fused {
    ($(#[$doc:meta])* $name:ident, $op:literal, |$a:ident, $b:ident, $c:ident| $plain:expr) => {
        $(#[$doc])*
        #[inline(always)]
        pub fn $name($a: f32, $b: f32, $c: f32) -> f32 {
            #[cfg(all(target_arch = "riscv32", feature = "p4"))]
            {
                let r: f32;
                // SAFETY: un conto fra registri, senza memoria.
                unsafe {
                    core::arch::asm!(concat!($op, " {}, {}, {}, {}"), out(freg) r, in(freg) $a, in(freg) $b, in(freg) $c, options(pure, nomem, nostack, preserves_flags))
                };
                r
            }
            #[cfg(not(all(target_arch = "riscv32", feature = "p4")))]
            {
                $plain
            }
        }
    };
}

fused!(/// `a·b + c`
    fma, "fmadd.s", |a, b, c| a * b + c);
fused!(/// `a·b - c`
    fms, "fmsub.s", |a, b, c| a * b - c);
fused!(/// `c - a·b`
    fnma, "fnmsub.s", |a, b, c| c - a * b);
fused!(/// `-(a·b) - c`
    fnms, "fnmadd.s", |a, b, c| -(a * b) - c);

/// Arrotondato al più vicino (a metà, al pari) e tagliato a 16 bit.
#[inline(always)]
pub fn to_i16(v: f32) -> i16 {
    #[cfg(all(target_arch = "riscv32", feature = "p4"))]
    let r = {
        let r: i32;
        // SAFETY: un conto fra registri; fuori dai 32 bit l'istruzione satura.
        unsafe { core::arch::asm!("fcvt.w.s {}, {}, rne", out(reg) r, in(freg) v, options(pure, nomem, nostack, preserves_flags)) };
        r
    };
    #[cfg(not(all(target_arch = "riscv32", feature = "p4")))]
    let r = libm::rintf(v) as i32;
    r.clamp(-32768, 32767) as i16
}

/// I quattro byte da `at`, il primo in alto.
///
/// # Safety
/// `at + 4 <= data.len()`.
#[inline(always)]
pub unsafe fn word(data: &[u8], at: usize) -> u32 {
    // SAFETY: lo promette chi chiama.
    let p = unsafe { data.as_ptr().add(at) };
    #[cfg(all(feature = "p4", target_arch = "riscv32"))]
    {
        let v: u32;
        // SAFETY: quattro byte da leggere; la CPU accetta indirizzi non allineati.
        unsafe { core::arch::asm!("lw {0}, 0({1})", out(reg) v, in(reg) p, options(pure, readonly, nostack, preserves_flags)) };
        v.swap_bytes()
    }
    #[cfg(not(all(feature = "p4", target_arch = "riscv32")))]
    // SAFETY: quattro byte da leggere, a un indirizzo qualunque.
    u32::from_be(unsafe { p.cast::<u32>().read_unaligned() })
}
