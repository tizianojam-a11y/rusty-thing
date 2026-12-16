//! JPEG normali e progressivi, a colori o in grigio, già rimpiccioliti mentre si sciolgono.
//!
//! Fonte: ITU-T T.81. Un blocco di 8 × 8 punti è scritto come 64 frequenze: per averlo ridotto a 4 × 4, 2 × 2 o 1 × 1 bastano
//! le più basse, e il conto è più corto. Una foto da 12 megapixel per un riquadro da 400 punti si scioglie a un ottavo: di
//! ogni blocco serve solo la media.
//!
//! Un JPEG progressivo racconta l'immagine in più passate. Qui si tengono solo le frequenze che servono, e per le altre un
//! bit che dice se c'erano: le passate che correggono lo devono sapere.

use crate::{Error, Shrink, Step, Want, more, shrink, sound};
use alloc::{boxed::Box, vec, vec::Vec};

/// Le 64 frequenze, dalla più bassa: dove stanno nel blocco.
#[rustfmt::skip]
pub(crate) const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Memoria per le frequenze tenute da parte, al massimo: se non basta si rimpicciolisce di più.
const MOST_MEMORY: usize = 4 << 20;

/// Un codice di lunghezza variabile.
struct Huffman {
    /// Dai prossimi 9 bit: lunghezza e simbolo, o zero se è più lungo.
    quick: [u16; 512],
    /// Per ogni lunghezza, il primo codice che è più lungo, allineato a 16 bit; e quanto aggiungere per trovare il simbolo.
    end: [u32; 17],
    shift: [i32; 17],
    symbols: [u8; 256],
}

impl Huffman {
    fn new(counts: &[u8], symbols: &[u8]) -> Option<Box<Self>> {
        let mut h = Box::new(Self { quick: [0; 512], end: [0; 17], shift: [0; 17], symbols: [0; 256] });
        h.symbols.get_mut(..symbols.len())?.copy_from_slice(symbols);
        let (mut code, mut at) = (0u32, 0usize);
        for len in 1..=16usize {
            h.shift[len] = at as i32 - code as i32;
            for _ in 0..counts[len - 1] {
                if code >= 1 << len {
                    return None;
                }
                if len <= 9 {
                    let first = (code as usize) << (9 - len);
                    h.quick[first..first + (1 << (9 - len))].fill((len as u16) << 8 | *symbols.get(at)? as u16);
                }
                (code, at) = (code + 1, at + 1);
            }
            h.end[len] = code << (16 - len);
            code <<= 1;
        }
        Some(h)
    }
}

/// I bit già presi e non ancora usati, da un passo all'altro.
#[derive(Clone, Copy, Default)]
struct Rest {
    acc: u32,
    n: u32,
    /// Si è arrivati a un segno: da lì in poi sono zeri.
    marker: bool,
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    rest: Rest,
    last: bool,
    /// I byte sono finiti, e il file no.
    short: bool,
}

impl Bits<'_> {
    /// Almeno 17 bit, zeri compresi se il file è finito.
    #[inline(always)]
    fn fill(&mut self) {
        // Quasi sempre i prossimi due byte sono normali: si prendono insieme.
        if self.rest.n <= 16 {
            match self.data.get(self.at..self.at + 2) {
                Some(&[a, b]) if a != 0xFF && b != 0xFF && !self.rest.marker => {
                    self.rest.acc |= ((a as u32) << 8 | b as u32) << (16 - self.rest.n);
                    (self.rest.n, self.at) = (self.rest.n + 16, self.at + 2);
                }
                _ => self.fill_slowly(),
            }
        }
    }

    #[inline(never)]
    fn fill_slowly(&mut self) {
        while self.rest.n <= 24 {
            let mut byte = 0;
            if !self.rest.marker {
                match (self.data.get(self.at), self.data.get(self.at + 1)) {
                    (Some(0xFF), Some(0)) => (byte, self.at) = (0xFF, self.at + 2),
                    (Some(0xFF), Some(_)) => self.rest.marker = true,
                    (Some(0xFF), None) | (None, _) => self.short |= !self.last,
                    (Some(&b), _) => (byte, self.at) = (b, self.at + 1),
                }
            }
            self.rest.acc |= (byte as u32) << (24 - self.rest.n);
            self.rest.n += 8;
        }
    }

    /// I prossimi `n` bit, fino a 16.
    #[inline(always)]
    fn take(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        if self.rest.n < n {
            self.fill();
        }
        let v = self.rest.acc >> (32 - n);
        self.rest.acc <<= n;
        self.rest.n -= n;
        v
    }

    #[inline(always)]
    fn symbol(&mut self, h: &Huffman) -> Result<u8, Error> {
        self.fill();
        let q = h.quick[(self.rest.acc >> 23) as usize];
        if q != 0 {
            let len = q as u32 >> 8;
            self.rest.acc <<= len;
            self.rest.n -= len;
            return Ok(q as u8);
        }
        self.long(h)
    }

    /// Un simbolo raro, col codice più lungo di 9 bit.
    #[inline(never)]
    fn long(&mut self, h: &Huffman) -> Result<u8, Error> {
        let top = self.rest.acc >> 16;
        let len = (10..=16).find(|&len| top < h.end[len]).ok_or(Error::Broken)?;
        let at = (top >> (16 - len)) as i32 + h.shift[len];
        self.take(len as u32);
        h.symbols.get(at as usize).copied().ok_or(Error::Broken)
    }

    /// Un numero di `n` bit: la prima metà dei valori sono i negativi.
    #[inline(always)]
    fn number(&mut self, n: u32) -> i32 {
        let n = n.min(16);
        if n == 0 {
            return 0;
        }
        let v = self.take(n) as i32;
        if v < 1 << (n - 1) { v - (1 << n) + 1 } else { v }
    }

    /// Dopo un certo numero di blocchi il file può avere un segno da cui ripartire puliti.
    fn restart(&mut self) {
        (self.rest.acc, self.rest.n) = (0, 0);
        loop {
            match (self.data.get(self.at), self.data.get(self.at + 1)) {
                (Some(0xFF), Some(0xD0..=0xD7)) => {
                    self.at += 2;
                    self.rest.marker = false;
                    return;
                }
                (Some(0xFF), Some(1..=0xFE)) => return self.rest.marker = true,
                (Some(_), Some(_)) => self.at += 1,
                _ => return self.short |= !self.last,
            }
        }
    }
}

