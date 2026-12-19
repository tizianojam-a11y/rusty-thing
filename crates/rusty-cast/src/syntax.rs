//! Le intestazioni H.264 che scriviamo noi (ITU-T H.264, §7.3): il chip produce solo i dati delle fette (manuale del P4,
//! §37.7.1, passo 2f).
//!
//! Scelte per la latenza più bassa e per il codificatore del chip (Baseline vincolato, livello 4.1, CAVLC):
//! - un solo quadro di riferimento, nessun riordino: ogni quadro si mostra appena arriva;
//! - l'ordine di presentazione è quello di decodifica (`pic_order_cnt_type` 2), quindi niente contatori nelle fette;
//! - deblocco sempre come dice il chip, senza campi nelle fette;
//! - `frame_num` su 4 bit: il ricevitore vede subito un quadro mancante.

/// Scrive bit dal più alto, come vuole lo standard.
pub struct Bits<'a> {
    out: &'a mut [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(out: &'a mut [u8]) -> Self {
        Bits { out, at: 0 }
    }

    pub fn len(&self) -> usize {
        self.at
    }

    pub fn is_empty(&self) -> bool {
        self.at == 0
    }

    /// `n` bit di `v`, il più alto per primo (`u(n)`).
    pub fn u(&mut self, n: u32, v: u32) {
        for i in (0..n).rev() {
            let byte = self.at / 8;
            if self.at.is_multiple_of(8) {
                self.out[byte] = 0;
            }
            self.out[byte] |= ((v >> i & 1) as u8) << (7 - self.at % 8);
            self.at += 1;
        }
    }

    /// Exp-Golomb senza segno (`ue(v)`, §9.1).
    pub fn ue(&mut self, v: u32) {
        let code = v as u64 + 1;
        let bits = 64 - code.leading_zeros();
        self.u(bits - 1, 0);
        // Al più 33 bit: in due pezzi.
        self.u(1, 1);
        let rest = bits - 1;
        if rest > 16 {
            self.u(rest - 16, (code >> 16) as u32 & ((1 << (rest - 16)) - 1));
            self.u(16, code as u32 & 0xffff);
        } else {
            self.u(rest, code as u32 & ((1 << rest) - 1));
        }
    }

    /// Exp-Golomb con segno (`se(v)`): 1 → 1, -1 → 2, 2 → 3…
    pub fn se(&mut self, v: i32) {
        self.ue(if v > 0 { 2 * v as u32 - 1 } else { 2 * v.unsigned_abs() });
    }

    /// Chiude con `rbsp_trailing_bits`: un 1 e gli zeri fino al byte. Ritorna i byte.
    pub fn trailing(mut self) -> usize {
        self.u(1, 1);
        while !self.at.is_multiple_of(8) {
            self.u(1, 0);
        }
        self.at / 8
    }
}

/// Un'unità NAL col codice d'inizio `00 00 00 01`: aggiunge i byte anti-emulazione (§7.4.1). Ritorna i byte scritti.
pub fn nal(header: u8, rbsp: &[u8], out: &mut [u8]) -> usize {
    out[..5].copy_from_slice(&[0, 0, 0, 1, header]);
    let mut n = 5;
    let mut zeros = 0;
    for &b in rbsp {
        if zeros >= 2 && b <= 3 {
            out[n] = 3;
            n += 1;
            zeros = 0;
        }
        out[n] = b;
        n += 1;
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    n
}

/// Intestazioni NAL: importanza 3 (riferimento), e il tipo.
pub const NAL_SLICE: u8 = 0x61;
pub const NAL_IDR: u8 = 0x65;
pub const NAL_SPS: u8 = 0x67;
pub const NAL_PPS: u8 = 0x68;

/// Le misure in macroblocchi di un quadro, e le righe da tagliare in fondo (1024 × 600 → 64 × 38, 8 righe).
#[derive(Clone, Copy)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
}

impl Shape {
    pub fn blocks(self) -> (u32, u32) {
        (self.width.div_ceil(16), self.height.div_ceil(16))
    }
}

