// rusty-thing: al posto del profilo ICC e di `moxcms`, i suoi risultati su una griglia 5×5×5×5 (assets/cmyk.bin, dal
// profilo CGATS001Compat-v2-micro), con i valori in mezzo interpolati. Scarto medio dall'originale: vendor/README.md.
use super::ToRgb;

#[derive(Debug, Clone)]
pub(crate) struct DeviceCmyk;

static GRID: &[u8; 5 * 5 * 5 * 5 * 3] = include_bytes!("../../assets/cmyk.bin");
const STEPS: [usize; 4] = [375, 75, 15, 3];

fn rgb(ink: [u8; 4]) -> [u8; 3] {
    let (mut base, mut part) = (0, [0; 4]);
    for ((v, step), part) in ink.into_iter().zip(STEPS).zip(&mut part) {
        // 0..=1024, quattro tratti da 256.
        let at = (u32::from(v) * 1028 + 128) >> 8;
        let cell = (at >> 8).min(3);
        base += cell as usize * step;
        *part = at - (cell << 8);
    }
    let mut sum = [1 << 15; 3];
    let half = |v: u32, on: bool| if on { v } else { 256 - v };
    for pair in 0..4 {
        let (c, m) = (pair & 2 != 0, pair & 1 != 0);
        let outer = half(part[0], c) * half(part[1], m);
        if outer == 0 {
            continue;
        }
        let at = base + usize::from(c) * STEPS[0] + usize::from(m) * STEPS[1];
        for pair in 0..4 {
            let (y, k) = (pair & 2 != 0, pair & 1 != 0);
            let weight = (outer >> 8) * half(part[2], y) >> 8;
            let weight = weight * half(part[3], k);
            let at = at + usize::from(y) * STEPS[2] + usize::from(k) * STEPS[3];
            for (sum, v) in sum.iter_mut().zip(&GRID[at..at + 3]) {
                *sum += weight * u32::from(*v);
            }
        }
    }
    sum.map(|v| (v >> 16).min(255) as u8)
}

impl ToRgb for DeviceCmyk {
    fn convert(&self, input: &[u8], output: &mut [u8]) -> Option<()> {
        let mut last = ([0; 4], [255; 3]);
        for (ink, out) in input.as_chunks::<4>().0.iter().zip(output.as_chunks_mut::<3>().0) {
            if last.0 != *ink {
                last = (*ink, rgb(*ink));
            }
            *out = last.1;
        }
        Some(())
    }
}
