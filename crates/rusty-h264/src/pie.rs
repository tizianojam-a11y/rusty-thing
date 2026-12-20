//! Il filtro a 6 tappe della luma (8-241) con le istruzioni vettoriali dell'ESP32-P4 (PIE, registri da 128 bit): 16
//! campioni alla volta, otto per registro in 16 bit.
//!
//! Le istruzioni sono parole già codificate, come in `rusty_ppu::pie`: l'assemblatore di LLVM non le conosce. Codifiche
//! della versione **xespv 2.2** (chip dalla revisione 3.0), dagli esempi di `llvm/test/MC/RISCV/xespv2p2-valid.s`, ramo
//! `release/esp_22.x` di github.com/espressif/llvm-project. Di ognuna c'è un esempio solo: i campi dei registri sono
//! quelli delle istruzioni della stessa famiglia già provate in `rusty_ppu::pie` (stessa base, stessi bit), e i test in
//! fondo rifanno gli esempi.
//!
//! Il significato di `vzip.8`, `ld.128.usar`, `src.q`, `vmax/vmin.s16` non è documentato da Espressif in una fonte che
//! si possa leggere: [`check`] lo prova sulla scheda contro il filtro scritto in Rust, su migliaia di casi, e l'app
//! `cinema` confronta l'impronta dei quadri con ffmpeg.
//!
//! I conti, tutti in 16 bit senza segno e senza traboccare: con `S = a + f`, `T = c + d`, `U = b + e`,
//! `S + 20·T + 5·(1023 − U) + 21 = tap + 5136`, che sta fra 16 e 15846; `1023 − U = U ^ 1023` perché `U ≤ 510`; 20·T e
//! 5·x si fanno con due spostamenti a sinistra di 2 bit, che nelle parole da 32 bit non passano da una metà all'altra
//! (T ≤ 510, x ≤ 1023). Poi `>> 5` (5136 = 160·32 + 16: l'arrotondamento è il `+ 16` del filtro), `− 160`, e il taglio
//! fra 0 e 255.

#![cfg(feature = "pie")]
#![cfg_attr(not(target_arch = "riscv32"), allow(dead_code))]

/// Registri ammessi come operandi: qui solo x8-x15 (a0-a5 e s0-s1), nei tre bit del campo.
const fn gpr(x: u32) -> u32 {
    assert!(x >= 8 && x <= 15, "registro non ammesso");
    (x & 7) << 15
}
/// Il secondo registro delle forme `.xp`, nei bit 20-22.
const fn gpr2(x: u32) -> u32 {
    assert!(x >= 8 && x <= 15, "registro non ammesso");
    (x & 7) << 20
}

const A0: u32 = 10;
const A1: u32 = 11;
const A2: u32 = 12;
const A3: u32 = 13;
const A4: u32 = 14;
const A5: u32 = 15;

/// `esp.ld.128.usar.xp q, rs1, rs2`: i 16 byte allineati che contengono `rs1`, `SAR_BYTE = rs1 & 15`, `rs1 += rs2`.
const fn usar_xp(q: u32, rs1: u32, rs2: u32) -> u32 {
    0x4000_601B | q << 10 | gpr(rs1) | gpr2(rs2)
}
/// `esp.vst.128.ip q, rs1, 0`, come `rusty_ppu::pie::vst`.
const fn vst0(q: u32, rs1: u32) -> u32 {
    0x8310_001F | q << 10 | gpr(rs1)
}
/// `esp.src.q z, w, y`: `z = {y:w} >> (SAR_BYTE · 8)`, come `src.q.qup` senza aggiornare `w`.
const fn src_q(z: u32, w: u32, y: u32) -> u32 {
    0x8000_401B | z << 7 | y << 26 | (w >> 2) << 19 | (w & 3) << 24
}
/// `esp.zero.q q`
const fn zero_q(q: u32) -> u32 {
    0x0000_101B | q << 7
}
/// `esp.vzip.8 x, y`, sul posto: i byte di x e y alternati, la prima metà in x e la seconda in y.
const fn zip8(x: u32, y: u32) -> u32 {
    0x0280_201B | x << 29 | y << 26
}
/// `esp.vunzip.8 x, y`, sul posto: i byte pari di x e y in x, i dispari in y.
const fn unzip8(x: u32, y: u32) -> u32 {
    0x0284_201B | x << 29 | y << 26
}
/// `esp.vadd.u16 v, x, y, 0`: somma in 16 bit, senza saturare (`rusty_ppu::pie::add16`).
const fn add16(v: u32, x: u32, y: u32) -> u32 {
    0x0284_231B | v << 20 | x << 29 | y << 26
}
const fn zxy(base: u32, z: u32, x: u32, y: u32) -> u32 {
    base | z << 7 | x << 29 | y << 26
}
const fn andq(z: u32, x: u32, y: u32) -> u32 {
    zxy(0x0180_001F, z, x, y)
}
const fn xorq(z: u32, x: u32, y: u32) -> u32 {
    zxy(0x0104_001F, z, x, y)
}
/// `esp.vmax.s16 z, x, y` e `esp.vmin.s16 z, x, y`.
const fn vmax16(z: u32, x: u32, y: u32) -> u32 {
    zxy(0x0346_181F, z, x, y)
}
const fn vmin16(z: u32, x: u32, y: u32) -> u32 {
    zxy(0x0346_981F, z, x, y)
}
/// `esp.vsl.u32 u, y, 0` e `esp.vsr.u32 u, y, 0`: di SAR bit, senza saturare e senza arrotondare.
const fn shl32(u: u32, y: u32) -> u32 {
    0x8004_201B | u << 10 | y << 26
}
const fn shr32(u: u32, y: u32) -> u32 {
    0x8014_201B | u << 10 | y << 26
}
/// `esp.movx.w.sar rs1`
const fn set_sar(rs1: u32) -> u32 {
    0x90C0_201B | gpr(rs1)
}
/// `esp.vldbc.16.ip q, rs1, 0`: lo stesso valore da 16 bit in tutte le otto corsie.
const fn vldbc16(q: u32, rs1: u32) -> u32 {
    0x0390_001F | q << 10 | gpr(rs1)
}

