//! Il pennello: disegna la parte di ogni forma che cade nella sua fascia.

use crate::{
    Rect,
    font::{ELLIPSIS, Font, Glyph, ICON, ICONS, Icon},
    theme::{Color, Ramp, Theme, mix},
};

/// Copertura di un angolo arrotondato: `r × r` pixel, quello in alto a sinistra.
#[derive(Clone, Copy)]
pub struct Corner {
    r: usize,
    cover: &'static [u8],
}

/// Conta, su una griglia di 8×8 punti per pixel, quanti cadono nel cerchio.
const fn corner<const R: usize>() -> [[u8; R]; R] {
    let mut out = [[0; R]; R];
    let mut i = 0;
    while i < R * R * 64 {
        let (x, y) = (16 * (i / 64 % R) + 2 * (i % 8) + 1, 16 * (i / 64 / R) + 2 * (i / 8 % 8) + 1);
        let (dx, dy) = (16 * R - x, 16 * R - y);
        if dx * dx + dy * dy <= 256 * R * R {
            out[i / 64 / R][i / 64 % R] += 1;
        }
        i += 1;
    }
    let mut i = 0;
    while i < R * R {
        out[i / R][i % R] = (out[i / R][i % R] as usize * 15 / 64) as u8;
        i += 1;
    }
    out
}

macro_rules! corners {
    ($($name:ident = $r:literal),*) => { $(
        pub static $name: Corner = {
            static COVER: [[u8; $r]; $r] = corner();
            Corner { r: $r, cover: COVER.as_flattened() }
        };
    )* };
}
corners!(R4 = 4, R8 = 8, R12 = 12, R16 = 16, R20 = 20);

/// Scrive due pixel alla volta, a blocchi di sedici: riempire è il grosso del lavoro di un quadro, e
/// sul P4 il ciclo semplice spende metà delle istruzioni a contare.
#[inline]
pub(crate) fn fill_run(dst: &mut [u16], color: u16) {
    // SAFETY: ogni valore di due `u16` è un `u32` valido, e viceversa;
    // `align_to_mut` pensa all'allineamento. In Rust sicuro resterebbero scritture da 16 bit.
    let (head, words, tail) = unsafe { dst.align_to_mut::<u32>() };
    head.fill(color);
    let pair = color as u32 * 0x1_0001;
    let (blocks, rest) = words.as_chunks_mut::<8>();
    for b in blocks {
        *b = [pair; 8];
    }
    rest.fill(pair);
    tail.fill(color);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Un cerchio. Centro e raggio in sedicesimi di pixel, così si muove senza scatti.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Circle {
    pub x: i32,
    pub y: i32,
    pub r: i32,
}

impl Circle {
    /// I pixel `x0..x1` della riga `y` che toccano il cerchio di raggio `r`, e il quadrato della distanza
    /// verticale dal centro.
    fn row(&self, y: i32, r: i32) -> Option<(i32, i32, i32)> {
        let dy = y * 16 + 8 - self.y;
        let left = r * r - dy * dy;
        if r <= 0 || left <= 0 {
            return None;
        }
        let w = left.isqrt();
        Some(((self.x - w) >> 4, ((self.x + w) >> 4) + 1, dy * dy))
    }

    fn rows(&self, r: i32, clip: Rect) -> core::ops::Range<i32> {
        ((self.y - r) >> 4).max(clip.y)..(((self.y + r) >> 4) + 1).min(clip.bottom())
    }
}

/// Una fascia di schermo in composizione.
pub struct Painter<'a> {
    buf: &'a mut [u16],
    width: i32,
    /// Riga dello schermo a cui corrisponde la prima di `buf`.
    y0: i32,
    /// Zona scrivibile, in coordinate dello schermo e sempre dentro `buf`.
    clip: Rect,
    theme: &'a Theme,
}

impl<'a> Painter<'a> {
    /// `buf` contiene righe intere da `width` pixel, a partire dalla riga `y0` dello schermo.
    pub fn new(buf: &'a mut [u16], width: usize, y0: i32, theme: &'a Theme) -> Self {
        let rows = buf.len() / width;
        Self { buf, width: width as i32, y0, clip: Rect::new(0, y0, width as i32, rows as i32), theme }
    }