/// Il set di parametri della sequenza (§7.3.2.1.1), unità NAL completa.
pub fn sps(shape: Shape, out: &mut [u8]) -> usize {
    let (w, h) = shape.blocks();
    let mut rbsp = [0u8; 32];
    let mut b = Bits::new(&mut rbsp);
    b.u(8, 66); // Baseline
    b.u(8, 0b1100_0000); // vincolato: constraint_set0 e set1
    b.u(8, 41); // livello 4.1, quello del chip
    b.ue(0); // seq_parameter_set_id
    b.ue(0); // log2_max_frame_num_minus4: frame_num su 4 bit
    b.ue(2); // pic_order_cnt_type: l'ordine è quello di decodifica
    b.ue(1); // max_num_ref_frames
    b.u(1, 0); // gaps_in_frame_num_value_allowed_flag
    b.ue(w - 1);
    b.ue(h - 1);
    b.u(1, 1); // frame_mbs_only_flag
    b.u(1, 1); // direct_8x8_inference_flag
    let (right, bottom) = (w * 16 - shape.width, h * 16 - shape.height);
    b.u(1, (right | bottom != 0) as u32);
    if right | bottom != 0 {
        // In 4:2:0 il taglio si conta a coppie di pixel (§7.4.2.1.1, CropUnitX e CropUnitY = 2).
        b.ue(0);
        b.ue(right / 2);
        b.ue(0);
        b.ue(bottom / 2);
    }
    b.u(1, 0); // vui_parameters_present_flag
    let n = b.trailing();
    nal(NAL_SPS, &rbsp[..n], out)
}

/// Il set di parametri delle immagini (§7.3.2.2), unità NAL completa. `qp` è il QP iniziale delle fette.
pub fn pps(qp: u8, out: &mut [u8]) -> usize {
    let mut rbsp = [0u8; 16];
    let mut b = Bits::new(&mut rbsp);
    b.ue(0); // pic_parameter_set_id
    b.ue(0); // seq_parameter_set_id
    b.u(1, 0); // CAVLC
    b.u(1, 0); // bottom_field_pic_order_in_frame_present_flag
    b.ue(0); // num_slice_groups_minus1
    b.ue(0); // num_ref_idx_l0_default_active_minus1
    b.ue(0); // num_ref_idx_l1_default_active_minus1
    b.u(1, 0); // weighted_pred_flag
    b.u(2, 0); // weighted_bipred_idc
    b.se(qp as i32 - 26); // pic_init_qp_minus26
    b.se(0); // pic_init_qs_minus26
    b.se(0); // chroma_qp_index_offset
    b.u(1, 0); // deblocking_filter_control_present_flag: deblocco come lo fa il chip
    b.u(1, 0); // constrained_intra_pred_flag
    b.u(1, 0); // redundant_pic_cnt_present_flag
    let n = b.trailing();
    nal(NAL_PPS, &rbsp[..n], out)
}

/// L'intestazione di una fetta che copre tutto il quadro (§7.3.3), senza l'intestazione NAL: bit allineati in alto in un
/// `u64`, e quanti sono. È quello che va nei registri `H264_SLICE_*`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SliceHeader {
    pub bits: u64,
    pub len: u32,
}

