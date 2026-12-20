//! Decodificatore H.264 (Rec. ITU-T H.264) in Rust senza `std`: profilo Main a quadri interi col CABAC, come i video di
//! YouTube fino a 480p (quadri B, predizione pesata, modo diretto spaziale e temporale, filtro dei bordi). Niente
//! CAVLC, campi, MBAFF, trasformata 8x8 né matrici proprie: danno [`Error::Unsupported`].
//!
//! Le tabelle vengono dalla norma (edizione 06/2026), ognuna col suo numero; il resto segue i suoi capitoli.
//!
//! Si danno le NAL una per una con [`Decoder::nal`]; i quadri escono nell'ordine in cui si mostrano da
//! [`Decoder::take`].

#![cfg_attr(not(feature = "trace"), no_std)]

// I blocchi si contano per indice come nella norma.
#![allow(clippy::needless_range_loop)]

extern crate alloc;

mod bits;
mod cabac;
mod deblock;
mod init;
pub mod inter;
mod mb;
pub mod params;
mod recon;
mod slice;
mod tables;

use alloc::collections::VecDeque;
use alloc::rc::Rc;
use alloc::vec::Vec;

use mb::{Col, Mb};
use params::{Header, Kind, Pps, Sps};
pub use slice::Frame;
use slice::{Picture, Slice};

pub use inter::Plane;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Mancano byte.
    Short,
    /// Il flusso non torna.
    Broken,
    /// Manca un parametro (SPS o PPS) o un riferimento.
    Missing,
    /// Una parte della norma che qui non c'è.
    Unsupported,
}

/// Un quadro nel buffer dei quadri decodificati.
struct Stored {
    frame: Rc<Frame>,
    frame_num: u32,
    /// Riferimento a breve termine, a lungo termine (con l'indice), o nessuno.
    short: bool,
    long: Option<u32>,
    /// Ancora da mostrare.
    waiting: bool,
}

/// L'immagine in corso, con ciò che serve per chiuderla.
struct Current {
    pic: Picture,
    header: Header,
    sps: Sps,
    pps: Pps,
    frame_num: u32,
    poc_msb: i32,
    frame_num_offset: i32,
}

/// Quanti quadri tiene il buffer per livello (Tabella A-1, MaxDpbMbs).
fn max_dpb_mbs(level: u8) -> u32 {
    match level {
        0..=10 => 396,
        11 => 900,
        12 | 13 | 20 => 2376,
        21 => 4752,
        22 | 30 => 8100,
        31 => 18000,
        32 => 20480,
        40 | 41 => 32768,
        42 => 34816,
        50 => 110_400,
        _ => 184_320,
    }
}

