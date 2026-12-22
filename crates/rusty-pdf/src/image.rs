//! Le immagini delle pagine, già ridotte a quanto si vedono.
//!
//! Una scansione a 300 punti per pollice sciolta pesa 26 MB. Le foto JPEG si sciolgono già piccole ([`rusty_image`]), e i
//! fax riga per riga. Il resto passa intero dalla memoria: se non ci sta, al suo posto si vede un riquadro.

use crate::ink::{Glass, from_565};
use alloc::{rc::Rc, vec, vec::Vec};
use hayro_ccitt::{DecodeSettings, EncodingMode};
use hayro_interpret::{
    CacheKey, ImageData, LumaData, RasterImage, StencilImage,
    hayro_syntax::{
        Filter,
        object::{Array, Dict, Name, Object, Stream, dict::keys},
    },
};

/// Chi scioglie una foto JPEG, grande quanto serve; `None` se non ci riesce.
pub type Photos = fn(&[u8], rusty_image::Want) -> Option<rusty_image::Picture>;

static PHOTOS: spin::Once<Photos> = spin::Once::new();

/// Da adesso le foto le scioglie `how`, che magari ha un chip apposta. Vale la prima volta.
pub fn photos_by(how: Photos) {
    PHOTOS.call_once(|| how);
}

/// I colori di un'immagine.
pub enum Dots {
    Color(Vec<u16>),
    Gray(Vec<u8>),
}

pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub dots: Dots,
    /// Dove si vede, se non dappertutto; può essere di un'altra misura.
    pub alpha: Option<Plane>,
}

impl Bitmap {
    pub fn at(&self, i: usize) -> Glass {
        match &self.dots {
            Dots::Color(c) => from_565(c[i]),
            Dots::Gray(g) => 0xFF00_0000 | u32::from(g[i]) * 0x01_0101,
        }
    }

    fn bytes(&self) -> usize {
        self.width * self.height * if matches!(self.dots, Dots::Color(_)) { 2 } else { 1 } + self.alpha.as_ref().map_or(0, |a| a.data.len())
    }
}

/// Le ultime immagini viste: una pagina si disegna a pezzi, e l'immagine è la stessa.
#[derive(Default)]
pub struct Album {
    list: Vec<((u128, usize, usize), Rc<Bitmap>)>,
}

/// Quanto tiene l'album, e quanti pixel al massimo ha un'immagine.
const KEEP: usize = 3 << 20;
const MOST: usize = 1_500_000;

impl Album {
    /// L'immagine `key`, di `full` punti, da vedere grande `seen` pixel. `None`: non si legge, o non ci sta.
    fn get(&mut self, key: u128, full: (u32, u32), seen: (f32, f32), make: impl FnOnce(usize, usize) -> Option<Bitmap>) -> Option<Rc<Bitmap>> {
        let fit = |seen: f32, full: u32| (rusty_math::ceilf(seen) as usize).clamp(1, full.max(1) as usize);
        let (mut w, mut h) = (fit(seen.0, full.0), fit(seen.1, full.1));
        if w * h > MOST {
            let k = rusty_math::sqrtf(MOST as f32 / (w as f32 * h as f32));
            (w, h) = (((w as f32 * k) as usize).max(1), ((h as f32 * k) as usize).max(1));
        }
        let key = (key, w, h);
        if let Some(i) = self.list.iter().position(|(k, _)| *k == key) {
            let it = self.list.remove(i);
            self.list.push(it);
        } else {
            // Prima si fa posto: sciogliere un'immagine vuole molta memoria.
            while self.list.iter().map(|(_, b)| b.bytes()).sum::<usize>() + 2 * w * h > KEEP && !self.list.is_empty() {
                self.list.remove(0);
            }
            self.list.push((key, Rc::new(make(w, h)?)));
        }
        self.list.last().map(|(_, b)| b.clone())
    }

    pub fn raster(&mut self, image: &RasterImage<'_>, seen: (f32, f32)) -> Option<Rc<Bitmap>> {
        let full = (image.width(), image.height());
        self.get(image.cache_key(), full, seen, |w, h| photo(image.stream(), w, h).or_else(|| any(image, w, h)))
    }