/// Le costanti, nell'ordine in cui le si usa.
static K: [u16; 5] = [1023, 21, 0x07FF, 0xFF60, 255];

/// Sedici byte allineati, per il risultato.
#[repr(C, align(16))]
pub struct Line(pub [u8; 16]);

/// I 16 campioni filtrati da `p`: il campione `k` è il filtro di `p[k + j·step]` per `j` da 0 a 5. Con `step = 1` è il
/// mezzo campione orizzontale `b`, con `step` = la riga il verticale `h`.
///
/// # Safety
/// Da `p` in poi, per `j` da 0 a 5, i blocchi da 16 byte allineati che contengono `p + j·step .. p + j·step + 16` si
/// possono leggere: memoria dell'app (i piani e la finestra hanno un margine in fondo). Va chiamata su un ESP32-P4 dalla
/// revisione 3.0, con l'unità vettoriale accesa (per le app la accende il sistema).
#[cfg(target_arch = "riscv32")]
#[inline(always)]
pub unsafe fn six(p: *const u8, step: usize, out: &mut Line) {
    // SAFETY: legge i 12 blocchi promessi da chi chiama e le 5 costanti, scrive i 16 byte di `out`. I registri q0-q7 il
    // compilatore non li conosce: il blocco li carica da sé e non lascia niente al successivo.
    unsafe {
        core::arch::asm!(
            // q0:q1 = a + f, q2:q3 = c + d, q4:q5 = b + e; q6 e q7 di passaggio. Ogni riga: i due blocchi allineati
            // attorno ai 16 byte da `p` (la seconda lettura rifà lo stesso SAR_BYTE), i 16 byte, le due metà a 16 bit.
            ".4byte {l00}, {l01}, {s0}, {z1}, {zip0}",
            ".4byte {l40}, {l41}, {s4}, {z5}, {zip4}",
            ".4byte {l20}, {l21}, {s2}, {z3}, {zip2}",
            ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {t2}, {t3}",
            ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {u4}, {u5}",
            ".4byte {l60}, {l61}, {s6}, {z7}, {zip6}, {a0q}, {a1q}",
            // 20·T, a sinistra di 2 bit due volte.
            "li a5, 2",
            ".4byte {sar}",
            ".4byte {sh62}, {ad62}, {sh66}, {ad06}",
            ".4byte {sh73}, {ad73}, {sh77}, {ad17}",
            // 5·(U ^ 1023).
            ".4byte {k}",
            ".4byte {x44}, {x55}",
            ".4byte {sh74}, {ad74}, {ad07}",
            ".4byte {sh75}, {ad75}, {ad17}",
            "addi a3, a3, 2",
            ".4byte {k}, {ad06}, {ad16}",
            "li a5, 5",
            ".4byte {sar}",
            ".4byte {shr0}, {shr1}",
            "addi a3, a3, 2",
            ".4byte {k}, {and0}, {and1}",
            "addi a3, a3, 2",
            ".4byte {k}, {ad06}, {ad16}",
            ".4byte {z6}, {max0}, {max1}",
            "addi a3, a3, 2",
            ".4byte {k}, {min0}, {min1}",
            ".4byte {unzip}, {st}",
            l00 = const usar_xp(0, A0, A2), l01 = const usar_xp(1, A0, A1), s0 = const src_q(0, 0, 1), z1 = const zero_q(1),
            zip0 = const zip8(0, 1),
            l40 = const usar_xp(4, A0, A2), l41 = const usar_xp(5, A0, A1), s4 = const src_q(4, 4, 5), z5 = const zero_q(5),
            zip4 = const zip8(4, 5),
            l20 = const usar_xp(2, A0, A2), l21 = const usar_xp(3, A0, A1), s2 = const src_q(2, 2, 3), z3 = const zero_q(3),
            zip2 = const zip8(2, 3),
            l60 = const usar_xp(6, A0, A2), l61 = const usar_xp(7, A0, A1), s6 = const src_q(6, 6, 7), z7 = const zero_q(7),
            zip6 = const zip8(6, 7),
            t2 = const add16(2, 2, 6), t3 = const add16(3, 3, 7),
            u4 = const add16(4, 4, 6), u5 = const add16(5, 5, 7),
            a0q = const add16(0, 0, 6), a1q = const add16(1, 1, 7),
            sar = const set_sar(A5),
            sh62 = const shl32(6, 2), ad62 = const add16(6, 6, 2), sh66 = const shl32(6, 6), ad06 = const add16(0, 0, 6),
            sh73 = const shl32(7, 3), ad73 = const add16(7, 7, 3), sh77 = const shl32(7, 7), ad17 = const add16(1, 1, 7),
            k = const vldbc16(6, A3),
            x44 = const xorq(4, 4, 6), x55 = const xorq(5, 5, 6),
            sh74 = const shl32(7, 4), ad74 = const add16(7, 7, 4), ad07 = const add16(0, 0, 7),
            sh75 = const shl32(7, 5), ad75 = const add16(7, 7, 5),
            ad16 = const add16(1, 1, 6),
            shr0 = const shr32(0, 0), shr1 = const shr32(1, 1),
            and0 = const andq(0, 0, 6), and1 = const andq(1, 1, 6),
            z6 = const zero_q(6), max0 = const vmax16(0, 0, 6), max1 = const vmax16(1, 1, 6),
            min0 = const vmin16(0, 0, 6), min1 = const vmin16(1, 1, 6),
            unzip = const unzip8(0, 1), st = const vst0(0, A4),
            inout("a0") p => _,
            in("a1") step.wrapping_sub(16),
            in("a2") 16usize,
            inout("a3") K.as_ptr() => _,
            in("a4") out.0.as_mut_ptr(),
            out("a5") _,
            options(nostack),
        );
    }
}

