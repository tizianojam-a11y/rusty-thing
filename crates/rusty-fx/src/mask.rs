//! Forme in trasparenze: scritte, aloni, contorni. Si preparano fuori dal quadro, e nel quadro si leggono soltanto.

use crate::{clip, color};
use alloc::{boxed::Box, vec, vec::Vec};
use rusty_type::{Look, SheetId, Type};
use rusty_ui::{Painter, theme};

/// Una forma `w` × `h`, una trasparenza da 0 a 32 per punto.
#[derive(Clone, Default)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub a: Vec<u8>,
}

impl Mask {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, a: vec![0; w * h] }
    }

    /// Una forma da una funzione che dà la copertura 0..1 di ogni punto (centro del punto in +0,5).
    pub fn shape(w: usize, h: usize, f: impl Fn(f32, f32) -> f32) -> Self {
        let mut m = Self::new(w, h);
        for (i, a) in m.a.iter_mut().enumerate() {
            *a = (f((i % w) as f32 + 0.5, (i / w) as f32 + 0.5).clamp(0.0, 1.0) * 32.0 + 0.5) as u8;
        }
        m
    }

    /// La stessa, con `pad` punti vuoti tutto intorno: lo spazio per un alone.
    pub fn padded(&self, pad: usize) -> Self {
        let mut m = Self::new(self.w + 2 * pad, self.h + 2 * pad);
        for y in 0..self.h {
            m.a[(y + pad) * m.w + pad..][..self.w].copy_from_slice(&self.a[y * self.w..][..self.w]);
        }
        m
    }

    /// Sfocata con tre passate di media su `r` punti per lato: quasi una gaussiana. Non cresce: va prima allargata.
    /// Lavora in un solo buffer da 16 bit e una riga d'appoggio: una scritta grande con l'alone costa poco più di sé.
    pub fn blur(&self, r: usize) -> Self {
        // In 1/256 di trentaduesimo: 32 × 256 sta in 16 bit.
        let mut v: Vec<u16> = self.a.iter().map(|&a| a as u16 * 256).collect();
        let mut line = vec![0u16; self.w.max(self.h)];
        for _ in 0..3 {
            for y in 0..self.h {
                box_pass(&mut v, &mut line, y * self.w, 1, self.w, r);
            }
            for x in 0..self.w {
                box_pass(&mut v, &mut line, x, self.w, self.h, r);
            }
        }
        Self { w: self.w, h: self.h, a: v.iter().map(|&x| (x / 256).min(32) as u8).collect() }
    }

    /// Ogni punto vale `gain` volte, fino al pieno: un alone sfocato diventa più denso.
    pub fn boost(mut self, gain: f32) -> Self {
        for a in &mut self.a {
            *a = (*a as f32 * gain).min(32.0) as u8;
        }
        self
    }

    /// Dipinge la forma con l'angolo in (`x`, `y`): `ink(riga della forma)` dà il colore, così si fanno le sfumature.
    pub fn paint(&self, rows: &mut [u16], width: usize, y0: usize, x: i32, y: i32, ink: impl Fn(usize) -> u16) {
        self.each(rows, width, y0, x, y, |line, from, sx, my| {
            let c = ink(my);
            for (p, &a) in line.iter_mut().zip(&self.a[from..]) {
                match a {
                    0 => {}
                    32.. => *p = c,
                    _ => *p = color::mix(*p, c, a as u32),
                }
            }
            let _ = sx;
        });
    }

    /// Come [`Mask::paint`], ma la luce si somma, scalata di `gain` trentaduesimi: aloni e bagliori.
    pub fn glow(&self, rows: &mut [u16], width: usize, y0: usize, x: i32, y: i32, gain: u32, ink: impl Fn(usize) -> u16) {
        self.each(rows, width, y0, x, y, |line, from, _, my| {
            let c = ink(my);
            for (p, &a) in line.iter_mut().zip(&self.a[from..]) {
                if a != 0 {
                    *p = color::add(*p, color::scale(c, a as u32 * gain >> 5));
                }
            }
        });
    }

    /// Scurisce ciò che sta sotto la forma: le ombre.
    pub fn shade(&self, rows: &mut [u16], width: usize, y0: usize, x: i32, y: i32, depth: u32) {
        self.each(rows, width, y0, x, y, |line, from, _, _| {
            for (p, &a) in line.iter_mut().zip(&self.a[from..]) {
                if a != 0 {
                    *p = color::scale(*p, 32 - (a as u32 * depth >> 5));
                }
            }
        });
    }

    /// Per ogni riga della forma che cade nella fascia: il pezzo di riga dello schermo, il primo punto della forma, la
    /// colonna dello schermo e la riga della forma.
    fn each(&self, rows: &mut [u16], width: usize, y0: usize, x: i32, y: i32, mut f: impl FnMut(&mut [u16], usize, i32, usize)) {
        let Some((top, bottom, left, right)) = clip(rows.len() / width, width, y0, x, y, self.w, self.h) else { return };
        for sy in top..bottom {
            let line = &mut rows[(sy - y0 as i32) as usize * width..][left as usize..right as usize];
            let my = (sy - y) as usize;
            f(line, my * self.w + (left - x) as usize, left, my);
        }
    }
}

