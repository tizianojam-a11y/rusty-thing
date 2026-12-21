//! Parametri della sequenza e dell'immagine (7.3.2.1 e 7.3.2.2), intestazione della slice (7.3.3). Si accetta ciò che
//! serve al profilo Main a quadri interi e al High senza matrici proprie: il resto dà [`Error::Unsupported`].

use alloc::vec::Vec;

use crate::Error;
use crate::bits::Bits;

#[derive(Clone, Debug, Default)]
pub struct Sps {
    pub profile: u8,
    pub level: u8,
    pub id: u32,
    pub chroma_format: u32,
    pub log2_max_frame_num: u32,
    pub poc_type: u32,
    pub log2_max_poc_lsb: u32,
    pub delta_pic_order_always_zero: bool,
    pub offset_for_non_ref_pic: i32,
    pub offset_for_top_to_bottom_field: i32,
    pub offset_for_ref_frame: Vec<i32>,
    pub max_num_ref_frames: u32,
    pub width_mbs: u32,
    pub height_mbs: u32,
    pub direct_8x8_inference: bool,
    /// Ritaglio in pixel: sinistra, destra, sopra, sotto.
    pub crop: [u32; 4],
    pub full_range: bool,
    /// I colori con le formule dell'alta definizione (BT.709, `matrix_coefficients` 1), non quelle della normale.
    pub bt709: bool,
    /// Quanti quadri possono arrivare prima di uno da mostrare (dalla VUI), se lo dice.
    pub max_num_reorder_frames: Option<u32>,
    pub max_dec_frame_buffering: Option<u32>,
}

impl Sps {
    pub fn width(&self) -> u32 {
        self.width_mbs * 16 - self.crop[0] - self.crop[1]
    }

    pub fn height(&self) -> u32 {
        self.height_mbs * 16 - self.crop[2] - self.crop[3]
    }
}

fn skip_scaling_lists(b: &mut Bits, n: usize) -> Result<(), Error> {
    for i in 0..n {
        if b.flag()? {
            // Una matrice propria cambia la dequantizzazione: non la si fa.
            let size = if i < 6 { 16 } else { 64 };
            let (mut last, mut next) = (8i32, 8i32);
            for j in 0..size {
                if next != 0 {
                    next = (last + b.se()? + 256) % 256;
                    // "usa la matrice di partenza": 0 al primo passo.
                    if j == 0 && next == 0 {
                        break;
                    }
                }
                last = if next == 0 { last } else { next };
            }
            return Err(Error::Unsupported);
        }
    }
    Ok(())
}

fn hrd(b: &mut Bits) -> Result<(), Error> {
    let n = b.ue()? + 1;
    b.u(8)?;
    for _ in 0..n {
        b.ue()?;
        b.ue()?;
        b.flag()?;
    }
    b.u(20)?;
    Ok(())
}

pub fn sps(data: &[u8]) -> Result<Sps, Error> {
    let mut b = Bits::new(data);
    let mut s = Sps { profile: b.u(8)? as u8, ..Sps::default() };
    b.u(8)?;
    s.level = b.u(8)? as u8;
    s.id = b.ue()?;
    s.chroma_format = 1;
    if matches!(s.profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        s.chroma_format = b.ue()?;
        if s.chroma_format == 3 {
            b.flag()?;
        }
        // Solo 8 bit.
        if b.ue()? != 0 || b.ue()? != 0 {
            return Err(Error::Unsupported);
        }
        if b.flag()? {
            return Err(Error::Unsupported);
        }
        if b.flag()? {
            skip_scaling_lists(&mut b, if s.chroma_format != 3 { 8 } else { 12 })?;
        }
    }
    if s.chroma_format != 1 {
        return Err(Error::Unsupported);
    }
    s.log2_max_frame_num = b.ue()? + 4;
    s.poc_type = b.ue()?;
    match s.poc_type {
        0 => s.log2_max_poc_lsb = b.ue()? + 4,
        1 => {
            s.delta_pic_order_always_zero = b.flag()?;
            s.offset_for_non_ref_pic = b.se()?;
            s.offset_for_top_to_bottom_field = b.se()?;
            let n = b.ue()?;
            if n > 255 {
                return Err(Error::Broken);
            }
            for _ in 0..n {
                s.offset_for_ref_frame.push(b.se()?);
            }
        }
        2 => {}
        _ => return Err(Error::Broken),
    }
    s.max_num_ref_frames = b.ue()?;
    b.flag()?;
    s.width_mbs = b.ue()? + 1;
    s.height_mbs = b.ue()? + 1;
    // Solo quadri interi.
    if !b.flag()? {
        return Err(Error::Unsupported);
    }
    s.direct_8x8_inference = b.flag()?;
    if b.flag()? {
        // Unità di ritaglio per il 4:2:0: due pixel.
        for c in &mut s.crop {
            *c = b.ue()? * 2;
        }
    }
    if s.width_mbs > 256 || s.height_mbs > 256 || s.crop[0] + s.crop[1] >= s.width_mbs * 16 || s.crop[2] + s.crop[3] >= s.height_mbs * 16 {
        return Err(Error::Broken);
    }
    if b.flag()? {
        vui(&mut b, &mut s)?;
    }
    Ok(s)
}