/// Il filtro scritto in Rust, per confronto.
fn slow(p: &[u8], at: usize, step: usize) -> [u8; 16] {
    core::array::from_fn(|k| {
        let v = |j: usize| p[at + k + j * step] as i32;
        let tap = v(0) + v(5) - 5 * (v(1) + v(4)) + 20 * (v(2) + v(3));
        ((tap + 16) >> 5).clamp(0, 255) as u8
    })
}

/// Prova [`six`] su `rounds` casi a caso contro il filtro in Rust, in orizzontale e in verticale, da tutti i 16
/// scarti d'indirizzo. Dice quanti sono andati storti, e il primo.
///
/// # Safety
/// Come [`six`]: sulla scheda, con l'unità vettoriale accesa.
#[cfg(target_arch = "riscv32")]
pub unsafe fn check(rounds: usize) -> (usize, Option<(usize, usize, [u8; 16], [u8; 16])>) {
    const W: usize = 48;
    let mut seed = 0x1234_5678u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut buf = alloc::vec![0u8; W * 8 + 64];
    let (mut bad, mut first) = (0, None);
    for n in 0..rounds {
        // Valori estremi spesso: il taglio sotto 0 e sopra 255 è dove si sbaglia.
        for b in buf.iter_mut() {
            let r = next();
            *b = if r & 3 == 0 { [0, 255][(r >> 2) as usize & 1] } else { (r >> 8) as u8 };
        }
        let at = n % 16 + (next() as usize % 2) * 16;
        let step = if n % 2 == 0 { 1 } else { W };
        let want = slow(&buf, at, step);
        let mut got = Line([0; 16]);
        // SAFETY: `at + 5 · W + 16 + 15 < buf.len()`; il resto lo promette chi chiama.
        unsafe { six(buf.as_ptr().add(at), step, &mut got) };
        if got.0 != want {
            bad += 1;
            first.get_or_insert((at, step, want, got.0));
        }
    }
    (bad, first)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gli esempi di `xespv2p2-valid.s`.
    #[test]
    fn codifiche() {
        assert_eq!(usar_xp(3, A4, A3), 0x4053_6C1B);
        assert_eq!(src_q(6, 3, 5), 0x9700_431B);
        assert_eq!(zero_q(5), 0x0000_129B);
        assert_eq!(zip8(2, 4), 0x5280_201B);
        assert_eq!(unzip8(5, 6), 0xBA84_201B);
        assert_eq!(vmax16(3, 1, 3), 0x2F46_199F);
        assert_eq!(vmin16(5, 2, 2), 0x4B46_9A9F);
    }
}
