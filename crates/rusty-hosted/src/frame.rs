//! Le cornici che viaggiano sul filo, l'annuncio del chip radio e la busta dei comandi.
//!
//! Ogni cornice: 12 byte di intestazione, poi il contenuto. I numeri sono little-endian.
//! Byte 0 interfaccia (bit 0-3), 1 segnali, 2-3 lunghezza del contenuto, 4-5 inizio del contenuto
//! (12), 6-7 somma di controllo, 8-9 numero d'ordine, 10 freno, 11 tipo di pacchetto.

use crate::pb::{Fields, Full, Writer};

pub const HEADER: usize = 12;
/// La cornice più grande, intestazione compresa.
pub const MAX_FRAME: usize = 1536;
/// Il messaggio di comando più grande, rimesso insieme dai pezzi.
pub const MAX_MESSAGE: usize = 8192;

/// A chi è destinata una cornice.
pub mod kind {
    /// Trame Ethernet della scheda Wi-Fi.
    pub const STATION: u8 = 1;
    pub const COMMANDS: u8 = 3;
    pub const BLUETOOTH: u8 = 4;
    /// Annuncio del chip e nostra risposta.
    pub const PRIVATE: u8 = 5;
}

const MORE_FRAGMENTS: u8 = 1;
/// Valore del byte 11 nell'annuncio del chip.
const ANNOUNCE: u8 = 0x33;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub kind: u8,
    flags: u8,
    tag: u8,
    pub payload: &'a [u8],
}

/// L'intestazione di una cornice con `len` byte di contenuto.
pub fn header(kind: u8, len: usize) -> [u8; HEADER] {
    let [l0, l1] = (len as u16).to_le_bytes();
    [kind, 0, l0, l1, HEADER as u8, 0, 0, 0, 0, 0, 0, 0]
}

/// Scrive la somma di controllo in una cornice completa. Serve solo se il chip la chiede.
pub fn seal(frame: &mut [u8]) {
    frame[6..8].fill(0);
    let sum = frame.iter().fold(0u16, |s, &b| s.wrapping_add(b as u16));
    frame[6..8].copy_from_slice(&sum.to_le_bytes());
}

/// Le cornici di una lettura, una dopo l'altra. Si ferma alla prima che non torna: il resto della
/// lettura non si può più interpretare.
pub struct Frames<'a> {
    data: &'a [u8],
    /// Le versioni 3 del firmware allineano ogni cornice a 4 byte, le 2 no.
    aligned: bool,
}

impl<'a> Frames<'a> {
    pub fn new(data: &'a [u8], aligned: bool) -> Self {
        Self { data, aligned }
    }
}

impl<'a> Iterator for Frames<'a> {
    type Item = Frame<'a>;

    fn next(&mut self) -> Option<Frame<'a>> {
        let (h, rest) = core::mem::take(&mut self.data).split_first_chunk::<HEADER>()?;
        let len = u16::from_le_bytes([h[2], h[3]]) as usize;
        if len == 0 || len > MAX_FRAME - HEADER || u16::from_le_bytes([h[4], h[5]]) as usize != HEADER {
            return None;
        }
        let payload = rest.get(..len)?;
        let step = if self.aligned { len.next_multiple_of(4) } else { len };
        self.data = rest.get(step..).unwrap_or_default();
        Some(Frame { kind: h[0] & 15, flags: h[1], tag: h[11], payload })
    }
}

/// Ciò che il chip dice di sé appena si apre il collegamento.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chip {
    /// 13 = ESP32-C6.
    pub id: u8,
    pub capabilities: u8,
    /// Versione del firmware; manca nelle più vecchie.
    pub version: Option<[u8; 3]>,
    /// Una lettura può contenere più cornici.
    pub streaming: bool,
    /// Le cornici di una lettura sono allineate a 4 byte.
    pub aligned: bool,
}

impl Chip {
    pub const C6: u8 = 13;

    /// Legge l'annuncio; `None` se la cornice è altro.
    pub fn announced(frame: &Frame) -> Option<Self> {
        let [0x22, len, data @ ..] = frame.payload else { return None };
        if frame.kind != kind::PRIVATE || frame.tag != ANNOUNCE {
            return None;
        }
        let mut data = data.get(..*len as usize)?;
        let mut chip = Self::default();
        while let [tag, len, rest @ ..] = data {
            let (value, rest) = rest.split_at_checked(*len as usize)?;
            match (tag, value) {
                (0x11, &[v]) => chip.capabilities = v,
                (0x12, &[v]) => chip.id = v,
                (0x17, &[patch, minor, major, _]) => chip.version = Some([major, minor, patch]),
                (0x18, &[v]) => chip.streaming = v != 0,
                (0x1B, &[_, mode, ..]) => chip.aligned = mode != 1,
                _ => {}
            }
            data = rest;
        }
        Some(chip)
    }

