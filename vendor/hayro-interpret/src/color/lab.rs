// rusty-thing: il conto è scritto qui, senza `moxcms`.
#[allow(unused_imports)]
use std::prelude::*;
use super::ToRgb;
use hayro_syntax::object::Dict;
use hayro_syntax::object::dict::keys::RANGE;

#[derive(Debug, Clone)]
pub(crate) struct Lab {
    pub(super) range: [f32; 4],
}

impl Lab {
    pub(super) fn new(dict: &Dict<'_>) -> Option<Self> {
        let range = dict
            .get::<[f32; 4]>(RANGE)
            .unwrap_or([-100.0, 100.0, -100.0, 100.0]);

        Some(Self { range })
    }
}

/// CIE L\*a\*b\* (bianco D50, come nei PDF) in sRGB. La matrice è quella di Bradford, da XYZ D50 a sRGB lineare.
fn rgb(lab: [u8; 3]) -> [u8; 3] {
    let l = f32::from(lab[0]) * (100.0 / 255.0);
    let (a, b) = (f32::from(lab[1]) - 128.0, f32::from(lab[2]) - 128.0);
    let y = (l + 16.0) / 116.0;
    let back = |t: f32| if t > 6.0 / 29.0 { t * t * t } else { (t - 4.0 / 29.0) * (108.0 / 841.0) };
    let (x, y, z) = (0.9642 * back(y + a / 500.0), back(y), 0.8249 * back(y - b / 200.0));
    [
        3.133_856 * x - 1.616_867 * y - 0.490_615 * z,
        -0.978_768 * x + 1.916_142 * y + 0.033_454 * z,
        0.071_945 * x - 0.228_991 * y + 1.405_243 * z,
    ]
    .map(|v| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0 + 0.5) as u8
    })
}

impl ToRgb for Lab {
    fn convert(&self, input: &[u8], output: &mut [u8]) -> Option<()> {
        let mut last = ([0; 3], [0; 3]);
        for (lab, out) in input.as_chunks::<3>().0.iter().zip(output.as_chunks_mut::<3>().0) {
            if last.0 != *lab {
                last = (*lab, rgb(*lab));
            }
            *out = last.1;
        }
        Some(())
    }
}