struct Component {
    id: u8,
    h: u32,
    v: u32,
    quant: u8,
    /// Di quanti punti è il lato di un blocco sciolto.
    n: usize,
    /// Blocchi per riga, arrotondati alle unità intere; e quelli veri, larghi e alti.
    across: usize,
    real: (u32, u32),
    /// Dove va ogni frequenza nel suo blocco, o [`NOWHERE`] se non serve; e quante ne servono.
    place: [u8; 64],
    slots: usize,
    dc: u8,
    ac: u8,
    last: i32,
    /// Una riga di unità, sciolta.
    plane: Vec<u8>,
    /// Le frequenze di tutta l'immagine, quando arriva in più passate.
    coefs: Vec<i16>,
    /// Quali frequenze di ogni blocco ci sono già. Vuoto se si tiene solo la media: le passate sulle altre si saltano.
    seen: Vec<u64>,
}

/// Memoria per tenere da parte un blocco di lato `n`.
fn kept(n: usize) -> usize {
    n * n * 2 + if n > 1 { 8 } else { 0 }
}

/// Una frequenza che non serve.
const NOWHERE: u8 = 255;

struct Frame {
    size: (u32, u32),
    progressive: bool,
    parts: Vec<Component>,
    most: (u32, u32),
    /// Unità: in orizzontale e in verticale.
    units: (u32, u32),
    /// Il lato di un blocco sciolto, per la componente più fitta; e l'immagine ridotta.
    n: usize,
    small: (u32, u32),
    shrink: Shrink,
    rgb: Vec<u8>,
    /// Le frequenze si tengono tutte fino alla fine.
    stored: bool,
    scans: u32,
}

/// Una passata.
#[derive(Clone)]
struct Scan {
    parts: Vec<usize>,
    from: usize,
    to: usize,
    high: u32,
    low: u32,
    row: u32,
    rest: Rest,
    /// Blocchi ancora da saltare.
    run: u32,
    /// Unità prima del prossimo segno di ripartenza.
    left: u32,
}

enum State {
    Headers,
    Scan(Scan),
    /// Una passata che non serve: si cerca dove finisce.
    Skip,
    /// Le passate sono finite, si disegna questa riga.
    Out(u32),
}

pub struct Jpeg {
    want: Want,
    turn: u8,
    quant: [Option<[u16; 64]>; 4],
    dc: [Option<Box<Huffman>>; 4],
    ac: [Option<Box<Huffman>>; 4],
    restart: u32,
    /// I tre colori sono già rosso, verde e blu.
    plain: bool,
    frame: Option<Frame>,
    state: State,
}

fn n16(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2).map_or(0, |b| (b[0] as usize) << 8 | b[1] as usize)
}

impl Jpeg {
    pub fn new(want: Want) -> Self {
        Self { want, turn: 1, quant: [None; 4], dc: [const { None }; 4], ac: [const { None }; 4], restart: 0, plain: false, frame: None, state: State::Headers }
    }