    /// Uno stampino: `alpha` dice dove passa il colore.
    pub fn stencil(&mut self, image: &StencilImage<'_, '_>, seen: (f32, f32)) -> Option<Rc<Bitmap>> {
        let full = (image.width(), image.height());
        self.get(image.cache_key(), full, seen, |w, h| {
            let plane = fax(image.stream(), w, h).map(|mut p| {
                // Nei fax il nero è zero, ed è dove si colora.
                p.data.iter_mut().for_each(|v| *v = 255 - *v);
                p
            });
            let plane = plane.or_else(|| {
                room(full.0 as usize * full.1 as usize * 5 / 4)?;
                let mut out = None;
                image.with_stencil(|luma, _| out = Some(luma), Some((w as u32, h as u32)));
                out.and_then(|luma| smaller(luma, w, h))
            })?;
            Some(Bitmap { width: plane.width, height: plane.height, dots: Dots::Gray(Vec::new()), alpha: Some(plane) })
        })
    }
}

/// `n` zeri, se c'è posto.
fn zeros<T: Clone + Default>(n: usize) -> Option<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, T::default());
    Some(v)
}

/// C'è posto per `bytes`? Chi scioglie le immagini non lo chiede, e senza posto l'app finisce.
fn room(bytes: usize) -> Option<()> {
    Vec::<u8>::new().try_reserve_exact(bytes).ok()
}

/// Nessuna maschera, e i colori letti come sono scritti.
fn plain(dict: &Dict<'_>) -> bool {
    use keys::*;
    let extra: [&[u8]; 5] = [SMASK, MASK, SMASK_IN_DATA, DECODE, D];
    !extra.iter().any(|k| dict.contains_key(k))
}

fn only(stream: &Stream<'_>, filter: Filter) -> bool {
    matches!(stream.filters().as_slice(), [f] if *f == filter)
}

/// Le foto, che si sciolgono già piccole. `None`: non è una foto semplice, e ci pensa [`any`].
fn photo(stream: &Stream<'_>, w: usize, h: usize) -> Option<Bitmap> {
    let dict = stream.dict();
    if !plain(dict) {
        return None;
    }
    if only(stream, Filter::CcittFaxDecode) {
        let plane = fax(stream, w, h)?;
        return Some(Bitmap { width: plane.width, height: plane.height, dots: Dots::Gray(plane.data), alpha: None });
    }
    if !only(stream, Filter::DctDecode) {
        return None;
    }
    // Un solo colore può voler dire un inchiostro qualsiasi: qui solo i grigi e i rossi-verdi-blu.
    let usual = |n: &Name<'_>| [keys::DEVICE_RGB, keys::RGB, keys::DEVICE_GRAY, keys::G, keys::ICC_BASED, keys::CALRGB, keys::CALGRAY].contains(&&**n);
    let known = match dict.get::<Object<'_>>(keys::COLORSPACE).or_else(|| dict.get::<Object<'_>>(keys::CS)) {
        None => true,
        Some(Object::Name(n)) => usual(&n),
        Some(Object::Array(a)) => a.iter::<Name<'_>>().next().is_some_and(|n| usual(&n)),
        _ => false,
    };
    if !known {
        return None;
    }
    let want = rusty_image::Want { width: w as u32, height: h as u32, under: [255; 3], as_is: true };
    let data = stream.raw_data();
    let p = match PHOTOS.get() {
        Some(how) => how(&data, want)?,
        None => rusty_image::decode(&data, want).ok()?,
    };
    Some(Bitmap { width: p.width, height: p.height, dots: Dots::Color(p.pixels), alpha: None })
}

