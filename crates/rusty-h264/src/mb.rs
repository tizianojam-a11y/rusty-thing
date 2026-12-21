//! Ciò che si sa di ogni macroblocco, per i vicini (CABAC, vettori, filtro) e per i quadri che verranno (diretto).

/// Le informazioni di un macroblocco dell'immagine in costruzione. Blocchi 4x4 in ordine di riga (`4 * y + x`).
///
/// I campi grandi stanno in testa, allineati a 16 byte, per azzerarli coi vettori: prima quelli a zero, poi quelli a -1.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct Mb {
    pub mv: [[[i16; 2]; 16]; 2],
    /// Il quadro di riferimento per blocco 8x8 (il suo numero), `u32::MAX` se nessuno.
    pub refid: [[u32; 4]; 2],
    pub modes: [i8; 16],
    /// Indice di riferimento per blocco 8x8; -1 se la lista non si usa.
    pub refi: [[i8; 4]; 2],
    /// Numero della slice, unico nel flusso: quelle dell'immagine in corso sono oltre `Picture::base`; un numero più
    /// piccolo vuol dire non ancora decodificato (la memoria viene da un quadro di prima).
    pub slice: u32,
    /// coded_block_flag: luma 0..15 (in ordine di riga), Cb 16..19, Cr 20..23, DC luma 24, DC Cb 25, DC Cr 26.
    pub cbf: u32,
    /// 0 inter, 1 Intra_4x4, 2 Intra_16x16, 3 I_PCM.
    pub intra: u8,
    pub skip: bool,
    /// B_Skip o B_Direct_16x16.
    pub direct16: bool,
    /// Luma nei 4 bit bassi, croma (0, 1, 2) sopra.
    pub cbp: u8,
    pub qp: i8,
    pub qpc: [i8; 2],
    pub chroma_mode: u8,
    /// Per blocco 8x8, se la lista è usata con indice e vettore scritti (non diretto).
    pub explicit: [u8; 2],
    /// La luma va a blocchi 8x8 (`transform_size_8x8_flag`).
    pub t8: bool,
    /// Un moto solo per tutto il macroblocco. Lo scrive il filtro dei bordi quando ci passa.
    pub one: bool,
}

const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Mb, mv) == 0 && offset_of!(Mb, refid) == 128);
    assert!(offset_of!(Mb, modes) == 160 && offset_of!(Mb, refi) == 176 && offset_of!(Mb, slice) == 184 && offset_of!(Mb, cbf) == 188);
};

impl Mb {
    /// Come `Mb { slice, ..Mb::default() }`, ma sul posto: senza costruirlo sulla pila e copiarlo (le copie erano il 10%
    /// del tempo sulla scheda). Il pattern elenca tutti i campi: uno nuovo non si dimentica.
    pub fn reset(&mut self, slice: u32) {
        let at = (&raw mut *self).cast::<u8>();
        // SAFETY: i primi 192 byte sono i campi da `mv` a `cbf` (qui sopra), tutti di interi: zero e tutti uni valgono.
        // `slice` e `cbf`, in fondo, si scrivono qui sotto.
        unsafe {
            crate::edges::fill::<8>(at, false);
            crate::edges::fill::<4>(at.add(128), true);
        }
        let Mb { mv: _, refid: _, modes: _, refi: _, slice: s, cbf, intra, skip, direct16, cbp, qp, qpc, chroma_mode, explicit, t8, one } = self;
        *s = slice;
        *cbf = 0;
        *intra = 0;
        *skip = false;
        *direct16 = false;
        *cbp = 0;
        *qp = 0;
        *qpc = [0; 2];
        *chroma_mode = 0;
        *explicit = [0; 2];
        *t8 = false;
        *one = false;
    }
}

impl Default for Mb {
    fn default() -> Self {
        Self {
            mv: [[[0; 2]; 16]; 2],
            refid: [[u32::MAX; 4]; 2],
            modes: [-1; 16],
            refi: [[-1; 4]; 2],
            slice: 0,
            cbf: 0,
            intra: 0,
            skip: false,
            direct16: false,
            cbp: 0,
            qp: 0,
            qpc: [0; 2],
            chroma_mode: 0,
            explicit: [0; 2],
            t8: false,
            one: false,
        }
    }
}

#[cfg(test)]
mod tests {
    /// Il reset sul posto dà il valore di partenza, qualunque cosa ci fosse.
    #[test]
    fn come_nuovo() {
        // SAFETY: tutti i campi sono interi o `bool`, e 1 vale per tutti.
        let mut m: super::Mb = unsafe { core::mem::transmute([1u8; size_of::<super::Mb>()]) };
        m.reset(7);
        let n = super::Mb { slice: 7, ..Default::default() };
        assert_eq!((m.mv, m.refid, m.modes, m.refi, m.slice, m.cbf), (n.mv, n.refid, n.modes, n.refi, 7, 0));
        assert_eq!((m.intra, m.skip, m.direct16, m.cbp, m.qp, m.qpc, m.chroma_mode, m.explicit, m.t8, m.one), (0, false, false, 0, 0, [0; 2], 0, [0; 2], false, false));
    }
}
