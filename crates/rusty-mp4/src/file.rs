//! I file MP4 normali (`.mp4`, `.m4v`, `.mov`), quelli che si salvano sul PC o sul telefono: una scatola `moov` sola, in testa
//! o in coda al file, con l'indice di ogni campione in tabelle compresse (ISO/IEC 14496-12, 8.6 e 8.7).
//!
//! Le tabelle restano com'erano, dentro i byte di `moov`: un film di due ore ha mezzo milione di campioni, e srotolarle
//! costerebbe 12 MB. Un [`Cursor`] ci cammina sopra un campione alla volta, e ne nasce uno in qualunque punto.
//!
//! Chi legge il file trova `moov` saltando di scatola in scatola con [`header`], e poi lo dà a [`Movie::new`].

use crate::{Codec, Got, Sample, Track, boxes, describe, find, path, u32_at, u64_at};
use alloc::{sync::Arc, vec::Vec};

/// La testa di una scatola del file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: [u8; 4],
    /// Byte della testa e di tutta la scatola. `None`: arriva alla fine del file.
    pub head: u64,
    pub len: Option<u64>,
}

/// Quanti byte servono a [`header`].
pub const HEADER: usize = 16;

/// Legge la testa di una scatola; `None` se i byte non bastano o non torna.
pub fn header(d: &[u8]) -> Option<Header> {
    let kind = d.get(4..8)?.try_into().ok()?;
    let (head, len) = match u32_at(d, 0).ok()? {
        0 => (8, None),
        1 => (16, Some(u64_at(d, 8).ok()?)),
        n => (8, Some(n as u64)),
    };
    len.is_none_or(|l| l >= head).then_some(Header { kind, head, len })
}

/// Un file aperto: il primo video e il primo suono, se ci sono.
pub struct Movie {
    pub video: Option<Reel>,
    pub sound: Option<Reel>,
    /// I campioni stanno in frammenti (`moof`), non qui: le tabelle sono vuote.
    pub fragmented: bool,
}

/// Una tabella dentro `moov`: dove comincia la prima voce, e quante sono.
#[derive(Clone, Copy, Default, Debug)]
struct Table {
    at: usize,
    count: u32,
}

impl Table {
    /// `body` comincia al byte `at` di `moov`; le voci, lunghe `entry` byte, dopo `skip`, e quante sono sta subito prima.
    fn new(at: usize, body: &[u8], skip: usize, entry: usize) -> Got<Self> {
        let count = u32_at(body, skip - 4)?;
        // Una tabella che dichiara più di quel che c'è: ci si ferma a quello che c'è.
        let most = body.len().saturating_sub(skip) / entry.max(1);
        Ok(Self { at: at + skip, count: if entry == 0 { count } else { count.min(most as u32) } })
    }
}

/// Una traccia e le sue tabelle.
#[derive(Clone)]
pub struct Reel {
    pub track: Track,
    /// Il tempo della traccia (nei suoi tic) in cui comincia il film: la lista dei tagli (`elst`) toglie così il ritardo dei
    /// quadri B e i blocchi di avviamento dell'AAC, e la durata da lì, in microsecondi.
    pub zero: i64,
    pub duration_us: u64,
    pub count: u32,
    moov: Arc<Vec<u8>>,
    /// Durate, scarti, campioni per blocco, misure, posti dei blocchi, quadri chiave.
    stts: Table,
    ctts: Table,
    stsc: Table,
    stsz: Table,
    /// Tutti i campioni sono lunghi così, se non è zero.
    size: u32,
    chunks: Table,
    /// I posti dei blocchi sono a 64 bit.
    wide: bool,
    /// Senza tabella ogni campione è chiave.
    keys: Option<Table>,
}