/// `idr` per un quadro chiave (allora `id` è `idr_pic_id`), altrimenti un quadro P. `frame` è `frame_num`, da 0 a 15.
/// `qp_delta` è la differenza fra il QP del quadro e quello del PPS.
pub fn slice_header(idr: bool, frame: u8, id: u16, qp_delta: i8) -> SliceHeader {
    let mut raw = [0u8; 16];
    let mut b = Bits::new(&mut raw);
    b.ue(0); // first_mb_in_slice
    b.ue(if idr { 7 } else { 5 }); // tutte le fette del quadro sono I, o P
    b.ue(0); // pic_parameter_set_id
    b.u(4, frame as u32 & 15);
    if idr {
        b.ue(id as u32);
        b.u(1, 0); // no_output_of_prior_pics_flag
        b.u(1, 0); // long_term_reference_flag
    } else {
        b.u(1, 0); // num_ref_idx_active_override_flag
        b.u(1, 0); // ref_pic_list_modification_flag_l0
        b.u(1, 0); // adaptive_ref_pic_marking_mode_flag: si scorre, un riferimento solo
    }
    b.se(qp_delta as i32);
    let len = b.len() as u32;
    assert!(len <= 64);
    let mut bits = 0u64;
    for (i, byte) in raw[..8].iter().enumerate() {
        bits |= (*byte as u64) << (56 - 8 * i);
    }
    SliceHeader { bits: bits & (!0u64 << (64 - len)), len }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Legge exp-Golomb, per controllare chi scrive.
    struct Read<'a>(&'a [u8], usize);
    impl Read<'_> {
        fn u(&mut self, n: u32) -> u32 {
            let mut v = 0;
            for _ in 0..n {
                v = v << 1 | (self.0[self.1 / 8] >> (7 - self.1 % 8) & 1) as u32;
                self.1 += 1;
            }
            v
        }
        fn ue(&mut self) -> u32 {
            let mut zeros = 0;
            while self.u(1) == 0 {
                zeros += 1;
            }
            (1 << zeros) - 1 + self.u(zeros)
        }
        fn se(&mut self) -> i32 {
            let k = self.ue() as i32;
            if k % 2 == 1 { (k + 1) / 2 } else { -k / 2 }
        }
    }

    #[test]
    fn exp_golomb_come_nello_standard() {
        let mut raw = [0u8; 8];
        let mut b = Bits::new(&mut raw);
        for v in [0, 1, 2, 3, 7] {
            b.ue(v);
        }
        // 1 010 011 00100 0001000 (tabella 9-2), poi l'1 di chiusura al bit 19
        assert_eq!(b.trailing(), 3);
        assert_eq!(&raw[..3], &[0b1010_0110, 0b0100_0001, 0b0001_0000]);
        let mut raw = [0u8; 16];
        let mut b = Bits::new(&mut raw);
        let values = [0, 1, -1, 25, -25, 100_000];
        for v in values {
            b.se(v);
        }
        b.ue(u32::MAX - 1);
        let mut r = Read(&raw, 0);
        for v in values {
            assert_eq!(r.se(), v);
        }
        assert_eq!(r.ue(), u32::MAX - 1);
    }

    #[test]
    fn gli_zeri_di_fila_prendono_il_byte_anti_emulazione() {
        let mut out = [0u8; 24];
        let n = nal(0x65, &[0, 0, 1, 0, 0, 0, 0, 0, 4], &mut out);
        assert_eq!(&out[..n], &[0, 0, 0, 1, 0x65, 0, 0, 3, 1, 0, 0, 3, 0, 0, 3, 0, 4]);
    }

    #[test]
    fn lo_schermo_del_tablet_nei_parametri() {
        let mut out = [0u8; 40];
        let n = sps(Shape { width: 1024, height: 600 }, &mut out);
        assert_eq!(&out[..8], &[0, 0, 0, 1, NAL_SPS, 66, 0xc0, 41]);
        let mut r = Read(&out[8..n], 0);
        assert_eq!([r.ue(), r.ue(), r.ue(), r.ue(), r.u(1)], [0, 0, 2, 1, 0]);
        assert_eq!([r.ue(), r.ue()], [63, 37], "64 × 38 macroblocchi");
        assert_eq!([r.u(1), r.u(1), r.u(1)], [1, 1, 1]);
        assert_eq!([r.ue(), r.ue(), r.ue(), r.ue()], [0, 0, 0, 4], "8 righe tagliate in fondo");
        assert_eq!(r.u(1), 0);

        let n = pps(30, &mut out);
        let mut r = Read(&out[5..n], 0);
        assert_eq!([r.ue(), r.ue(), r.u(1), r.u(1), r.ue(), r.ue(), r.ue(), r.u(1), r.u(2)], [0; 9]);
        assert_eq!([r.se(), r.se(), r.se()], [4, 0, 0]);
    }

    #[test]
    #[allow(clippy::unusual_byte_groupings, reason = "i gruppi sono i campi dell'intestazione")]
    fn l_intestazione_della_fetta_sta_nei_registri() {
        let h = slice_header(true, 0, 0, 0);
        // 1 0001000 1 0000 1 0 0 1
        assert_eq!(h.len, 1 + 7 + 1 + 4 + 1 + 2 + 1);
        assert_eq!(h.bits >> (64 - h.len), 0b1_0001000_1_0000_1_00_1);
        let p = slice_header(false, 9, 0, -3);
        let raw = p.bits.to_be_bytes();
        let mut r = Read(&raw, 0);
        assert_eq!([r.ue(), r.ue(), r.ue(), r.u(4), r.u(1), r.u(1), r.u(1)], [0, 5, 0, 9, 0, 0, 0]);
        assert_eq!(r.se(), -3);
        assert_eq!(r.1 as u32, p.len);
    }
}