/// Le immagini fax, gruppo 3 e 4: bianche e nere, e si leggono a righe. Il nero è zero.
fn fax(stream: &Stream<'_>, w: usize, h: usize) -> Option<Plane> {
    struct Rows {
        small: Shrink,
        row: Vec<u8>,
        flip: bool,
        left: u32,
    }
    impl hayro_ccitt::Decoder for Rows {
        fn push_row(&mut self, changes: &[u32]) {
            if self.left == 0 {
                return;
            }
            self.left -= 1;
            let columns = self.row.len();
            let (paper, ink) = if self.flip { (0, 255) } else { (255, 0) };
            self.row.fill(paper);
            for span in changes.chunks(2) {
                let end = span.get(1).map_or(columns, |e| (*e as usize).min(columns));
                self.row[(span[0] as usize).min(end)..end].fill(ink);
            }
            self.small.push(&self.row);
        }
    }
    use keys::*;
    if !only(stream, Filter::CcittFaxDecode) {
        return None;
    }
    let dict = stream.dict();
    let params = dict
        .get::<Dict<'_>>(DECODE_PARMS)
        .or_else(|| dict.get::<Dict<'_>>(DP))
        .or_else(|| dict.get::<Array<'_>>(DECODE_PARMS).and_then(|a| a.iter::<Dict<'_>>().next()))
        .unwrap_or_default();
    let flag = |k: &[u8], usual| params.get::<bool>(k).unwrap_or(usual);
    let side = |long: &[u8], short: &[u8]| dict.get::<u32>(long).or_else(|| dict.get::<u32>(short));
    let k = params.get::<i32>(K).unwrap_or(0);
    let columns = params.get::<u32>(COLUMNS).unwrap_or(1728);
    let rows = side(HEIGHT, H)?;
    if columns == 0 || rows == 0 || columns > 20_000 || rows > 40_000 || side(WIDTH, W)? != columns {
        return None;
    }
    let swapped = dict.get::<Array<'_>>(DECODE).or_else(|| dict.get::<Array<'_>>(D)).and_then(|a| a.iter::<f32>().next()) == Some(1.0);
    let mut to = Rows {
        small: Shrink::new(1, (columns as usize, rows as usize), (w, h))?,
        row: vec![0; columns as usize],
        flip: flag(BLACK_IS_1, false) != swapped,
        left: rows,
    };
    let settings = DecodeSettings {
        columns,
        rows,
        end_of_block: flag(END_OF_BLOCK, true),
        end_of_line: flag(END_OF_LINE, false),
        rows_are_byte_aligned: flag(ENCODED_BYTE_ALIGN, false),
        encoding: if k < 0 { EncodingMode::Group4 } else if k == 0 { EncodingMode::Group3_1D } else { EncodingMode::Group3_2D },
        strict: false,
        cancel: None,
    };
    let end = hayro_ccitt::decode(&stream.raw_data(), &mut to, &settings);
    if end.is_err() && to.left == rows {
        return None;
    }
    // Un fax troncato finisce in bianco.
    while to.left > 0 {
        hayro_ccitt::Decoder::push_row(&mut to, &[]);
    }
    Some(Plane { width: w, height: h, data: to.small.out })
}

/// Qualunque immagine, sciolta intera e poi ridotta.
fn any(image: &RasterImage<'_>, w: usize, h: usize) -> Option<Bitmap> {
    let dots = image.width() as usize * image.height() as usize;
    let dict = image.stream().dict();
    let bits = dict.get::<u8>(keys::BITS_PER_COMPONENT).or_else(|| dict.get::<u8>(keys::BPC)).unwrap_or(8);
    // Il decodificatore, e poi la copia piccola e i suoi colori: 5 byte a punto disegnato.
    room(if bits == 1 { dots * 5 / 4 } else { dots * 6 } + w * h * 5)?;
    let mut out = None;
    image.with_rgba(|data, alpha| out = Some((data, alpha)), Some((w as u32, h as u32)));
    let (data, alpha) = out?;
    let alpha = match alpha {
        Some(a) => Some(smaller(a, w, h)?),
        None => None,
    };
    let (width, height, dots) = match data {
        ImageData::Luma(l) => {
            let p = smaller(l, w, h)?;
            (p.width, p.height, Dots::Gray(p.data))
        }
        ImageData::Rgb(rgb) => {
            let (from, to) = fit((rgb.width, rgb.height), w, h);
            let mut small = Shrink::new(3, from, to)?;
            rgb.data.chunks_exact(from.0 * 3).take(from.1).for_each(|row| small.push(row));
            drop(rgb);
            let pack = |c: &[u8]| u16::from(c[0] >> 3) << 11 | u16::from(c[1] >> 2) << 5 | u16::from(c[2] >> 3);
            let mut dots = Vec::new();
            dots.try_reserve_exact(to.0 * to.1).ok()?;
            dots.extend(small.out.chunks_exact(3).map(pack));
            (to.0, to.1, Dots::Color(dots))
        }
    };
    Some(Bitmap { width, height, dots, alpha })
}

/// I punti di un'immagine, e come si guardano: il più vicino, o la media dei quattro attorno quando è ingrandita.
pub struct Grid {
    width: usize,
    height: usize,
    smooth: bool,
}

impl Grid {
    pub fn new((width, height): (usize, usize), (wide, high): (f32, f32)) -> Self {
        Self { width, height, smooth: wide > width as f32 * 1.05 || high > height as f32 * 1.05 }
    }