/// Una passata di media mobile su `n` punti di `v`, dal punto `start` con passo `step`: il risultato torna al suo posto.
/// `line` tiene la linea originale, perché la media legge punti che sono già stati riscritti.
fn box_pass(v: &mut [u16], line: &mut [u16], start: usize, step: usize, n: usize, r: usize) {
    for i in 0..n {
        line[i] = v[start + i * step];
    }
    let at = |i: isize| if i < 0 || i >= n as isize { 0 } else { line[i as usize] as u32 };
    let width = (2 * r + 1) as u32;
    let mut sum: u32 = (-(r as isize)..=r as isize).map(at).sum();
    for i in 0..n {
        v[start + i * step] = (sum / width) as u16;
        sum = sum + at(i as isize + r as isize + 1) - at(i as isize - r as isize);
    }
}

/// Scrive frasi intere in una [`Mask`], coi caratteri del sistema.
///
/// I caratteri (4 KB di tabelle) stanno sul mucchio: chi tiene uno scrittore nel suo ciclo principale non li porta
/// sulla pila, dove con i conti della PPU del quadro non ci starebbero (Rusty-troopers cadeva all'avvio).
pub struct Writer {
    ty: Box<Type>,
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

impl Writer {
    pub fn new() -> Self {
        Self { ty: Box::new(Type::upright()) }
    }

    /// Con un carattere tutto suo, lo stesso per il normale e il grassetto: i giochi con la loro faccia.
    pub fn with_face(face: &'static [u8]) -> Self {
        Self { ty: Box::new(Type::custom(face, face)) }
    }

    /// Il carattere da cartone animato dei giochi: Bangers (The Bangers Project Authors), con la SIL Open Font License
    /// (`assets/OFL-Bangers.txt`). Sta nel programma di chi lo usa, circa 90 KB.
    pub fn cartoon() -> Self {
        Self::with_face(include_bytes!("../assets/bangers.ttf"))
    }

    fn sheet(&mut self, size: u16, bold: bool) -> SheetId {
        self.ty.sheet(Look { size, bold, italic: false, even: true })
    }

    /// Quanto è larga `text`, in punti.
    pub fn width(&mut self, size: u16, bold: bool, text: &str) -> i32 {
        let s = self.sheet(size, bold);
        text.chars().map(|c| self.ty.advance(s, c)).sum::<i32>().saturating_add(rusty_type::UNIT - 1) / rusty_type::UNIT
    }

    /// `text` in una forma alta quanto il corpo, larga quanto serve; `space` aggiunge punti fra una lettera e l'altra.
    pub fn text(&mut self, size: u16, bold: bool, space: i32, text: &str) -> Mask {
        let s = self.sheet(size, bold);
        let m = self.ty.metrics(s);
        let (h, base) = ((m.ascent + m.descent + 2) as usize, m.ascent + 1);
        let gaps = space * (text.chars().count() as i32 - 1).max(0);
        let w = (self.width(size, bold, text) + gaps + 4).max(1) as usize;
        let mut buf = vec![0u16; w * h];
        let ramp = theme::blend(0, 0xFFFF);
        {
            let mut p = Painter::new(&mut buf, w, 0, &theme::DARK);
            let mut pen = 2 * rusty_type::UNIT;
            for c in text.chars() {
                let g = self.ty.place(s, c, pen);
                self.ty.paint(&mut p, g, 0, base, &ramp);
                pen += self.ty.advance(s, c) + space * rusty_type::UNIT;
            }
        }
        // Il verde ha sei bit: è la copertura più fine.
        Mask { w, h, a: buf.iter().map(|&c| ((c >> 5 & 63) as u32 * 32 / 63) as u8).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_scritta_ha_punti_pieni_e_vuoti() {
        let mut w = Writer::new();
        let m = w.text(40, true, 0, "Rusty");
        assert!(m.w > 80 && m.h > 40, "{} × {}", m.w, m.h);
        assert!(m.a.contains(&32) && m.a.contains(&0));
        let glow = m.padded(10).blur(4);
        assert_eq!(glow.w, m.w + 20);
        assert!(glow.a.iter().filter(|&&a| a > 0).count() > m.a.iter().filter(|&&a| a > 0).count());
    }

    #[test]
    fn una_forma_si_dipinge_solo_nella_sua_fascia() {
        let m = Mask::shape(4, 4, |_, _| 1.0);
        let mut rows = [0u16; 16 * 8];
        m.paint(&mut rows, 16, 8, 2, 6, |_| 0xFFFF);
        // Righe 8 e 9 dello schermo: le ultime due della forma.
        assert_eq!(rows.iter().filter(|&&p| p == 0xFFFF).count(), 8);
        assert_eq!(rows[16 + 2], 0xFFFF);
        assert_eq!(rows[2 * 16 + 2], 0);
    }
}
