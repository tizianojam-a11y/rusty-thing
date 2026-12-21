//! MP4 a frammenti (ISO/IEC 14496-12), come i flussi DASH di YouTube: una testa (`ftyp` e `moov`), l'indice dei pezzi
//! (`sidx`), e poi pezzi `moof` + `mdat`. Un flusso ha una traccia sola: video H.264 (`avc1`) o suono AAC (`mp4a`).
//!
//! Si legge senza copiare: la testa dà [`Track`], l'indice dà dove sta ogni pezzo ([`Piece`]), e ogni pezzo scaricato
//! dà i suoi campioni ([`Sample`]), con il posto dentro i byte del pezzo.
//!
//! I file normali, quelli salvati su una scheda o su un PC, hanno un indice diverso: li legge [`file`].

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

pub mod file;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Mancano byte: il file è tagliato, o il pezzo non è intero.
    Short,
    /// Una scatola che non torna.
    Broken,
    /// Manca ciò che serve (la traccia, la sua descrizione, l'indice).
    Missing,
}

type Got<T> = Result<T, Error>;

/// Che cosa c'è nella traccia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Codec {
    /// H.264: misure, byte della lunghezza di ogni NAL (di solito 4), e i parametri (SPS e PPS) senza lunghezza.
    Avc { width: u16, height: u16, profile: u8, level: u8, nal_length: u8, sps: Vec<Vec<u8>>, pps: Vec<Vec<u8>> },
    /// AAC: la `AudioSpecificConfig` intera, canali e frequenza della descrizione.
    Aac { config: Vec<u8>, channels: u16, rate: u32 },
    /// Altro: il nome della descrizione.
    Other([u8; 4]),
}

/// La traccia della testa.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub id: u32,
    /// Tic al secondo dei tempi di questa traccia.
    pub timescale: u32,
    pub codec: Codec,
    /// I valori di partenza dei campioni (`trex`), quando il frammento non li dice.
    pub duration: u32,
    pub size: u32,
    pub flags: u32,
}

/// Un pezzo dell'indice: dove sta nel file, quanto è lungo, e il tempo che copre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub at: u64,
    pub len: u32,
    /// Tempo d'inizio e durata, nei tic dell'indice.
    pub start: u64,
    pub duration: u32,
}

/// L'indice: tic al secondo e pezzi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub timescale: u32,
    pub pieces: Vec<Piece>,
}

impl Index {
    /// Il pezzo che contiene il secondo `s`, contato dall'inizio del primo pezzo (che può non essere zero: i quadri B
    /// spostano in avanti il primo quadro mostrato).
    pub fn at_second(&self, s: f32) -> Option<usize> {
        let zero = self.pieces.first()?.start;
        let t = zero + (s.max(0.0) as f64 * self.timescale as f64) as u64;
        self.pieces.iter().rposition(|p| p.start <= t)
    }
}

/// Un campione di un pezzo: un quadro o un blocco di suono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// Dove comincia, dentro i byte del pezzo (`moof` compreso).
    pub at: usize,
    pub len: u32,
    /// Tempo di decodifica, durata e scarto fino al tempo in cui si mostra, nei tic della traccia.
    pub time: u64,
    pub duration: u32,
    pub offset: i32,
    /// Si può cominciare da qui (quadro chiave).
    pub key: bool,
}

impl Sample {
    /// Quando si mostra, nei tic della traccia.
    pub fn shown(&self) -> i64 {
        self.time as i64 + self.offset as i64
    }
}

/// Una scatola: nome, contenuto, e dove finisce.
struct Bx<'a> {
    kind: [u8; 4],
    body: &'a [u8],
    /// Dove comincia la scatola, dentro i byte dati a [`boxes`].
    at: usize,
    len: usize,
}