    /// Il chip vuole la somma di controllo su ogni cornice.
    pub fn checksum(&self) -> bool {
        self.capabilities & 0x80 != 0
    }

    /// La risposta all'annuncio: chi siamo e quando il chip deve chiederci di rallentare (80 e 60%
    /// della coda, i valori di Espressif).
    pub fn reply(&self) -> [u8; HEADER + 17] {
        let mut out = [0; HEADER + 17];
        out[..HEADER].copy_from_slice(&header(kind::PRIVATE, 17));
        out[HEADER..].copy_from_slice(&[0x22, 15, 0x44, 1, 0, 0x45, 1, self.id, 0x46, 1, 0, 0x47, 1, 80, 0x48, 1, 60]);
        out
    }
}

const REPLY: &[u8; 6] = b"RPCRsp";
const EVENT: &[u8; 6] = b"RPCEvt";
/// Nome del canale e lunghezza, prima del protobuf.
const ENVELOPE: usize = 12;

/// Un comando in una cornice pronta da spedire. `body` scrive i suoi campi.
///
/// Il corpo si scrive sempre, anche vuoto: il firmware del chip ci arriva senza controllare.
pub fn request<'a>(buf: &'a mut [u8; MAX_FRAME], id: u32, uid: u32, body: impl FnOnce(&mut Writer)) -> Result<&'a [u8], Full> {
    let (head, proto) = buf.split_at_mut(HEADER + ENVELOPE);
    let mut w = Writer::new(proto);
    w.uint(1, 1);
    w.uint(2, id as u64);
    w.uint(3, uid as u64);
    w.message(id, body);
    let n = w.finish()?.len();
    head[..HEADER].copy_from_slice(&header(kind::COMMANDS, ENVELOPE + n));
    head[HEADER..].copy_from_slice(&[1, 6, 0, 0, 0, 0, 0, 0, 0, 2, n as u8, (n >> 8) as u8]);
    // Anche le richieste vanno sul canale chiamato "risposte": è così nel protocollo.
    head[HEADER + 3..HEADER + 9].copy_from_slice(REPLY);
    Ok(&buf[..HEADER + ENVELOPE + n])
}

/// Una risposta o un evento del chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    pub id: u32,
    /// Il numero della richiesta a cui risponde.
    pub uid: u32,
    /// `None` se il messaggio non ha contenuto: un comando che il chip non conosce.
    pub body: Option<&'a [u8]>,
}

impl<'a> Message<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        let (head, rest) = data.split_first_chunk::<ENVELOPE>()?;
        let name = &head[3..9];
        if head[..3] != [1, 6, 0] || (name != REPLY && name != EVENT) || head[9] != 2 {
            return None;
        }
        let proto = Fields::new(rest.get(..u16::from_le_bytes([head[10], head[11]]) as usize)?);
        let number = |field| proto.get(field).map_or(0, |v| v.uint() as u32);
        let id = number(2);
        Some(Self { id, uid: number(3), body: proto.get(id).map(|v| v.bytes()) })
    }
}

/// Rimette insieme i messaggi di comando arrivati a pezzi.
pub struct Assembler {
    buf: [u8; MAX_MESSAGE],
    len: usize,
    /// Il messaggio in corso non sta nel buffer: si salta fino al suo ultimo pezzo.
    skip: bool,
}

impl Default for Assembler {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembler {
    pub const fn new() -> Self {
        Self { buf: [0; MAX_MESSAGE], len: 0, skip: false }
    }

    /// Scarta il messaggio in corso: il chip si è riavviato e non lo finirà.
    pub fn clear(&mut self) {
        (self.len, self.skip) = (0, false);
    }