    pub fn step(&mut self, data: &[u8], last: bool) -> Result<Step, Error> {
        match &mut self.state {
            State::Headers => self.headers(data, last),
            State::Skip => match data.windows(2).position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xD0..=0xD7 | 0xFF)) {
                Some(at) => {
                    self.state = State::Headers;
                    Ok(Step::Going(at as u64))
                }
                None if last => self.over(),
                None if data.len() < 2 => Ok(Step::More(0)),
                None => Ok(Step::Going(data.len() as u64 - 1)),
            },
            State::Out(_) => self.draw(),
            State::Scan(_) => self.scan(data, last),
        }
    }

    /// Le passate sono finite, anche se il file è tronco: si disegna ciò che c'è.
    fn over(&mut self) -> Result<Step, Error> {
        match &mut self.frame {
            Some(f) if f.stored && f.scans > 0 => {
                self.state = State::Out(0);
                Ok(Step::Going(0))
            }
            Some(f) if f.shrink.taken() > 0 => Ok(Step::Done(f.shrink.finish(self.turn, f.size))),
            _ => Err(Error::Broken),
        }
    }

    fn headers(&mut self, data: &[u8], last: bool) -> Result<Step, Error> {
        let Some(start) = data.windows(2).position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xFF)) else {
            return match data.len() {
                _ if last => self.over(),
                0 | 1 => Ok(Step::More(0)),
                n => Ok(Step::Going(n as u64 - 1)),
            };
        };
        let (kind, data) = (data[start + 1], &data[start..]);
        match kind {
            0xD8 | 0x01 | 0xD0..=0xD7 => return Ok(Step::Going(start as u64 + 2)),
            0xD9 => return self.over(),
            _ => {}
        }
        if data.len() < 4 {
            return if last { self.over() } else { more(last) };
        }
        let len = n16(data, 2);
        if len < 2 {
            return Err(Error::Broken);
        }
        // Delle informazioni della macchina fotografica serve solo l'inizio, dove c'è com'era girata. Il resto si salta senza
        // leggerlo.
        let need = match kind {
            0xE1 => (2 + len).min(4096),
            0xC0..=0xCF | 0xDA | 0xDB | 0xDD | 0xEE => 2 + len,
            _ => 4,
        };
        let Some(b) = data.get(4..need) else { return if last { self.over() } else { more(last) } };
        match kind {
            0xDB => self.quants(b)?,
            0xC4 => self.codes(b)?,
            0xC0..=0xC2 => self.begin(b, kind == 0xC2)?,
            0xC3 | 0xC5..=0xCF => return Err(Error::Unsupported),
            0xDD => self.restart = n16(b, 0) as u32,
            0xE1 if self.frame.is_none() && !self.want.as_is => self.turn = turn(b).unwrap_or(self.turn),
            0xEE if b.starts_with(b"Adobe") && b.len() >= 12 => self.plain = b[11] == 0,
            0xDA => self.state = self.open(b)?,
            _ => {}
        }
        Ok(Step::Going((start + 2 + len) as u64))
    }

    fn quants(&mut self, mut b: &[u8]) -> Result<(), Error> {
        while let Some((&head, rest)) = b.split_first() {
            let each = if head >> 4 == 0 { 1 } else { 2 };
            let table = rest.get(..64 * each).ok_or(Error::Broken)?;
            let to = self.quant.get_mut(head as usize & 15).ok_or(Error::Broken)?;
            *to = Some(core::array::from_fn(|i| if each == 1 { table[i] as u16 } else { n16(table, 2 * i) as u16 }));
            b = &rest[64 * each..];
        }
        Ok(())
    }

    fn codes(&mut self, mut b: &[u8]) -> Result<(), Error> {
        while let Some((&head, rest)) = b.split_first() {
            let counts = rest.get(..16).ok_or(Error::Broken)?;
            let sum: usize = counts.iter().map(|&c| c as usize).sum();
            let symbols = rest.get(16..16 + sum).ok_or(Error::Broken)?;
            let tables = if head >> 4 == 0 { &mut self.dc } else { &mut self.ac };
            *tables.get_mut(head as usize & 15).ok_or(Error::Broken)? = Some(Huffman::new(counts, symbols).ok_or(Error::Broken)?);
            b = &rest[16 + sum..];
        }
        Ok(())
    }

    fn begin(&mut self, b: &[u8], progressive: bool) -> Result<(), Error> {
        if self.frame.is_some() || b.len() < 6 {
            return Err(Error::Broken);
        }
        let (size, count) = ((n16(b, 3) as u32, n16(b, 1) as u32), b[5] as usize);
        sound(size.0, size.1)?;
        if b[0] != 8 || !matches!(count, 1 | 3) {
            return Err(Error::Unsupported);
        }
        let rows = b.get(6..6 + 3 * count).ok_or(Error::Broken)?.as_chunks::<3>().0;
        // Da sola, una componente non ha bisogno di unità più grandi di un blocco.
        let sides = |hv: u8| if count == 1 { (1, 1) } else { (hv as u32 >> 4, hv as u32 & 15) };
        if rows.iter().any(|r| !(1..=4).contains(&sides(r[1]).0) || !(1..=4).contains(&sides(r[1]).1) || r[2] > 3) {
            return Err(Error::Broken);
        }
        let most = rows.iter().fold((1, 1), |m, r| (m.0.max(sides(r[1]).0), m.1.max(sides(r[1]).1)));
        let units = (size.0.div_ceil(8 * most.0), size.1.div_ceil(8 * most.1));
        let small = |n: usize| ((size.0 * n as u32).div_ceil(8), (size.1 * n as u32).div_ceil(8));
        // Chi ha metà dei punti in tutti e due i versi si scioglie al doppio: i colori non perdono niente.
        let side = |n: usize, hv: u8| {
            let (h, v) = sides(hv);
            let wider = (most.0 / h).min(most.1 / v) as usize;
            if wider.is_power_of_two() { (n * wider).min(8) } else { n }
        };
        let blocks = |hv: u8| units.0 as usize * units.1 as usize * (sides(hv).0 * sides(hv).1) as usize;
        let weight = |n: usize| rows.iter().map(|r| blocks(r[1]) * kept(side(n, r[1]))).sum::<usize>();

        let to = shrink::fit(size, shrink::room(&self.want, self.turn));
        let mut n = [1, 2, 4].into_iter().find(|&n| small(n).0 >= to.0 && small(n).1 >= to.1).unwrap_or(8);
        while progressive && weight(n) > MOST_MEMORY {
            if n == 1 {
                return Err(Error::Unsupported);
            }
            n /= 2;
        }
        let parts = rows
            .iter()
            .map(|r| {
                let ((h, v), own) = (sides(r[1]), side(n, r[1]));
                // Le frequenze tenute da parte stanno già in riga, larghe quanto il blocco sciolto.
                let place = ZIGZAG.map(|z| if z / 8 < own as u8 && z % 8 < own as u8 { z / 8 * own as u8 + z % 8 } else { NOWHERE });
                let across = (units.0 * h) as usize;
                let stored = if progressive { blocks(r[1]) } else { 0 };
                Component {
                    id: r[0],
                    h,
                    v,
                    quant: r[2],
                    n: own,
                    across,
                    real: ((size.0 * h).div_ceil(most.0).div_ceil(8), (size.1 * v).div_ceil(most.1).div_ceil(8)),
                    place,
                    slots: own * own,
                    dc: 0,
                    ac: 0,
                    last: 0,
                    plane: vec![0; across * own * v as usize * own],
                    coefs: vec![0; stored * own * own],
                    seen: vec![0; if own > 1 { stored } else { 0 }],
                }
            })
            .collect();
        if count == 3 && rows.iter().map(|r| r[0]).eq(*b"RGB") {
            self.plain = true;
        }
        let small = small(n);
        self.frame = Some(Frame {
            size,
            progressive,
            parts,
            most,
            units,
            n,
            small,
            shrink: Shrink::new(small, (to.0.min(small.0), to.1.min(small.1))),
            rgb: vec![0; small.0 as usize * 3],
            stored: progressive,
            scans: 0,
        });
        Ok(())
    }

    fn open(&mut self, b: &[u8]) -> Result<State, Error> {
        let f = self.frame.as_mut().ok_or(Error::Broken)?;
        let count = *b.first().ok_or(Error::Broken)? as usize;
        let (list, tail) = b[1..].split_at_checked(2 * count).ok_or(Error::Broken)?;
        let &[from, to, bits] = tail.first_chunk().ok_or(Error::Broken)?;
        let mut parts = Vec::new();
        for [id, tables] in list.as_chunks::<2>().0 {
            let i = f.parts.iter().position(|p| p.id == *id).filter(|i| !parts.contains(i)).ok_or(Error::Broken)?;
            (f.parts[i].dc, f.parts[i].ac, f.parts[i].last) = (tables >> 4 & 3, tables & 3, 0);
            parts.push(i);
        }
        let (from, to, high, low) = if f.progressive { (from as usize, to as usize, bits as u32 >> 4, bits as u32 & 15) } else { (0, 63, 0, 0) };
        let alone = !f.progressive || from == 0 && to == 0 || from > 0 && count == 1;
        if parts.is_empty() || from > to || to > 63 || low > 13 || !alone {
            return Err(Error::Broken);
        }
        // Un JPEG normale con una passata per componente: si tiene tutto come se fosse progressivo.
        if !f.progressive && count < f.parts.len() && !f.stored {
            let blocks = |p: &Component| p.across * (f.units.1 * p.v) as usize;
            if f.parts.iter().map(|p| blocks(p) * kept(p.n)).sum::<usize>() > MOST_MEMORY {
                return Err(Error::Unsupported);
            }
            let units = f.units.1;
            f.stored = true;
            for p in &mut f.parts {
                p.coefs = vec![0; p.across * (units * p.v) as usize * p.slots];
            }
        }
        f.scans += 1;
        if from > 0 && f.parts[parts[0]].n == 1 {
            return Ok(State::Skip);
        }
        Ok(State::Scan(Scan { parts, from, to, high, low, row: 0, rest: Rest::default(), run: 0, left: self.restart }))
    }

    fn scan(&mut self, data: &[u8], last: bool) -> Result<Step, Error> {
        if last && data.is_empty() {
            return self.over();
        }
        let (State::Scan(scan), Some(f)) = (&mut self.state, &mut self.frame) else { return Err(Error::Broken) };
        let single = scan.parts.len() == 1;
        let rows = if single { f.parts[scan.parts[0]].real.1 } else { f.units.1 };
        // Se i byte non bastano la riga si rifà da capo. Le passate che correggono cambiano ciò che c'era: lo si mette da parte.
        let before = (scan.clone(), f.parts.iter().map(|p| p.last).collect::<Vec<_>>());
        let first = |p: &Component| scan.row as usize * if single { 1 } else { p.v as usize } * p.across;
        let saved: Vec<(usize, usize, Vec<i16>, Vec<u64>)> = if last || scan.high == 0 {
            Vec::new()
        } else {
            let keep = |&i: &usize| {
                let (p, at) = (&f.parts[i], first(&f.parts[i]));
                let n = if single { 1 } else { p.v as usize } * p.across;
                (i, at, p.coefs[at * p.slots..(at + n) * p.slots].to_vec(), p.seen.get(at..at + n).unwrap_or_default().to_vec())
            };
            scan.parts.iter().map(keep).collect()
        };
        let mut bits = Bits { data, at: 0, rest: scan.rest, last, short: false };
        let tables = Tables { dc: &self.dc, ac: &self.ac, quant: &self.quant, restart: self.restart };
        let done = row(scan, f, &mut bits, &tables, single);
        if bits.short {
            f.parts.iter_mut().zip(before.1).for_each(|(p, last)| p.last = last);
            for (i, at, coefs, seen) in saved {
                let p = &mut f.parts[i];
                p.coefs[at * p.slots..][..coefs.len()].copy_from_slice(&coefs);
                if !seen.is_empty() {
                    p.seen[at..][..seen.len()].copy_from_slice(&seen);
                }
            }
            *scan = before.0;
            return Ok(Step::More(0));
        }
        if done.is_err() {
            // Rovinata da qui in poi: resta ciò che si è visto finora.
            return self.over();
        }
        (scan.rest, scan.row) = (bits.rest, scan.row + 1);
        let (row, at) = (scan.row, bits.at as u64);
        if !f.stored {
            f.emit(row - 1, self.plain);
            if row == rows {
                return self.over();
            }
        } else if row == rows {
            self.state = State::Headers;
        }
        Ok(Step::Going(at))
    }

    /// Una riga di unità dalle frequenze tenute da parte.
    fn draw(&mut self) -> Result<Step, Error> {
        let (State::Out(row), Some(f)) = (&mut self.state, &mut self.frame) else { return Err(Error::Broken) };
        for p in &mut f.parts {
            let quant = self.quant[p.quant as usize].as_ref().ok_or(Error::Broken)?;
            let stride = p.across * p.n;
            let mut scale = [0; 64];
            p.place.iter().zip(quant).filter(|(at, _)| **at != NOWHERE).for_each(|(&at, &q)| scale[at as usize & 63] = q);
            for by in 0..p.v as usize {
                let first = (*row as usize * p.v as usize + by) * p.across;
                for bx in 0..p.across {
                    let mut block = [0; 64];
                    for ((to, &v), &q) in block.iter_mut().zip(&p.coefs[(first + bx) * p.slots..][..p.slots]).zip(&scale) {
                        *to = v as i32 * q as i32;
                    }
                    inverse(&mut block, p.n, &mut p.plane[by * p.n * stride + bx * p.n..], stride);
                }
            }
        }
        f.emit(*row, self.plain);
        *row += 1;
        Ok(if *row == f.units.1 { Step::Done(f.shrink.finish(self.turn, f.size)) } else { Step::Going(0) })
    }
}

