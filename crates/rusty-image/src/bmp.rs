//! BMP senza compressione, a 8, 24 e 32 bit.

use crate::{Error, Shrink, Step, Want, more, shrink, sound};
use alloc::{vec, vec::Vec};

pub struct Bmp {
    want: Want,
    body: Option<Body>,
}

struct Body {
    shrink: Shrink,
    size: (u32, u32),
    /// Byte per pixel, e di una riga intera.
    each: usize,
    stride: usize,
    palette: Vec<[u8; 4]>,
    /// Le righe vanno dal basso in alto.
    up: bool,
    line: Vec<u8>,
}

fn n(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

impl Bmp {
    pub fn new(want: Want) -> Self {
        Self { want, body: None }
    }

    pub fn step(&mut self, data: &[u8], last: bool) -> Result<Step, Error> {
        let Some(b) = &mut self.body else {
            // L'intestazione e la tavolozza, che stanno sempre entro 4 KB.
            if data.len() < 4096 && !last {
                return Ok(Step::More(0));
            }
            let (start, head) = (n(data, 10), n(data, 14) as usize);
            let (w, h) = (n(data, 18), n(data, 22) as i32);
            let size = (w, h.unsigned_abs());
            sound(size.0, size.1)?;
            let bits = n(data, 28) & 0xFFFF;
            let usual = [0x00FF_0000, 0xFF00, 0xFF];
            match n(data, 30) {
                0 => {}
                3 if bits == 32 && (0..3).all(|i| n(data, 54 + 4 * i) == usual[i]) => {}
                _ => return Err(Error::Unsupported),
            }
            if !matches!(bits, 8 | 24 | 32) {
                return Err(Error::Unsupported);
            }
            let each = bits as usize / 8;
            let count = if each == 1 { Some(n(data, 46)).filter(|c| (1..=256).contains(c)).unwrap_or(256) as usize } else { 0 };
            let palette = data.get(14 + head..).unwrap_or_default().as_chunks::<4>().0.iter().take(count).copied().collect();
            let to = shrink::fit(size, (self.want.width, self.want.height));
            let stride = (size.0 as usize * each).next_multiple_of(4);
            self.body = Some(Body { shrink: Shrink::new(size, to), size, each, stride, palette, up: h > 0, line: vec![0; size.0 as usize * 3] });
            return Ok(Step::Going(start as u64));
        };
        let left = (b.size.1 - b.shrink.taken()) as usize;
        let rows = (data.len() / b.stride).min(left).min(32);
        for row in data.chunks_exact(b.stride).take(rows) {
            for (to, p) in b.line.as_chunks_mut::<3>().0.iter_mut().zip(row.chunks_exact(b.each)) {
                let [blue, green, red] = match p {
                    [i] => b.palette.get(*i as usize).map_or([0; 3], |p| [p[0], p[1], p[2]]),
                    [a, b, c, ..] => [*a, *b, *c],
                    _ => [0; 3],
                };
                *to = [red, green, blue];
            }
            b.shrink.push(&b.line);
        }
        if rows == left || rows == 0 && last && b.shrink.taken() > 0 {
            return Ok(Step::Done(b.shrink.finish(if b.up { 4 } else { 1 }, b.size)));
        }
        if rows == 0 { more(last) } else { Ok(Step::Going((rows * b.stride) as u64)) }
    }
}
