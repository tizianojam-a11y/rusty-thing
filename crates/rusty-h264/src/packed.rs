//! Il quadro anche nel formato del PPA dell'ESP32-P4, il circuito che converte i colori e ingrandisce: YUV 4:2:0 a righe,
//! per ogni coppia di punti un colore e le due luminosità, il blu (U) sulle righe pari e il rosso (V) sulle dispari
//! (`OUYY_EVYY` di ESP-IDF, `rusty_abi::video`).
//!
//! Lo scrive il filtro dei bordi, una fila di macroblocchi alla volta, mentre i punti sono ancora nella cache: copiarli
//! dopo, dal quadro intero in PSRAM, costava 5,3 ms a quadro a 360p sulla scheda, e scriverli dal filtro 4,4 ms. Il costo
//! è la PSRAM: la cache rilegge ogni riga prima di lasciarla scrivere. Con un [`Mover`] le righe si compongono invece in
//! memoria interna, e le porta in PSRAM un DMA, che scrive righe intere senza rileggerle.

use crate::inter::Plane;
use alloc::vec::Vec;

/// Righe di cache intere: il PPA legge col DMA, e la memoria deve cominciare e finire su un multiplo di 128 byte.
#[repr(C, align(128))]
#[derive(Clone, Copy)]
struct Line([u8; 128]);

/// Porta in PSRAM le righe composte in memoria interna: sulla scheda col DMA del sistema (`call::COPY`), che per ogni filo
/// fa una copia alla volta. Le righe si compongono a turno nelle due metà di `room`: mentre il DMA porta l'una, la CPU
/// riempie l'altra.
pub struct Mover {
    room: &'static mut [u8],
    copy: unsafe fn(*mut u8, *const u8, usize),
    wait: fn(),
    turn: bool,
}

impl Mover {
    /// La copia più lunga: metà della stanza in cui si compone una fascia dello schermo (`rusty_abi::ROOM`).
    const MOST: usize = 16 * 1024;

    /// `copy` comincia una copia, dopo aver aspettato quella prima dello stesso filo; `wait` aspetta l'ultima. Indirizzi e
    /// lunghezze che riceve sono multipli di 128.
    pub fn new(room: &'static mut [u8], copy: unsafe fn(*mut u8, *const u8, usize), wait: fn()) -> Self {
        let skip = room.as_ptr().align_offset(128).min(room.len());
        Self { room: &mut room[skip..], copy, wait, turn: false }
    }

    /// I byte di una metà, in righe di cache intere.
    fn half(&self) -> usize {
        (self.room.len() / 2).min(Self::MOST) & !127
    }

    /// Aspetta che sia arrivata l'ultima copia.
    pub fn wait(&mut self) {
        (self.wait)();
    }

    /// Finite le copie, ridà la memoria (dall'inizio allineato a 128).
    pub fn into_room(mut self) -> &'static mut [u8] {
        self.wait();
        self.room
    }
}

/// Il quadro nel formato del PPA, `width` × `height` punti.
pub struct Packed {
    lines: Vec<Line>,
    pub width: usize,
    pub height: usize,
}

impl Packed {
    pub fn new(width: usize, height: usize) -> Self {
        Self { lines: alloc::vec![Line([0; 128]); (width * 3 / 2 * height).div_ceil(128)], width, height }
    }

