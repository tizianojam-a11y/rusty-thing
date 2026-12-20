//! Il pennello: disegna la parte di ogni forma che cade nella sua fascia.

use crate::{
    Rect,
    font::{ELLIPSIS, Font, Glyph, ICON, ICONS, Icon},
    theme::{Color, Ramp, Theme},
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

    /// La zona in cui si scrive: la fascia, o ciò che ne resta con [`Painter::clipped`].
    pub fn area(&self) -> Rect {
        self.clip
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

    /// Copre per `cover` quindicesimi ciò che c'è già in `r` con `color`: ombre e aloni sopra qualunque fondo.
    pub fn shade(&mut self, r: Rect, color: u16, cover: u16) {
        let c = cut(self.clip, r);
        if c.w <= 0 || c.h <= 0 || cover == 0 {
            return;
        }
        for y in c.y..c.bottom() {
            for px in self.span(y, c.x, c.right()) {
                *px = crate::theme::mix(*px, color, cover);
            }
        }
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

    /// I punti di tutta la fascia, larga quanto lo schermo, da una sua riga in poi: per chi disegna a modo suo, e sa da sé di
    /// dover restare in [`Painter::area`].
    pub fn raw(&mut self) -> (i32, &mut [u16]) {
        (self.y0, self.buf)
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

    pub fn theme(&self) -> &'a Theme {
        self.theme
    }

    fn blit(&mut self, g: &Glyph, bits: &[u8], x: i32, base: i32, ramp: &Ramp) {
        self.mask(&bits[g.at as usize..], Rect::new(x + g.dx as i32, base + g.dy as i32, g.w as i32, g.h as i32), ramp);
    }

    /// Un'immagine di coperture a 4 bit, grande quanto `at`: due pixel per byte, ogni riga su un byte nuovo.
    pub fn mask(&mut self, bits: &[u8], at: Rect, ramp: &Ramp) {
        let c = cut(self.clip, at);
        if c.w <= 0 || c.h <= 0 {
            return;
        }
        let pitch = (at.w as usize).div_ceil(2);
        for y in c.y..c.bottom() {
            let src = &bits[(y - at.y) as usize * pitch..][..pitch];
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