    /// Lo stesso pennello, che scrive solo dentro `r`.
    pub fn clipped(&mut self, r: Rect) -> Painter<'_> {
        Painter { buf: self.buf, width: self.width, y0: self.y0, clip: cut(self.clip, r), theme: self.theme }
    }

    /// `false` se `r` non ha nulla in questa fascia: chi disegna può saltarlo per intero.
    #[inline]
    pub fn touches(&self, r: Rect) -> bool {
        r.y < self.clip.bottom() && r.bottom() > self.clip.y
    }

    /// I pixel `x0..x1` della riga `y`, che devono stare nella zona scrivibile.
    #[inline]
    fn span(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u16] {
        let row = (y - self.y0) * self.width;
        &mut self.buf[(row + x0) as usize..(row + x1) as usize]
    }

    pub fn fill(&mut self, r: Rect, color: Color) {
        self.flood(r, self.theme.color(color));
    }

    /// Nero pieno, che nessun tema cambia.
    pub fn black(&mut self, r: Rect) {
        self.flood(r, 0);
    }

    /// Un rettangolo di un colore già calcolato.
    pub fn paint(&mut self, r: Rect, color: u16) {
        self.flood(r, color);
    }

    fn flood(&mut self, r: Rect, color: u16) {
        let c = cut(self.clip, r);
        if c.w <= 0 || c.h <= 0 {
            return;
        }
        if c.w == self.width {
            // Righe contigue: una scrittura sola.
            let end = c.w * c.h;
            return fill_run(self.span(c.y, 0, end), color);
        }
        for y in c.y..c.bottom() {
            fill_run(self.span(y, c.x, c.right()), color);
        }
    }

    /// Una griglia di quadretti grandi `side` pixel, larga `width` e con l'angolo in (`x`, `y`): `cells`
    /// sono indici in `colors`. Deve stare tutta nella larghezza dello schermo.
    pub fn cells(&mut self, x: i32, y: i32, side: i32, width: usize, cells: &[u8], colors: &[u16; 256]) {
        let height = (cells.len() / width) as i32;
        let at = Rect::new(x, y, width as i32 * side, height * side);
        let c = cut(self.clip, at);
        if c.w < at.w || c.h <= 0 {
            return;
        }
        let (mut done, mut row) = (-1, c.y);
        while row < c.bottom() {
            let j = (row - y) / side;
            if j == done {
                // Le righe dello stesso quadretto sono uguali: si copia quella sopra. Non con `copy_within`,
                // che sul P4 va un byte alla volta.
                let from = ((row - 1 - self.y0) * self.width + x) as usize;
                let (above, below) = self.buf.split_at_mut(from + self.width as usize);
                below[..at.w as usize].copy_from_slice(&above[from..from + at.w as usize]);
            } else {
                let src = &cells[j as usize * width..][..width];
                for (px, &i) in self.span(row, c.x, c.right()).chunks_exact_mut(side as usize).zip(src) {
                    px.fill(colors[i as usize]);
                }
                done = j;
            }
            row += 1;
        }
    }

    /// Rettangolo con gli angoli arrotondati, su uno sfondo che lì è tutto `under`.
    pub fn round(&mut self, r: Rect, corner: Corner, color: Color, under: Color) {
        let n = corner.r as i32;
        debug_assert!(r.w >= 2 * n && r.h >= 2 * n);
        if !self.touches(r) {
            return;
        }
        self.fill(Rect::new(r.x, r.y + n, r.w, r.h - 2 * n), color);
        let ramp = self.theme.ramp(under, color);
        for i in 0..n {
            let cover = &corner.cover[(i * n) as usize..][..n as usize];
            for y in [r.y + i, r.bottom() - 1 - i] {
                if y < self.clip.y || y >= self.clip.bottom() {
                    continue;
                }
                self.fill(Rect::new(r.x + n, y, r.w - 2 * n, 1), color);
                for (k, &c) in cover.iter().enumerate() {
                    for x in [r.x + k as i32, r.right() - 1 - k as i32] {
                        if c != 0 && x >= self.clip.x && x < self.clip.right() {
                            self.span(y, x, x + 1)[0] = ramp[c as usize & 15];
                        }
                    }
                }
            }
        }
    }

    /// Scrive `text` con la penna in `x` e la riga di base in `base`. Restituisce la penna finale.
    pub fn text(&mut self, font: &Font, x: i32, base: i32, text: impl Iterator<Item = char>, ink: Color, bg: Color) -> i32 {
        let ramp = self.theme.ramp(bg, ink);
        let mut pen = x;
        for c in text {
            let g = font.glyph(c);
            self.blit(g, font.bits, pen, base, ramp);
            pen += g.advance as i32;
        }
        pen
    }

    /// Un'etichetta: una riga centrata in altezza in `r`, con i puntini se non ci sta.
    pub fn label(&mut self, font: &Font, r: Rect, align: Align, text: impl Iterator<Item = char> + Clone, ink: Color, bg: Color) {
        if !self.touches(r) {
            return;
        }
        let base = r.y + (r.h + font.cap) / 2;
        if let Some(kept) = font.fit(text.clone(), r.w) {
            self.text(font, r.x, base, text.take(kept).chain([ELLIPSIS]), ink, bg);
            return;
        }
        let free = if align == Align::Left { 0 } else { r.w - font.width(text.clone()) };
        let x = r.x + if align == Align::Center { free / 2 } else { free };
        self.text(font, x, base, text, ink, bg);
    }

    /// Un'icona al centro di `r`.
    pub fn icon(&mut self, icon: Icon, r: Rect, ink: Color, bg: Color) {
        let (x, base) = (r.x + (r.w - ICON) / 2, r.y + (r.h + ICON) / 2);
        self.blit(icon.glyph(), ICONS.bits, x, base, self.theme.ramp(bg, ink));
    }

    /// Una circonferenza spessa `pen` sedicesimi di pixel.
    pub fn ring(&mut self, c: Circle, pen: i32, color: u16) {
        let (out, into) = (c.r + pen / 2 + 8, c.r - pen / 2 - 8);
        for y in c.rows(out, self.clip) {
            let Some((x0, x1, dy2)) = c.row(y, out) else { continue };
            let (s0, s1) = c.row(y, into).map_or((x1, x1), |(a, b, _)| (a + 1, b - 1));
            let (s0, s1) = if s0 < s1 { (s0, s1) } else { (x1, x1) };
            self.rim(y, x0, s0, c, dy2, out, into, color);
            self.rim(y, s1, x1, c, dy2, out, into, color);
        }
    }

    /// Il bordo sfumato nei pixel `x0..x1`: pieno tra `into` e `out`, con un pixel di sfumatura ai lati.
    ///
    /// La distanza dal bordo è `(d² - r²) / 2r`: vicino al bordo è esatta, e non vuole radici.
    #[allow(clippy::too_many_arguments)]
    fn rim(&mut self, y: i32, x0: i32, x1: i32, c: Circle, dy2: i32, out: i32, into: i32, color: u16) {
        let (x0, x1) = (x0.max(self.clip.x), x1.min(self.clip.right()));
        if x0 >= x1 {
            return;
        }
        // Le divisioni, una volta per riga invece che per pixel. Qui si è a meno di due pixel dal bordo,
        // quindi i prodotti stanno in 32 bit.
        let part = |r: i32| if r > 0 { (1 << 19) / r } else { 0 };
        let (by_out, by_in) = (part(out), part(into));
        let near = |d: i32| d.clamp(-64 * out, 64 * out);
        let mut dx = x0 * 16 + 8 - c.x;
        for px in self.span(y, x0, x1) {
            let d2 = dx * dx + dy2;
            let from_out = (near(out * out - d2) * by_out) >> 20;
            let from_in = if into > 0 { (near(d2 - into * into) * by_in) >> 20 } else { 16 };
            let cover = from_out.min(from_in).min(16);
            if cover > 0 {
                *px = mix(*px, color, (cover * 15 / 16) as u16);
            }
            dx += 16;
        }
    }

    /// Un'immagine quadrata di coperture a 4 bit portata a `size` sedicesimi di pixel di lato, col centro
    /// in (`x`, `y`), anch'esso in sedicesimi: ogni pixel è la media pesata dei quattro più vicini.
    pub fn sprite(&mut self, bits: &[u8], side: i32, (x, y): (i32, i32), size: i32, ramp: &Ramp) {
        let (left, top) = (x - size / 2, y - size / 2);
        let at = Rect::new(left >> 4, top >> 4, (size >> 4) + 2, (size >> 4) + 2);
        let c = cut(self.clip, at);
        if c.w <= 0 || c.h <= 0 || size < 16 {
            return;
        }
        // In 256esimi di pixel dell'immagine, che ha un pixel vuoto tutto intorno.
        let step = 16 * 256 * side / size;
        let map = |p: i32, from: i32| (p * 16 + 8 - from) * (side * 256) / size + 128;
        let pitch = side as usize / 2;
        let u0 = map(c.x, left);
        for py in c.y..c.bottom() {
            let v = map(py, top);
            let line = |v: i32| if (1..=side).contains(&v) { &bits[(v - 1) as usize * pitch..][..pitch] } else { &[] };
            let (up, down, fv) = (line(v >> 8), line((v >> 8) + 1), v & 255);
            let texel = |row: &[u8], u: i32| {
                let u = (u - 1) as usize;
                row.get(u / 2).map_or(0, |b| b >> (4 * (1 - (u & 1))) & 15) as i32
            };
            let mut u = u0;
            // La colonna a sinistra e quella a destra, già pesate in altezza: si rifanno solo cambiando pixel.
            let column = |i: i32| texel(up, i) * (256 - fv) + texel(down, i) * fv;
            let (mut at, mut a, mut b) = (u >> 8, column(u >> 8), column((u >> 8) + 1));
            for px in self.span(py, c.x, c.right()) {
                while at < u >> 8 {
                    at += 1;
                    (a, b) = (b, column(at + 1));
                }
                if a | b != 0 {
                    let fu = u & 255;
                    let cover = (a * (256 - fu) + b * fu + 0x8000) >> 16;
                    if cover > 0 {
                        *px = ramp[cover as usize & 15];
                    }
                }
                u += step;
            }
        }
    }

    /// Le righe di `r` che cadono nella fascia: altezza, primo pixel e pixel di ognuna.
    #[inline]
    pub fn rows(&mut self, r: Rect, mut f: impl FnMut(i32, i32, &mut [u16])) {
        let c = cut(self.clip, r);
        if c.w > 0 {
            for y in c.y..c.bottom() {
                f(y, c.x, self.span(y, c.x, c.right()));
            }
        }
    }

    /// `c` copre ogni pixel di questa fascia: ciò che sta sotto non si vedrebbe.
    pub fn hidden_by(&self, c: Circle) -> bool {
        let far = |a: i32, b: i32, at: i32| (a * 16 - at).abs().max((b * 16 - at).abs());
        let (dx, dy) = (far(self.clip.x, self.clip.right(), c.x), far(self.clip.y, self.clip.bottom(), c.y));
        dx * dx + dy * dy < c.r * c.r
    }

    /// Le righe di un cerchio.
    #[inline]
    pub fn rows_in(&mut self, c: Circle, mut f: impl FnMut(i32, i32, &mut [u16])) {
        for y in c.rows(c.r, self.clip) {
            if let Some((x0, x1, _)) = c.row(y, c.r) {
                self.rows(Rect::new(x0, y, x1 - x0, 1), &mut f);
            }
        }
    }

    pub fn theme(&self) -> &'a Theme {
        self.theme
    }

    fn blit(&mut self, g: &Glyph, bits: &[u8], x: i32, base: i32, ramp: &Ramp) {
        let at = Rect::new(x + g.dx as i32, base + g.dy as i32, g.w as i32, g.h as i32);
        let c = cut(self.clip, at);
        if c.w <= 0 || c.h <= 0 {
            return;
        }
        let pitch = (g.w as usize).div_ceil(2);
        for y in c.y..c.bottom() {
            let src = &bits[g.at as usize + (y - at.y) as usize * pitch..][..pitch];
            let dst = self.span(y, c.x, c.right());
            if c.w == at.w {
                let (pairs, last) = dst.as_chunks_mut::<2>();
                for ([a, b], &s) in pairs.iter_mut().zip(src) {
                    // Gran parte di un glifo è vuota: un confronto salta due pixel.
                    if s == 0 {
                        continue;
                    }
                    if s >> 4 != 0 {
                        *a = ramp[(s >> 4) as usize];
                    }
                    if s & 15 != 0 {
                        *b = ramp[(s & 15) as usize];
                    }
                }
                if let ([p], Some(&s)) = (last, src.last())
                    && s >> 4 != 0
                {
                    *p = ramp[(s >> 4) as usize];
                }
            } else {
                // Tagliato ai lati: raro, va bene un pixel alla volta.
                for (k, p) in dst.iter_mut().enumerate() {
                    let k = k + (c.x - at.x) as usize;
                    let s = src[k / 2] >> (4 - k % 2 * 4) & 15;
                    if s != 0 {
                        *p = ramp[s as usize];
                    }
                }
            }
        }
    }
}