    /// `u` e `v` vanno da 0 a 1; `at` dà quattro colori da 8 bit in un numero.
    pub fn look(&self, u: f32, v: f32, at: impl Fn(usize) -> u32) -> u32 {
        let (x, y) = (u * self.width as f32, v * self.height as f32);
        if !self.smooth {
            return at((y as usize).min(self.height - 1) * self.width + (x as usize).min(self.width - 1));
        }
        let (x, y) = ((x - 0.5).max(0.0), (y - 0.5).max(0.0));
        let (i, j) = ((x as usize).min(self.width - 1), (y as usize).min(self.height - 1));
        let (a, b) = (((x - i as f32) * 256.0) as u32, ((y - j as f32) * 256.0) as u32);
        let (i2, j2) = ((i + 1).min(self.width - 1), (j + 1).min(self.height - 1));
        let between = |p: u32, q: u32, k: u32| {
            let two = |v: u32, w: u32| ((v & 0x00FF_00FF) * (256 - k) + (w & 0x00FF_00FF) * k) >> 8 & 0x00FF_00FF;
            two(p, q) | two(p >> 8, q >> 8) << 8
        };
        let line = |j: usize| between(at(j * self.width + i), at(j * self.width + i2), a);
        between(line(j), line(j2), b)
    }
}

/// Le colonne di un'immagine dritta: le stesse per ogni riga, e si calcolano una volta sola.
pub struct Columns {
    /// Il primo pixel coperto, contando da quello da cui si è partiti.
    pub from: i32,
    /// Il punto a sinistra, quello a destra, e quanto pesa il secondo, su 256.
    list: Vec<(u32, u32, u32)>,
    grid: Grid,
}

impl Columns {
    /// `u` e `du`: dove cade il primo pixel di `n`, e di quanto ci si sposta a ogni passo.
    pub fn new(grid: Grid, u: f32, du: f32, n: i32) -> Self {
        let (mut from, mut list) = (0, Vec::new());
        for i in 0..n {
            let u = u + du * i as f32;
            if (0.0..1.0).contains(&u) {
                if list.is_empty() {
                    from = i;
                }
                list.push(spot(u, grid.width, grid.smooth));
            }
        }
        Self { from, list, grid }
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// I colori della riga all'altezza `v`, come [`Grid::look`].
    pub fn row(&self, b: &Bitmap, v: f32, mut put: impl FnMut(usize, u16)) {
        let (w, smooth) = (self.grid.width, self.grid.smooth);
        let (j, j2, k) = spot(v, self.grid.height, smooth);
        let line = |j: u32| j as usize * w..(j as usize + 1) * w;
        let gray = |v: u32| (v >> 3 << 11 | v >> 2 << 5 | v >> 3) as u16;
        match &b.dots {
            Dots::Color(c) if !smooth => {
                let c = &c[line(j)];
                self.list.iter().enumerate().for_each(|(n, s)| put(n, c[s.0 as usize]));
            }
            Dots::Color(c) => {
                // I tre colori di un pixel, distanziati in modo da poterli moltiplicare insieme per un peso su 32.
                const APART: u32 = 0x07E0_F81F;
                let apart = |v: u16| (u32::from(v) | u32::from(v) << 16) & APART;
                let between = |p: u32, q: u32, k: u32| (p * (32 - k) + q * k) >> 5 & APART;
                let (up, down, k) = (&c[line(j)], &c[line(j2)], k >> 3);
                for (n, &(i, i2, a)) in self.list.iter().enumerate() {
                    let (i, i2, a) = (i as usize, i2 as usize, a >> 3);
                    let v = between(between(apart(up[i]), apart(up[i2]), a), between(apart(down[i]), apart(down[i2]), a), k);
                    put(n, (v | v >> 16) as u16);
                }
            }
            Dots::Gray(g) if !smooth => {
                let g = &g[line(j)];
                self.list.iter().enumerate().for_each(|(n, s)| put(n, gray(g[s.0 as usize].into())));
            }
            Dots::Gray(g) => {
                let (up, down) = (&g[line(j)], &g[line(j2)]);
                for (n, &(i, i2, a)) in self.list.iter().enumerate() {
                    let (i, i2) = (i as usize, i2 as usize);
                    let between = |r: &[u8]| u32::from(r[i]) * (256 - a) + u32::from(r[i2]) * a;
                    put(n, gray((between(up) * (256 - k) + between(down) * k) >> 16));
                }
            }
        }
    }
}

/// Tra quali due punti di `n` cade `at`, da 0 a 1, e quanto è vicino al secondo, su 256. Senza `smooth`: il più vicino.
fn spot(at: f32, n: usize, smooth: bool) -> (u32, u32, u32) {
    let x = at * n as f32;
    let last = n as u32 - 1;
    if !smooth {
        return ((x as u32).min(last), 0, 0);
    }
    let x = (x - 0.5).max(0.0);
    let i = (x as u32).min(last);
    (i, (i + 1).min(last), ((x - i as f32) * 256.0) as u32)
}

/// Solo più piccola, mai più grande.
fn fit((fw, fh): (u32, u32), w: usize, h: usize) -> ((usize, usize), (usize, usize)) {
    let (fw, fh) = (fw as usize, fh as usize);
    ((fw, fh), (w.min(fw), h.min(fh)))
}

fn smaller(luma: LumaData, w: usize, h: usize) -> Option<Plane> {
    let (from, to) = fit((luma.width, luma.height), w, h);
    if from == to {
        return Some(Plane { width: to.0, height: to.1, data: luma.data });
    }
    let mut small = Shrink::new(1, from, to)?;
    luma.data.chunks_exact(from.0).take(from.1).for_each(|row| small.push(row));
    Some(Plane { width: to.0, height: to.1, data: small.out })
}

/// Rimpicciolisce una riga alla volta: ogni punto è la media dell'area che copre.
struct Shrink {
    parts: usize,
    from: (usize, usize),
    to: (usize, usize),
    /// Una riga già stretta, con quattro bit in più di 255.
    thin: Vec<u32>,
    sum: Vec<u32>,
    /// Quanto manca alla riga che si sta sommando: in tutto `from.1`, e ogni riga che arriva vale `to.1`.
    need: usize,
    out: Vec<u8>,
}

impl Shrink {
    /// `to` non è mai più grande di `from`, e nessuno dei due è zero. `None`: non c'è posto, e l'immagine non si disegna.
    /// Prima si chiedeva senza rete, e un'immagine ingrandita in un PDF chiudeva l'app (2026-12-22).
    fn new(parts: usize, from: (usize, usize), to: (usize, usize)) -> Option<Self> {
        let n = to.0 * parts;
        Some(Self { parts, from, to, thin: zeros(n)?, sum: zeros(n)?, need: from.1, out: zeros(n * to.1).map(|mut v| { v.clear(); v })? })
    }

