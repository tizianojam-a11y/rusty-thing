//! La risposta, letta a pezzi come arriva: la testa (RFC 9112, 4-5), poi il corpo a lunghezza nota, a pezzi
//! (`chunked`, RFC 9112, 7.1) o fino alla chiusura; infine il gzip (RFC 1952), se il server lo ha usato.

use crate::Error;
use alloc::{string::String, vec::Vec};

/// Testa più lunga di così: il server non è un server.
pub const MOST_HEAD: usize = 16 * 1024;

/// La testa di una risposta.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub status: u16,
    /// Nomi in minuscolo, nell'ordine di arrivo.
    pub headers: Vec<(String, String)>,
}

impl Head {
    /// Il primo valore di un'intestazione, col nome in qualunque maiuscola.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str())
    }

    /// Cerca la fine della testa in `all`; se c'è tutta, la legge e dice dove comincia il corpo.
    pub fn parse(all: &[u8]) -> Result<Option<(Self, usize)>, Error> {
        let Some(end) = all.windows(4).position(|w| w == b"\r\n\r\n") else {
            return if all.len() > MOST_HEAD { Err(Error::Strange) } else { Ok(None) };
        };
        let text = core::str::from_utf8(&all[..end]).map_err(|_| Error::Strange)?;
        let mut lines = text.split("\r\n");
        let first = lines.next().ok_or(Error::Strange)?;
        let mut words = first.splitn(3, ' ');
        let version = words.next().unwrap_or("");
        if !version.starts_with("HTTP/1.") {
            return Err(Error::Strange);
        }
        let status = words.next().and_then(|s| s.parse().ok()).filter(|s| (100..1000).contains(s)).ok_or(Error::Strange)?;
        let mut headers = Vec::new();
        for line in lines {
            // Le righe che continuano la precedente sono vietate (RFC 9112, 5.2): si rifiuta la risposta.
            if line.starts_with([' ', '\t']) {
                return Err(Error::Strange);
            }
            let (name, value) = line.split_once(':').ok_or(Error::Strange)?;
            headers.push((name.trim().to_ascii_lowercase(), String::from(value.trim())));
        }
        Ok(Some((Self { status, headers }, end + 4)))
    }

    /// Come finisce il corpo (RFC 9112, 6.3). Una risposta a GET ha il corpo sempre, tranne 1xx, 204 e 304.
    pub fn framing(&self) -> Result<Framing, Error> {
        if self.status < 200 || self.status == 204 || self.status == 304 {
            return Ok(Framing::Length(0));
        }
        if let Some(t) = self.get("transfer-encoding") {
            // `chunked` deve essere l'ultima codifica; altre (rare e deprecate) non le leggiamo.
            return match t.rsplit(',').next().map(str::trim) {
                Some(last) if last.eq_ignore_ascii_case("chunked") && !t.contains(',') => Ok(Framing::Chunked),
                _ => Err(Error::Strange),
            };
        }
        match self.get("content-length") {
            Some(l) => l.parse().map(Framing::Length).map_err(|_| Error::Strange),
            None => Ok(Framing::Close),
        }
    }

    /// Il corpo è in gzip: va aperto.
    pub fn gzip(&self) -> bool {
        self.get("content-encoding").is_some_and(|e| e.trim().eq_ignore_ascii_case("gzip"))
    }
}

/// Come si riconosce la fine del corpo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    Length(usize),
    Chunked,
    /// Finisce quando il server chiude.
    Close,
}

/// Il corpo, ricomposto un pezzo di rete alla volta.
pub struct Body {
    framing: Framing,
    state: Chunk,
    line: Vec<u8>,
    pub out: Vec<u8>,
    most: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chunk {
    /// La riga con la misura del pezzo.
    Size,
    /// Byte del pezzo che mancano.
    Data(usize),
    /// Il `\r\n` dopo il pezzo.
    End,
    /// Le intestazioni finali, fino alla riga vuota.
    Trailer,
    Done,
}

impl Body {
    pub fn new(framing: Framing, most: usize) -> Self {
        Self::new_in(framing, most, None)
    }

    /// Come [`Self::new`], scrivendo in `room` se c'è (svuotato, e ingrandito se non basta).
    pub fn new_in(framing: Framing, most: usize, room: Option<Vec<u8>>) -> Self {
        let state = if framing == Framing::Length(0) { Chunk::Done } else { Chunk::Size };
        // Con la lunghezza nota lo spazio si prende tutto e subito: crescendo a raddoppi un corpo da 256 KB passava per
        // sette blocchi, copiandosi ogni volta e lasciando buchi che frammentano la memoria (misurato col lettore video).
        let mut out = room.unwrap_or_default();
        out.clear();
        if let Framing::Length(n) = framing
            && n <= most
        {
            out.reserve_exact(n);
        }
        Self { framing, state, line: Vec::new(), out, most }
    }