    /// I byte, righe di `width * 3 / 2` byte, allineati a 128.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `Line` sono 128 byte senza buchi.
        unsafe { core::slice::from_raw_parts(self.lines.as_ptr().cast(), self.lines.len() * 128) }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: come `bytes`, e il prestito è esclusivo.
        unsafe { core::slice::from_raw_parts_mut(self.lines.as_mut_ptr().cast(), self.lines.len() * 128) }
    }

    /// Copia le coppie di righe da `from` a `to` (escluso) dei tre piani. Con `mover` le righe passano dalla memoria
    /// interna e arrivano col DMA: chi chiama aspetta [`Mover::wait`] prima di usare il quadro.
    pub fn rows(&mut self, planes: &[Plane; 3], from: usize, to: usize, mover: Option<&mut Mover>) {
        let row = self.width * 3 / 2;
        let pair = 2 * row;
        if let Some(m) = mover
            && pair % 128 == 0
            && m.half() >= pair
        {
            let (half, base) = (m.half(), self.bytes_mut().as_mut_ptr());
            let mut p = from;
            while p < to {
                let n = (half / pair).min(to - p);
                // La metà usata due copie fa: la copia appena partita ha aspettato che finisse.
                let at = if m.turn { half } else { 0 };
                m.turn = !m.turn;
                let stage = &mut m.room[at..at + n * pair];
                fill(stage, planes, self.width, p);
                // SAFETY: `p + n` coppie stanno nel quadro, e la metà resta ferma finché la prossima copia non aspetta
                // questa; tutti e due gli indirizzi e la lunghezza sono multipli di 128 (`pair`, `half`, `room`).
                unsafe { (m.copy)(base.add(p * pair), stage.as_ptr(), n * pair) };
                p += n;
            }
            return;
        }
        let w = self.width;
        fill(&mut self.bytes_mut()[from * pair..to * pair], planes, w, from);
    }
}

/// Riempie `out` di righe intere, la prima è la coppia `pair` del quadro.
fn fill(out: &mut [u8], planes: &[Plane; 3], width: usize, pair: usize) {
    let row = width * 3 / 2;
    for (k, o) in out.chunks_exact_mut(row).enumerate() {
        let r = pair * 2 + k;
        let luma = &planes[0].data[r * planes[0].width..][..width];
        let c = &planes[1 + r % 2];
        pack_row(o, luma, &c.data[r / 2 * c.width..][..width / 2]);
    }
}

/// Una riga. Otto punti alla volta diventano tre parole da 32 bit, `C0 Y0 Y1 C1 | Y2 Y3 C2 Y4 | Y5 C3 Y6 Y7`: in PSRAM
/// conta scrivere a parole intere. Se le righe non sono allineate a 4 byte si va un punto alla volta.
pub fn pack_row(out: &mut [u8], luma: &[u8], chroma: &[u8]) {
    #[cfg(all(feature = "pie", target_arch = "riscv32"))]
    if crate::blocks::weaves(out, luma, chroma) {
        return crate::blocks::weave(out, luma, chroma);
    }
    pack_words(out, luma, chroma);
}

pub(crate) fn pack_words(out: &mut [u8], luma: &[u8], chroma: &[u8]) {
    let groups = luma.len() / 8;
    // SAFETY: `u32` accetta qualunque gruppo di 4 byte.
    let (op, ow, _) = unsafe { out[..groups * 12].align_to_mut::<u32>() };
    // SAFETY: come sopra.
    let (lp, lw, _) = unsafe { luma[..groups * 8].align_to::<u32>() };
    // SAFETY: come sopra.
    let (cp, cw, _) = unsafe { chroma[..groups * 4].align_to::<u32>() };
    let done = if op.is_empty() && lp.is_empty() && cp.is_empty() {
        for ((o, l), &c) in ow.chunks_exact_mut(3).zip(lw.chunks_exact(2)).zip(cw) {
            let (y0, y1, c) = (u32::from_le(l[0]), u32::from_le(l[1]), u32::from_le(c));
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

    #[test]
    fn righe() {
        let luma: Vec<u8> = (0..36).map(|i| 100 + i as u8).collect();
        let chroma: Vec<u8> = (0..18).map(|i| i as u8).collect();
        let slow: Vec<u8> = (0..18).flat_map(|k| [chroma[k], luma[2 * k], luma[2 * k + 1]]).collect();
        let mut words = [0u32; 14];
        // SAFETY: 56 byte allineati a 4, se ne usano 54.
        let fast = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), 54) };
        pack_row(fast, &luma, &chroma);
        assert_eq!(fast, &slow[..]);
        let mut odd = alloc::vec![0u8; 55];
        pack_row(&mut odd[1..], &luma, &chroma);
        assert_eq!(&odd[1..], &slow[..]);
    }
}
