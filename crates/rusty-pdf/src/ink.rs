//! Le miscele di colori dei PDF, sopra a quelle semplici di `rusty-pen`.

use hayro_interpret::BlendMode;
pub use rusty_pen::ink::*;

/// Le miscele dei PDF (ISO 32000-1, 11.3.5). `under` e `over` sono già moltiplicati per alfa, e così il risultato.
pub fn mix(mode: BlendMode, under: Glass, over: Glass) -> Glass {
    let (d, s) = (under.to_le_bytes(), over.to_le_bytes());
    let (da, sa) = (d[3], s[3]);
    if mode == BlendMode::Normal || sa == 0 || da == 0 {
        return lay(under, over);
    }
    let pure = |c: [u8; 4]| -> [f32; 3] {
        let k = if c[3] == 0 { 0.0 } else { 1.0 / f32::from(c[3]) };
        core::array::from_fn(|i| (f32::from(c[i]) * k).min(1.0))
    };
    let (b, c) = (pure(d), pure(s));
    let blend = whole(mode, b, c).unwrap_or_else(|| core::array::from_fn(|i| one(mode, b[i], c[i])));
    let (da, sa) = (f32::from(da) / 255.0, f32::from(sa) / 255.0);
    let both = da * sa;
    let mut out = [0; 4];
    for i in 0..3 {
        let v = f32::from(d[i]) * (1.0 - sa) + f32::from(s[i]) * (1.0 - da) + 255.0 * both * blend[i];
        out[i] = (v + 0.5) as u8;
    }
    out[3] = ((da + sa - both) * 255.0 + 0.5) as u8;
    u32::from_le_bytes(out)
}

/// Le miscele che guardano un colore alla volta: `b` sotto, `s` sopra.
fn one(mode: BlendMode, b: f32, s: f32) -> f32 {
    let hard = |b: f32, s: f32| if s <= 0.5 { 2.0 * b * s } else { let s = 2.0 * s - 1.0; b + s - b * s };
    match mode {
        BlendMode::Multiply => b * s,
        BlendMode::Screen => b + s - b * s,
        BlendMode::Overlay => hard(s, b),
        BlendMode::HardLight => hard(b, s),
        BlendMode::Darken => b.min(s),
        BlendMode::Lighten => b.max(s),
        BlendMode::ColorDodge => if b == 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) },
        BlendMode::ColorBurn => if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) },
        BlendMode::SoftLight if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
        BlendMode::SoftLight => {
            let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { rusty_math::sqrtf(b) };
            b + (2.0 * s - 1.0) * (d - b)
        }
        BlendMode::Difference => (b - s).abs(),
        BlendMode::Exclusion => b + s - 2.0 * b * s,
        _ => s,
    }
}

/// Quelle che guardano i tre colori insieme: tinta, saturazione e luce.
fn whole(mode: BlendMode, b: [f32; 3], s: [f32; 3]) -> Option<[f32; 3]> {
    let lum = |c: [f32; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let sat = |c: [f32; 3]| c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
    let set_lum = |c: [f32; 3], l: f32| {
        let d = l - lum(c);
        let c = c.map(|v| v + d);
        let (low, high) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        c.map(|v| {
            let v = if low < 0.0 { l + (v - l) * l / (l - low) } else { v };
            if high > 1.0 { l + (v - l) * (1.0 - l) / (high - l) } else { v }
        })
    };
    let set_sat = |c: [f32; 3], to: f32| {
        let (low, range) = (c[0].min(c[1]).min(c[2]), sat(c));
        c.map(|v| if range > 0.0 { (v - low) * to / range } else { 0.0 })
    };
    Some(match mode {
        BlendMode::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        BlendMode::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        BlendMode::Color => set_lum(s, lum(b)),
        BlendMode::Luminosity => set_lum(b, lum(s)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blends_follow_the_book() {
        let c = |r, g, b| u32::from_le_bytes([r, g, b, 255]);
        let near = |a: Glass, b: Glass| a.to_le_bytes().iter().zip(b.to_le_bytes()).all(|(a, b)| a.abs_diff(b) <= 1);
        assert!(near(mix(BlendMode::Multiply, c(128, 255, 0), c(128, 64, 200)), c(64, 64, 0)));
        assert!(near(mix(BlendMode::Screen, c(128, 0, 0), c(128, 64, 0)), c(192, 64, 0)));
        assert!(near(mix(BlendMode::Difference, c(10, 200, 0), c(30, 50, 0)), c(20, 150, 0)));
        // La luce di uno e il colore dell'altro: sul grigio resta grigio.
        let l = mix(BlendMode::Luminosity, c(100, 100, 100), c(255, 0, 0)).to_le_bytes();
        assert!(l[0].abs_diff(77) <= 1 && l[0] == l[1] && l[1] == l[2]);
        // Trasparente sopra, o niente sotto: come senza miscela.
        assert_eq!(mix(BlendMode::Multiply, c(9, 9, 9), CLEAR), c(9, 9, 9));
        assert_eq!(mix(BlendMode::Multiply, CLEAR, c(9, 9, 9)), c(9, 9, 9));
    }
}
