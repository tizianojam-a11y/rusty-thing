//! Ciò che si sa di ogni macroblocco, per i vicini (CABAC, vettori, filtro) e per i quadri che verranno (diretto).

/// Le informazioni di un macroblocco dell'immagine in costruzione. Blocchi 4x4 in ordine di riga (`4 * y + x`).
#[derive(Clone, Copy)]
pub struct Mb {
    /// Numero della slice, unico nel flusso: quelle dell'immagine in corso sono oltre `Picture::base`; un numero più
    /// piccolo vuol dire non ancora decodificato (la memoria viene da un quadro di prima).
    pub slice: u32,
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
    pub modes: [i8; 16],
    /// coded_block_flag: luma 0..15 (in ordine di riga), Cb 16..19, Cr 20..23, DC luma 24, DC Cb 25, DC Cr 26.
    pub cbf: u32,
    pub mv: [[[i16; 2]; 16]; 2],
    /// Indice di riferimento per blocco 8x8; -1 se la lista non si usa.
    pub refi: [[i8; 4]; 2],
    /// Il quadro di riferimento per blocco 8x8 (il suo numero), `u32::MAX` se nessuno.
    pub refid: [[u32; 4]; 2],
    pub mvd: [[[u8; 2]; 16]; 2],
    /// Per blocco 8x8, se la lista è usata con indice e vettore scritti (non diretto).
    pub explicit: [u8; 2],
    /// Un moto solo per tutto il macroblocco. Lo scrive il filtro dei bordi quando ci passa.
    pub one: bool,
}

impl Mb {
    /// Come `Mb { slice, ..Mb::default() }`, ma sul posto: senza costruirlo sulla pila e copiarlo (le copie erano il 10%
    /// del tempo sulla scheda). Il pattern elenca tutti i campi: uno nuovo non si dimentica.
    pub fn reset(&mut self, slice: u32) {
        let Mb { slice: s, intra, skip, direct16, cbp, qp, qpc, chroma_mode, modes, cbf, mv, refi, refid, mvd, explicit, one } = self;
        *s = slice;
        *intra = 0;
        *skip = false;
        *direct16 = false;
        *cbp = 0;
        *qp = 0;
        *qpc = [0; 2];
        *chroma_mode = 0;
        *modes = [-1; 16];
        *cbf = 0;
        *mv = [[[0; 2]; 16]; 2];
        *refi = [[-1; 4]; 2];
        *refid = [[u32::MAX; 4]; 2];
        *mvd = [[[0; 2]; 16]; 2];
        *explicit = [0; 2];
        *one = false;
    }
}

impl Default for Mb {
    fn default() -> Self {
        Self {
            slice: 0,
            intra: 0,
            skip: false,
            direct16: false,
            cbp: 0,
            qp: 0,
            qpc: [0; 2],
            chroma_mode: 0,
            modes: [-1; 16],
            cbf: 0,
            mv: [[[0; 2]; 16]; 2],
            refi: [[-1; 4]; 2],
            refid: [[u32::MAX; 4]; 2],
            mvd: [[[0; 2]; 16]; 2],
            explicit: [0; 2],
            one: false,
        }
    }
}

