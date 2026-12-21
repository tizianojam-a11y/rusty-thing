//! Il motore aritmetico del CABAC (9.3.1.2 e 9.3.3.2) e i contesti (9.3.1.1). Le tabelle vengono dalla norma: Tabella
//! 9-44 (`RANGE_LPS`), 9-45 (`NEXT_LPS`; dopo un MPS lo stato sale di uno fino a 62) e 9-12..9-23 ([`crate::init`]).

use crate::Error;
use crate::init::INIT;

#[rustfmt::skip]
static RANGE_LPS: [[u8; 4]; 64] = [
    [128, 176, 208, 240], [128, 167, 197, 227], [128, 158, 187, 216], [123, 150, 178, 205], [116, 142, 169, 195],
    [111, 135, 160, 185], [105, 128, 152, 175], [100, 122, 144, 166], [95, 116, 137, 158], [90, 110, 130, 150],
    [85, 104, 123, 142], [81, 99, 117, 135], [77, 94, 111, 128], [73, 89, 105, 122], [69, 85, 100, 116],
    [66, 80, 95, 110], [62, 76, 90, 104], [59, 72, 86, 99], [56, 69, 81, 94], [53, 65, 77, 89], [51, 62, 73, 85],
    [48, 59, 69, 80], [46, 56, 66, 76], [43, 53, 63, 72], [41, 50, 59, 69], [39, 48, 56, 65], [37, 45, 54, 62],
    [35, 43, 51, 59], [33, 41, 48, 56], [32, 39, 46, 53], [30, 37, 43, 50], [29, 35, 41, 48], [27, 33, 39, 45],
    [26, 31, 37, 43], [24, 30, 35, 41], [23, 28, 33, 39], [22, 27, 32, 37], [21, 26, 30, 35], [20, 24, 29, 33],
    [19, 23, 27, 31], [18, 22, 26, 30], [17, 21, 25, 28], [16, 20, 23, 27], [15, 19, 22, 25], [14, 18, 21, 24],
    [14, 17, 20, 23], [13, 16, 19, 22], [12, 15, 18, 21], [12, 14, 17, 20], [11, 14, 16, 19], [11, 13, 15, 18],
    [10, 12, 15, 17], [10, 12, 14, 16], [9, 11, 13, 15], [9, 11, 12, 14], [8, 10, 12, 14], [8, 9, 11, 13],
    [7, 9, 11, 12], [7, 9, 10, 12], [7, 8, 10, 11], [6, 8, 9, 11], [6, 7, 9, 10], [6, 7, 8, 9], [2, 2, 2, 2],
];

#[rustfmt::skip]
static NEXT_LPS: [u8; 64] = [
    0, 0, 1, 2, 2, 4, 4, 5, 6, 7, 8, 9, 9, 11, 11, 12, 13, 13, 15, 15, 16, 16, 18, 18, 19, 19, 21, 21, 22, 22, 23, 24,
    24, 25, 26, 26, 27, 27, 28, 29, 29, 30, 30, 30, 31, 32, 32, 33, 33, 33, 34, 34, 35, 35, 35, 36, 36, 36, 37, 37, 37,
    38, 38, 63,
];

/// Quanti contesti si usano: da `mb_type` ai livelli dei blocchi 8x8.
pub const CONTEXTS: usize = 436;

pub struct Cabac<'a> {
    data: &'a [u8],
    /// Il prossimo byte da leggere.
    at: usize,
    range: u32,
    /// L'offset con `bits` bit in più già letti in fondo.
    offset: u32,
    bits: u32,
    cache: u32,
    /// (pStateIdx << 1) | valMPS.
    ctx: [u8; CONTEXTS],
}

impl<'a> Cabac<'a> {
    /// Comincia ai dati della slice (`data[at..]`, già allineati al byte), con i contesti per `kind` (0 per le slice I,
    /// altrimenti `cabac_init_idc + 1`) e il QP della slice.
    pub fn new(data: &'a [u8], at: usize, table: usize, qp: i32) -> Result<Self, Error> {
        let mut c = Self { data, at, range: 510, offset: 0, bits: 0, cache: 0, ctx: [0; CONTEXTS] };
        let q = qp.clamp(0, 51);
        for (ctx, init) in c.ctx.iter_mut().zip(INIT.iter()) {
            let (m, n) = init[table];
            let pre = (((m as i32 * q) >> 4) + n as i32).clamp(1, 126);
            *ctx = if pre <= 63 { ((63 - pre) << 1) as u8 } else { (((pre - 64) << 1) | 1) as u8 };
        }
        c.start()?;
        Ok(c)
    }

    /// 9.3.1.2: dal byte `at`.
    fn start(&mut self) -> Result<(), Error> {
        self.range = 510;
        self.offset = 0;
        self.bits = 0;
        for _ in 0..9 {
            self.offset = self.offset << 1 | self.bit();
        }
        if self.offset >= 510 {
            return Err(Error::Broken);
        }
        Ok(())
    }

    #[inline(always)]
    fn bit(&mut self) -> u32 {
        if self.bits == 0 {
            // Oltre la fine si leggono zeri: un flusso rotto si ferma da solo coi controlli di chi chiama.
            self.cache = self.data.get(self.at).copied().unwrap_or(0) as u32;
            self.at += 1;
            self.bits = 8;
        }
        self.bits -= 1;
        (self.cache >> self.bits) & 1
    }

    /// DecodeDecision (9.3.3.2.1).
    #[inline]
    pub fn decision(&mut self, i: usize) -> u32 {
        let s = self.ctx[i];
        let (state, mps) = ((s >> 1) as usize, (s & 1) as u32);
        let lps = RANGE_LPS[state][((self.range >> 6) & 3) as usize] as u32;
        self.range -= lps;
        let bin;
        if self.offset >= self.range {
            bin = mps ^ 1;
            self.offset -= self.range;
            self.range = lps;
            let flip = if state == 0 { 1 } else { 0 };
            self.ctx[i] = (NEXT_LPS[state] << 1) | (mps ^ flip) as u8;
        } else {
            bin = mps;
            self.ctx[i] = ((if state < 62 { state + 1 } else { state }) as u8) << 1 | mps as u8;
        }
        while self.range < 256 {
            self.range <<= 1;
            self.offset = self.offset << 1 | self.bit();
        }
        bin
    }

    /// DecodeBypass (9.3.3.2.3).
    #[inline]
    pub fn bypass(&mut self) -> u32 {
        self.offset = self.offset << 1 | self.bit();
        if self.offset >= self.range {
            self.offset -= self.range;
            1
        } else {
            0
        }
    }

    /// DecodeTerminate (9.3.3.2.4).
    pub fn terminate(&mut self) -> u32 {
        self.range -= 2;
        if self.offset >= self.range {
            1
        } else {
            while self.range < 256 {
                self.range <<= 1;
                self.offset = self.offset << 1 | self.bit();
            }
            0
        }
    }

    /// Dopo il bin di I_PCM (terminato con 1): l'ultimo bit entrato nell'offset è l'ultimo letto (9.3.3.2.4), poi gli
    /// zeri fino al byte intero e i campioni grezzi; poi il motore riparte (9.3.1.2).
    pub fn pcm(&mut self, out: &mut [u8]) -> Result<(), Error> {
        // I bit non usati dell'ultimo byte letto sono l'allineamento.
        let p = self.at;
        let raw = self.data.get(p..p + out.len()).ok_or(Error::Short)?;
        out.copy_from_slice(raw);
        self.at = p + out.len();
        self.start()
    }
}
