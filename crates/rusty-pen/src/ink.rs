//! Colori: quelli pieni della pagina, in RGB565, e quelli trasparenti dei gruppi, moltiplicati per la loro trasparenza.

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
        // Il più vicino, e non quello appena sotto: un grigio resta grigio.
        let near = |v: u8, most: u16| (u16::from(v) * most + 127) / 255;
        let solid = near(r, 31) << 11 | near(g, 63) << 5 | near(b, 31);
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
}
