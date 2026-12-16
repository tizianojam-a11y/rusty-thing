//! PNG, tutti i tipi di colore; non quelli interlacciati.
//!
//! Fonte: "Portable Network Graphics (PNG) Specification", W3C. I controlli CRC non si guardano: un'immagine rovinata si vede.

use crate::{Error, Shrink, Step, Want, more, shrink, sound};
use alloc::{boxed::Box, vec, vec::Vec};
use miniz_oxide::inflate::{
    TINFLStatus,
    core::{DecompressorOxide, decompress, inflate_flags::*},
};

/// Quanto indietro può guardare la compressione.
const WINDOW: usize = 32 * 1024;

pub struct Png {
    want: Want,
    /// Byte di un pezzo `IDAT` ancora da leggere.
    inside: u32,
    started: bool,
    head: Option<Head>,
    palette: Vec<[u8; 3]>,
    /// Trasparenza: una copertura per colore della tavolozza, o il colore che vale niente.
    clear: Vec<u8>,
    body: Option<Body>,
}

#[derive(Clone, Copy)]
struct Head {
    size: (u32, u32),
    /// Bit di un campione.
    depth: u8,
    color: u8,
}

impl Head {
    fn samples(&self) -> usize {
        match self.color {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        }
    }
}

struct Body {
    inflate: Box<DecompressorOxide>,
    window: Vec<u8>,
    at: usize,
    /// La riga che si sta riempiendo, col suo filtro davanti, e quella di prima.
    row: Vec<u8>,
    above: Vec<u8>,
    filled: usize,
    rgb: Vec<u8>,
    shrink: Shrink,
}

fn n(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

impl Png {
    pub fn new(want: Want) -> Self {
        Self { want, inside: 0, started: false, head: None, palette: Vec::new(), clear: Vec::new(), body: None }
    }

    pub fn step(&mut self, data: &[u8], last: bool) -> Result<Step, Error> {
        if !self.started {
            self.started = true;
            return Ok(Step::Going(8));
        }
        if self.inside > 0 {
            return self.pixels(data, last);
        }
        if data.len() < 8 {
            return self.cut(last);
        }
        let len = n(data, 0);
        let whole = len as u64 + 12;
        let kind = &data[4..8];
        match kind {
            b"IDAT" => {
                self.begin()?;
                self.inside = len;
                return Ok(Step::Going(if len == 0 { 12 } else { 8 }));
            }
            b"IEND" => return self.cut(true),
            b"IHDR" | b"PLTE" | b"tRNS" if len > 4096 => return Err(Error::Broken),
            b"IHDR" | b"PLTE" | b"tRNS" => {}
            _ => return Ok(Step::Going(whole)),
        }
        let Some(b) = data.get(8..8 + len as usize) else { return more(last) };
        match kind {
            b"IHDR" => {
                let [.., depth, color, _, _, interlaced] = *b else { return Err(Error::Broken) };
                let size = (n(b, 0), n(b, 4));
                sound(size.0, size.1)?;
                let good = matches!((color, depth), (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) | (2 | 4 | 6, 8 | 16));
                if b.len() != 13 || !good {
                    return Err(Error::Broken);
                }
                if interlaced != 0 {
                    return Err(Error::Unsupported);
                }
                self.head = Some(Head { size, depth, color });
            }
            b"PLTE" => self.palette = b.as_chunks::<3>().0.to_vec(),
            _ => self.clear = b.to_vec(),
        }
        Ok(Step::Going(whole))
    }

    /// Il file finisce prima dell'immagine: si mostra ciò che c'è.
    fn cut(&mut self, last: bool) -> Result<Step, Error> {
        match (&mut self.body, self.head, last) {
            (Some(b), Some(h), true) if b.shrink.taken() > 0 => Ok(Step::Done(b.shrink.finish(1, h.size))),
            _ => more(last),
        }
    }

    fn begin(&mut self) -> Result<(), Error> {
        if self.body.is_some() {
            return Ok(());
        }
        let h = self.head.ok_or(Error::Broken)?;
        let bytes = (h.size.0 as usize * h.samples() * h.depth as usize).div_ceil(8) + 1;
        let to = shrink::fit(h.size, (self.want.width, self.want.height));
        self.body = Some(Body {
            inflate: Box::default(),
            window: vec![0; WINDOW],
            at: 0,
            row: vec![0; bytes],
            above: vec![0; bytes],
            filled: 0,
            rgb: vec![0; h.size.0 as usize * 3],
            shrink: Shrink::new(h.size, to),
        });
        Ok(())
    }

    fn pixels(&mut self, data: &[u8], last: bool) -> Result<Step, Error> {
        let (Some(h), Some(b)) = (self.head, &mut self.body) else { return Err(Error::Broken) };
        // Poco per volta: un passo non deve durare.
        let input = &data[..data.len().min(self.inside as usize).min(8192)];
        if input.is_empty() {
            return self.cut(last);
        }
        let (status, read, wrote) = decompress(&mut b.inflate, input, &mut b.window, b.at, TINFL_FLAG_PARSE_ZLIB_HEADER | TINFL_FLAG_HAS_MORE_INPUT);
        let mut fresh = &b.window[b.at..b.at + wrote];
        b.at = (b.at + wrote) % WINDOW;
        while !fresh.is_empty() && b.shrink.taken() < h.size.1 {
            let n = fresh.len().min(b.row.len() - b.filled);
            b.row[b.filled..b.filled + n].copy_from_slice(&fresh[..n]);
            (b.filled, fresh) = (b.filled + n, &fresh[n..]);
            if b.filled == b.row.len() {
                let each = (h.samples() * h.depth as usize).div_ceil(8);
                unfilter(&mut b.row, &b.above, each)?;
                color(&h, &b.row[1..], &mut b.rgb, &self.palette, &self.clear, self.want.under);
                b.shrink.push(&b.rgb);
                core::mem::swap(&mut b.row, &mut b.above);
                b.filled = 0;
            }
        }
        if b.shrink.taken() == h.size.1 {
            return Ok(Step::Done(b.shrink.finish(1, h.size)));
        }
        match status {
            TINFLStatus::NeedsMoreInput | TINFLStatus::HasMoreOutput if read > 0 || wrote > 0 => {}
            // Finita prima delle righe, o rovinata: ciò che si è visto resta.
            _ if b.shrink.taken() > 0 => return Ok(Step::Done(b.shrink.finish(1, h.size))),
            _ => return Err(Error::Broken),
        }
        self.inside -= read as u32;
        // Dopo un pezzo c'è il suo CRC.
        Ok(Step::Going(read as u64 + if self.inside == 0 { 4 } else { 0 }))
    }
}

/// Rimette i byte com'erano: ognuno era scritto come differenza dai vicini.
fn unfilter(row: &mut [u8], above: &[u8], each: usize) -> Result<(), Error> {
    let (filter, row) = row.split_first_mut().ok_or(Error::Broken)?;
    let above = &above[1..];
    let n = row.len();
    match *filter {
        0 => {}
        1 => (each..n).for_each(|i| row[i] = row[i].wrapping_add(row[i - each])),
        2 => row.iter_mut().zip(above).for_each(|(v, a)| *v = v.wrapping_add(*a)),
        3 => {
            for i in 0..n {
                let left = if i >= each { row[i - each] } else { 0 };
                row[i] = row[i].wrapping_add(((left as u16 + above[i] as u16) / 2) as u8);
            }
        }
        4 => {
            for i in 0..n {
                let (a, b, c) = if i >= each { (row[i - each] as i16, above[i] as i16, above[i - each] as i16) } else { (0, above[i] as i16, 0) };
                let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                let best = if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c };
                row[i] = row[i].wrapping_add(best as u8);
            }
        }
        _ => return Err(Error::Broken),
    }
    Ok(())
}