/// Un punto della traccia: il prossimo campione che darà [`Reel::next`].
#[derive(Clone, Debug, Default)]
pub struct Cursor {
    pub index: u32,
    time: u64,
    /// Voce e campioni che le restano.
    stts: (u32, u32),
    ctts: (u32, u32),
    /// Voce di `stsc`, blocco (da zero), campioni che gli restano, posto nel file del prossimo.
    run: u32,
    chunk: u32,
    left: u32,
    at: u64,
    /// La prima voce dei quadri chiave non ancora passata.
    key: u32,
}

impl Movie {
    /// `moov`: il contenuto della scatola, senza la sua testa.
    pub fn new(moov: Vec<u8>) -> Got<Self> {
        let moov = Arc::new(moov);
        let mvhd = find(&moov, b"mvhd")?;
        let scale = if mvhd.first() == Some(&1) { u32_at(mvhd, 20)? } else { u32_at(mvhd, 12)? }.max(1);
        let mut m = Self { video: None, sound: None, fragmented: find(&moov, b"mvex").is_ok() };
        for b in boxes(&moov) {
            let b = b?;
            if &b.kind != b"trak" {
                continue;
            }
            let Ok(hdlr) = path(b.body, &[b"mdia", b"hdlr"]) else { continue };
            let slot = match hdlr.get(8..12) {
                Some(b"vide") => &mut m.video,
                Some(b"soun") => &mut m.sound,
                _ => continue,
            };
            // La copertina di un disco è un "video" di un quadro solo: vale solo se non c'è altro.
            if slot.as_ref().is_some_and(|r| !matches!(r.track.codec, Codec::Other(_))) {
                continue;
            }
            // Una traccia rotta non toglie le altre.
            if let Ok(r) = Reel::new(&moov, b.body, scale) {
                *slot = Some(r);
            }
        }
        Ok(m)
    }
}

impl Reel {
    fn new(moov: &Arc<Vec<u8>>, trak: &[u8], movie_scale: u32) -> Got<Self> {
        let track = describe(moov, trak)?;
        let stbl = path(trak, &[b"mdia", b"minf", b"stbl"])?;
        // Le tabelle sono pezzi di `moov`: dove, lo dice la distanza fra i due puntatori.
        let base = moov.as_ptr() as usize;
        let table = |kind: &[u8; 4], skip: usize, entry: usize| -> Got<Table> {
            let b = find(stbl, kind)?;
            Table::new(b.as_ptr() as usize - base, b, skip, entry)
        };
        let size = u32_at(find(stbl, b"stsz")?, 4)?;
        let stsz = table(b"stsz", 12, if size == 0 { 4 } else { 0 })?;
        let (chunks, wide) = match table(b"stco", 8, 4) {
            Ok(t) => (t, false),
            Err(_) => (table(b"co64", 8, 8)?, true),
        };
        let mut r = Self {
            zero: 0,
            duration_us: 0,
            count: stsz.count,
            moov: moov.clone(),
            stts: table(b"stts", 8, 8)?,
            ctts: table(b"ctts", 8, 8).unwrap_or_default(),
            stsc: table(b"stsc", 8, 12)?,
            stsz,
            size,
            chunks,
            wide,
            keys: table(b"stss", 8, 4).ok(),
            track,
        };
        let scale = r.track.timescale.max(1) as u64;
        if let Ok(elst) = path(trak, &[b"edts", b"elst"]) {
            r.zero = cut(elst, scale, movie_scale as u64).unwrap_or(0);
        }
        let ticks: u64 = (0..r.stts.count).map(|k| r.word(r.stts, k, 8, 0) as u64 * r.word(r.stts, k, 8, 4) as u64).sum();
        // I quadri B spostano in avanti di tanto tutti i tempi di visione, l'ultimo compreso.
        let late = r.next(&mut r.cursor(0)).map_or(0, |(_, s)| s.offset);
        r.duration_us = r.us(ticks as i64 + late as i64).max(0) as u64;
        Ok(r)
    }

