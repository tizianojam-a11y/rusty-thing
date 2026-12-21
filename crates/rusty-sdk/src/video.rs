//! I quadri dei video, che il sistema mette a schermo col PPA, il circuito dei punti: [`rusty_abi::call::VIDEO`].
//!
//! L'app tiene il quadro in un [`Buffer`], ci copia dentro i tre piani del decodificatore con [`Buffer::pack`] e lo
//! manda con [`Buffer::show`]: conversione dei colori e ingrandimento li fa il PPA mentre l'app decodifica il prossimo.
//! Il prossimo [`Screen::show`](crate::Screen::show) aspetta che il PPA abbia finito.

use crate::sys;
use alloc::vec::Vec;
/// La copia col DMA del filo che chiama, [`rusty_abi::call::COPY`], e l'attesa che finisca: per chi compone in memoria
/// interna (`App::fast`) e porta il risultato in PSRAM, come `rusty_h264::packed::Mover`.
pub use crate::sys::{copy, sync};
pub use rusty_abi::video::{BT709, FULL, POINTS, Plan, fit, row, scaled};
use rusty_abi::{Error, Span};

/// Memoria per un quadro di `width` × `height` punti, nel formato del PPA, allineata a righe di cache intere.
pub struct Buffer {
    lines: Vec<Line>,
    width: usize,
    height: usize,
}

#[repr(C, align(128))]
#[derive(Clone, Copy)]
struct Line([u8; 128]);

impl Buffer {
    /// `width` e `height` pari.
    pub fn new(width: usize, height: usize) -> Self {
        assert!(width % 2 == 0 && height % 2 == 0, "misure pari");
        Self { lines: alloc::vec![Line([0; 128]); (row(width) * height).div_ceil(128)], width, height }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: `Line` sono 128 byte senza buchi.
        unsafe { core::slice::from_raw_parts(self.lines.as_ptr().cast(), self.lines.len() * 128) }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: come `bytes`, e il prestito è esclusivo.
        unsafe { core::slice::from_raw_parts_mut(self.lines.as_mut_ptr().cast(), self.lines.len() * 128) }
    }

    /// Copia i tre piani di un quadro 4:2:0, la luminosità `y` con righe di `ys` byte e i colori `u` e `v` con righe di
    /// `cs` byte, a partire dal punto (`x`, `y0`) della luminosità, entrambi pari.
    pub fn pack(&mut self, planes: [&[u8]; 3], ys: usize, cs: usize, from: (usize, usize)) {
        let (w, h) = (self.width, self.height);
        let (x, y0) = from;
        assert!(x % 2 == 0 && y0 % 2 == 0);
        let out = self.bytes_mut();
        for (r, o) in out[..row(w) * h].chunks_exact_mut(row(w)).enumerate() {
            let luma = &planes[0][(y0 + r) * ys + x..][..w];
            let chroma = &planes[1 + r % 2][(y0 + r) / 2 * cs + x / 2..][..w / 2];
            pack_row(o, luma, chroma);
        }
    }

    /// Manda il quadro a schermo: il rettangolo `crop` (`x`, `y`, larghezza, altezza) con l'angolo in `at`, ingrandito di
    /// `scale` sedicesimi in larghezza e in altezza; `colors` è fatto di [`BT709`] e [`FULL`]. Il quadro non va toccato
    /// fino al prossimo [`Screen::show`](crate::Screen::show).
    pub fn show(&self, crop: [u16; 4], at: [u16; 2], scale: [u16; 2], colors: u32) -> Result<(), Error> {
        show(self.bytes(), (self.width, self.height), crop, at, scale, colors)
    }
}

/// Come [`Buffer::show`], per un quadro che l'app ha già nel formato del PPA, `size` punti, in memoria sua allineata a 128
/// byte (come `rusty_h264::packed::Packed`), o in punti RGB565 con [`POINTS`] (come [`Sheet`](crate::jpeg::Sheet)).
pub fn show(bytes: &[u8], size: (usize, usize), crop: [u16; 4], at: [u16; 2], scale: [u16; 2], colors: u32) -> Result<(), Error> {
    let data = Span { start: bytes.as_ptr() as u32, len: bytes.len() as u32 };
    let plan = Plan { data, width: size.0 as u16, height: size.1 as u16, crop, at, scale, colors };
    sys::video(&plan, bytes)
}

