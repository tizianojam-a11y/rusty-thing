//! Colori: quelli pieni della pagina, in RGB565, e quelli trasparenti dei gruppi, moltiplicati per la loro trasparenza.

use hayro_interpret::BlendMode;

/// Rosso, verde, blu e alfa, dal byte più basso; i colori già moltiplicati per alfa.
pub type Glass = u32;

pub const CLEAR: Glass = 0;

pub fn glass([r, g, b]: [u8; 3], a: u8) -> Glass {
    dim(u32::from_le_bytes([r, g, b, 255]), a)
}

/// `c` per `a / 255`.
pub fn dim(c: Glass, a: u8) -> Glass {
    // Due colori per volta, divisi per 255 senza scarto: un fondo pieno resta pieno.
    const TWO: u32 = 0x00FF_00FF;
    let two = |v: u32| {
        let v = (v & TWO) * u32::from(a) + 0x0080_0080;
        (v + (v >> 8 & TWO)) >> 8 & TWO
    };
    two(c) | two(c >> 8) << 8
}

pub fn times(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 128) * 257 >> 16) as u8
}

/// Sopra `under`, `over`.
pub fn lay(under: Glass, over: Glass) -> Glass {
    match over >> 24 {
        255 => over,
        0 => under,
        a => over.saturating_add(dim(under, 255 - a as u8)),
    }
}

pub fn to_565(c: Glass) -> u16 {
    ((c & 0xF8) << 8 | (c >> 5 & 0x07E0) | (c >> 19 & 0x1F)) as u16
}

pub fn from_565(c: u16) -> Glass {
    let (r, g, b) = (u32::from(c >> 11), u32::from(c >> 5 & 63), u32::from(c & 31));
    0xFF00_0000 | (b << 3 | b >> 2) << 16 | (g << 2 | g >> 4) << 8 | (r << 3 | r >> 2)
}

/// Un colore pieno portato a uno di quelli che la pagina sa mostrare, diverso da un pixel all'altro: in mezzo a una
/// sfumatura 32 rossi farebbero dei gradini, così l'occhio ne vede di più.
pub fn scatter(c: Glass, x: i32, y: i32) -> Glass {
    const ORDER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    if c >> 24 != 255 {
        return c;
    }
    let lift = ORDER[(y & 3) as usize][(x & 3) as usize] * 16 + 7;
    let step = |v: u32, most: u32| ((v & 255) * most + lift) / 255;
    from_565((step(c, 31) << 11 | step(c >> 8, 63) << 5 | step(c >> 16, 31)) as u16)
}

/// Un colore solo, pronto in tutti i modi in cui serve.
#[derive(Clone, Copy)]
pub struct Flat {
    pub rgb: [u8; 3],
    pub alpha: u8,
    pub solid: u16,
    /// `solid` con i tre colori distanziati, per moltiplicarli insieme.
    spread: u32,
}

const SPREAD: u32 = 0x07E0_F81F;

impl Flat {
    pub fn new([r, g, b, alpha]: [u8; 4]) -> Self {
        let solid = to_565(u32::from_le_bytes([r, g, b, 255]));
        let spread = (u32::from(solid) | u32::from(solid) << 16) & SPREAD;
        Self { rgb: [r, g, b], alpha, solid, spread }
    }

    /// Il colore su un pixel della pagina, coperto per `a / 255`.
    pub fn on(&self, under: u16, a: u8) -> u16 {
        let a = (u32::from(a) + 4) >> 3;
        let d = (u32::from(under) | u32::from(under) << 16) & SPREAD;
        let d = (d * (32 - a) + self.spread * a) >> 5 & SPREAD;
        (d | d >> 16) as u16
    }
}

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
            let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { libm::sqrtf(b) };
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
    fn full_and_empty_cover_exactly() {
        let f = Flat::new([200, 100, 50, 255]);
        for d in [0x0000, 0xFFFF, 0x1234, 0xABCD] {
            assert_eq!(f.on(d, 0), d);
            assert_eq!(f.on(d, 255), f.solid);
        }
        assert_eq!(to_565(from_565(0xABCD)), 0xABCD);
        assert_eq!(dim(0xFFFF_FFFF, 255), 0xFFFF_FFFF);
        assert_eq!(dim(0xFFFF_FFFF, 0), 0);
        assert_eq!((times(255, 255), times(255, 7), times(0, 255)), (255, 7, 0));
        assert_eq!(lay(0xFF00_0000, glass([255; 3], 128)) >> 24, 255);
    }

    #[test]
    fn scattering_keeps_the_color_on_average() {
        for v in [0u8, 1, 100, 131, 254, 255] {
            let all = (0..16).map(|i| scatter(glass([v; 3], 255), i % 4, i / 4).to_le_bytes());
            let mean = |k: usize| all.clone().map(|c| f32::from(c[k])).sum::<f32>() / 16.0;
            assert!((mean(0) - f32::from(v)).abs() < 1.5 && (mean(1) - f32::from(v)).abs() < 1.5, "{v}: {} {}", mean(0), mean(1));
        }
    }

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