/// Le scatole una dopo l'altra. Se l'ultima è tagliata si ferma con `Short`.
fn boxes(d: &[u8]) -> impl Iterator<Item = Got<Bx<'_>>> {
    let mut i = 0;
    core::iter::from_fn(move || {
        if i >= d.len() {
            return None;
        }
        let r = (|| {
            let size = u32_at(d, i)? as usize;
            let kind: [u8; 4] = d.get(i + 4..i + 8).ok_or(Error::Short)?.try_into().unwrap();
            let (head, len) = match size {
                1 => (16, u64_at(d, i + 8)? as usize),
                0 => (8, d.len() - i),
                n => (8, n),
            };
            if len < head {
                return Err(Error::Broken);
            }
            let body = d.get(i + head..i + len).ok_or(Error::Short)?;
            Ok(Bx { kind, body, at: i, len })
        })();
        match r {
            Ok(b) => {
                i += b.len;
                Some(Ok(b))
            }
            Err(e) => {
                i = d.len();
                Some(Err(e))
            }
        }
    })
}

fn find<'a>(d: &'a [u8], kind: &[u8; 4]) -> Got<&'a [u8]> {
    for b in boxes(d) {
        let b = b?;
        if &b.kind == kind {
            return Ok(b.body);
        }
    }
    Err(Error::Missing)
}

fn path<'a>(mut d: &'a [u8], kinds: &[&[u8; 4]]) -> Got<&'a [u8]> {
    for k in kinds {
        d = find(d, k)?;
    }
    Ok(d)
}

fn u16_at(d: &[u8], i: usize) -> Got<u16> {
    Ok(u16::from_be_bytes(d.get(i..i + 2).ok_or(Error::Short)?.try_into().unwrap()))
}

fn u32_at(d: &[u8], i: usize) -> Got<u32> {
    Ok(u32::from_be_bytes(d.get(i..i + 4).ok_or(Error::Short)?.try_into().unwrap()))
}

fn u64_at(d: &[u8], i: usize) -> Got<u64> {
    Ok(u64::from_be_bytes(d.get(i..i + 8).ok_or(Error::Short)?.try_into().unwrap()))
}

/// Legge la testa: `data` comincia dal primo byte del file e arriva almeno alla fine di `moov`.
pub fn track(data: &[u8]) -> Got<Track> {
    let moov = find(data, b"moov")?;
    describe(moov, find(moov, b"trak")?)
}

