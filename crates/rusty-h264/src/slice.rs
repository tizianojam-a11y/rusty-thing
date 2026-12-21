//! Una slice col CABAC: macroblocchi (7.3.4, 7.3.5), contesti dai vicini (9.3.3.1), vettori (8.4.1), ricostruzione.

use alloc::vec::Vec;

use crate::Error;
use crate::cabac::Cabac;
use crate::inter::{self, Mix, Plane};
use crate::mb::Mb;
use crate::params::{Header, Kind, Pps, Sps};
use crate::recon::{self, Near};
use crate::tables::{BLK_XY, LAST8, NORM, NORM8, SIG8, ZIGZAG, ZIGZAG8, qpc};

/// Un quadro decodificato, come riferimento.
pub struct Frame {
    pub planes: [Plane; 3],
    pub poc: i32,
    pub id: u32,
    pub long_term: bool,
    /// I macroblocchi, per il modo diretto delle immagini dopo.
    pub col: Vec<Mb>,
    /// Lo stesso quadro nel formato del PPA, se il decodificatore lo prepara ([`crate::Decoder::packed`]).
    pub packed: Option<crate::packed::Packed>,
    /// Non decodificato ([`crate::Job::skip`]): il contenuto non vale niente, conta solo il posto nell'ordine.
    pub dropped: bool,
    /// Quanto è finito, se un altro filo lo sta ancora decodificando.
    pub rows: crate::relay::Rows,
}

/// L'immagine in costruzione.
pub struct Picture {
    pub planes: [Plane; 3],
    pub mbs: Vec<Mb>,
    pub w: usize,
    pub h: usize,
    pub poc: i32,
    /// Le slice di questa immagine hanno numeri da `base + 1`.
    pub base: u32,
    /// Per slice (dal numero 1): disable_deblocking_filter_idc, FilterOffsetA, FilterOffsetB.
    pub filter: Vec<(u32, i32, i32)>,
    /// Dove il filtro dei bordi copia i punti finiti nel formato del PPA.
    pub packed: Option<crate::packed::Packed>,
    /// File di macroblocchi già filtrate, e coppie di righe già copiate nel formato del PPA.
    pub filtered: usize,
    pub copied: usize,
    /// Senza il filtro dei bordi: vedi [`crate::Job::light`].
    pub light: bool,
}

const PCM: u8 = 3;

/// Forma e liste delle partizioni: (x, y, larghezza, altezza) in blocchi 4x4, liste usate (bit 0: L0, bit 1: L1; 0:
/// diretto).
#[derive(Clone, Copy)]
struct Part {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    pred: u8,
}

/// Tipo B da 4 a 21 (Tabella 7-14): coppie di liste.
const B_PAIRS: [(u8, u8); 9] = [(1, 1), (2, 2), (1, 2), (2, 1), (1, 3), (2, 3), (3, 1), (3, 2), (3, 3)];
/// Sottotipi B (Tabella 7-18): liste e forma (larghezza, altezza in blocchi 4x4).
const B_SUB: [(u8, usize, usize); 13] =
    [(0, 2, 2), (1, 2, 2), (2, 2, 2), (3, 2, 2), (1, 2, 1), (1, 1, 2), (2, 2, 1), (2, 1, 2), (3, 2, 1), (3, 1, 2), (1, 1, 1), (2, 1, 1), (3, 1, 1)];
const P_SUB: [(usize, usize); 4] = [(2, 2), (2, 1), (1, 2), (1, 1)];

/// I coefficienti di un blocco 4x4.
#[repr(C, align(16))]
struct Coef([i32; 16]);

impl Coef {
    #[inline(always)]
    fn clear(&mut self) {
        // SAFETY: 64 byte allineati a 16, e lo zero è un `i32`.
        unsafe { crate::edges::fill::<4>((&raw mut self.0).cast(), false) };
    }
}

/// Le differenze dei vettori di un macroblocco, per lista e blocco: servono solo a scegliere i contesti dei vicini a sinistra e
/// sopra, nella stessa slice.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Diffs([[[u8; 2]; 16]; 2]);

fn median(a: i16, b: i16, c: i16) -> i16 {
    a.max(b).min(a.min(b).max(c))
}

pub struct Slice<'a, 'b> {
    h: &'a Header,
    pps: &'a Pps,
    sps: &'a Sps,
    refs: [&'a [&'b Frame]; 2],
    pic: &'a mut Picture,
    c: Cabac<'a>,
    id: u32,
    cur: usize,
    /// Le differenze di due file di macroblocchi, quella in corso e quella sopra. Stavano nei macroblocchi di ogni quadro:
    /// 64 byte l'uno, tenuti per niente (a 854x480, 100 KB a quadro).
    diffs: Vec<Diffs>,
    /// Il primo macroblocco della coppia di file (pari e dispari) in corso.
    pair: usize,
    mx: i32,
    my: i32,
    qp: i32,
    last_dqp: bool,
    /// I blocchi 4x4 del macroblocco corrente già fatti (per i vicini in alto a destra).
    done: u16,
    /// Diretto spaziale del macroblocco: indici e vettori, se già calcolati.
    spatial: Option<([i8; 2], [[i16; 2]; 2])>,
    coef: [Coef; 16],
    dc: [i32; 16],
    cdc: [[i32; 4]; 2],
    cac: [[Coef; 4]; 2],
    /// Quali blocchi hanno coefficienti: `coef` (bit `r`), `cac` (bit `cc * 4 + b`), `cdc` (bit `cc`). Le tabelle valgono
    /// solo dove il bit è acceso: così non si azzerano a ogni macroblocco (memset era il 6% sulla scheda).
    nz: u16,
    /// Fra questi, i blocchi della luma col solo coefficiente DC.
    only: u16,
    cnz: u8,
    cdcnz: u8,
    /// Nei macroblocchi a blocchi 8x8 `nz` e `only` hanno un bit per blocco 8x8, e il blocco `k` sta in `coef[4 * k..]`: qui
    /// quali righe non sono tutte zero.
    rows8: [u8; 4],
    /// Le due predizioni di un blocco prima di mescolarle, e la memoria di lavoro: vivono quanto la slice, così non si
    /// azzerano a ogni blocco.
    bufs: [inter::Buf; 2],
    scratch: inter::Scratch,
    /// I pesi dell'ultima coppia di riferimenti (vedi [`Slice::weights`]).
    mix: (Option<[i8; 2]>, [Mix; 3]),
    /// Che cosa fare mentre si aspettano le righe di un riferimento ancora in lavorazione ([`crate::relay`]).
    pub idle: fn(),
}

/// I livelli di un blocco (7.3.5.3.3, 9.3.3.1.3): `put` riceve posto nella lista e valore di quelli non nulli, dall'ultimo.
/// Torna un bit per posto. Vanno dritti dove servono: passare da una lista azzerata, riordinata e poi scalata costava
/// quattro giri sui 16 posti, e in un blocco i livelli sono pochi.
fn levels(c: &mut Cabac, cat: usize, max: usize, mut put: impl FnMut(usize, i32)) -> u32 {
    let sig = 105 + [0, 15, 29, 44, 47][cat];
    let last = 166 + [0, 15, 29, 44, 47][cat];
    let abs = 227 + [0, 10, 20, 30, 39][cat];
    let mut flags = 0u32;
    let mut n = max;
    let mut i = 0;
    while i + 1 < n {
        let inc = if cat == 3 { i.min(2) } else { i };
        if c.decision(sig + inc) == 1 {
            flags |= 1 << i;
            if c.decision(last + inc) == 1 {
                n = i + 1;
                break;
            }
        }
        i += 1;
    }
    flags |= 1 << (n - 1);
    let mut seen = (0, 0);
    let mut left = flags;
    while left != 0 {
        let i = 31 - left.leading_zeros() as usize;
        left &= !(1 << i);
        put(i, level(c, abs, 4 - (cat == 3) as usize, &mut seen));
    }
    flags
}

/// Un livello col segno (`coeff_abs_level_minus1` e `coeff_sign_flag`). `seen`: quanti da 1 e quanti più grandi ci sono già
/// stati nel blocco (9-23 e 9-24).
#[inline(always)]
fn level(c: &mut Cabac, abs: usize, most: usize, (eq1, gt1): &mut (usize, usize)) -> i32 {
    let inc0 = if *gt1 != 0 { 0 } else { (1 + *eq1).min(4) };
    let mut v = 0i32;
    if c.decision(abs + inc0) == 1 {
        v = 1;
        let ctx = abs + 5 + (*gt1).min(most);
        while v < 14 && c.decision(ctx) == 1 {
            v += 1;
        }
        if v == 14 {
            let mut k = 0;
            while c.bypass() == 1 && k < 30 {
                v += 1 << k;
                k += 1;
            }
            while k > 0 {
                k -= 1;
                v += (c.bypass() as i32) << k;
            }
        }
    }
    let level = v + 1;
    if level == 1 {
        *eq1 += 1;
    } else {
        *gt1 += 1;
    }
    if c.bypass() == 1 { -level } else { level }
}

