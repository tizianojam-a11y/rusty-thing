//! Il sigillo di ogni pacchetto: AES-256-GCM (NIST SP 800-38D).
//!
//! L'intestazione RTP resta in chiaro, perché la rete e il ricevitore la leggono prima di aprire, ma entra nel sigillo:
//! cambiarla rompe il pacchetto. Il numero usato una volta sola (nonce) è il flusso più l'indice intero del pacchetto:
//! non si ripete finché la chiave è la stessa, e i due flussi non si pestano. Un pacchetto rimandato è identico al primo,
//! quindi ripetere lo stesso numero con lo stesso contenuto non rivela niente.
//!
//! Perché AES-GCM: il P4 lo fa tutto in hardware, GHASH compreso (TRM v1.0, capitolo 28). Sulla scheda un pacchetto
//! pieno costa 63 us contro i 165 di ChaCha20-Poly1305 in software, un blocco di suono 57 contro 116 (misurato,
//! docs/bench/bench.md, docs/studio-accelerazioni-audio.md). La scheda sigilla con l'hardware (un altro [`Close`]); questo, in software, è del ricevitore e
//! delle prove, e sul PC usa le istruzioni AES del processore.

use aes_gcm::aead::inout::InOutBuf;
use aes_gcm::{Aes256Gcm, AeadInOut, KeyInit, Tag};

use crate::rtp::HEADER;

pub const TAG: usize = 16;

/// Chi sigilla i pacchetti che partono: [`Seal`] in software, l'AES del chip sulla scheda.
pub trait Close {
    /// Sigilla `packet[..len]`, intestazione compresa, e mette il sigillo subito dopo. Ritorna la lunghezza finale.
    /// `index` è l'indice intero del pacchetto: i 16 bit bassi sono il numero nell'intestazione.
    fn close(&mut self, index: u64, packet: &mut [u8], len: usize) -> usize;
}

pub struct Seal {
    cipher: Aes256Gcm,
}

/// Il numero usato una volta sola: il flusso (dall'intestazione) e l'indice intero del pacchetto.
pub fn nonce(packet: &[u8], index: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[..4].copy_from_slice(&packet[8..12]);
    n[4..].copy_from_slice(&index.to_be_bytes());
    n
}

impl Close for Seal {
    fn close(&mut self, index: u64, packet: &mut [u8], len: usize) -> usize {
        Seal::close(self, index, packet, len)
    }
}

impl Seal {
    pub fn new(key: &[u8; 32]) -> Self {
        Seal { cipher: Aes256Gcm::new(&(*key).into()) }
    }

    /// Sigilla `packet[..len]`, intestazione compresa, e mette il sigillo subito dopo. Ritorna la lunghezza finale.
    /// `index` è l'indice intero del pacchetto: i 16 bit bassi sono il numero nell'intestazione.
    pub fn close(&self, index: u64, packet: &mut [u8], len: usize) -> usize {
        debug_assert_eq!(index as u16, u16::from_be_bytes([packet[2], packet[3]]));
        let n = nonce(packet, index);
        let (header, rest) = packet.split_at_mut(HEADER);
        let tag = self
            .cipher
            .encrypt_inout_detached(&n.into(), header, InOutBuf::from(&mut rest[..len - HEADER]))
            .expect("un pacchetto è molto sotto il limite di GCM");
        packet[len..len + TAG].copy_from_slice(&tag);
        len + TAG
    }

    /// Apre un pacchetto sigillato: ritorna la lunghezza senza sigillo, o niente se è stato cambiato o non è nostro.
    pub fn open(&self, index: u64, packet: &mut [u8]) -> Option<usize> {
        let len = packet.len().checked_sub(TAG).filter(|&l| l >= HEADER)?;
        let n = nonce(packet, index);
        let tag = Tag::try_from(&packet[len..]).ok()?;
        let (header, rest) = packet.split_at_mut(HEADER);
        self.cipher.decrypt_inout_detached(&n.into(), header, InOutBuf::from(&mut rest[..len - HEADER]), &tag).ok()?;
        Some(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rtp::Header;

    fn packet(seq: u16, body: &[u8]) -> ([u8; 64], usize) {
        let mut p = [0u8; 64];
        Header { marker: false, kind: 96, seq, time: 7, source: 0x0102_0304 }.write(&mut p);
        p[HEADER..HEADER + body.len()].copy_from_slice(body);
        (p, HEADER + body.len())
    }

    /// Il vettore noto che passa anche l'AES del chip (McGrew e Viega, "The Galois/Counter Mode of Operation", caso 14:
    /// chiave AES-256 di zeri, IV di zeri, 16 byte di zeri).
    #[test]
    fn il_vettore_noto_del_gcm() {
        let cipher = Aes256Gcm::new(&[0u8; 32].into());
        let mut text = [0u8; 16];
        let tag = cipher.encrypt_inout_detached(&[0u8; 12].into(), &[], InOutBuf::from(&mut text[..])).unwrap();
        assert_eq!(text, [0xce, 0xa7, 0x40, 0x3d, 0x4d, 0x60, 0x6b, 0x6e, 0x07, 0x4e, 0xc5, 0xd3, 0xba, 0xf3, 0x9d, 0x18]);
        assert_eq!(tag[..], [0xd0, 0xd1, 0xc8, 0xa7, 0x99, 0x99, 0x6b, 0xf0, 0x26, 0x5b, 0x98, 0xb5, 0xd4, 0x8a, 0xb9, 0x19]);
    }

    #[test]
    fn si_chiude_si_apre_e_non_si_cambia() {
        let seal = Seal::new(&[7; 32]);
        let (mut p, len) = packet(0x0005, b"lo schermo");
        let sealed = seal.close(0x3_0005, &mut p, len);
        assert_eq!(sealed, len + TAG);
        assert_ne!(&p[HEADER..len], b"lo schermo", "il contenuto viaggia cifrato");

        let mut good = p;
        assert_eq!(seal.open(0x3_0005, &mut good[..sealed]), Some(len));
        assert_eq!(&good[HEADER..len], b"lo schermo");

        // Un altro giro del contatore, un'intestazione toccata, un bit del contenuto, un'altra chiave: tutto rifiutato.
        assert_eq!(seal.open(0x2_0005, &mut { p }[..sealed]), None);
        let mut h = p;
        h[1] ^= 0x80;
        assert_eq!(seal.open(0x3_0005, &mut h[..sealed]), None);
        let mut b = p;
        b[HEADER + 3] ^= 1;
        assert_eq!(seal.open(0x3_0005, &mut b[..sealed]), None);
        assert_eq!(Seal::new(&[8; 32]).open(0x3_0005, &mut { p }[..sealed]), None);
        assert_eq!(seal.open(0x3_0005, &mut { p }[..HEADER + 3]), None, "troppo corto per un sigillo");
    }
}