    pub fn done(&self) -> bool {
        self.state == Chunk::Done
    }

    /// Byte arrivati. Quelli dopo la fine del corpo si ignorano (la richiesta chiude il collegamento).
    pub fn feed(&mut self, mut bytes: &[u8]) -> Result<(), Error> {
        while !bytes.is_empty() && !self.done() {
            match self.framing {
                Framing::Length(len) => {
                    let take = bytes.len().min(len - self.out.len());
                    self.push(&bytes[..take])?;
                    bytes = &bytes[take..];
                    if self.out.len() == len {
                        self.state = Chunk::Done;
                    }
                }
                Framing::Close => {
                    self.push(bytes)?;
                    bytes = &[];
                }
                Framing::Chunked => bytes = self.chunk(bytes)?,
            }
        }
        Ok(())
    }

    fn chunk<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8], Error> {
        match self.state {
            Chunk::Data(left) => {
                let take = bytes.len().min(left);
                self.push(&bytes[..take])?;
                self.state = if take == left { Chunk::End } else { Chunk::Data(left - take) };
                Ok(&bytes[take..])
            }
            Chunk::Size | Chunk::End | Chunk::Trailer => {
                let Some(nl) = bytes.iter().position(|&b| b == b'\n') else {
                    self.line.extend_from_slice(bytes);
                    return if self.line.len() > 1024 { Err(Error::Strange) } else { Ok(&[]) };
                };
                self.line.extend_from_slice(&bytes[..nl]);
                let line = core::mem::take(&mut self.line);
                let line = line.strip_suffix(b"\r").unwrap_or(&line);
                self.state = match self.state {
                    Chunk::End if line.is_empty() => Chunk::Size,
                    Chunk::End => return Err(Error::Strange),
                    Chunk::Trailer if line.is_empty() => Chunk::Done,
                    Chunk::Trailer => Chunk::Trailer,
                    _ => {
                        let size = core::str::from_utf8(line)
                            .ok()
                            .and_then(|l| usize::from_str_radix(l.split(';').next()?.trim(), 16).ok())
                            .ok_or(Error::Strange)?;
                        if size == 0 { Chunk::Trailer } else { Chunk::Data(size) }
                    }
                };
                Ok(&bytes[nl + 1..])
            }
            Chunk::Done => Ok(&[]),
        }
    }

    fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.out.len() + bytes.len() > self.most {
            return Err(Error::TooBig);
        }
        self.out.extend_from_slice(bytes);
        Ok(())
    }

    /// Il server ha chiuso: per `Close` è la fine giusta, per gli altri il corpo è tagliato.
    pub fn closed(&mut self) -> Result<(), Error> {
        match self.framing {
            Framing::Close => {
                self.state = Chunk::Done;
                Ok(())
            }
            _ if self.done() => Ok(()),
            _ => Err(Error::Cut),
        }
    }
}

/// Apre un corpo gzip (RFC 1952) e ne controlla CRC e lunghezza.
pub fn gunzip(data: &[u8], most: usize) -> Result<Vec<u8>, Error> {
    const FHCRC: u8 = 2;
    const FEXTRA: u8 = 4;
    const FNAME: u8 = 8;
    const FCOMMENT: u8 = 16;
    let bad = Error::Gzip;
    if data.len() < 18 || data[..3] != [0x1f, 0x8b, 8] {
        return Err(bad);
    }
    let flags = data[3];
    let mut at = 10;
    if flags & FEXTRA != 0 {
        let len = u16::from_le_bytes([*data.get(at).ok_or(Error::Gzip)?, *data.get(at + 1).ok_or(Error::Gzip)?]) as usize;
        at += 2 + len;
    }
    for flag in [FNAME, FCOMMENT] {
        if flags & flag != 0 {
            at += data.get(at..).and_then(|r| r.iter().position(|&b| b == 0)).ok_or(Error::Gzip)? + 1;
        }
    }
    if flags & FHCRC != 0 {
        at += 2;
    }
    let body = data.get(at..data.len() - 8).ok_or(Error::Gzip)?;
    let out = miniz_oxide::inflate::decompress_to_vec_with_limit(body, most).map_err(|e| match e.status {
        miniz_oxide::inflate::TINFLStatus::HasMoreOutput => Error::TooBig,
        _ => Error::Gzip,
    })?;
    let tail = &data[data.len() - 8..];
    let crc = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    let size = u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]);
    if crc32(&out) != crc || out.len() as u32 != size {
        return Err(Error::Gzip);
    }
    Ok(out)
}