    /// La parola al byte `more` della voce `k`, lunga `entry`. La voce c'è: lo garantisce [`Table::new`].
    fn word(&self, t: Table, k: u32, entry: usize, more: usize) -> u32 {
        u32_at(&self.moov, t.at + k as usize * entry + more).unwrap_or(0)
    }

    /// Un tempo della traccia, in microsecondi dall'inizio del film.
    pub fn us(&self, ticks: i64) -> i64 {
        ((ticks - self.zero) as i128 * 1_000_000 / self.track.timescale.max(1) as i128) as i64
    }

    fn len(&self, i: u32) -> u32 {
        if self.size != 0 { self.size } else { self.word(self.stsz, i, 4, 0) }
    }

    fn chunk_at(&self, k: u32) -> u64 {
        if self.wide { u64_at(&self.moov, self.chunks.at + k as usize * 8).unwrap_or(0) } else { self.word(self.chunks, k, 4, 0) as u64 }
    }

    /// Quanti campioni ha ogni blocco della voce `run`, e il blocco (da zero) dove comincia la prossima.
    fn run(&self, run: u32) -> (u32, u32) {
        let next = if run + 1 < self.stsc.count { self.word(self.stsc, run + 1, 12, 0).saturating_sub(1) } else { u32::MAX };
        (self.word(self.stsc, run, 12, 4), next)
    }

    /// Il prossimo campione: dove comincia nel file, e il resto (con `at` a zero).
    pub fn next(&self, c: &mut Cursor) -> Option<(u64, Sample)> {
        if c.index >= self.count {
            return None;
        }
        while c.left == 0 {
            c.chunk += 1;
            if c.chunk >= self.chunks.count {
                return None;
            }
            while c.run + 1 < self.stsc.count && self.run(c.run).1 <= c.chunk {
                c.run += 1;
            }
            (c.left, c.at) = (self.run(c.run).0, self.chunk_at(c.chunk));
        }
        let step = |t: Table, (k, left): &mut (u32, u32)| {
            while *left == 0 && *k + 1 < t.count {
                *k += 1;
                *left = self.word(t, *k, 8, 0);
            }
            *left = left.saturating_sub(1);
            if *k < t.count { self.word(t, *k, 8, 4) } else { 0 }
        };
        let duration = step(self.stts, &mut c.stts);
        let offset = step(self.ctts, &mut c.ctts) as i32;
        let key = match self.keys {
            None => true,
            Some(t) => {
                let is = c.key < t.count && self.word(t, c.key, 4, 0) == c.index + 1;
                c.key += is as u32;
                is
            }
        };
        let len = self.len(c.index);
        let out = (c.at, Sample { at: 0, len, time: c.time, duration, offset, key });
        c.at += len as u64;
        c.time += duration as u64;
        c.left -= 1;
        c.index += 1;
        Some(out)
    }

    /// Il punto del campione `index`.
    pub fn cursor(&self, index: u32) -> Cursor {
        let mut c = Cursor { index, ..Cursor::default() };
        // Il campione `index` in una tabella di (quanti, valore): la voce e quanti gliene restano. `each` le vede passare.
        let find = |t: Table, each: &mut dyn FnMut(u32, u32)| {
            let mut before = 0;
            for k in 0..t.count {
                let n = self.word(t, k, 8, 0);
                let inside = (index - before).min(n);
                each(inside, self.word(t, k, 8, 4));
                if inside < n {
                    return (k, n - inside);
                }
                before += n;
            }
            (t.count.saturating_sub(1), 0)
        };
        let mut time = 0;
        c.stts = find(self.stts, &mut |n, delta| time += n as u64 * delta as u64);
        c.time = time;
        c.ctts = find(self.ctts, &mut |_, _| ());
        // Il blocco: ogni voce di `stsc` vale per una fila di blocchi uguali.
        let (mut left, mut first) = (index, 0);
        for run in 0..self.stsc.count {
            let (per, next) = self.run(run);
            let next = next.min(self.chunks.count);
            let here = next.saturating_sub(first) as u64 * per as u64;
            if per > 0 && (left as u64) < here {
                (c.run, c.chunk) = (run, first + left / per);
                let inside = left % per;
                c.left = per - inside;
                c.at = self.chunk_at(c.chunk) + (index - inside..index).map(|i| self.len(i) as u64).sum::<u64>();
                break;
            }
            left -= here.min(left as u64) as u32;
            first = next;
        }
        if let Some(t) = self.keys {
            c.key = self.keys_before(t, index);
        }
        c
    }

