//! Decodificatore AAC-LC (ISO/IEC 14496-3, Low Complexity), senza std: il suono dei video di YouTube e dei file MP4.
//!
//! Prende la configurazione (`AudioSpecificConfig`, quella che l'MP4 tiene in `esds`) e poi un blocco alla volta
//! (`raw_data_block`, 1024 campioni per canale). Ci sono tutti gli strumenti del profilo LC: sezioni e fattori di
//! scala, impulsi, TNS (il filtro che modella il suono nel tempo), PNS (il rumore al posto dei coefficienti), M/S e
//! intensità per le coppie di canali, finestre lunghe e corte a seno o KBD. Le tabelle di Huffman sono in `tables.rs`,
//! sotto la loro licenza (MPL-2.0).

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod bits;
mod huffman;
mod ics;
mod imdct;
mod math;
mod tables;
mod window;

use alloc::boxed::Box;
use alloc::vec::Vec;
use bits::{Bits, Input};
use ics::{INTENSITY_HCB, INTENSITY_HCB2, Ics, Info, NOISE_HCB, Quant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Finito prima del tempo.
    Short,
    /// Dati che lo standard non permette.
    Broken,
    /// Uno strumento che non è dell'AAC-LC (SBR a parte, che si salta).
    Unsupported,
}

/// Campioni per canale in un blocco.
pub const FRAME: usize = 1024;

const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

pub struct Decoder {
    /// Il blocco che si legge.
    input: Input,
    rate_index: usize,
    rate: u32,
    channels: usize,
    books: huffman::Books,
    quant: Quant,
    bank: window::Bank,
    ics: [Box<Ics>; 2],
    carry: Vec<Carry>,
    noise: u32,
    pcm: [Box<[i16; FRAME]>; 2],
    /// Quante volte si è usato ogni strumento: [`Tools`].
    pub tools: Tools,
}

/// I conti degli strumenti usati, per le prove.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tools {
    pub short_blocks: u32,
    pub tns_filters: u32,
    pub pulses: u32,
    pub noise_bands: u32,
    pub intensity_bands: u32,
    pub ms_bands: u32,
}

use window::Carry;