/// Il CRC-32 di gzip (polinomio riflesso 0xEDB88320), a tabella da 16 voci: 64 byte, mezzo byte per volta.
pub(crate) fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 16] = {
        let mut t = [0u32; 16];
        let mut i = 0;
        while i < 16 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 4 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    let mut c = !0u32;
    for &b in data {
        c = TABLE[((c ^ b as u32) & 15) as usize] ^ (c >> 4);
        c = TABLE[((c ^ (b as u32 >> 4)) & 15) as usize] ^ (c >> 4);
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(framing: Framing, bytes: &[u8], step: usize) -> Result<Vec<u8>, Error> {
        let mut b = Body::new(framing, 1 << 20);
        for piece in bytes.chunks(step) {
            b.feed(piece)?;
        }
        b.closed()?;
        Ok(b.out)
    }

    #[test]
    fn la_testa() {
        let (h, at) = Head::parse(b"HTTP/1.1 301 Moved\r\nLocation: /x\r\nETag:  \"a\"\r\n\r\nbody").unwrap().unwrap();
        assert_eq!((h.status, at), (301, 48));
        assert_eq!((h.get("location"), h.get("ETAG")), (Some("/x"), Some("\"a\"")));
        assert_eq!(Head::parse(b"HTTP/1.1 200 OK\r\n").unwrap(), None);
        for bad in [&b"HTTP/2 200\r\n\r\n"[..], b"HTTP/1.1 abc\r\n\r\n", b"HTTP/1.1 200 OK\r\nx\r\n\r\n", b"HTTP/1.1 200 OK\r\na: b\r\n c\r\n\r\n"] {
            assert!(Head::parse(bad).is_err());
        }
        assert!(Head::parse(&[b'a'; MOST_HEAD + 1]).is_err());
    }

    #[test]
    fn come_finisce() {
        let h = |s: &[u8]| Head::parse(s).unwrap().unwrap().0.framing();
        assert_eq!(h(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n"), Ok(Framing::Length(5)));
        assert_eq!(h(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\nContent-Length: 5\r\n\r\n"), Ok(Framing::Chunked));
        assert_eq!(h(b"HTTP/1.1 200 OK\r\n\r\n"), Ok(Framing::Close));
        assert_eq!(h(b"HTTP/1.1 304 Not Modified\r\nContent-Length: 5\r\n\r\n"), Ok(Framing::Length(0)));
        assert_eq!(h(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n"), Err(Error::Strange));
        assert_eq!(h(b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n"), Err(Error::Strange));
    }

    #[test]
    fn a_pezzi_un_byte_alla_volta() {
        let wire = b"4\r\nciao\r\n3;x=y\r\n, a\r\nA\r\n0123456789\r\n0\r\nX-Fine: si\r\n\r\nresto";
        for step in [1, 2, 5, 1000] {
            assert_eq!(whole(Framing::Chunked, wire, step).unwrap(), b"ciao, a0123456789");
        }
        assert_eq!(whole(Framing::Chunked, b"4\r\nciao\r\n", 3), Err(Error::Cut));
        assert_eq!(whole(Framing::Chunked, b"4\r\nciaoX\r\n", 3), Err(Error::Strange));
        assert_eq!(whole(Framing::Chunked, b"zz\r\n", 3), Err(Error::Strange));
    }

    #[test]
    fn lunghezza_e_chiusura() {
        assert_eq!(whole(Framing::Length(4), b"ciaoXX", 1).unwrap(), b"ciao");
        assert_eq!(whole(Framing::Length(4), b"cia", 1), Err(Error::Cut));
        assert_eq!(whole(Framing::Close, b"tutto", 2).unwrap(), b"tutto");
        let mut b = Body::new(Framing::Close, 3);
        assert_eq!(b.feed(b"troppo"), Err(Error::TooBig));
    }

    #[test]
    fn gzip_vero() {
        // `printf 'ciao ciao ciao\n' | gzip -n`, con nome del file e commento aggiunti a mano nei flag.
        let plain = b"ciao ciao ciao\n";
        let raw = miniz_oxide::deflate::compress_to_vec(plain, 6);
        let mut gz = alloc::vec![0x1f, 0x8b, 8, 8 | 16, 0, 0, 0, 0, 0, 3];
        gz.extend_from_slice(b"nome\0commento\0");
        gz.extend_from_slice(&raw);
        gz.extend_from_slice(&crc32(plain).to_le_bytes());
        gz.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        assert_eq!(gunzip(&gz, 100).unwrap(), plain);
        assert_eq!(gunzip(&gz, 4), Err(Error::TooBig));
        let mut broken = gz.clone();
        let n = broken.len();
        broken[n - 5] ^= 1;
        assert_eq!(gunzip(&broken, 100), Err(Error::Gzip));
        // Il valore noto del CRC-32 (la stringa "123456789").
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