fn vui(b: &mut Bits, s: &mut Sps) -> Result<(), Error> {
    if b.flag()? && b.u(8)? == 255 {
        b.u(32)?;
    }
    if b.flag()? {
        b.flag()?;
    }
    if b.flag()? {
        b.u(3)?;
        s.full_range = b.flag()?;
        if b.flag()? {
            // colour_primaries, transfer_characteristics, matrix_coefficients: 8 bit l'uno.
            s.bt709 = b.u(24)? & 0xFF == 1;
        }
    }
    if b.flag()? {
        b.ue()?;
        b.ue()?;
    }
    if b.flag()? {
        b.u(32)?;
        b.u(32)?;
        b.flag()?;
    }
    let nal = b.flag()?;
    if nal {
        hrd(b)?;
    }
    let vcl = b.flag()?;
    if vcl {
        hrd(b)?;
    }
    if nal || vcl {
        b.flag()?;
    }
    b.flag()?;
    if b.flag()? {
        b.flag()?;
        for _ in 0..4 {
            b.ue()?;
        }
        s.max_num_reorder_frames = Some(b.ue()?);
        s.max_dec_frame_buffering = Some(b.ue()?);
    }
    Ok(())
}

#[derive(Clone, Debug, Default)]
pub struct Pps {
    pub id: u32,
    pub sps: u32,
    pub cabac: bool,
    pub bottom_field_pic_order: bool,
    pub num_ref_idx_default: [u32; 2],
    pub weighted_pred: bool,
    pub weighted_bipred: u32,
    pub init_qp: i32,
    pub chroma_qp_offset: [i32; 2],
    pub deblocking_control: bool,
    pub constrained_intra: bool,
    pub redundant_pic_cnt: bool,
    /// Il macroblocco può scegliere la trasformata 8x8 (profilo High).
    pub transform_8x8: bool,
}