impl Decoder {
    /// Dalla configurazione: tipo 2 (LC), frequenza e canali (1 o 2).
    pub fn new(config: &[u8]) -> Result<Self, Error> {
        let mut input = Input::default();
        let mut b = input.load(config);
        let mut kind = b.read(5)?;
        if kind == 31 {
            kind = 32 + b.read(6)?;
        }
        let mut rate_index = b.read(4)? as usize;
        let rate = if rate_index == 15 {
            let r = b.read(24)?;
            rate_index = RATES.iter().position(|&x| x <= r).unwrap_or(11).min(11);
            r
        } else {
            *RATES.get(rate_index).ok_or(Error::Broken)?
        };
        let channels = b.read(4)? as usize;
        // SBR e PS (HE-AAC) portano dentro un AAC-LC: si suona quello, a metà frequenza.
        if kind != 2 && kind != 5 && kind != 29 {
            return Err(Error::Unsupported);
        }
        if kind == 2 && b.left() >= 1 && b.bit()? {
            // Blocchi da 960 campioni: non si usano nei file.
            return Err(Error::Unsupported);
        }
        if !(1..=2).contains(&channels) {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            input,
            rate_index: rate_index.min(11),
            rate,
            channels,
            books: huffman::Books::new(),
            quant: Quant::new(),
            bank: window::Bank::new(),
            ics: [Box::default(), Box::default()],
            carry: (0..channels).map(|_| Carry::default()).collect(),
            noise: 0x1F2E_3D4C,
            pcm: [Box::new([0; FRAME]), Box::new([0; FRAME])],
            tools: Tools::default(),
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Decodifica un blocco in `out`, i canali alternati (`FRAME × canali` campioni). Dice quanti campioni per canale.
    pub fn decode(&mut self, frame: &[u8], out: &mut [i16]) -> Result<usize, Error> {
        let chans = self.channels;
        if out.len() < FRAME * chans {
            return Err(Error::Short);
        }
        for (c, plane) in self.planes(frame)?.into_iter().enumerate().take(chans) {
            out[c..].iter_mut().step_by(chans).zip(plane).for_each(|(o, v)| *o = *v);
        }
        Ok(FRAME)
    }

    /// Decodifica un blocco e dà i due canali, ognuno per conto suo; con un canale solo, due volte lo stesso.
    pub fn planes(&mut self, frame: &[u8]) -> Result<[&[i16; FRAME]; 2], Error> {
        // Fuori dal decodificatore per il tempo del blocco: `b` la legge mentre il resto cambia.
        let mut input = core::mem::take(&mut self.input);
        let r = self.block(input.load(frame));
        self.input = input;
        r?;
        Ok([&self.pcm[0], &self.pcm[self.channels - 1]])
    }

    /// Un `raw_data_block`: i campioni vanno in `pcm`.
    fn block(&mut self, mut b: Bits) -> Result<(), Error> {
        let chans = self.channels;
        let mut done = 0;
        loop {
            let id = b.read(3)?;
            match id {
                // SCE e LFE: un canale.
                0 | 3 => {
                    b.skip(4)?;
                    if done >= chans {
                        return Err(Error::Broken);
                    }
                    let [ics, _] = &mut self.ics;
                    ics.read(&mut b, &self.books, &self.quant, self.rate_index, None, &mut self.noise)?;
                    ics.count(&mut self.tools);
                    ics.apply_tns(self.rate_index);
                    self.bank.synth(&ics.info, &ics.spec, &mut self.carry[done], &mut self.pcm[done]);
                    done += 1;
                }
                // CPE: una coppia.
                1 => {
                    b.skip(4)?;
                    if done + 2 > chans {
                        return Err(Error::Broken);
                    }
                    self.pair(&mut b)?;
                    for c in 0..2 {
                        let ics = &mut self.ics[c];
                        ics.count(&mut self.tools);
                        ics.apply_tns(self.rate_index);
                        self.bank.synth(&ics.info, &ics.spec, &mut self.carry[done + c], &mut self.pcm[done + c]);
                    }
                    done += 2;
                }
                // CCE (canale di accoppiamento) e PCE (configurazione nel flusso): non nei file comuni.
                2 | 5 => return Err(Error::Unsupported),
                // DSE: dati che non sono suono.
                4 => {
                    b.skip(4)?;
                    let align = b.bit()?;
                    let mut n = b.read(8)?;
                    if n == 255 {
                        n += b.read(8)?;
                    }
                    if align {
                        b.align();
                    }
                    b.skip(8 * n)?;
                }
                // FIL: riempimento ed estensioni (anche SBR), saltati.
                6 => {
                    let mut n = b.read(4)?;
                    if n == 15 {
                        n += b.read(8)? - 1;
                    }
                    b.skip(8 * n)?;
                }
                _ => break,
            }
        }
        if done != chans {
            return Err(Error::Broken);
        }
        Ok(())
    }

    /// Una coppia di canali: finestre in comune, M/S e intensità.
    fn pair(&mut self, b: &mut Bits) -> Result<(), Error> {
        let common = b.bit()?;
        // Un bit per banda, la prima in basso.
        let mut ms = [0u64; 8];
        let mut ms_present = 0;
        let info = if common {
            let info = Info::read(b)?;
            ms_present = b.read(2)?;
            match ms_present {
                1 => {
                    for g in ms.iter_mut().take(info.n_groups) {
                        for k in (0..info.max_sfb).step_by(24) {
                            let n = (info.max_sfb - k).min(24) as u32;
                            *g |= ((b.read(n)?.reverse_bits() >> (32 - n)) as u64) << k;
                        }
                    }
                }
                2 => ms = [u64::MAX; 8],
                3 => return Err(Error::Broken),
                _ => {}
            }
            Some(info)
        } else {
            None
        };
        let [l, r] = &mut self.ics;
        l.read(b, &self.books, &self.quant, self.rate_index, info, &mut self.noise)?;
        r.read(b, &self.books, &self.quant, self.rate_index, info, &mut self.noise)?;
        if !common {
            return Ok(());
        }
        // Le bande a rumore restano fuori da M/S, ognuna col suo rumore anche se M/S è acceso: come ffmpeg e
        // symphonia, così il confronto con ffmpeg è esatto (provato su 5318 blocchi di YouTube).
        let info = l.info;
        let bands = info.bands(self.rate_index);
        let mut w0 = 0;
        for g in 0..info.n_groups {
            let windows = info.groups[g] as usize;
            for k in 0..info.max_sfb {
                let (start, end) = (bands[k] as usize, bands[k + 1] as usize);
                let (lc, rc, ms) = (l.cb[g][k], r.cb[g][k], ms[g] >> k & 1 != 0);
                for w in w0..w0 + windows {
                    let (lo, hi) = (w * 128 + start, w * 128 + end);
                    if rc == INTENSITY_HCB || rc == INTENSITY_HCB2 {
                        self.tools.intensity_bands += 1;
                        // Il destro è il sinistro, scalato: 0,5^(posizione/4), col segno del libro e di M/S.
                        let mut scale = libm::powf(0.5, 0.25 * r.sf[g][k] as f32);
                        if (rc == INTENSITY_HCB2) != (ms_present == 1 && ms) {
                            scale = -scale;
                        }
                        for (r, l) in r.spec[lo..hi].iter_mut().zip(&l.spec[lo..hi]) {
                            *r = l * scale;
                        }
                    } else if ms && lc != NOISE_HCB && rc != NOISE_HCB {
                        self.tools.ms_bands += 1;
                        // Le bande sono lunghe sempre un multiplo di quattro.
                        let (l, r) = (l.spec[lo..hi].as_chunks_mut::<4>().0, r.spec[lo..hi].as_chunks_mut::<4>().0);
                        for (l, r) in l.iter_mut().zip(r) {
                            let (m, s) = (*l, *r);
                            *l = [m[0] + s[0], m[1] + s[1], m[2] + s[2], m[3] + s[3]];
                            *r = [m[0] - s[0], m[1] - s[1], m[2] - s[2], m[3] - s[3]];
                        }
                    }
                }
            }
            w0 += windows;
        }
        Ok(())
    }
}

/// L'intestazione ADTS (quella dei file `.aac`): la configurazione equivalente, la lunghezza dell'intestazione e del
/// blocco intero.
pub fn adts(data: &[u8]) -> Option<([u8; 2], usize, usize)> {
    if data.len() < 7 || data[0] != 0xFF || data[1] & 0xF6 != 0xF0 {
        return None;
    }
    let crc = data[1] & 1 == 0;
    let kind = (data[2] >> 6) + 1;
    let rate = (data[2] >> 2) & 15;
    let chans = (data[2] & 1) << 2 | data[3] >> 6;
    let len = ((data[3] as usize & 3) << 11) | (data[4] as usize) << 3 | (data[5] as usize) >> 5;
    let config = [kind << 3 | rate >> 1, (rate & 1) << 7 | chans << 3];
    Some((config, if crc { 9 } else { 7 }, len))
}
