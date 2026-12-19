//! L'intestazione RTP (RFC 3550 §5.1): 12 byte, senza fonti aggiunte, riempimento né estensioni.

pub const HEADER: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Per il video: l'ultimo pacchetto di un quadro. Per il suono: il primo dopo un silenzio.
    pub marker: bool,
    /// Il tipo di contenuto (`crate::kind`).
    pub kind: u8,
    pub seq: u16,
    /// L'istante del contenuto, coi tic del suo orologio (`crate::clock`).
    pub time: u32,
    /// Il flusso: uno per il video, uno per il suono.
    pub source: u32,
}

impl Header {
    pub fn write(&self, to: &mut [u8]) {
        to[0] = 0x80; // versione 2, il resto a zero
        to[1] = (self.marker as u8) << 7 | (self.kind & 0x7f);
        to[2..4].copy_from_slice(&self.seq.to_be_bytes());
        to[4..8].copy_from_slice(&self.time.to_be_bytes());
        to[8..12].copy_from_slice(&self.source.to_be_bytes());
    }

    /// Legge un'intestazione come la scriviamo noi; il resto (versioni diverse, estensioni) non è nostro.
    pub fn read(from: &[u8]) -> Option<Header> {
        if from.len() < HEADER || from[0] != 0x80 {
            return None;
        }
        let word = |at: usize| u32::from_be_bytes([from[at], from[at + 1], from[at + 2], from[at + 3]]);
        Some(Header {
            marker: from[1] & 0x80 != 0,
            kind: from[1] & 0x7f,
            seq: u16::from_be_bytes([from[2], from[3]]),
            time: word(4),
            source: word(8),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_intestazione_si_scrive_e_si_rilegge() {
        let h = Header { marker: true, kind: crate::kind::H264, seq: 0xbeef, time: 0x1234_5678, source: 0xcafe_f00d };
        let mut b = [0u8; HEADER];
        h.write(&mut b);
        // I byte come li vede un analizzatore di rete: versione 2, segno e tipo 96.
        assert_eq!(&b[..4], &[0x80, 0x80 | 96, 0xbe, 0xef]);
        assert_eq!(Header::read(&b), Some(h));
        b[0] = 0x90; // con un'estensione: non è nostro
        assert_eq!(Header::read(&b), None);
        assert_eq!(Header::read(&b[..11]), None);
    }
}