impl Frame {
    /// Le righe di un'unità, dai piani ai colori.
    fn emit(&mut self, row: u32, plain: bool) {
        let high = self.most.1 as usize * self.n;
        let wide = self.most.0 as usize * self.n;
        for y in 0..high {
            if row as usize * high + y >= self.small.1 as usize {
                return;
            }
            let line = |p: &Component| {
                let (y, stride) = (y * p.v as usize * p.n / high, p.across * p.n);
                y * stride..(y + 1) * stride
            };
            let rgb = self.rgb.as_chunks_mut::<3>().0;
            match &self.parts[..] {
                [a, b, c] => {
                    let (la, lb, lc) = (&a.plane[line(a)], &b.plane[line(b)], &c.plane[line(c)]);
                    let mut put = |x: usize, [y, cb, cr]: [u8; 3]| rgb[x] = if plain { [y, cb, cr] } else { color(y, cb, cr) };
                    let points = |p: &Component| p.h as usize * p.n;
                    if [a, b, c].iter().all(|p| points(p) == wide) {
                        (0..self.small.0 as usize).for_each(|x| put(x, [la[x], lb[x], lc[x]]));
                    } else {
                        let at = |p: &Component, x: usize| x * points(p) / wide;
                        (0..self.small.0 as usize).for_each(|x| put(x, [la[at(a, x)], lb[at(b, x)], lc[at(c, x)]]));
                    }
                }
                [a, ..] => rgb.iter_mut().zip(&a.plane[line(a)]).for_each(|(to, &v)| *to = [v; 3]),
                _ => return,
            }
            self.shrink.push(&self.rgb);
        }
    }
}