pub struct Decoder {
    sps: Vec<Option<Sps>>,
    pps: Vec<Option<Pps>>,
    dpb: Vec<Stored>,
    cur: Option<Current>,
    out: VecDeque<Rc<Frame>>,
    next_id: u32,
    prev_msb: i32,
    prev_lsb: i32,
    prev_frame_num: u32,
    prev_frame_num_offset: i32,
    max_long: Option<u32>,
    /// Il ritaglio e la gamma dell'ultimo SPS usato.
    pub crop: [u32; 4],
    pub full_range: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            sps: alloc::vec![None; 32],
            pps: alloc::vec![None; 256],
            dpb: Vec::new(),
            cur: None,
            out: VecDeque::new(),
            next_id: 0,
            prev_msb: 0,
            prev_lsb: 0,
            prev_frame_num: 0,
            prev_frame_num_offset: 0,
            max_long: None,
            crop: [0; 4],
            full_range: false,
        }
    }

    /// Una NAL senza il codice d'inizio né la lunghezza.
    pub fn nal(&mut self, nal: &[u8]) -> Result<(), Error> {
        let (&head, body) = nal.split_first().ok_or(Error::Short)?;
        let (ref_idc, kind) = ((head >> 5) & 3, head & 31);
        match kind {
            1 | 5 => {
                let data = bits::rbsp(body);
                self.slice(&data, kind, ref_idc as u32)
            }
            7 => {
                let s = params::sps(&bits::rbsp(body))?;
                let id = s.id as usize;
                *self.sps.get_mut(id).ok_or(Error::Broken)? = Some(s);
                Ok(())
            }
            8 => {
                let p = params::pps(&bits::rbsp(body))?;
                let id = p.id as usize;
                *self.pps.get_mut(id).ok_or(Error::Broken)? = Some(p);
                Ok(())
            }
            // Fine della sequenza o del flusso: tutto fuori.
            10 | 11 => {
                self.flush();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Il prossimo quadro da mostrare.
    pub fn take(&mut self) -> Option<Rc<Frame>> {
        self.out.pop_front()
    }

    /// Fine del flusso: chiude l'immagine in corso e fa uscire tutto.
    pub fn flush(&mut self) {
        self.finish();
        self.bump(0);
    }

    fn slice(&mut self, data: &[u8], nal_type: u8, ref_idc: u32) -> Result<(), Error> {
        let (h, pps, sps, at) = {
            let (spss, ppss) = (&self.sps, &self.pps);
            params::header(data, nal_type, ref_idc, |id| {
                let p = ppss.get(id as usize)?.clone()?;
                let s = spss.get(p.sps as usize)?.clone()?;
                Some((p, s))
            })?
        };
        if h.first_mb == 0 {
            self.finish();
            self.start(&h, &pps, &sps)?;
        }
        let Some(cur) = self.cur.as_mut() else { return Err(Error::Missing) };
        if cur.pic.w != sps.width_mbs as usize || cur.pic.h != sps.height_mbs as usize {
            return Err(Error::Broken);
        }
        let lists = lists(&self.dpb, &h, cur, &sps);
        let refs: [Vec<&Frame>; 2] = [lists[0].iter().map(|&i| &*self.dpb[i].frame).collect(), lists[1].iter().map(|&i| &*self.dpb[i].frame).collect()];
        if refs[0].len() < h.num_ref_idx[0] as usize || refs[1].len() < h.num_ref_idx[1] as usize {
            // Un riferimento perso: si prova lo stesso, i blocchi che lo usano restano come sono.
        }
        let mut s = Slice::new(&h, &pps, &sps, [&refs[0], &refs[1]], &mut cur.pic, data, at)?;
        s.run()
    }

    /// La prima slice di un'immagine: ordine di uscita (8.2.1) e immagine vuota.
    fn start(&mut self, h: &Header, pps: &Pps, sps: &Sps) -> Result<(), Error> {
        let max_frame_num = 1i32 << sps.log2_max_frame_num;
        if h.idr {
            self.prev_msb = 0;
            self.prev_lsb = 0;
            self.prev_frame_num_offset = 0;
            self.prev_frame_num = 0;
        }
        let frame_num_offset = if h.idr {
            0
        } else if self.prev_frame_num > h.frame_num {
            self.prev_frame_num_offset + max_frame_num
        } else {
            self.prev_frame_num_offset
        };
        let (poc, msb) = match sps.poc_type {
            0 => {
                let max = 1i32 << sps.log2_max_poc_lsb;
                let lsb = h.poc_lsb as i32;
                let msb = if lsb < self.prev_lsb && self.prev_lsb - lsb >= max / 2 {
                    self.prev_msb + max
                } else if lsb > self.prev_lsb && lsb - self.prev_lsb > max / 2 {
                    self.prev_msb - max
                } else {
                    self.prev_msb
                };
                let top = msb + lsb;
                (top.min(top + h.delta_poc_bottom), msb)
            }
            1 => {
                let n = sps.offset_for_ref_frame.len() as i32;
                let mut abs = if n != 0 { frame_num_offset + h.frame_num as i32 } else { 0 };
                if h.nal_ref_idc == 0 && abs > 0 {
                    abs -= 1;
                }
                let mut expected = 0;
                if abs > 0 {
                    let delta: i32 = sps.offset_for_ref_frame.iter().sum();
                    let (cycle, inside) = ((abs - 1) / n, (abs - 1) % n);
                    expected = cycle * delta + sps.offset_for_ref_frame[..=inside as usize].iter().sum::<i32>();
                }
                if h.nal_ref_idc == 0 {
                    expected += sps.offset_for_non_ref_pic;
                }
                let top = expected + h.delta_poc[0];
                let bottom = top + sps.offset_for_top_to_bottom_field + h.delta_poc[1];
                (top.min(bottom), 0)
            }
            _ => {
                let t = if h.idr {
                    0
                } else if h.nal_ref_idc == 0 {
                    2 * (frame_num_offset + h.frame_num as i32) - 1
                } else {
                    2 * (frame_num_offset + h.frame_num as i32)
                };
                (t, 0)
            }
        };
        if h.idr {
            // Tutti i quadri di prima escono, e nessuno resta riferimento.
            self.bump(0);
            for s in &mut self.dpb {
                s.short = false;
                s.long = None;
            }
            self.dpb.retain(|s| s.waiting);
        }
        let (w, hh) = (sps.width_mbs as usize, sps.height_mbs as usize);
        let pic = Picture {
            planes: [Plane::new(w * 16, hh * 16), Plane::new(w * 8, hh * 8), Plane::new(w * 8, hh * 8)],
            mbs: alloc::vec![Mb::default(); w * hh],
            w,
            h: hh,
            poc,
            filter: Vec::new(),
        };
        self.crop = sps.crop;
        self.full_range = sps.full_range;
        self.cur = Some(Current { pic, header: h.clone(), sps: sps.clone(), pps: pps.clone(), frame_num: h.frame_num, poc_msb: msb, frame_num_offset });
        Ok(())
    }

    /// Chiude l'immagine in corso: filtro, marcatura dei riferimenti (8.2.5), buffer e uscita.
    fn finish(&mut self) {
        let Some(mut cur) = self.cur.take() else { return };
        deblock::filter(&mut cur.pic, cur.pps.chroma_qp_offset);
        let h = &cur.header;
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let col: Vec<Col> = cur.pic.mbs.iter().map(Col::from).collect();
        let mut poc = cur.pic.poc;
        let max_frame_num = 1i32 << cur.sps.log2_max_frame_num;
        let pic_num = |s: &Stored| if s.frame_num > cur.frame_num { s.frame_num as i32 - max_frame_num } else { s.frame_num as i32 };
        let mut long = None;
        let mut mmco5 = false;
        if h.nal_ref_idc != 0 {
            if h.idr {
                self.max_long = if h.long_term_reference { Some(0) } else { None };
                if h.long_term_reference {
                    long = Some(0);
                }
            } else if let Some(ops) = &h.mmco {
                for &(op, a, c) in ops {
                    match op {
                        1 => {
                            let x = cur.frame_num as i32 - (a as i32 + 1);
                            for s in self.dpb.iter_mut().filter(|s| s.short) {
                                if pic_num(s) == x {
                                    s.short = false;
                                }
                            }
                        }
                        2 => self.dpb.iter_mut().filter(|s| s.long == Some(a)).for_each(|s| s.long = None),
                        3 => {
                            let x = cur.frame_num as i32 - (a as i32 + 1);
                            self.dpb.iter_mut().filter(|s| s.long == Some(c)).for_each(|s| s.long = None);
                            for s in self.dpb.iter_mut().filter(|s| s.short) {
                                if pic_num(s) == x {
                                    s.short = false;
                                    s.long = Some(c);
                                }
                            }
                        }
                        4 => {
                            self.max_long = a.checked_sub(1);
                            let max = self.max_long;
                            self.dpb.iter_mut().filter(|s| s.long.is_some_and(|l| max.is_none_or(|m| l > m))).for_each(|s| s.long = None);
                        }
                        5 => {
                            self.dpb.iter_mut().for_each(|s| {
                                s.short = false;
                                s.long = None;
                            });
                            self.max_long = None;
                            mmco5 = true;
                        }
                        6 => {
                            self.dpb.iter_mut().filter(|s| s.long == Some(a)).for_each(|s| s.long = None);
                            long = Some(a);
                        }
                        _ => {}
                    }
                }
            } else {
                let used = self.dpb.iter().filter(|s| s.short || s.long.is_some()).count();
                if used >= cur.sps.max_num_ref_frames.max(1) as usize
                    && let Some(old) = self.dpb.iter_mut().filter(|s| s.short).min_by_key(|s| pic_num(s))
                {
                    old.short = false;
                }
            }
        }
        if mmco5 {
            // Dopo la 5 il quadro conta come primo (8.2.1).
            self.bump(0);
            for f in &mut self.out {
                let _ = f;
            }
            poc = 0;
        }
        let frame = Rc::new(Frame { planes: cur.pic.planes, poc, id, long_term: long.is_some(), col });
        if h.nal_ref_idc != 0 {
            self.prev_msb = if mmco5 { 0 } else { cur.poc_msb };
            self.prev_lsb = if mmco5 { 0 } else { h.poc_lsb as i32 };
        }
        self.prev_frame_num = if mmco5 { 0 } else { cur.frame_num };
        self.prev_frame_num_offset = if mmco5 { 0 } else { cur.frame_num_offset };
        self.dpb.retain(|s| s.short || s.long.is_some() || s.waiting);
        self.dpb.push(Stored { frame, frame_num: if mmco5 { 0 } else { cur.frame_num }, short: h.nal_ref_idc != 0 && long.is_none(), long, waiting: true });
        let sps = &cur.sps;
        let size = (max_dpb_mbs(sps.level) / (sps.width_mbs * sps.height_mbs)).clamp(1, 16);
        let reorder = sps.max_num_reorder_frames.unwrap_or(sps.max_dec_frame_buffering.unwrap_or(size)) as usize;
        self.bump(reorder);
    }

    /// Fa uscire, in ordine, i quadri in attesa finché ne restano al più `keep`.
    fn bump(&mut self, keep: usize) {
        loop {
            let waiting: Vec<usize> = (0..self.dpb.len()).filter(|&i| self.dpb[i].waiting).collect();
            if waiting.len() <= keep {
                break;
            }
            let i = *waiting.iter().min_by_key(|&&i| self.dpb[i].frame.poc).unwrap();
            self.dpb[i].waiting = false;
            self.out.push_back(self.dpb[i].frame.clone());
        }
        self.dpb.retain(|s| s.short || s.long.is_some() || s.waiting);
    }
}

/// Le liste dei riferimenti (8.2.4): indici nel buffer.
fn lists(dpb: &[Stored], h: &Header, cur: &Current, sps: &Sps) -> [Vec<usize>; 2] {
    let max = 1i32 << sps.log2_max_frame_num;
    let pic_num = |s: &Stored| if s.frame_num > cur.frame_num { s.frame_num as i32 - max } else { s.frame_num as i32 };
    let short: Vec<usize> = (0..dpb.len()).filter(|&i| dpb[i].short).collect();
    let mut long: Vec<usize> = (0..dpb.len()).filter(|&i| dpb[i].long.is_some()).collect();
    long.sort_by_key(|&i| dpb[i].long);
    let poc = cur.pic.poc;
    let mut out = [Vec::new(), Vec::new()];
    match h.kind {
        Kind::I => return out,
        Kind::P => {
            let mut s = short.clone();
            s.sort_by_key(|&i| -pic_num(&dpb[i]));
            out[0] = s;
            out[0].extend(&long);
        }
        Kind::B => {
            let mut before: Vec<usize> = short.iter().copied().filter(|&i| dpb[i].frame.poc < poc).collect();
            let mut after: Vec<usize> = short.iter().copied().filter(|&i| dpb[i].frame.poc > poc).collect();
            before.sort_by_key(|&i| -dpb[i].frame.poc);
            after.sort_by_key(|&i| dpb[i].frame.poc);
            out[0] = before.iter().chain(&after).chain(&long).copied().collect();
            out[1] = after.iter().chain(&before).chain(&long).copied().collect();
            if out[1].len() > 1 && out[0] == out[1] {
                out[1].swap(0, 1);
            }
        }
    }
    for (list, o) in out.iter_mut().enumerate() {
        let n = h.num_ref_idx[list] as usize;
        let mut pred = cur.frame_num as i32;
        for (k, &(idc, v)) in h.modification[list].iter().enumerate() {
            let pick = match idc {
                0 | 1 => {
                    let d = v as i32 + 1;
                    let mut no_wrap = if idc == 0 { pred - d } else { pred + d };
                    if no_wrap < 0 {
                        no_wrap += max;
                    } else if no_wrap >= max {
                        no_wrap -= max;
                    }
                    pred = no_wrap;
                    let num = if no_wrap > cur.frame_num as i32 { no_wrap - max } else { no_wrap };
                    short.iter().copied().find(|&i| pic_num(&dpb[i]) == num)
                }
                2 => long.iter().copied().find(|&i| dpb[i].long == Some(v)),
                _ => None,
            };
            let Some(p) = pick else { continue };
            o.insert(k.min(o.len()), p);
            if let Some(dup) = (k + 1..o.len()).find(|&j| o[j] == p) {
                o.remove(dup);
            }
        }
        o.truncate(n);
    }
    out
}