    /// Aggiunge una cornice di comandi; restituisce il messaggio se era l'ultimo pezzo.
    pub fn push(&mut self, frame: &Frame) -> Option<Message<'_>> {
        match self.buf.get_mut(self.len..self.len + frame.payload.len()) {
            Some(to) if !self.skip => {
                to.copy_from_slice(frame.payload);
                self.len += frame.payload.len();
            }
            _ => self.skip = true,
        }
        if frame.flags & MORE_FRAGMENTS != 0 {
            return None;
        }
        let len = core::mem::take(&mut self.len);
        if core::mem::take(&mut self.skip) { None } else { Message::parse(&self.buf[..len]) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn frame(kind: u8, flags: u8, tag: u8, payload: &[u8]) -> Vec<u8> {
        let mut v = header(kind, payload.len()).to_vec();
        (v[1], v[11]) = (flags, tag);
        v.extend(payload);
        v
    }

    /// I byte attesi vengono dai sorgenti di Espressif, non da questo codice.
    #[test]
    fn request_matches_the_c_driver() {
        let mut buf = [0; MAX_FRAME];
        let got = request(&mut buf, 257, 1, |w| w.uint(1, 0)).unwrap();
        let want = [
            3, 0, 22, 0, 12, 0, 0, 0, 0, 0, 0, 0, 1, 6, 0, b'R', b'P', b'C', b'R', b's', b'p', 2, 10, 0, 8, 1, 0x10, 0x81, 2, 0x18, 1, 0x8A, 0x10, 0,
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn announcement_and_reply() {
        let data = frame(5, 0, 0x33, &[0x22, 15, 0x12, 1, 13, 0x18, 1, 1, 0x11, 1, 0x0D, 0x17, 4, 1, 13, 2, 0]);
        let f = Frames::new(&data, false).next().unwrap();
        let chip = Chip::announced(&f).unwrap();
        assert_eq!(chip, Chip { id: 13, capabilities: 0x0D, version: Some([2, 13, 1]), streaming: true, aligned: false });
        assert!(!chip.checksum());
        assert_eq!(Frames::new(&chip.reply(), false).next().unwrap().payload[7], 13);
        // Una lunghezza che esce dalla cornice non si legge.
        let bad = frame(5, 0, 0x33, &[0x22, 9, 0x12, 1]);
        assert_eq!(Chip::announced(&Frames::new(&bad, false).next().unwrap()), None);
    }

    #[test]
    fn several_frames_in_one_read() {
        for aligned in [false, true] {
            let mut data = Vec::new();
            for n in 1..=9u8 {
                data.extend(frame(1, 0, 0, &[n; 9][..n as usize]));
                if aligned {
                    data.resize(data.len().next_multiple_of(4), 0);
                }
            }
            data.extend([0; 40]);
            let got: Vec<_> = Frames::new(&data, aligned).map(|f| (f.payload.len(), f.payload[0])).collect();
            assert_eq!(got, (1..=9).map(|n| (n as usize, n)).collect::<Vec<_>>());
        }
    }

    #[test]
    fn fragments_make_one_message() {
        let mut buf = [0; MAX_FRAME];
        let long = [b'x'; 1000];
        let whole = request(&mut buf, 545, 7, |w| w.bytes(3, &long)).unwrap()[HEADER..].to_vec();
        let mut a = std::boxed::Box::new(Assembler::new());
        for _ in 0..3 {
            let parts: Vec<_> = whole.chunks(300).collect();
            for (i, part) in parts.iter().enumerate() {
                let last = i + 1 == parts.len();
                let data = frame(3, !last as u8, 0, part);
                let got = a.push(&Frames::new(&data, false).next().unwrap());
                assert_eq!(got.is_some(), last);
                if let Some(m) = got {
                    assert_eq!((m.id, m.uid), (545, 7));
                    assert_eq!(Fields::new(m.body.unwrap()).get(3).unwrap().bytes(), long);
                }
            }
        }
        // Uno troppo lungo si perde, il successivo no.
        for _ in 0..8 {
            assert!(a.push(&Frame { kind: 3, flags: 1, tag: 0, payload: &[0; 1500] }).is_none());
        }
        assert!(a.push(&Frame { kind: 3, flags: 0, tag: 0, payload: &[0; 10] }).is_none());
        assert!(a.push(&Frame { kind: 3, flags: 0, tag: 0, payload: &whole }).is_some());
    }

    #[test]
    fn checksum_adds_every_byte() {
        let mut f = frame(1, 0, 0, &[0xFF; 600]);
        seal(&mut f);
        let sum = f.iter().enumerate().filter(|(i, _)| !(6..8).contains(i)).fold(0u16, |s, (_, &b)| s.wrapping_add(b as u16));
        assert_eq!(u16::from_le_bytes([f[6], f[7]]), sum);
    }
}