/// I livelli di un blocco 8x8 (ctxBlockCat 5) in `b`, in ordine di riga e già scalati con le matrici piatte (8.5.13.1). Torna
/// un bit per ogni riga con qualcosa, e se c'è solo il coefficiente DC.
fn block8(c: &mut Cabac, qp: i32, b: &mut [Coef; 4]) -> (u8, bool) {
    b.iter_mut().for_each(Coef::clear);
    // SAFETY: quattro `Coef` sono 64 `i32` in fila, senza buchi (64 byte l'uno, allineati a 16).
    let b = unsafe { &mut *b.as_mut_ptr().cast::<[i32; 64]>() };
    let mut flags = 0u64;
    let mut n = 64;
    for i in 0..63 {
        if c.decision(402 + SIG8[i] as usize) == 1 {
            flags |= 1 << i;
            if c.decision(417 + LAST8[i] as usize) == 1 {
                n = i + 1;
                break;
            }
        }
    }
    flags |= 1 << (n - 1);
    let (norm, s) = (&NORM8[(qp % 6) as usize], qp / 6);
    let (mut seen, mut rows, mut left) = ((0, 0), 0u8, flags);
    while left != 0 {
        let i = 63 - left.leading_zeros() as usize;
        left &= !(1 << i);
        let v = level(c, 426, 4, &mut seen);
        let k = ZIGZAG8[i & 63] as usize & 63;
        rows |= 1 << (k / 8);
        // Con 16 in tutta la matrice lo scorrimento è esatto da qP 12 in su.
        b[k] = if s >= 2 { (v * norm[k]) << (s - 2) } else { (v * norm[k] * 16 + (1 << (5 - s))) >> (6 - s) };
    }
    (rows, flags == 1)
}

/// I livelli di un blocco 4x4 in `b`, in ordine di riga e già scalati con le matrici piatte (8.5.6, 8.5.12.1):
/// `c * 16 * v << qP / 6 >> 4`, che è esatto. La lista comincia dal coefficiente `16 - max`.
fn block(c: &mut Cabac, cat: usize, max: usize, qp: i32, b: &mut Coef) -> u32 {
    let (norm, s) = (&NORM[(qp % 6) as usize], qp / 6);
    b.clear();
    let b = &mut b.0;
    levels(c, cat, max, |i, v| {
        let k = ZIGZAG[(16 - max + i) & 15];
        b[k] = (v * norm[k]) << s;
    })
}