struct Tables<'a> {
    dc: &'a [Option<Box<Huffman>>; 4],
    ac: &'a [Option<Box<Huffman>>; 4],
    quant: &'a [Option<[u16; 64]>; 4],
    restart: u32,
}

/// Una riga di unità, o di blocchi se la componente è sola.
fn row(scan: &mut Scan, f: &mut Frame, bits: &mut Bits, t: &Tables, single: bool) -> Result<(), Error> {
    let across = if single { f.parts[scan.parts[0]].real.0 } else { f.units.0 };
    for x in 0..across as usize {
        if t.restart > 0 {
            if scan.left == 0 {
                bits.restart();
                scan.parts.iter().for_each(|&i| f.parts[i].last = 0);
                (scan.run, scan.left) = (0, t.restart);
            }
            scan.left -= 1;
        }
        for n in 0..scan.parts.len() {
            let p = &mut f.parts[scan.parts[n]];
            let (h, v) = if single { (1, 1) } else { (p.h as usize, p.v as usize) };
            let (dc, ac) = (t.dc[p.dc as usize].as_deref(), t.ac[p.ac as usize].as_deref());
            for i in 0..h * v {
                let (by, column) = (i / h, x * h + i % h);
                if f.stored {
                    let at = (scan.row as usize * v + by) * p.across + column;
                    stored(scan, p, at, f.progressive, bits, dc, ac)?;
                } else {
                    let quant = t.quant[p.quant as usize].as_ref().ok_or(Error::Broken)?;
                    let mut block = [0; 64];
                    sequential(&mut p.last, bits, dc.ok_or(Error::Broken)?, ac.ok_or(Error::Broken)?, &p.place, |k, at, v| {
                        block[at & 63] = v * quant[k & 63] as i32;
                    })?;
                    let stride = p.across * p.n;
                    inverse(&mut block, p.n, &mut p.plane[by * p.n * stride + column * p.n..], stride);
                }
                if bits.short {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

/// Un blocco di un JPEG normale: `put(k, posto, valore)` per ogni frequenza che c'è e che serve.
#[inline(always)]
fn sequential(last: &mut i32, bits: &mut Bits, dc: &Huffman, ac: &Huffman, place: &[u8; 64], mut put: impl FnMut(usize, usize, i32)) -> Result<(), Error> {
    let n = bits.symbol(dc)? as u32;
    *last = (*last + bits.number(n)).clamp(-32768, 32767);
    put(0, 0, *last);
    let mut k = 1;
    while k < 64 {
        let s = bits.symbol(ac)?;
        let (zeros, n) = (s as usize >> 4, s as u32 & 15);
        if n == 0 {
            if zeros < 15 {
                break;
            }
            k += 16;
            continue;
        }
        k += zeros;
        match place.get(k) {
            None => return Err(Error::Broken),
            Some(&NOWHERE) => _ = bits.take(n),
            Some(&at) => put(k, at as usize, bits.number(n)),
        }
        k += 1;
    }
    Ok(())
}

/// Un blocco di una passata, nelle frequenze tenute da parte. T.81, allegato G.
fn stored(scan: &mut Scan, p: &mut Component, at: usize, progressive: bool, bits: &mut Bits, dc: Option<&Huffman>, ac: Option<&Huffman>) -> Result<(), Error> {
    let base = at * p.slots;
    if !progressive {
        let mut last = p.last;
        sequential(&mut last, bits, dc.ok_or(Error::Broken)?, ac.ok_or(Error::Broken)?, &p.place, |_, at, v| p.coefs[base + at] = v as i16)?;
        p.last = last;
        return Ok(());
    }
    if scan.from == 0 {
        if scan.high == 0 {
            let n = bits.symbol(dc.ok_or(Error::Broken)?)? as u32;
            p.last = (p.last + bits.number(n)).clamp(-32768, 32767);
            p.coefs[base] = (p.last << scan.low) as i16;
        } else if bits.take(1) == 1 {
            p.coefs[base] |= 1 << scan.low;
        }
        return Ok(());
    }
    let ac = ac.ok_or(Error::Broken)?;
    let mut k = scan.from;
    if scan.high == 0 {
        if scan.run > 0 {
            scan.run -= 1;
            return Ok(());
        }
        while k <= scan.to {
            let s = bits.symbol(ac)?;
            let (zeros, n) = (s as usize >> 4, s as u32 & 15);
            if n == 0 {
                if zeros < 15 {
                    scan.run = (1 << zeros) - 1 + bits.take(zeros as u32);
                    break;
                }
                k += 16;
                continue;
            }
            k += zeros;
            let v = bits.number(n) << scan.low;
            if k > 63 {
                return Err(Error::Broken);
            }
            p.seen[at] |= 1 << k;
            if p.place[k] != NOWHERE {
                p.coefs[base + p.place[k] as usize] = v as i16;
            }
            k += 1;
        }
        return Ok(());
    }
    // Una passata che aggiunge un bit: a chi c'era già, e a qualcuno di nuovo.
    let one = 1i16 << scan.low;
    let seen = &mut p.seen[at];
    let coefs = &mut p.coefs[base..base + p.slots];
    let place = &p.place;
    let refine = |coefs: &mut [i16], bits: &mut Bits, k: usize| {
        if bits.take(1) == 1 && place[k] != NOWHERE {
            let v = &mut coefs[place[k] as usize];
            *v = v.wrapping_add(if *v >= 0 { one } else { -one });
        }
    };
    // Si salta da una frequenza che c'è alla prossima, senza guardare quelle in mezzo.
    let next = |seen: u64, k: usize| match seen.checked_shr(k as u32) {
        None | Some(0) => 64,
        Some(rest) => k + rest.trailing_zeros() as usize,
    };
    while scan.run == 0 && k <= scan.to {
        let s = bits.symbol(ac)?;
        let (mut zeros, n) = (s as usize >> 4, s as u32 & 15);
        let mut fresh = 0;
        if n > 0 {
            fresh = if bits.take(1) == 1 { one } else { -one };
        } else if zeros < 15 {
            scan.run = (1 << zeros) + bits.take(zeros as u32);
            break;
        }
        loop {
            let there = next(*seen, k);
            if there > scan.to || there - k > zeros {
                k += zeros;
                if fresh != 0 && k <= scan.to {
                    *seen |= 1 << k;
                    if place[k] != NOWHERE {
                        coefs[place[k] as usize] = fresh;
                    }
                }
                k += 1;
                break;
            }
            zeros -= there - k;
            refine(coefs, bits, there);
            k = there + 1;
        }
    }
    if scan.run > 0 {
        k = next(*seen, k);
        while k <= scan.to {
            refine(coefs, bits, k);
            k = next(*seen, k + 1);
        }
        scan.run -= 1;
    }
    Ok(())
}

/// Dalla luminosità e due differenze ai tre colori (JFIF).
fn color(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let (y, cb, cr) = (((y as i32) << 16) + (1 << 15), cb as i32 - 128, cr as i32 - 128);
    [y + 91_881 * cr, y - 22_554 * cb - 46_802 * cr, y + 116_130 * cb].map(|v| (v >> 16).clamp(0, 255) as u8)
}

/// cos(k · π / 16) · 8192, un giro intero.
const COS: [i32; 32] = {
    const Q: [i32; 9] = [8192, 8035, 7568, 6811, 5793, 4551, 3135, 1598, 0];
    let mut t = [0; 32];
    let mut k = 0;
    while k < 32 {
        let near = if k > 16 { 32 - k } else { k };
        t[k] = if near <= 8 { Q[near] } else { -Q[16 - near] };
        k += 1;
    }
    t
};

const fn cos(k: usize) -> i32 {
    COS[k]
}

/// Un giro di 4 frequenze: 6 moltiplicazioni. Il risultato ha 13 bit di decimali in più.
#[inline(always)]
fn four([a, b, c, d]: [i32; 4]) -> [i32; 4] {
    let (even, less) = (a.wrapping_add(c).wrapping_mul(cos(4)), a.wrapping_sub(c).wrapping_mul(cos(4)));
    let odd = b.wrapping_mul(cos(2)).wrapping_add(d.wrapping_mul(cos(6)));
    let side = b.wrapping_mul(cos(6)).wrapping_sub(d.wrapping_mul(cos(2)));
    [even.wrapping_add(odd), less.wrapping_add(side), less.wrapping_sub(side), even.wrapping_sub(odd)]
}

/// Un giro di 8: le frequenze pari sono un giro di 4, e le dispari cambiano segno da una metà all'altra.
#[inline(always)]
fn eight(v: [i32; 8]) -> [i32; 8] {
    let even = four([v[0], v[2], v[4], v[6]]);
    let odd: [i32; 4] = core::array::from_fn(|x| [1, 3, 5, 7].iter().fold(0i32, |s, &u| s.wrapping_add(v[u].wrapping_mul(cos((2 * x + 1) * u % 32)))));
    core::array::from_fn(|x| if x < 4 { even[x].wrapping_add(odd[x]) } else { even[7 - x].wrapping_sub(odd[7 - x]) })
}

/// Dalle frequenze ai punti, `n` × `n`, con le frequenze in riga larghe `n`. I numeri di un file rovinato fanno il giro
/// senza fermare niente.
#[inline(always)]
fn inverse(block: &mut [i32; 64], n: usize, to: &mut [u8], stride: usize) {
    if n == 1 {
        to[0] = (block[0].wrapping_add(4) >> 3).wrapping_add(128).clamp(0, 255) as u8;
        return;
    }
    spread(block, n, to, stride);
}

#[inline(never)]
fn spread(block: &mut [i32; 64], n: usize, to: &mut [u8], stride: usize) {
    if block[1..n * n].iter().all(|v| *v == 0) {
        let flat = (block[0].wrapping_add(4) >> 3).wrapping_add(128).clamp(0, 255) as u8;
        to.chunks_mut(stride).take(n).for_each(|row| row[..n].fill(flat));
        return;
    }
    match n {
        2 => turns::<2>(block, to, stride, |[a, b]| [a.wrapping_add(b).wrapping_mul(cos(4)), a.wrapping_sub(b).wrapping_mul(cos(4))]),
        4 => turns::<4>(block, to, stride, four),
        _ => turns::<8>(block, to, stride, eight),
    }
}

/// Prima le colonne, poi le righe. 13 bit di decimali a ogni passaggio, e due metà da dividere.
#[inline(always)]
fn turns<const N: usize>(block: &mut [i32; 64], to: &mut [u8], stride: usize, turn: impl Fn([i32; N]) -> [i32; N]) {
    let (rows, _) = block.as_chunks_mut::<N>();
    let rows = &mut rows[..N];
    for u in 0..N {
        let column: [i32; N] = core::array::from_fn(|v| rows[v][u]);
        if column[1..].iter().all(|v| *v == 0) {
            let flat = column[0].wrapping_mul(cos(4)).wrapping_add(512) >> 10;
            rows.iter_mut().for_each(|r| r[u] = flat);
            continue;
        }
        let out = turn(column);
        rows.iter_mut().zip(out).for_each(|(r, v)| r[u] = v.wrapping_add(512) >> 10);
    }
    for (row, to) in rows.iter().zip(to.chunks_mut(stride)) {
        let out = turn(*row);
        to[..N].iter_mut().zip(out).for_each(|(to, v)| *to = ((v.wrapping_add(1 << 17) >> 18) + 128).clamp(0, 255) as u8);
    }
}

/// Com'era girata la macchina fotografica: il valore 0x0112 di EXIF.
pub(crate) fn turn(b: &[u8]) -> Option<u8> {
    let b = b.strip_prefix(b"Exif\0\0")?;
    let small = b.starts_with(b"II");
    let n = |at: usize, len: usize| {
        let b = b.get(at..at + len)?;
        Some(b.iter().enumerate().fold(0usize, |n, (i, &v)| n | (v as usize) << (8 * if small { i } else { len - 1 - i })))
    };
    let at = n(4, 4)?.min(1 << 16);
    let entry = (0..n(at, 2)?).map(|i| at + 2 + 12 * i).find(|&e| n(e, 2) == Some(0x0112))?;
    n(entry + 8, 2).filter(|v| (1..=8).contains(v)).map(|v| v as u8)
}