/// Aspetta che il PPA abbia finito il quadro di [`show`] e lo manda al pannello: come
/// [`Screen::show`](crate::Screen::show), per chi non ha lo schermo in mano. Solo dal primo filo dell'app.
pub fn present() {
    crate::present();
}

/// Una riga: per ogni coppia di punti il colore e poi le due luminosità.
///
/// Otto punti alla volta diventano tre parole da 32 bit, `C0 Y0 Y1 C1 | Y2 Y3 C2 Y4 | Y5 C3 Y6 Y7`: in memoria PSRAM
/// conta scrivere a parole intere. Se le righe non sono allineate a 4 byte si va un punto alla volta.
fn pack_row(out: &mut [u8], luma: &[u8], chroma: &[u8]) {
    let groups = luma.len() / 8;
    // SAFETY: `u32` accetta qualunque gruppo di 4 byte.
    let (op, ow, _) = unsafe { out[..groups * 12].align_to_mut::<u32>() };
    let (lp, lw, _) = unsafe { luma[..groups * 8].align_to::<u32>() };
    let (cp, cw, _) = unsafe { chroma[..groups * 4].align_to::<u32>() };
    let done = if op.is_empty() && lp.is_empty() && cp.is_empty() {
        for ((o, l), &c) in ow.chunks_exact_mut(3).zip(lw.chunks_exact(2)).zip(cw) {
            let (y0, y1) = (u32::from_le(l[0]), u32::from_le(l[1]));
            let c = u32::from_le(c);
            o[0] = (c & 0xFF | (y0 & 0xFFFF) << 8 | (c >> 8 & 0xFF) << 24).to_le();
            o[1] = (y0 >> 16 | (c >> 16 & 0xFF) << 16 | (y1 & 0xFF) << 24).to_le();
            o[2] = (y1 >> 8 & 0xFF | (c >> 24) << 8 | (y1 >> 16) << 16).to_le();
        }
        groups * 8
    } else {
        0
    };
    for ((o, l), &c) in out[done / 2 * 3..].chunks_exact_mut(3).zip(luma[done..].chunks_exact(2)).zip(&chroma[done / 2..]) {
        o.copy_from_slice(&[c, l[0], l[1]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La riga veloce e quella un punto alla volta danno gli stessi byte, nell'ordine del PPA.
    #[test]
    fn righe() {
        let luma: Vec<u8> = (0..36).map(|i| 100 + i as u8).collect();
        let chroma: Vec<u8> = (0..18).map(|i| i as u8).collect();
        let mut fast = [0u32; 14];
        // SAFETY: 56 byte allineati a 4.
        let fast = unsafe { core::slice::from_raw_parts_mut(fast.as_mut_ptr().cast::<u8>(), 54) };
        pack_row(fast, &luma, &chroma);
        let slow: Vec<u8> = (0..18).flat_map(|k| [chroma[k], luma[2 * k], luma[2 * k + 1]]).collect();
        assert_eq!(fast, &slow[..]);
        let mut odd = alloc::vec![0u8; 55];
        pack_row(&mut odd[1..], &luma, &chroma);
        assert_eq!(&odd[1..], &slow[..]);
    }

    #[test]
    fn piani() {
        let (w, h) = (16, 4);
        let y: Vec<u8> = (0..w * h).map(|i| i as u8).collect();
        let u = alloc::vec![200u8; w * h / 4];
        let v = alloc::vec![50u8; w * h / 4];
        let mut b = Buffer::new(w, h);
        b.pack([&y, &u, &v], w, w / 2, (0, 0));
        let out = b.bytes();
        assert_eq!(&out[..6], &[200, 0, 1, 200, 2, 3]);
        assert_eq!(&out[row(w)..row(w) + 6], &[50, 16, 17, 50, 18, 19]);
    }
}