/// La parte comune a due rettangoli; larghezza o altezza non positive se non si toccano.
#[inline]
fn cut(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect::new(x, y, a.right().min(b.right()) - x, a.bottom().min(b.bottom()) - y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        font::{BODY, TITLE},
        theme::DARK,
    };
    use std::{vec, vec::Vec};

    const W: usize = 160;
    const H: usize = 96;

    /// Forme messe apposta a cavallo delle fasce e dei bordi.
    fn shapes(p: &mut Painter) {
        p.fill(Rect::new(0, 0, W as i32, H as i32), Color::Screen);
        p.fill(Rect::new(-5, 13, 30, 1), Color::Line);
        p.round(Rect::new(3, 5, 61, 41), R20, Color::Panel, Color::Screen);
        p.round(Rect::new(130, 60, 60, 60), R12, Color::Accent, Color::Screen);
        p.text(&TITLE, 10, 37, "Àgj".chars(), Color::Text, Color::Panel);
        p.text(&BODY, -7, 70, "Wi-Fi è qui, tagliato ai lati".chars(), Color::Text, Color::Screen);
        p.icon(Icon::Lock, Rect::new(100, 3, 40, 40), Color::Dim, Color::Screen);
        let mut c = p.clipped(Rect::new(21, 75, 50, 13));
        c.fill(Rect::new(0, 0, 999, 999), Color::Key);
        c.text(&BODY, 15, 90, "dentro".chars(), Color::Text, Color::Key);
    }

    #[test]
    fn bands_of_any_height_compose_the_same_image() {
        let mut whole = vec![0; W * H];
        shapes(&mut Painter::new(&mut whole, W, 0, &DARK));
        for rows in [1, 3, 8, 32] {
            let mut pieces = vec![0; W * H];
            for (i, band) in pieces.chunks_mut(W * rows).enumerate() {
                shapes(&mut Painter::new(band, W, (i * rows) as i32, &DARK));
            }
            assert!(whole == pieces, "fasce da {rows} righe");
        }
    }

    #[test]
    fn corners_are_round_and_symmetric() {
        for c in [R4, R8, R12, R16, R20] {
            let n = c.r;
            assert!((0..n * n).all(|i| c.cover[i] == c.cover[i % n * n + i / n]));
            assert_eq!((c.cover[0], c.cover[n * n - 1]), (0, 15));
            let area: f64 = c.cover.iter().map(|&v| v as f64 / 15.0).sum();
            let want = core::f64::consts::FRAC_PI_4 * (n * n) as f64;
            assert!((area - want).abs() < want * 0.05, "raggio {n}: {area} invece di {want}");
        }
    }

    #[test]
    fn labels_stay_inside_their_box() {
        let r = Rect::new(20, 20, 90, 40);
        for align in [Align::Left, Align::Center, Align::Right] {
            for text in ["", "i", "Rete", "Una rete con un nome lunghissimo"] {
                let mut px = vec![0; W * H];
                Painter::new(&mut px, W, 0, &DARK).label(&BODY, r, align, text.chars(), Color::Text, Color::Screen);
                let out: Vec<_> = (0..W * H).filter(|&i| px[i] != 0 && !r.contains((i % W) as i32, (i / W) as i32)).collect();
                assert!(out.is_empty(), "{text:?} {align:?}");
            }
        }
    }
}