impl<'a, 'b> Slice<'a, 'b> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(h: &'a Header, pps: &'a Pps, sps: &'a Sps, refs: [&'a [&'b Frame]; 2], pic: &'a mut Picture, data: &'a [u8], at_bit: usize) -> Result<Self, Error> {
        pic.filter.push((h.disable_deblocking, h.alpha_offset, h.beta_offset));
        let id = pic.base + pic.filter.len() as u32;
        let table = if h.kind == Kind::I { 0 } else { h.cabac_init_idc + 1 };
        let diffs = alloc::vec![Diffs([[[0; 2]; 16]; 2]); 2 * pic.w];
        let c = Cabac::new(data, at_bit.div_ceil(8), table, h.qp)?;
        Ok(Self {
            h,
            pps,
            sps,
            refs,
            pic,
            c,
            id,
            cur: 0,
            diffs,
            pair: 0,
            mx: 0,
            my: 0,
            qp: h.qp,
            last_dqp: false,
            done: 0,
            spatial: None,
            coef: [const { Coef([0; 16]) }; 16],
            dc: [0; 16],
            cdc: [[0; 4]; 2],
            cac: [const { [const { Coef([0; 16]) }; 4] }; 2],
            nz: 0,
            only: 0,
            cnz: 0,
            cdcnz: 0,
            rows8: [0; 4],
            bufs: [const { inter::Buf([0; 256 + inter::MARGIN]) }; 2],
            scratch: inter::Scratch::default(),
            mix: (None, [Mix::Plain; 3]),
            idle: core::hint::spin_loop,
        })
    }

    /// Decodifica la slice. Finita una fila di macroblocchi filtra quella sopra, e la copia nel formato del PPA col
    /// [`crate::packed::Mover`] del filo, se c'è.
    /// Fra una fila e l'altra chiama `each`, con quante sono finite.
    pub fn run_with(&mut self, mut mover: Option<&mut crate::packed::Mover>, each: &mut crate::Each) -> Result<(), Error> {
        let total = self.pic.w * self.pic.h;
        let mut addr = self.h.first_mb as usize;
        loop {
            if addr >= total || self.pic.mbs[addr].slice > self.pic.base {
                #[cfg(feature = "trace")]
                std::eprintln!("slice {:?} poc {}: fuori a mb {addr}", self.h.kind, self.pic.poc);
                return Err(Error::Broken);
            }
            self.begin(addr);
            if (self.mx == 0 || addr == self.h.first_mb as usize)
                && let Some(col) = self.refs[1].first()
            {
                // Il moto diretto legge i macroblocchi di questa fila.
                col.rows.wait(self.my as usize + 1, self.idle);
            }
            let skip = self.h.kind != Kind::I && self.skip_flag();
            let r = if skip { self.skipped() } else { self.macroblock() };
            #[cfg(feature = "trace")]
            if r.is_err() || std::env::var("H264_MB").is_ok_and(|v| v.parse() == Ok(self.pic.poc)) {
                let m = self.mb();
                std::eprintln!("poc {} mb {addr}: skip {skip} intra {} cbp {:x} refi {:?} mv0 {:?} mv1 {:?} {r:?}", self.pic.poc, m.intra, m.cbp, m.refi, m.mv[0][0], m.mv[1][0]);
            }
            r?;
            let last = self.c.terminate() == 1;
            if (addr + 1) % self.pic.w == 0 && addr >= self.pic.w {
                crate::deblock::rows(self.pic, self.pps.chroma_qp_offset, addr / self.pic.w, mover.as_deref_mut());
                each(self.pic.filtered, mover.as_deref_mut());
            }
            if last {
                return Ok(());
            }
            addr += 1;
        }
    }

    fn begin(&mut self, addr: usize) {
        self.cur = addr;
        self.mx = (addr % self.pic.w) as i32;
        self.my = (addr / self.pic.w) as i32;
        self.pic.mbs[addr].reset(self.id);
        self.pair = (addr / self.pic.w & !1) * self.pic.w;
        // SAFETY: 64 byte allineati a 16, e lo zero vale.
        unsafe { crate::edges::fill::<4>((&raw mut self.diffs[addr - self.pair]).cast(), false) };
        self.done = 0;
        self.spatial = None;
    }

    fn mb(&self) -> &Mb {
        &self.pic.mbs[self.cur]
    }

    fn diffs_mut(&mut self) -> &mut Diffs {
        &mut self.diffs[self.cur - self.pair]
    }

    fn mb_mut(&mut self) -> &mut Mb {
        &mut self.pic.mbs[self.cur]
    }

    /// Il macroblocco a (dx, dy) da quello corrente, se c'è ed è della stessa slice (6.4.8, 6.4.9).
    fn mb_at(&self, dx: i32, dy: i32) -> Option<usize> {
        let (x, y) = (self.mx + dx, self.my + dy);
        if x < 0 || y < 0 || x >= self.pic.w as i32 || y >= self.pic.h as i32 {
            return None;
        }
        let a = y as usize * self.pic.w + x as usize;
        (a <= self.cur && self.pic.mbs[a].slice == self.id).then_some(a)
    }

    /// Il blocco 4x4 a (bx, by), in blocchi dal macroblocco corrente (da -1 a 4): macroblocco e posto (6.4.11.4).
    fn blk(&self, bx: i32, by: i32) -> Option<(usize, usize)> {
        let a = self.mb_at(bx.div_euclid(4), by.div_euclid(4))?;
        let i = (by.rem_euclid(4) * 4 + bx.rem_euclid(4)) as usize;
        if a == self.cur && self.done >> i & 1 == 0 && !(bx < 4 && by < 0) {
            // Dentro il macroblocco solo ciò che è già fatto: serve per C.
            return None;
        }
        Some((a, i))
    }

    // ---------------------------------------------------------------------------------------------------------------
    // Elementi del CABAC.

    fn skip_flag(&mut self) -> bool {
        let n = |s: &Self, a: Option<usize>| a.is_some_and(|a| !s.pic.mbs[a].skip) as usize;
        let inc = n(self, self.mb_at(-1, 0)) + n(self, self.mb_at(0, -1));
        let base = if self.h.kind == Kind::P { 11 } else { 24 };
        self.c.decision(base + inc) == 1
    }

    /// mb_type delle I (Tabella 9-36): 0 I_NxN, 1..24 Intra_16x16, 25 I_PCM. Nelle slice I i contesti partono da 3,
    /// altrimenti `suffix` è 17 (P) o 32 (B) (Tabella 9-34).
    fn i_type(&mut self, suffix: Option<usize>) -> u32 {
        let slice_i = suffix.is_none();
        let o = suffix.unwrap_or(0);
        // Tabelle 9-39 e 9-41: con le I i bin dopo il quarto usano 3 + (5, 6, 7); nelle P e B 17 + (2, 3, 3).
        let (b0, b2, b3, b4, p1, p2) = if slice_i {
            let n = |s: &Self, a: Option<usize>| a.is_some_and(|a| s.pic.mbs[a].intra != 1) as usize;
            let inc = n(self, self.mb_at(-1, 0)) + n(self, self.mb_at(0, -1));
            (3 + inc, 6, 7, 8, 9, 10)
        } else {
            (o, o + 1, o + 2, o + 2, o + 3, o + 3)
        };
        if self.c.decision(b0) == 0 {
            return 0;
        }
        if self.c.terminate() == 1 {
            return 25;
        }
        let luma = self.c.decision(b2);
        let mut chroma = self.c.decision(b3);
        if chroma == 1 {
            chroma += self.c.decision(b4);
        }
        let hi = self.c.decision(p1);
        let lo = self.c.decision(p2);
        1 + (hi * 2 + lo) + 4 * chroma + 12 * luma
    }

    fn ref_idx(&mut self, list: usize, bx: usize, by: usize) -> i8 {
        let cond = |s: &Self, n: Option<(usize, usize)>| {
            n.is_some_and(|(a, i)| {
                let m = &s.pic.mbs[a];
                let k = (i / 4 / 2) * 2 + (i % 4) / 2;
                !m.skip && m.intra == 0 && m.explicit[list] >> k & 1 == 1 && m.refi[list][k] > 0
            }) as usize
        };
        let (bx, by) = (bx as i32, by as i32);
        let inc = cond(self, self.blk_ab(bx - 1, by)) + 2 * cond(self, self.blk_ab(bx, by - 1));
        let mut v = 0;
        if self.c.decision(54 + inc) == 1 {
            v = 1;
            let mut ctx = 58;
            while self.c.decision(ctx) == 1 && v < 32 {
                v += 1;
                ctx = 59;
            }
        }
        v
    }

    /// A e B non hanno bisogno della maschera dei fatti.
    fn blk_ab(&self, bx: i32, by: i32) -> Option<(usize, usize)> {
        let a = self.mb_at(bx.div_euclid(4), by.div_euclid(4))?;
        Some((a, (by.rem_euclid(4) * 4 + bx.rem_euclid(4)) as usize))
    }

    fn mvd(&mut self, list: usize, comp: usize, bx: usize, by: usize) -> i32 {
        let abs = |s: &Self, n: Option<(usize, usize)>| {
            n.map_or(0, |(a, i)| {
                // La fila sopra una pari è la dispari della coppia di prima: sta ancora al suo posto.
                let at = if a >= s.pair { a - s.pair } else { a + s.diffs.len() - s.pair };
                s.diffs[at].0[list][i][comp] as u32
            })
        };
        let (x, y) = (bx as i32, by as i32);
        let sum = abs(self, self.blk_ab(x - 1, y)) + abs(self, self.blk_ab(x, y - 1));
        let base = if comp == 0 { 40 } else { 47 };
        let inc = if sum > 32 {
            2
        } else if sum > 2 {
            1
        } else {
            0
        };
        if self.c.decision(base + inc) == 0 {
            return 0;
        }
        let mut v = 1;
        let mut ctx = base + 3;
        while v < 9 && self.c.decision(ctx) == 1 {
            v += 1;
            if ctx < base + 6 {
                ctx += 1;
            }
        }
        if v >= 9 {
            let mut k = 3;
            while self.c.bypass() == 1 && k < 30 {
                v += 1 << k;
                k += 1;
            }
            while k > 0 {
                k -= 1;
                v += (self.c.bypass() as i32) << k;
            }
        }
        if self.c.bypass() == 1 { -v } else { v }
    }

    fn cbp(&mut self) -> u8 {
        let mut luma = 0u8;
        for k in 0..4usize {
            let (x, y) = ((k & 1) as i32 * 2, (k >> 1) as i32 * 2);
            let cond = |s: &Self, n: Option<(usize, usize)>, luma: u8| {
                let Some((a, i)) = n else { return 0 };
                let m = &s.pic.mbs[a];
                let kk = (i / 4 / 2) * 2 + (i % 4) / 2;
                if m.intra == PCM {
                    return 0;
                }
                let bit = if a == s.cur { luma >> kk & 1 } else { m.cbp >> kk & 1 };
                (bit == 0) as usize
            };
            let inc = cond(self, self.blk_ab(x - 1, y), luma) + 2 * cond(self, self.blk_ab(x, y - 1), luma);
            luma |= (self.c.decision(73 + inc) as u8) << k;
        }
        let cond = |s: &Self, a: Option<usize>, bin: u32| {
            let Some(a) = a else { return 0 };
            let m = &s.pic.mbs[a];
            if m.intra == PCM {
                return 1;
            }
            let c = m.cbp >> 4;
            (!m.skip && if bin == 0 { c != 0 } else { c == 2 }) as usize
        };
        let (a, b) = (self.mb_at(-1, 0), self.mb_at(0, -1));
        let mut chroma = 0;
        if self.c.decision(77 + cond(self, a, 0) + 2 * cond(self, b, 0)) == 1 {
            chroma = 1 + self.c.decision(81 + cond(self, a, 1) + 2 * cond(self, b, 1)) as u8;
        }
        luma | chroma << 4
    }

    /// `transform_size_8x8_flag` (9.3.3.1.1.10).
    fn transform8(&mut self) {
        let n = |s: &Self, a: Option<usize>| a.is_some_and(|a| s.pic.mbs[a].t8) as usize;
        let inc = n(self, self.mb_at(-1, 0)) + n(self, self.mb_at(0, -1));
        self.mb_mut().t8 = self.c.decision(399 + inc) == 1;
    }

    fn qp_delta(&mut self) -> Result<(), Error> {
        let mut k = 0;
        if self.c.decision(60 + self.last_dqp as usize) == 1 {
            k = 1;
            let mut ctx = 62;
            while self.c.decision(ctx) == 1 {
                k += 1;
                ctx = 63;
                if k > 104 {
                    return Err(Error::Broken);
                }
            }
        }
        let d = if k & 1 == 1 { (k + 1) / 2 } else { -(k / 2) };
        if !(-26..=25).contains(&d) {
            return Err(Error::Broken);
        }
        self.last_dqp = d != 0;
        self.qp = (self.qp + d + 52) % 52;
        Ok(())
    }

    /// coded_block_flag (9.3.3.1.1.9). `cat` 0..4; `i`: blocco luma (ordine di riga) o croma (0..3); `cc`: 0 Cb, 1 Cr.
    fn cbf(&mut self, cat: usize, i: usize, cc: usize) -> bool {
        let intra = self.mb().intra != 0;
        let bit = match cat {
            0 => 24,
            3 => 25 + cc,
            1 | 2 => i,
            _ => 16 + cc * 4 + i,
        };
        let cond = |s: &Self, n: Option<(usize, usize)>| -> usize {
            let Some((a, j)) = n else { return intra as usize };
            let m = &s.pic.mbs[a];
            if m.intra == PCM {
                return 1;
            }
            let ok = match cat {
                0 => m.intra == 2,
                1 | 2 => !m.skip && m.cbp >> ((j / 4 / 2) * 2 + (j % 4) / 2) & 1 == 1,
                3 => !m.skip && m.cbp >> 4 != 0,
                _ => !m.skip && m.cbp >> 4 == 2,
            };
            if !ok {
                return 0;
            }
            let b = match cat {
                0 | 3 => bit,
                1 | 2 => j,
                _ => 16 + cc * 4 + j,
            };
            (m.cbf >> b & 1) as usize
        };
        let (a, b) = match cat {
            0 | 3 => (self.mb_at(-1, 0).map(|a| (a, 0)), self.mb_at(0, -1).map(|a| (a, 0))),
            1 | 2 => {
                let (x, y) = ((i % 4) as i32, (i / 4) as i32);
                (self.blk_ab(x - 1, y), self.blk_ab(x, y - 1))
            }
            _ => {
                // Blocchi croma 2x2 per macroblocco (6.4.11.5).
                let (x, y) = ((i % 2) as i32, (i / 2) as i32);
                let f = |s: &Self, x: i32, y: i32| s.mb_at(x.div_euclid(2), y.div_euclid(2)).map(|a| (a, (y.rem_euclid(2) * 2 + x.rem_euclid(2)) as usize));
                (f(self, x - 1, y), f(self, x, y - 1))
            }
        };
        let inc = cond(self, a) + 2 * cond(self, b);
        let flag = self.c.decision(85 + [0, 4, 8, 12, 16][cat] + inc) == 1;
        if flag {
            self.mb_mut().cbf |= 1 << bit;
        }
        flag
    }

    // ---------------------------------------------------------------------------------------------------------------
    // Macroblocchi.

    fn macroblock(&mut self) -> Result<(), Error> {
        let t = match self.h.kind {
            Kind::I => self.i_type(None),
            Kind::P => {
                if self.c.decision(14) == 1 {
                    5 + self.i_type(Some(17))
                } else if self.c.decision(15) == 0 {
                    if self.c.decision(16) == 0 { 0 } else { 3 }
                } else if self.c.decision(17) == 1 {
                    1
                } else {
                    2
                }
            }
            Kind::B => self.b_type(),
        };
        let first_intra = match self.h.kind {
            Kind::I => 0,
            Kind::P => 5,
            Kind::B => 23,
        };
        if t >= first_intra {
            self.intra(t - first_intra)
        } else {
            self.inter(t)
        }
    }

    fn b_type(&mut self) -> u32 {
        let n = |s: &Self, a: Option<usize>| a.is_some_and(|a| !s.pic.mbs[a].direct16) as usize;
        let inc = n(self, self.mb_at(-1, 0)) + n(self, self.mb_at(0, -1));
        if self.c.decision(27 + inc) == 0 {
            return 0;
        }
        if self.c.decision(30) == 0 {
            return 1 + self.c.decision(32);
        }
        let mut bits = 0;
        bits |= self.c.decision(31) << 3;
        bits |= self.c.decision(32) << 2;
        bits |= self.c.decision(32) << 1;
        bits |= self.c.decision(32);
        match bits {
            0..=7 => 3 + bits,
            8..=11 => 12 + ((bits & 3) << 1 | self.c.decision(32)),
            12 => 20 + self.c.decision(32),
            13 => 23 + self.i_type(Some(32)),
            14 => 11,
            _ => 22,
        }
    }

    fn sub_type(&mut self) -> u32 {
        if self.h.kind == Kind::P {
            if self.c.decision(21) == 1 {
                0
            } else if self.c.decision(22) == 0 {
                1
            } else if self.c.decision(23) == 1 {
                2
            } else {
                3
            }
        } else {
            if self.c.decision(36) == 0 {
                return 0;
            }
            if self.c.decision(37) == 0 {
                return 1 + self.c.decision(39);
            }
            if self.c.decision(38) == 1 {
                if self.c.decision(39) == 1 {
                    return 11 + self.c.decision(39);
                }
                let a = self.c.decision(39);
                let b = self.c.decision(39);
                return 7 + (a << 1 | b);
            }
            let a = self.c.decision(39);
            let b = self.c.decision(39);
            3 + (a << 1 | b)
        }
    }

    fn intra(&mut self, t: u32) -> Result<(), Error> {
        if t == 25 {
            return self.pcm();
        }
        let constrained = self.pps.constrained_intra;
        if t == 0 {
            self.mb_mut().intra = 1;
            if self.pps.transform_8x8 {
                self.transform8();
            }
            let t8 = self.mb().t8;
            // Con i blocchi 8x8 un modo vale per quattro blocchi 4x4, e i vicini sono quelli del primo (8.3.2.1).
            for blk in (0..16).step_by(if t8 { 4 } else { 1 }) {
                let (bx, by) = BLK_XY[blk];
                let raster = by * 4 + bx;
                let flag = self.c.decision(68) == 1;
                let rem = if flag { 0 } else { self.c.decision(69) | self.c.decision(69) << 1 | self.c.decision(69) << 2 };
                let mode = |s: &Self, n: Option<(usize, usize)>| -> Option<i8> {
                    let (a, i) = n?;
                    let m = &s.pic.mbs[a];
                    if m.intra == 0 && constrained {
                        return None;
                    }
                    Some(if m.intra == 1 { m.modes[i] } else { 2 })
                };
                let (x, y) = (bx as i32, by as i32);
                let pred = match (mode(self, self.blk_ab(x - 1, y)), mode(self, self.blk_ab(x, y - 1))) {
                    (Some(a), Some(b)) => a.min(b),
                    _ => 2,
                };
                let m = if flag {
                    pred
                } else if (rem as i8) < pred {
                    rem as i8
                } else {
                    rem as i8 + 1
                };
                let modes = &mut self.mb_mut().modes;
                modes[raster] = m;
                if t8 {
                    (modes[raster + 1], modes[raster + 4], modes[raster + 5]) = (m, m, m);
                }
            }
        } else {
            self.mb_mut().intra = 2;
        }
        // intra_chroma_pred_mode (9.3.3.1.1.8).
        let n = |s: &Self, a: Option<usize>| a.is_some_and(|a| s.pic.mbs[a].intra != 0 && s.pic.mbs[a].intra != PCM && s.pic.mbs[a].chroma_mode != 0) as usize;
        let inc = n(self, self.mb_at(-1, 0)) + n(self, self.mb_at(0, -1));
        let mut cm = 0;
        if self.c.decision(64 + inc) == 1 {
            cm = 1;
            while cm < 3 && self.c.decision(67) == 1 {
                cm += 1;
            }
        }
        self.mb_mut().chroma_mode = cm as u8;
        let cbp = if t == 0 {
            self.cbp()
        } else {
            let k = t - 1;
            ((if k >= 12 { 15 } else { 0 }) | ((k / 4) % 3) << 4) as u8
        };
        self.mb_mut().cbp = cbp;
        self.residual(t != 0)?;
        self.reconstruct_intra(if t == 0 { None } else { Some(((t - 1) % 4) as u8) });
        Ok(())
    }

    fn pcm(&mut self) -> Result<(), Error> {
        let mut raw = [0u8; 384];
        self.c.pcm(&mut raw)?;
        let (x0, y0) = (self.mx as usize * 16, self.my as usize * 16);
        for (k, plane) in self.pic.planes.iter_mut().enumerate() {
            let (n, from, x, y) = if k == 0 { (16, 0, x0, y0) } else { (8, 256 + (k - 1) * 64, x0 / 2, y0 / 2) };
            for r in 0..n {
                let at = (y + r) * plane.width + x;
                plane.data[at..at + n].copy_from_slice(&raw[from + r * n..from + r * n + n]);
            }
        }
        let qp = self.qp;
        let m = self.mb_mut();
        m.intra = PCM;
        m.cbp = 0x2F;
        m.cbf = 0x7FF_FFFF;
        m.qp = qp as i8;
        self.last_dqp = false;
        self.done = 0xFFFF;
        Ok(())
    }

    fn set_qp(&mut self) {
        let (qp, c0, c1) = (self.qp, self.pps.chroma_qp_offset[0], self.pps.chroma_qp_offset[1]);
        let m = self.mb_mut();
        m.qp = qp as i8;
        m.qpc = [qpc(qp + c0) as i8, qpc(qp + c1) as i8];
    }

    /// mb_qp_delta e residual( 0, 15 ) (7.3.5.3) per 4:2:0.
    fn residual(&mut self, i16: bool) -> Result<(), Error> {
        let cbp = self.mb().cbp;
        if cbp & 15 != 0 || cbp >> 4 != 0 || i16 {
            self.qp_delta()?;
        } else {
            self.last_dqp = false;
        }
        self.set_qp();
        (self.nz, self.cnz, self.cdcnz) = (0, 0, 0);
        self.only = 0;
        if i16 {
            self.dc = [0; 16];
            if self.cbf(0, 0, 0) {
                let mut c = [0; 16];
                levels(&mut self.c, 0, 16, |i, v| c[ZIGZAG[i & 15]] = v);
                self.dc = recon::luma_dc(&c, self.qp);
            }
        }
        let t8 = self.mb().t8;
        if t8 {
            for k in (0..4).filter(|k| cbp >> k & 1 == 1) {
                // Il blocco c'è sempre: `coded_block_flag` vale 1 senza leggerlo, per i vicini e per il filtro dei bordi.
                let b = self.coef[4 * k..].first_chunk_mut().unwrap();
                let (rows, only) = block8(&mut self.c, self.qp, b);
                self.rows8[k] = rows;
                self.nz |= 1 << k;
                self.only |= (only as u16) << k;
                self.mb_mut().cbf |= 0x33 << (k % 2 * 2 + k / 2 * 8);
            }
        }
        for blk in if t8 { 0..0 } else { 0..16 } {
            let (bx, by) = BLK_XY[blk];
            let r = by * 4 + bx;
            if cbp >> (blk / 4) & 1 == 0 {
                continue;
            }
            let (cat, max) = if i16 { (1, 15) } else { (2, 16) };
            if self.cbf(cat, r, 0) {
                let found = block(&mut self.c, cat, max, self.qp, &mut self.coef[r]);
                self.nz |= 1 << r;
                self.only |= ((found == 1 && !i16) as u16) << r;
            }
        }
        if cbp >> 4 != 0 {
            for cc in 0..2 {
                if self.cbf(3, 0, cc) {
                    let mut list = [0; 4];
                    levels(&mut self.c, 3, 4, |i, v| list[i & 3] = v);
                    let q = self.mb().qpc[cc] as i32;
                    self.cdc[cc] = recon::chroma_dc(&list, q);
                    self.cdcnz |= 1 << cc;
                }
            }
        }
        if cbp >> 4 == 2 {
            for cc in 0..2 {
                for b in 0..4 {
                    if self.cbf(4, b, cc) {
                        let q = self.mb().qpc[cc] as i32;
                        block(&mut self.c, 4, 15, q, &mut self.cac[cc][b]);
                        self.cnz |= 1 << (cc * 4 + b);
                    }
                }
            }
        }
        Ok(())
    }

    /// Somma il residuo luma del blocco `r` (ordine di riga) alla predizione già scritta.
    fn add_luma(&mut self, r: usize, i16: bool) {
        crate::skip!(4);
        let dc = if i16 { self.dc[r] } else { 0 };
        let p = &mut self.pic.planes[0];
        let at = (self.my as usize * 16 + (r / 4) * 4) * p.width + self.mx as usize * 16 + (r % 4) * 4;
        let w = p.width;
        if self.nz >> r & 1 == 0 {
            recon::dc_add(dc, &mut p.data, at, w);
            return;
        }
        let c = &mut self.coef[r].0;
        if self.only >> r & 1 == 1 {
            recon::dc_add(c[0], &mut p.data, at, w);
            return;
        }
        if i16 {
            c[0] = dc;
        }
        recon::idct_add(c, &mut p.data, at, w);
    }

    /// Come [`Slice::add_luma`] per il blocco 8x8 `k`.
    fn add_luma8(&mut self, k: usize) {
        crate::skip!(4);
        if self.nz >> k & 1 == 0 {
            return;
        }
        let p = &mut self.pic.planes[0];
        let at = (self.my as usize * 16 + k / 2 * 8) * p.width + self.mx as usize * 16 + k % 2 * 8;
        let w = p.width;
        let b: &[Coef; 4] = self.coef[4 * k..].first_chunk().unwrap();
        // SAFETY: come in `block8`.
        let b = unsafe { &*b.as_ptr().cast::<[i32; 64]>() };
        if self.only >> k & 1 == 1 {
            recon::dc8_add(b[0], &mut p.data, at, w);
        } else {
            recon::idct8_add(b, self.rows8[k] as u32, &mut p.data, at, w);
        }
    }

    fn add_chroma(&mut self) {
        crate::skip!(4);
        if self.cnz == 0 && self.cdcnz == 0 {
            return;
        }
        for cc in 0..2 {
            for b in 0..4 {
                let dc = if self.cdcnz >> cc & 1 != 0 { self.cdc[cc][b] } else { 0 };
                let p = &mut self.pic.planes[1 + cc];
                let at = (self.my as usize * 8 + (b / 2) * 4) * p.width + self.mx as usize * 8 + (b % 2) * 4;
                let w = p.width;
                if self.cnz >> (cc * 4 + b) & 1 == 0 {
                    recon::dc_add(dc, &mut p.data, at, w);
                    continue;
                }
                let c = &mut self.cac[cc][b].0;
                c[0] = dc;
                recon::idct_add(c, &mut p.data, at, w);
            }
        }
    }

    /// Un vicino è buono per la predizione intra (con constrained_intra_pred le inter no).
    fn intra_ok(&self, a: usize) -> bool {
        !self.pps.constrained_intra || self.pic.mbs[a].intra != 0
    }

    /// `n` campioni sopra, `rows` a sinistra, in `near`: quelli che non ci sono restano com'erano, e chi predice non li legge.
    #[allow(clippy::too_many_arguments)]
    fn near(&self, plane: usize, x0: usize, y0: usize, n: usize, rows: usize, top: bool, left: bool, corner: bool, near: &mut Near) {
        let p = &self.pic.planes[plane];
        (near.has_top, near.has_left) = (top, left);
        if top {
            let at = (y0 - 1) * p.width + x0;
            inter::copy_row(&mut near.top[..n], &p.data[at..at + n]);
        }
        if left {
            let col = &p.data[y0 * p.width + x0 - 1..];
            for (l, &v) in near.left[..rows].iter_mut().zip(col.iter().step_by(p.width)) {
                *l = v;
            }
        }
        if corner {
            near.corner = p.data[(y0 - 1) * p.width + x0 - 1];
        }
    }

    fn reconstruct_intra(&mut self, i16: Option<u8>) {
        crate::skip!(8);
        let (x0, y0) = (self.mx as usize * 16, self.my as usize * 16);
        let mut near = Near { top: [0; 16], left: [0; 16], corner: 0, has_top: false, has_left: false };
        let ok = |s: &Self, a: Option<usize>| a.is_some_and(|a| s.intra_ok(a));
        if let Some(mode) = i16 {
            let (t, l, c) = (ok(self, self.mb_at(0, -1)), ok(self, self.mb_at(-1, 0)), ok(self, self.mb_at(-1, -1)));
            self.near(0, x0, y0, 16, 16, t, l, c, &mut near);
            let p = &mut self.pic.planes[0];
            let w = p.width;
            recon::intra16(mode, &near, &mut p.data, y0 * w + x0, w);
            for r in 0..16 {
                self.add_luma(r, true);
            }
            self.done = 0xFFFF;
        } else if self.mb().t8 {
            for k in 0..4 {
                let (bx, by) = (k % 2 * 2, k / 2 * 2);
                let (x, y) = (bx as i32, by as i32);
                let okb = |s: &Self, n: Option<(usize, usize)>| n.is_some_and(|(a, _)| s.intra_ok(a));
                let t = okb(self, self.blk_ab(x, y - 1));
                let l = okb(self, self.blk_ab(x - 1, y));
                let c = okb(self, self.blk_ab(x - 1, y - 1));
                let tr = t && okb(self, self.blk(x + 2, y - 1));
                let (px, py) = (x0 + bx * 4, y0 + by * 4);
                self.near(0, px, py, if tr { 16 } else { 8 }, 8, t, l, c, &mut near);
                if t && !tr {
                    let v = near.top[7];
                    near.top[8..].fill(v);
                }
                let mode = self.mb().modes[by * 4 + bx] as u8;
                let p = &mut self.pic.planes[0];
                let w = p.width;
                recon::intra8x8(mode, &near, c, &mut p.data, py * w + px, w);
                self.add_luma8(k);
                self.done |= 0x33 << (by * 4 + bx);
            }
        } else {
            for blk in 0..16 {
                let (bx, by) = BLK_XY[blk];
                let r = by * 4 + bx;
                let (x, y) = (bx as i32, by as i32);
                let okb = |s: &Self, n: Option<(usize, usize)>| n.is_some_and(|(a, _)| s.intra_ok(a));
                let t = okb(self, self.blk_ab(x, y - 1));
                let l = okb(self, self.blk_ab(x - 1, y));
                let c = okb(self, self.blk_ab(x - 1, y - 1));
                let tr = okb(self, self.blk(x + 1, y - 1));
                let (px, py) = (x0 + bx * 4, y0 + by * 4);
                self.near(0, px, py, if tr { 8 } else { 4 }, 4, t, l, c, &mut near);
                if t && !tr {
                    let v = near.top[3];
                    near.top[4..8].fill(v);
                }
                let mode = self.mb().modes[r] as u8;
                let p = &mut self.pic.planes[0];
                let w = p.width;
                recon::intra4x4(mode, &near, &mut p.data, py * w + px, w);
                self.add_luma(r, false);
                self.done |= 1 << r;
            }
        }
        let (t, l, c) = (ok(self, self.mb_at(0, -1)), ok(self, self.mb_at(-1, 0)), ok(self, self.mb_at(-1, -1)));
        let mode = self.mb().chroma_mode;
        for k in 1..3 {
            self.near(k, x0 / 2, y0 / 2, 8, 8, t, l, c, &mut near);
            let p = &mut self.pic.planes[k];
            let w = p.width;
            recon::intra_chroma(mode, &near, &mut p.data, (y0 / 2) * w + x0 / 2, w);
        }
        self.add_chroma();
    }

    // ---------------------------------------------------------------------------------------------------------------
    // Inter.

    fn skipped(&mut self) -> Result<(), Error> {
        self.last_dqp = false;
        self.set_qp();
        let m = self.mb_mut();
        m.skip = true;
        if self.h.kind == Kind::P {
            let mv = self.p_skip_mv();
            self.set_motion(0, Part { x: 0, y: 0, w: 4, h: 4, pred: 1 }, 0, mv, false);
            self.done = 0xFFFF;
            self.predict(Part { x: 0, y: 0, w: 4, h: 4, pred: 1 });
        } else {
            self.mb_mut().direct16 = true;
            let whole = self.direct16();
            self.predict_direct16(whole);
        }
        Ok(())
    }

    /// P_Skip (8.4.1.1).
    fn p_skip_mv(&self) -> [i16; 2] {
        let (Some(_), Some(_)) = (self.mb_at(-1, 0), self.mb_at(0, -1)) else { return [0, 0] };
        let zero = |n: Option<(usize, usize)>| {
            n.is_some_and(|(a, i)| {
                let m = &self.pic.mbs[a];
                let k = (i / 4 / 2) * 2 + (i % 4) / 2;
                m.refi[0][k] == 0 && m.mv[0][i] == [0, 0]
            })
        };
        if zero(self.blk_ab(-1, 0)) || zero(self.blk_ab(0, -1)) {
            return [0, 0];
        }
        self.mvp(0, Part { x: 0, y: 0, w: 4, h: 4, pred: 1 }, 0)
    }

    /// Vettore, indice e disponibilità di un vicino per la predizione (8.4.1.3.2).
    fn neighbour(&self, list: usize, n: Option<(usize, usize)>) -> Option<(i8, [i16; 2])> {
        let (a, i) = n?;
        let m = &self.pic.mbs[a];
        if m.intra != 0 {
            return Some((-1, [0, 0]));
        }
        let k = (i / 4 / 2) * 2 + (i % 4) / 2;
        let r = m.refi[list][k];
        Some(if r < 0 { (-1, [0, 0]) } else { (r, m.mv[list][i]) })
    }

    /// Predizione del vettore (8.4.1.3).
    fn mvp(&self, list: usize, p: Part, refi: i8) -> [i16; 2] {
        let (x, y) = (p.x as i32, p.y as i32);
        let a = self.neighbour(list, self.blk_ab(x - 1, y));
        let b = self.neighbour(list, self.blk_ab(x, y - 1));
        let mut c = self.neighbour(list, self.blk(x + p.w as i32, y - 1));
        if c.is_none() {
            c = self.neighbour(list, self.blk_ab(x - 1, y - 1));
        }
        let (mut a, mut b, mut c) = (a, b, c);
        if b.is_none() && c.is_none() && a.is_some() {
            b = a;
            c = a;
        }
        let un = (-1i8, [0i16, 0i16]);
        let (a2, b2, c2) = (a.take().unwrap_or(un), b.take().unwrap_or(un), c.take().unwrap_or(un));
        // Partizioni 16x8 e 8x16 (8.4.1.3).
        if p.w == 4 && p.h == 2 {
            if p.y == 0 && b2.0 == refi {
                return b2.1;
            }
            if p.y == 2 && a2.0 == refi {
                return a2.1;
            }
        }
        if p.w == 2 && p.h == 4 {
            if p.x == 0 && a2.0 == refi {
                return a2.1;
            }
            if p.x == 2 && c2.0 == refi {
                return c2.1;
            }
        }
        let same = [a2.0 == refi, b2.0 == refi, c2.0 == refi];
        match same {
            [true, false, false] => a2.1,
            [false, true, false] => b2.1,
            [false, false, true] => c2.1,
            _ => [median(a2.1[0], b2.1[0], c2.1[0]), median(a2.1[1], b2.1[1], c2.1[1])],
        }
    }

    /// Scrive indice e vettore di una partizione per una lista.
    fn set_motion(&mut self, list: usize, p: Part, refi: i8, mv: [i16; 2], explicit: bool) {
        let id = if refi >= 0 { self.refs[list].get(refi as usize).map_or(u32::MAX, |f| f.id) } else { u32::MAX };
        let m = self.mb_mut();
        if p.w * p.h == 16 {
            m.mv[list] = [mv; 16];
            m.refi[list] = [refi; 4];
            m.refid[list] = [id; 4];
            if explicit {
                m.explicit[list] = 15;
            }
            return;
        }
        for y in p.y..p.y + p.h {
            for x in p.x..p.x + p.w {
                m.mv[list][y * 4 + x] = mv;
                let k = (y / 2) * 2 + x / 2;
                m.refi[list][k] = refi;
                m.refid[list][k] = id;
                if explicit {
                    m.explicit[list] |= 1 << k;
                }
            }
        }
    }

    fn inter(&mut self, t: u32) -> Result<(), Error> {
        let b = self.h.kind == Kind::B;
        if b && t == 0 {
            // B_Direct_16x16.
            self.mb_mut().direct16 = true;
            let whole = self.direct16();
            self.coded(self.sps.direct_8x8_inference)?;
            self.predict_direct16(whole);
            self.add_inter();
            return Ok(());
        }
        let eight = if b { t == 22 } else { t == 3 };
        if eight {
            return self.inter8x8();
        }
        let parts: Vec<Part> = if b {
            if t <= 3 {
                alloc::vec![Part { x: 0, y: 0, w: 4, h: 4, pred: t as u8 }]
            } else {
                let (p0, p1) = B_PAIRS[(t as usize - 4) / 2];
                if t.is_multiple_of(2) {
                    alloc::vec![Part { x: 0, y: 0, w: 4, h: 2, pred: p0 }, Part { x: 0, y: 2, w: 4, h: 2, pred: p1 }]
                } else {
                    alloc::vec![Part { x: 0, y: 0, w: 2, h: 4, pred: p0 }, Part { x: 2, y: 0, w: 2, h: 4, pred: p1 }]
                }
            }
        } else {
            match t {
                0 => alloc::vec![Part { x: 0, y: 0, w: 4, h: 4, pred: 1 }],
                1 => alloc::vec![Part { x: 0, y: 0, w: 4, h: 2, pred: 1 }, Part { x: 0, y: 2, w: 4, h: 2, pred: 1 }],
                _ => alloc::vec![Part { x: 0, y: 0, w: 2, h: 4, pred: 1 }, Part { x: 2, y: 0, w: 2, h: 4, pred: 1 }],
            }
        };
        let mut refi = [[0i8; 2]; 2];
        for list in 0..2 {
            for (n, p) in parts.iter().enumerate() {
                if p.pred >> list & 1 == 1 {
                    let r = if self.h.num_ref_idx[list] > 1 { self.ref_idx(list, p.x, p.y) } else { 0 };
                    if r as u32 >= self.h.num_ref_idx[list] {
                        return Err(Error::Broken);
                    }
                    refi[n][list] = r;
                    // Subito: il prossimo indice guarda questo come vicino.
                    self.set_motion(list, *p, r, [0, 0], true);
                }
            }
        }
        let mut mvd = [[[0i32; 2]; 2]; 2];
        for list in 0..2 {
            for (n, p) in parts.iter().enumerate() {
                if p.pred >> list & 1 == 1 {
                    let d = [self.mvd(list, 0, p.x, p.y), self.mvd(list, 1, p.x, p.y)];
                    mvd[n][list] = d;
                    let m = self.diffs_mut();
                    for y in p.y..p.y + p.h {
                        for x in p.x..p.x + p.w {
                            m.0[list][y * 4 + x] = [d[0].unsigned_abs().min(255) as u8, d[1].unsigned_abs().min(255) as u8];
                        }
                    }
                }
            }
        }
        for (n, p) in parts.iter().enumerate() {
            for list in 0..2 {
                if p.pred >> list & 1 == 1 {
                    let pred = self.mvp(list, *p, refi[n][list]);
                    let mv = [pred[0].wrapping_add(mvd[n][list][0] as i16), pred[1].wrapping_add(mvd[n][list][1] as i16)];
                    self.set_motion(list, *p, refi[n][list], mv, true);
                }
            }
            for y in p.y..p.y + p.h {
                for x in p.x..p.x + p.w {
                    self.done |= 1 << (y * 4 + x);
                }
            }
        }
        self.coded(true)?;
        for p in &parts {
            self.predict(*p);
        }
        self.add_inter();
        Ok(())
    }

    fn inter8x8(&mut self) -> Result<(), Error> {
        let b = self.h.kind == Kind::B;
        let mut sub = [0u32; 4];
        for s in &mut sub {
            *s = self.sub_type();
        }
        let shape = |s: u32| -> (u8, usize, usize) {
            if b {
                B_SUB[s as usize]
            } else {
                let (w, h) = P_SUB[s as usize];
                (1, w, h)
            }
        };
        let mut refi = [[0i8; 2]; 4];
        for list in 0..2 {
            for k in 0..4 {
                let (pred, _, _) = shape(sub[k]);
                if pred >> list & 1 == 1 {
                    let (x, y) = ((k & 1) * 2, (k >> 1) * 2);
                    let r = if self.h.num_ref_idx[list] > 1 { self.ref_idx(list, x, y) } else { 0 };
                    if r as u32 >= self.h.num_ref_idx[list] {
                        return Err(Error::Broken);
                    }
                    refi[k][list] = r;
                    self.set_motion(list, Part { x, y, w: 2, h: 2, pred }, r, [0, 0], true);
                }
            }
        }
        let mut mvd = [[[[0i32; 2]; 2]; 4]; 4];
        for list in 0..2 {
            for k in 0..4 {
                let (pred, w, h) = shape(sub[k]);
                if pred >> list & 1 == 0 {
                    continue;
                }
                let (x0, y0) = ((k & 1) * 2, (k >> 1) * 2);
                let mut n = 0;
                for y in (y0..y0 + 2).step_by(h) {
                    for x in (x0..x0 + 2).step_by(w) {
                        let d = [self.mvd(list, 0, x, y), self.mvd(list, 1, x, y)];
                        mvd[k][n][list] = d;
                        n += 1;
                        let m = self.diffs_mut();
                        for yy in y..y + h {
                            for xx in x..x + w {
                                m.0[list][yy * 4 + xx] = [d[0].unsigned_abs().min(255) as u8, d[1].unsigned_abs().min(255) as u8];
                            }
                        }
                    }
                }
            }
        }
        let mut parts = Vec::new();
        for k in 0..4 {
            let (pred, w, h) = shape(sub[k]);
            let (x0, y0) = ((k & 1) * 2, (k >> 1) * 2);
            if pred == 0 {
                self.direct8x8(k);
                for y in y0..y0 + 2 {
                    for x in x0..x0 + 2 {
                        self.done |= 1 << (y * 4 + x);
                    }
                }
                continue;
            }
            let mut n = 0;
            for y in (y0..y0 + 2).step_by(h) {
                for x in (x0..x0 + 2).step_by(w) {
                    let p = Part { x, y, w, h, pred };
                    for list in 0..2 {
                        if pred >> list & 1 == 1 {
                            let pr = self.mvp(list, p, refi[k][list]);
                            let d = mvd[k][n][list];
                            let mv = [pr[0].wrapping_add(d[0] as i16), pr[1].wrapping_add(d[1] as i16)];
                            self.set_motion(list, p, refi[k][list], mv, true);
                        }
                    }
                    for yy in y..y + h {
                        for xx in x..x + w {
                            self.done |= 1 << (yy * 4 + xx);
                        }
                    }
                    parts.push(p);
                    n += 1;
                }
            }
        }
        // Blocchi 8x8 solo se nessun pezzo è più piccolo; un pezzo diretto lo è, se il moto va a blocchi 4x4.
        let whole = sub.iter().all(|&s| match shape(s) {
            (0, ..) => self.sps.direct_8x8_inference,
            (_, w, h) => w * h == 4,
        });
        self.coded(whole)?;
        for p in parts {
            self.predict(p);
        }
        let direct: Vec<usize> = (0..4).filter(|&k| shape(sub[k]).0 == 0).collect();
        self.predict_direct(direct.into_iter());
        self.add_inter();
        Ok(())
    }

    /// Che cosa c'è nel residuo di un macroblocco inter, e il residuo; `eight`: può andare a blocchi 8x8.
    fn coded(&mut self, eight: bool) -> Result<(), Error> {
        let cbp = self.cbp();
        self.mb_mut().cbp = cbp;
        if eight && self.pps.transform_8x8 && cbp & 15 != 0 {
            self.transform8();
        }
        self.residual(false)
    }

    fn add_inter(&mut self) {
        if self.mb().t8 {
            (0..4).for_each(|k| self.add_luma8(k));
            return self.add_chroma();
        }
        let mut left = self.nz;
        while left != 0 {
            self.add_luma(left.trailing_zeros() as usize, false);
            left &= left - 1;
        }
        self.add_chroma();
    }

    // ---------------------------------------------------------------------------------------------------------------
    // Diretto (8.4.1.2).

    /// Il blocco del quadro colocato per il blocco 4x4 `i` (ordine di riga): vettore e indice (8.4.1.2.1).
    fn colocated(&self, i: usize) -> (Option<&'b Frame>, [i16; 2], i8, u32) {
        let Some(&col) = self.refs[1].first() else { return (None, [0, 0], -1, u32::MAX) };
        let i = if self.sps.direct_8x8_inference { ((i / 4) / 2) * 3 * 4 + ((i % 4) / 2) * 3 } else { i };
        let c = &col.col[self.cur];
        let k = ((i / 4) / 2) * 2 + (i % 4) / 2;
        if c.intra != 0 {
            return (Some(col), [0, 0], -1, u32::MAX);
        }
        if c.refi[0][k] >= 0 {
            (Some(col), c.mv[0][i], c.refi[0][k], c.refid[0][k])
        } else {
            (Some(col), c.mv[1][i], c.refi[1][k], c.refid[1][k])
        }
    }

    /// Il moto diretto di tutto il macroblocco. Vero se è uno solo: allora lo si predice in un pezzo.
    fn direct16(&mut self) -> bool {
        // Un colocato intra, o con un moto solo (lo ha già segnato il suo filtro dei bordi), vale per tutti i blocchi.
        if self.refs[1].first().is_none_or(|col| col.col[self.cur].intra != 0 || col.col[self.cur].one) {
            self.direct(Part { x: 0, y: 0, w: 4, h: 4, pred: 0 });
            return true;
        }
        (0..4).for_each(|k| self.direct8x8(k));
        false
    }

    fn direct8x8(&mut self, k: usize) {
        let (x0, y0, n) = ((k & 1) * 2, (k >> 1) * 2, self.direct_step());
        for y in (y0..y0 + 2).step_by(n) {
            for x in (x0..x0 + 2).step_by(n) {
                self.direct(Part { x, y, w: n, h: n, pred: 0 });
            }
        }
    }

    /// Il moto diretto di `p`, dal colocato del suo primo blocco.
    fn direct(&mut self, p: Part) {
        if self.h.direct_spatial { self.direct_in_space(p) } else { self.direct_in_time(p) }
    }

    /// Di quanti blocchi 4x4 in 4x4 cambia il moto diretto: con `direct_8x8_inference` tutto l'8x8 prende quello di un angolo.
    fn direct_step(&self) -> usize {
        if self.sps.direct_8x8_inference { 2 } else { 1 }
    }

    fn direct_in_space(&mut self, p: Part) {
        let (refs, mvs) = match self.spatial {
            Some(s) => s,
            None => {
                let whole = Part { x: 0, y: 0, w: 4, h: 4, pred: 3 };
                let mut refs = [0i8; 2];
                for (list, r) in refs.iter_mut().enumerate() {
                    let a = self.neighbour(list, self.blk_ab(-1, 0));
                    let b = self.neighbour(list, self.blk_ab(0, -1));
                    let mut c = self.neighbour(list, self.blk(4, -1));
                    if c.is_none() {
                        c = self.neighbour(list, self.blk_ab(-1, -1));
                    }
                    let min_pos = |x: i8, y: i8| if x >= 0 && y >= 0 { x.min(y) } else { x.max(y) };
                    let g = |n: Option<(i8, [i16; 2])>| n.map_or(-1, |n| n.0);
                    *r = min_pos(g(a), min_pos(g(b), g(c)));
                }
                let mut mvs = [[0i16; 2]; 2];
                if refs[0] < 0 && refs[1] < 0 {
                    refs = [0, 0];
                } else {
                    for list in 0..2 {
                        if refs[list] >= 0 {
                            mvs[list] = self.mvp(list, whole, refs[list]);
                        }
                    }
                }
                self.spatial = Some((refs, mvs));
                (refs, mvs)
            }
        };
        let long = self.refs[1].first().is_none_or(|f| f.long_term);
        let (_, mv_col, ref_col, _) = self.colocated(p.y * 4 + p.x);
        let zero = !long && ref_col == 0 && (-1..=1).contains(&mv_col[0]) && (-1..=1).contains(&mv_col[1]);
        for list in 0..2 {
            let mv = if refs[list] < 0 || (refs[list] == 0 && zero) { [0, 0] } else { mvs[list] };
            self.set_motion(list, p, refs[list], mv, false);
        }
    }

    fn direct_in_time(&mut self, p: Part) {
        let (_, mv_col, ref_col, id_col) = self.colocated(p.y * 4 + p.x);
        let r0 = if ref_col < 0 { 0 } else { self.refs[0].iter().position(|f| f.id == id_col).unwrap_or(0) as i8 };
        let (mut mv0, mut mv1) = (mv_col, [0i16, 0]);
        if let (Some(p0), Some(p1)) = (self.refs[0].get(r0 as usize), self.refs[1].first()) {
            let td = (p1.poc - p0.poc).clamp(-128, 127);
            if !p0.long_term && td != 0 {
                let tb = (self.pic.poc - p0.poc).clamp(-128, 127);
                let tx = (16384 + (td / 2).abs()) / td;
                let dsf = ((tb * tx + 32) >> 6).clamp(-1024, 1023);
                for c in 0..2 {
                    mv0[c] = ((dsf * mv_col[c] as i32 + 128) >> 8) as i16;
                    mv1[c] = mv0[c] - mv_col[c];
                }
            }
        }
        self.set_motion(0, p, r0, mv0, false);
        self.set_motion(1, p, 0, mv1, false);
    }

    // ---------------------------------------------------------------------------------------------------------------
    // Compensazione del moto.

    /// Un macroblocco tutto diretto; `whole` se si sa già che il moto è uno solo.
    fn predict_direct16(&mut self, whole: bool) {
        let m = self.mb();
        // Il caso più comune dei B_Skip: un blocco solo.
        let whole = whole || (0..2).all(|l| m.refi[l] == [m.refi[l][0]; 4] && m.mv[l] == [m.mv[l][0]; 16]);
        if whole {
            let pred = (m.refi[0][0] >= 0) as u8 | ((m.refi[1][0] >= 0) as u8) << 1;
            self.predict(Part { x: 0, y: 0, w: 4, h: 4, pred });
        } else {
            self.predict_direct(0..4);
        }
    }

    fn predict_direct(&mut self, blocks: impl Iterator<Item = usize>) {
        for k in blocks {
            let (x0, y0) = ((k & 1) * 2, (k >> 1) * 2);
            let m = self.mb();
            let i0 = y0 * 4 + x0;
            let same = [i0, i0 + 1, i0 + 4, i0 + 5].iter().all(|&i| m.mv[0][i] == m.mv[0][i0] && m.mv[1][i] == m.mv[1][i0]);
            let pred = (m.refi[0][k] >= 0) as u8 | ((m.refi[1][k] >= 0) as u8) << 1;
            if same {
                self.predict(Part { x: x0, y: y0, w: 2, h: 2, pred });
            } else {
                for i in [i0, i0 + 1, i0 + 4, i0 + 5] {
                    self.predict(Part { x: i % 4, y: i / 4, w: 1, h: 1, pred });
                }
            }
        }
    }

    /// Pesi per luma e croma di una partizione con questi indici (8.4.2.3).
    fn weights(&self, r0: i8, r1: i8) -> [Mix; 3] {
        if let Some(w) = &self.h.weights {
            let (l, c) = (self.h.luma_log2_denom as i32, self.h.chroma_log2_denom as i32);
            let get = |list: usize, r: i8| w[list].get(r.max(0) as usize).copied().unwrap_or_default();
            let (a, b) = (get(0, r0), get(1, r1));
            // Peso 1 e nessuno spostamento sulle liste usate: il risultato è proprio quello senza pesi (8-270, 8-273),
            // che scrive dritto nell'immagine senza passare da un buffer.
            let pick = |x: (i32, i32), y: (i32, i32), log: i32| {
                let one = |p: (i32, i32)| p == (1 << log, 0);
                if (r0 < 0 || one(x)) && (r1 < 0 || one(y)) { Mix::Plain } else { Mix::Weighted { log_wd: log, w: [x.0, y.0], o: [x.1, y.1] } }
            };
            return [pick(a.luma, b.luma, l), pick(a.chroma[0], b.chroma[0], c), pick(a.chroma[1], b.chroma[1], c)];
        }
        if self.h.kind == Kind::B && self.pps.weighted_bipred == 2 && r0 >= 0 && r1 >= 0 {
            let (p0, p1) = (self.refs[0][r0 as usize], self.refs[1][r1 as usize]);
            let td = (p1.poc - p0.poc).clamp(-128, 127);
            let (mut w0, mut w1) = (32, 32);
            if td != 0 && !p0.long_term && !p1.long_term {
                let tb = (self.pic.poc - p0.poc).clamp(-128, 127);
                let tx = (16384 + (td / 2).abs()) / td;
                let dsf = ((tb * tx + 32) >> 6).clamp(-1024, 1023);
                if (-64..=128).contains(&(dsf >> 2)) {
                    w0 = 64 - (dsf >> 2);
                    w1 = dsf >> 2;
                }
            }
            // Pesi uguali: ((32a + 32b + 32) >> 6) è proprio la media semplice.
            let m = if w0 == w1 { Mix::Plain } else { Mix::Weighted { log_wd: 5, w: [w0, w1], o: [0, 0] } };
            return [m; 3];
        }
        [Mix::Plain; 3]
    }

    fn predict(&mut self, p: Part) {
        crate::skip!(2);
        let k = (p.y / 2) * 2 + p.x / 2;
        let i = p.y * 4 + p.x;
        let (refi, mvs) = {
            let m = self.mb();
            ([m.refi[0][k], m.refi[1][k]], [m.mv[0][i], m.mv[1][i]])
        };
        let (r0, r1) = (refi[0], refi[1]);
        // I pesi dipendono solo dai due riferimenti, che quasi sempre sono quelli del blocco prima: rifarli ogni volta
        // costava una divisione a blocco.
        if self.mix.0 != Some([r0, r1]) {
            self.mix = (Some([r0, r1]), self.weights(r0, r1));
        }
        let (bx, by) = (self.mx * 16 + p.x as i32 * 4, self.my * 16 + p.y as i32 * 4);
        let (w, h) = (p.w * 4, p.h * 4);
        let refs: [Option<&Frame>; 2] = core::array::from_fn(|l| if refi[l] < 0 { None } else { self.refs[l].get(refi[l] as usize).copied() });
        for (f, mv) in refs.iter().zip(mvs) {
            if let Some(f) = f {
                f.rows.need(by + (mv[1] as i32 >> 2) + h as i32 + 2, self.idle);
            }
        }
        let Slice { pic, bufs, scratch, mix: (_, mixes), .. } = self;
        for plane in 0..3 {
            #[cfg(feature = "profile")]
            if plane > 0 && crate::profile::off(16) {
                continue;
            }
            #[cfg(feature = "trace")]
            let t0 = std::time::Instant::now();
            #[cfg(feature = "trace")]
            let _time = crate::Timer(plane, t0);
            let (pw, ph, x, y) = if plane == 0 { (w, h, bx, by) } else { (w / 2, h / 2, bx / 2, by / 2) };
            let dst = &mut pic.planes[plane];
            let stride = dst.width;
            let at = y as usize * stride + x as usize;
            let one = |f: &Frame, list: usize, out: &mut [u8], os: usize, sc: &mut inter::Scratch| {
                let mv = mvs[list];
                #[cfg(feature = "profile")]
                let mv = if plane == 0 && crate::profile::off(32) { [mv[0] & !3, mv[1] & !3] } else { mv };
                if plane == 0 {
                    #[cfg(feature = "trace")]
                    crate::count(w * h, (mv[0] & 3 != 0) as usize + (mv[1] & 3 != 0) as usize, refi[0] >= 0 && refi[1] >= 0);
                    inter::luma(&f.planes[0], x, y, mv, pw, ph, out, os, sc);
                } else {
                    inter::chroma(&f.planes[plane], x, y, mv, pw, ph, out, os, sc);
                }
            };
            match (refs, mixes[plane]) {
                // Una lista sola senza pesi: dritto nell'immagine.
                ([Some(f), None], Mix::Plain) => one(f, 0, &mut dst.data[at..], stride, scratch),
                ([None, Some(f)], Mix::Plain) => one(f, 1, &mut dst.data[at..], stride, scratch),
                ([None, None], _) => {}
                _ => {
                    for list in 0..2 {
                        if let Some(f) = refs[list] {
                            one(f, list, &mut bufs[list].0, 16, scratch);
                        }
                    }
                    #[cfg(feature = "profile")]
                    if crate::profile::off(64) {
                        continue;
                    }
                    #[cfg(feature = "trace")]
                    crate::count(1000 + plane, matches!(mixes[plane], Mix::Weighted { .. }) as usize, refs[0].is_some() && refs[1].is_some());
                    let (a, b) = (refs[0].map(|_| &bufs[0].0[..]), refs[1].map(|_| &bufs[1].0[..]));
                    #[cfg(feature = "trace")]
                    let _mix = crate::Timer(3 + plane, std::time::Instant::now());
                    inter::mix(mixes[plane], a, b, pw, ph, &mut dst.data, at, stride);
                }
            }
        }
    }
}