    fn push(&mut self, row: &[u8]) {
        let (fw, tw) = (self.from.0 as u32, self.to.0 as u32);
        if fw == tw {
            for (t, v) in self.thin.iter_mut().zip(row) {
                *t = u32::from(*v) << 4;
            }
        } else {
            let parts = self.parts;
            let (mut need, mut i) = (fw, 0);
            let mut sum = [0u32; 3];
            for dot in row.chunks_exact(parts).take(fw as usize) {
                if need > tw {
                    need -= tw;
                    for (s, v) in sum.iter_mut().zip(dot) {
                        *s += u32::from(*v) * tw;
                    }
                    continue;
                }
                let rest = tw - need;
                for (k, v) in dot.iter().enumerate() {
                    self.thin[i + k] = (sum[k] + u32::from(*v) * need) * 16 / fw;
                    sum[k] = u32::from(*v) * rest;
                }
                i += parts;
                need = fw - rest;
            }
        }
        let (fh, th) = (self.from.1, self.to.1);
        let take = self.need.min(th) as u32;
        for (s, t) in self.sum.iter_mut().zip(&self.thin) {
            *s += t * take;
        }
        self.need -= take as usize;
        if self.need == 0 {
            let whole = fh as u32 * 16;
            let rest = th as u32 - take;
            for (s, t) in self.sum.iter_mut().zip(&self.thin) {
                self.out.push(((*s + whole / 2) / whole).min(255) as u8);
                *s = t * rest;
            }
            self.need = fh - rest as usize;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_keeps_the_average() {
        for (from, to) in [((7, 5), (7, 5)), ((7, 5), (3, 2)), ((100, 80), (33, 79)), ((2480, 10), (1024, 4)), ((5, 5), (1, 1))] {
            for parts in [1, 3] {
                let mut s = Shrink::new(parts, from, to).unwrap();
                let mut seed = 7u32;
                let mut total = 0u64;
                for _ in 0..from.1 {
                    let row: Vec<u8> = (0..from.0 * parts).map(|_| { seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345); (seed >> 16) as u8 }).collect();
                    total += row.iter().map(|v| u64::from(*v)).sum::<u64>();
                    s.push(&row);
                }
                assert_eq!(s.out.len(), to.0 * to.1 * parts);
                let a = total as f64 / (from.0 * from.1 * parts) as f64;
                let b = s.out.iter().map(|v| f64::from(*v)).sum::<f64>() / s.out.len() as f64;
                assert!((a - b).abs() < 1.0, "{from:?} {to:?}: {a} {b}");
            }
        }
    }

    #[test]
    fn white_stays_white() {
        let mut s = Shrink::new(1, (2479, 3507), (1023, 1447)).unwrap();
        (0..3507).for_each(|_| s.push(&[255; 2479]));
        assert!(s.out.len() == 1023 * 1447 && s.out.iter().all(|v| *v == 255));
    }
}