pub fn pps(data: &[u8]) -> Result<Pps, Error> {
    let mut b = Bits::new(data);
    let mut p = Pps { id: b.ue()?, sps: b.ue()?, cabac: b.flag()?, bottom_field_pic_order: b.flag()?, ..Pps::default() };
    if b.ue()? != 0 {
        return Err(Error::Unsupported);
    }
    p.num_ref_idx_default = [b.ue()? + 1, b.ue()? + 1];
    p.weighted_pred = b.flag()?;
    p.weighted_bipred = b.u(2)?;
    p.init_qp = 26 + b.se()?;
    b.se()?;
    let c = b.se()?;
    p.chroma_qp_offset = [c, c];
    p.deblocking_control = b.flag()?;
    p.constrained_intra = b.flag()?;
    p.redundant_pic_cnt = b.flag()?;
    if b.more() {
        p.transform_8x8 = b.flag()?;
        if b.flag()? {
            skip_scaling_lists(&mut b, if p.transform_8x8 { 8 } else { 6 })?;
        }
        p.chroma_qp_offset[1] = b.se()?;
    }
    if !p.cabac {
        return Err(Error::Unsupported);
    }
    Ok(p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    P,
    B,
    I,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Weight {
    pub luma: (i32, i32),
    pub chroma: [(i32, i32); 2],
}

#[derive(Clone, Debug)]
pub struct Header {
    pub first_mb: u32,
    pub kind: Kind,
    pub pps: u32,
    pub frame_num: u32,
    pub idr: bool,
    pub idr_pic_id: u32,
    pub poc_lsb: u32,
    pub delta_poc_bottom: i32,
    pub delta_poc: [i32; 2],
    pub direct_spatial: bool,
    pub num_ref_idx: [u32; 2],
    /// Le modifiche alle liste (7.3.3.1): (idc, valore).
    pub modification: [Vec<(u32, u32)>; 2],
    pub luma_log2_denom: u32,
    pub chroma_log2_denom: u32,
    /// Pesi espliciti, se ci sono.
    pub weights: Option<[Vec<Weight>; 2]>,
    pub nal_ref_idc: u32,
    pub long_term_reference: bool,
    /// Operazioni di marcatura (7.3.3.3): (operazione, a, b).
    pub mmco: Option<Vec<(u32, u32, u32)>>,
    pub cabac_init_idc: usize,
    pub qp: i32,
    pub disable_deblocking: u32,
    pub alpha_offset: i32,
    pub beta_offset: i32,
}

/// Legge l'intestazione e dice dove cominciano i dati della slice (in bit).
pub fn header(data: &[u8], nal_type: u8, nal_ref_idc: u32, sps_of: impl Fn(u32) -> Option<(Pps, Sps)>) -> Result<(Header, Pps, Sps, usize), Error> {
    let mut b = Bits::new(data);
    let first_mb = b.ue()?;
    let kind = match b.ue()? % 5 {
        0 => Kind::P,
        1 => Kind::B,
        2 => Kind::I,
        _ => return Err(Error::Unsupported),
    };
    let pps_id = b.ue()?;
    let (pps, sps) = sps_of(pps_id).ok_or(Error::Missing)?;
    let idr = nal_type == 5;
    let mut h = Header {
        first_mb,
        kind,
        pps: pps_id,
        frame_num: b.u(sps.log2_max_frame_num)?,
        idr,
        idr_pic_id: 0,
        poc_lsb: 0,
        delta_poc_bottom: 0,
        delta_poc: [0; 2],
        direct_spatial: false,
        num_ref_idx: pps.num_ref_idx_default,
        modification: [Vec::new(), Vec::new()],
        luma_log2_denom: 0,
        chroma_log2_denom: 0,
        weights: None,
        nal_ref_idc,
        long_term_reference: false,
        mmco: None,
        cabac_init_idc: 0,
        qp: 0,
        disable_deblocking: 0,
        alpha_offset: 0,
        beta_offset: 0,
    };
    if idr {
        h.idr_pic_id = b.ue()?;
    }
    if sps.poc_type == 0 {
        h.poc_lsb = b.u(sps.log2_max_poc_lsb)?;
        if pps.bottom_field_pic_order {
            h.delta_poc_bottom = b.se()?;
        }
    }
    if sps.poc_type == 1 && !sps.delta_pic_order_always_zero {
        h.delta_poc[0] = b.se()?;
        if pps.bottom_field_pic_order {
            h.delta_poc[1] = b.se()?;
        }
    }
    if pps.redundant_pic_cnt && b.ue()? != 0 {
        return Err(Error::Unsupported);
    }
    if kind == Kind::B {
        h.direct_spatial = b.flag()?;
    }
    if kind != Kind::I && b.flag()? {
        h.num_ref_idx[0] = b.ue()? + 1;
        if kind == Kind::B {
            h.num_ref_idx[1] = b.ue()? + 1;
        }
    }
    if kind != Kind::B {
        h.num_ref_idx[1] = 0;
    }
    if kind == Kind::I {
        h.num_ref_idx[0] = 0;
    }
    if h.num_ref_idx[0] > 32 || h.num_ref_idx[1] > 32 {
        return Err(Error::Broken);
    }
    for list in 0..(kind != Kind::I) as usize + (kind == Kind::B) as usize {
        if b.flag()? {
            loop {
                let idc = b.ue()?;
                if idc == 3 {
                    break;
                }
                if idc > 5 || h.modification[list].len() > 64 {
                    return Err(Error::Broken);
                }
                h.modification[list].push((idc, b.ue()?));
            }
        }
    }
    if (pps.weighted_pred && kind == Kind::P) || (pps.weighted_bipred == 1 && kind == Kind::B) {
        h.luma_log2_denom = b.ue()?;
        h.chroma_log2_denom = b.ue()?;
        if h.luma_log2_denom > 7 || h.chroma_log2_denom > 7 {
            return Err(Error::Broken);
        }
        let mut w: [Vec<Weight>; 2] = [Vec::new(), Vec::new()];
        for (list, w) in w.iter_mut().enumerate().take(1 + (kind == Kind::B) as usize) {
            for _ in 0..h.num_ref_idx[list] {
                let mut x = Weight { luma: (1 << h.luma_log2_denom, 0), chroma: [(1 << h.chroma_log2_denom, 0); 2] };
                if b.flag()? {
                    x.luma = (b.se()?, b.se()?);
                }
                if b.flag()? {
                    for c in &mut x.chroma {
                        *c = (b.se()?, b.se()?);
                    }
                }
                w.push(x);
            }
        }
        h.weights = Some(w);
    }
    if nal_ref_idc != 0 {
        if idr {
            b.flag()?;
            h.long_term_reference = b.flag()?;
        } else if b.flag()? {
            let mut ops = Vec::new();
            loop {
                let op = b.ue()?;
                if op == 0 {
                    break;
                }
                if op > 6 || ops.len() > 64 {
                    return Err(Error::Broken);
                }
                let a = if matches!(op, 1..=4 | 6) { b.ue()? } else { 0 };
                let c = if op == 3 { b.ue()? } else { 0 };
                ops.push((op, a, c));
            }
            h.mmco = Some(ops);
        }
    }
    if kind != Kind::I {
        h.cabac_init_idc = b.ue()? as usize;
        if h.cabac_init_idc > 2 {
            return Err(Error::Broken);
        }
    }
    h.qp = pps.init_qp + b.se()?;
    if !(0..=51).contains(&h.qp) {
        return Err(Error::Broken);
    }
    if pps.deblocking_control {
        h.disable_deblocking = b.ue()?;
        if h.disable_deblocking != 1 {
            h.alpha_offset = b.se()? * 2;
            h.beta_offset = b.se()? * 2;
        }
    }
    let at = b.pos();
    Ok((h, pps, sps, at))
}