/// Da una riga di campioni ai colori, posati su `under` dove sono trasparenti.
fn color(h: &Head, row: &[u8], rgb: &mut [u8], palette: &[[u8; 3]], clear: &[u8], under: [u8; 3]) {
    let wide = h.depth == 16;
    let on = |c: [u8; 3], a: u8| if a == 255 { c } else { core::array::from_fn(|i| ((c[i] as u32 * a as u32 + under[i] as u32 * (255 - a as u32) + 127) / 255) as u8) };
    // Il colore trasparente, com'è scritto: 16 bit per campione.
    let key = |i: usize| clear.get(2 * i..2 * i + 2).map(|b| (b[0] as u16) << 8 | b[1] as u16);
    let rgb = rgb.as_chunks_mut::<3>().0;
    if h.depth < 8 || h.color == 3 {
        let (bits, most) = (h.depth as usize, ((1u16 << h.depth) - 1) as u8);
        for (x, to) in rgb.iter_mut().enumerate() {
            let v = row[x * bits / 8] >> (8 - bits - x * bits % 8) & most;
            *to = if h.color == 3 {
                on(palette.get(v as usize).copied().unwrap_or_default(), clear.get(v as usize).copied().unwrap_or(255))
            } else {
                on([(v as u16 * 255 / most as u16) as u8; 3], if key(0) == Some(v as u16) { 0 } else { 255 })
            };
        }
        return;
    }
    let each = h.samples() * if wide { 2 } else { 1 };
    for (to, p) in rgb.iter_mut().zip(row.chunks_exact(each)) {
        let top = |i: usize| p[if wide { 2 * i } else { i }];
        let all = |i: usize| if wide { (p[2 * i] as u16) << 8 | p[2 * i + 1] as u16 } else { p[i] as u16 };
        *to = match h.color {
            0 => on([top(0); 3], if key(0) == Some(all(0)) { 0 } else { 255 }),
            2 => on([top(0), top(1), top(2)], if !clear.is_empty() && (0..3).all(|i| key(i) == Some(all(i))) { 0 } else { 255 }),
            4 => on([top(0); 3], top(1)),
            _ => on([top(0), top(1), top(2)], top(3)),
        };
    }
}