    /// Quanti quadri chiave ci sono prima del campione `index`.
    fn keys_before(&self, t: Table, index: u32) -> u32 {
        let (mut a, mut b) = (0, t.count);
        while a < b {
            let m = (a + b) / 2;
            if self.word(t, m, 4, 0) <= index { a = m + 1 } else { b = m }
        }
        a
    }

    /// Il campione che si decodifica all'istante `us` del film.
    fn index_at(&self, us: u64) -> u32 {
        let t = (us as u128 * self.track.timescale as u128 / 1_000_000) as i64 + self.zero;
        let (mut t, mut before) = (t.max(0) as u64, 0u32);
        for k in 0..self.stts.count {
            let (n, delta) = (self.word(self.stts, k, 8, 0), self.word(self.stts, k, 8, 4) as u64);
            if delta > 0 && t < n as u64 * delta {
                return (before + (t / delta) as u32).min(self.count.saturating_sub(1));
            }
            t = t.saturating_sub(n as u64 * delta);
            before += n;
        }
        self.count.saturating_sub(1)
    }

    /// Da dove si può cominciare a decodificare per vedere l'istante `us` del film: il quadro chiave più vicino. Dà anche
    /// l'istante vero, in microsecondi.
    pub fn seek(&self, us: u64) -> (Cursor, u64) {
        let mut index = self.index_at(us);
        if let Some(t) = self.keys.filter(|t| t.count > 0) {
            let k = self.keys_before(t, index);
            let key = |k: u32| self.word(t, k, 4, 0).saturating_sub(1).min(self.count.saturating_sub(1));
            let before = key(k.saturating_sub(1));
            let near = |i: u32| self.shown(i).abs_diff(us);
            index = if k > 0 && k < t.count && near(key(k)) < near(before) { key(k) } else { before };
        }
        (self.cursor(index), self.shown(index))
    }

    /// Il campione che suona all'istante `us` del film, o l'ultimo prima. Dà anche il suo istante, che può essere negativo.
    pub fn at(&self, us: u64) -> (Cursor, i64) {
        let c = self.cursor(self.index_at(us));
        let start = self.us(c.time as i64);
        (c, start)
    }

    /// Quando si mostra il campione `index`, in microsecondi dall'inizio del film.
    fn shown(&self, index: u32) -> u64 {
        self.next(&mut self.cursor(index)).map_or(0, |(_, s)| self.us(s.shown()).max(0) as u64)
    }
}

/// Il tempo della traccia in cui comincia il film, dalla lista dei tagli: le attese vuote in testa lo spostano indietro. Dei
/// tagli in mezzo non si tiene conto.
fn cut(elst: &[u8], scale: u64, movie_scale: u64) -> Got<i64> {
    let (wide, count) = (elst.first() == Some(&1), u32_at(elst, 4)?);
    let mut wait = 0;
    for k in 0..count as usize {
        let (lasts, from) = if wide { (u64_at(elst, 8 + 20 * k)?, u64_at(elst, 16 + 20 * k)? as i64) } else { (u32_at(elst, 8 + 12 * k)? as u64, u32_at(elst, 12 + 12 * k)? as i32 as i64) };
        if from >= 0 {
            return Ok(from - wait);
        }
        wait += (lasts as u128 * scale as u128 / movie_scale as u128) as i64;
    }
    Ok(-wait)
}