/// La descrizione della traccia `trak` di `moov`.
fn describe(moov: &[u8], trak: &[u8]) -> Got<Track> {
    let tkhd = path(trak, &[b"tkhd"])?;
    let id = if tkhd.first() == Some(&1) { u32_at(tkhd, 20)? } else { u32_at(tkhd, 12)? };
    let mdhd = path(trak, &[b"mdia", b"mdhd"])?;
    let timescale = if mdhd.first() == Some(&1) { u32_at(mdhd, 20)? } else { u32_at(mdhd, 12)? };
    let stsd = path(trak, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
    // versione e flag (4), quante (4), poi le descrizioni.
    let entry = boxes(stsd.get(8..).ok_or(Error::Short)?).next().ok_or(Error::Missing)??;
    let codec = match &entry.kind {
        b"avc1" | b"avc3" => avc(entry.body)?,
        b"mp4a" => aac(entry.body)?,
        k => Codec::Other(*k),
    };
    let (mut duration, mut size, mut flags) = (0, 0, 0);
    if let Ok(mvex) = find(moov, b"mvex") {
        for b in boxes(mvex) {
            let b = b?;
            if &b.kind == b"trex" && u32_at(b.body, 4)? == id {
                (duration, size, flags) = (u32_at(b.body, 12)?, u32_at(b.body, 16)?, u32_at(b.body, 20)?);
            }
        }
    }
    Ok(Track { id, timescale, codec, duration, size, flags })
}

/// `avc1`: 78 byte di descrizione visiva, poi le scatole, fra cui `avcC`.
fn avc(e: &[u8]) -> Got<Codec> {
    let (width, height) = (u16_at(e, 24)?, u16_at(e, 26)?);
    let c = find(e.get(78..).ok_or(Error::Short)?, b"avcC")?;
    let (profile, level) = (*c.get(1).ok_or(Error::Short)?, *c.get(3).ok_or(Error::Short)?);
    let nal_length = (c.get(4).ok_or(Error::Short)? & 3) + 1;
    let mut i = 5;
    let sets = |i: &mut usize, mask: u8| -> Got<Vec<Vec<u8>>> {
        let n = c.get(*i).ok_or(Error::Short)? & mask;
        *i += 1;
        let mut out = Vec::new();
        for _ in 0..n {
            let len = u16_at(c, *i)? as usize;
            out.push(c.get(*i + 2..*i + 2 + len).ok_or(Error::Short)?.to_vec());
            *i += 2 + len;
        }
        Ok(out)
    };
    let sps = sets(&mut i, 0x1F)?;
    let pps = sets(&mut i, 0xFF)?;
    Ok(Codec::Avc { width, height, profile, level, nal_length, sps, pps })
}

/// `mp4a`: 28 byte di descrizione del suono, poi `esds` coi descrittori MPEG-4 (14496-1).
fn aac(e: &[u8]) -> Got<Codec> {
    let channels = u16_at(e, 16)?;
    let rate = u32_at(e, 24)? >> 16;
    let esds = find(e.get(28..).ok_or(Error::Short)?, b"esds")?;
    // Un descrittore: etichetta, lunghezza a 7 bit per byte, contenuto.
    fn descriptor(d: &[u8]) -> Got<(u8, &[u8], usize)> {
        let tag = *d.first().ok_or(Error::Short)?;
        let (mut len, mut i) = (0usize, 1);
        loop {
            let b = *d.get(i).ok_or(Error::Short)?;
            len = len << 7 | (b & 0x7F) as usize;
            i += 1;
            if b & 0x80 == 0 || i > 4 {
                break;
            }
        }
        Ok((tag, d.get(i..i + len).ok_or(Error::Short)?, i + len))
    }
    let (tag, es, _) = descriptor(esds.get(4..).ok_or(Error::Short)?)?;
    if tag != 3 {
        return Err(Error::Broken);
    }
    let flags = *es.get(2).ok_or(Error::Short)?;
    let mut i = 3 + if flags & 0x80 != 0 { 2 } else { 0 };
    if flags & 0x40 != 0 {
        i += 1 + *es.get(i).ok_or(Error::Short)? as usize;
    }
    if flags & 0x20 != 0 {
        i += 2;
    }
    let (tag, config, _) = descriptor(es.get(i..).ok_or(Error::Short)?)?;
    if tag != 4 {
        return Err(Error::Broken);
    }
    // Tipo, flusso, memoria e velocità (13 byte), poi le informazioni del decodificatore.
    let (tag, info, _) = descriptor(config.get(13..).ok_or(Error::Short)?)?;
    if tag != 5 {
        return Err(Error::Missing);
    }
    Ok(Codec::Aac { config: info.to_vec(), channels, rate })
}

/// Legge l'indice: `data` è la scatola `sidx` intera, che nel file comincia al byte `at`.
pub fn index(data: &[u8], at: u64) -> Got<Index> {
    let b = boxes(data).next().ok_or(Error::Missing)??;
    if &b.kind != b"sidx" {
        return Err(Error::Missing);
    }
    let s = b.body;
    let timescale = u32_at(s, 8)?;
    let (mut start, first, mut i) = if s.first() == Some(&0) { (u32_at(s, 12)? as u64, u32_at(s, 16)? as u64, 20) } else { (u64_at(s, 12)?, u64_at(s, 20)?, 28) };
    let count = u16_at(s, i + 2)? as usize;
    i += 4;
    let mut place = at + b.len as u64 + first;
    let mut pieces = Vec::with_capacity(count);
    for _ in 0..count {
        let (size, duration) = (u32_at(s, i)?, u32_at(s, i + 4)?);
        // Un rimando a un altro indice: in questi flussi non c'è.
        if size & 0x8000_0000 != 0 {
            return Err(Error::Broken);
        }
        pieces.push(Piece { at: place, len: size, start, duration });
        place += size as u64;
        start += duration as u64;
        i += 12;
    }
    Ok(Index { timescale, pieces })
}

/// I campioni di un pezzo: `data` comincia dal suo `moof` e arriva almeno alla fine del suo `mdat`.
pub fn samples(data: &[u8], track: &Track) -> Got<Vec<Sample>> {
    let mut out = Vec::new();
    for b in boxes(data) {
        let b = b?;
        if &b.kind != b"moof" {
            continue;
        }
        let moof_at = b.at;
        for t in boxes(b.body) {
            let t = t?;
            if &t.kind != b"traf" {
                continue;
            }
            let tfhd = find(t.body, b"tfhd")?;
            let flags = u32_at(tfhd, 0)? & 0xFF_FFFF;
            if u32_at(tfhd, 4)? != track.id {
                continue;
            }
            let mut i = 8;
            let mut base = moof_at as u64;
            if flags & 0x1 != 0 {
                base = u64_at(tfhd, i)?;
                i += 8;
            }
            if flags & 0x2 != 0 {
                i += 4;
            }
            let mut read = |on: u32, default: u32| -> Got<u32> {
                if flags & on != 0 {
                    let v = u32_at(tfhd, i)?;
                    i += 4;
                    Ok(v)
                } else {
                    Ok(default)
                }
            };
            let duration = read(0x8, track.duration)?;
            let size = read(0x10, track.size)?;
            let sample_flags = read(0x20, track.flags)?;
            let mut time = match find(t.body, b"tfdt") {
                Ok(d) if d.first() == Some(&1) => u64_at(d, 4)?,
                Ok(d) => u32_at(d, 4)? as u64,
                Err(_) => out.last().map_or(0, |s: &Sample| s.time + s.duration as u64),
            };
            for r in boxes(t.body) {
                let r = r?;
                if &r.kind != b"trun" {
                    continue;
                }
                let (version, tf) = (r.body[0], u32_at(r.body, 0)? & 0xFF_FFFF);
                let count = u32_at(r.body, 4)? as usize;
                let mut j = 8;
                let mut at = base as i64;
                if tf & 0x1 != 0 {
                    at += u32_at(r.body, j)? as i32 as i64;
                    j += 4;
                }
                let mut first = None;
                if tf & 0x4 != 0 {
                    first = Some(u32_at(r.body, j)?);
                    j += 4;
                }
                for k in 0..count {
                    let mut field = |on: u32, default: u32| -> Got<u32> {
                        if tf & on != 0 {
                            let v = u32_at(r.body, j)?;
                            j += 4;
                            Ok(v)
                        } else {
                            Ok(default)
                        }
                    };
                    let d = field(0x100, duration)?;
                    let len = field(0x200, size)?;
                    let f = field(0x400, if k == 0 { first.unwrap_or(sample_flags) } else { sample_flags })?;
                    let o = field(0x800, 0)?;
                    let offset = if version == 0 { o as i64 as i32 } else { o as i32 };
                    let start = usize::try_from(at).map_err(|_| Error::Broken)?;
                    if start + len as usize > data.len() {
                        return Err(Error::Short);
                    }
                    out.push(Sample { at: start, len, time, duration: d, offset, key: f & 0x1_0000 == 0 });
                    at += len as i64;
                    time += d as u64;
                }
            }
        }
    }
    Ok(out)
}

/// Le NAL di un campione H.264, ognuna preceduta dalla sua lunghezza su `len` byte.
pub fn nals(sample: &[u8], len: u8) -> impl Iterator<Item = &[u8]> {
    let mut i = 0;
    core::iter::from_fn(move || {
        let head = sample.get(i..i + len as usize)?;
        let n = head.iter().fold(0usize, |n, &b| n << 8 | b as usize);
        let nal = sample.get(i + len as usize..i + len as usize + n)?;
        i += len as usize + n;
        Some(nal)
    })
}

/// Dove finisce la testa (`ftyp` e `moov`) e dove sta `sidx`, leggendo l'inizio del file: per sapere che cosa scaricare
/// quando il server non lo dice. `None`: servono più byte.
pub fn layout(start: &[u8]) -> Option<(usize, Option<(usize, usize)>)> {
    let mut head = None;
    let mut sidx = None;
    for b in boxes(start) {
        let b = b.ok()?;
        match &b.kind {
            b"moov" => head = Some(b.at + b.len),
            b"sidx" => sidx = Some((b.at, b.len)),
            b"moof" => break,
            _ => {}
        }
    }
    head.map(|h| (h, sidx))
}

#[cfg(test)]
mod tests;
