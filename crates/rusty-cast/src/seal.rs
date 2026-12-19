//! Il sigillo di ogni pacchetto: ChaCha20-Poly1305 (RFC 8439).
//!
//! L'intestazione RTP resta in chiaro, perché la rete e il ricevitore la leggono prima di aprire, ma entra nel sigillo:
//! cambiarla rompe il pacchetto. Il numero usato una volta sola (nonce) è il flusso più l'indice intero del pacchetto:
//! non si ripete finché la chiave è la stessa, e i due flussi non si pestano. Un pacchetto rimandato è identico al primo,
//! quindi ripetere lo stesso numero con lo stesso contenuto non rivela niente.
//!
//! Prestazioni: in software sul P4, a 10 Mbit/s, la stima è sotto il 5% di un core (da misurare in T2). Il chip ha l'AES
//! in hardware: se servisse, AES-GCM è un'alternativa.

use chacha20poly1305::aead::inout::InOutBuf;
use chacha20poly1305::{AeadInOut, ChaCha20Poly1305, KeyInit, Nonce, Tag};

use crate::rtp::HEADER;

pub const TAG: usize = 16;

pub struct Seal {
    cipher: ChaCha20Poly1305,
}

fn nonce(packet: &[u8], index: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[..4].copy_from_slice(&packet[8..12]); // il flusso, dall'intestazione
    n[4..].copy_from_slice(&index.to_be_bytes());
    Nonce::from(n)
}

impl Seal {
    pub fn new(key: &[u8; 32]) -> Self {
        Seal { cipher: ChaCha20Poly1305::new(&(*key).into()) }
    }

    /// Sigilla `packet[..len]`, intestazione compresa, e mette il sigillo subito dopo. Ritorna la lunghezza finale.
    /// `index` è l'indice intero del pacchetto: i 16 bit bassi sono il numero nell'intestazione.
    pub fn close(&self, index: u64, packet: &mut [u8], len: usize) -> usize {
        debug_assert_eq!(index as u16, u16::from_be_bytes([packet[2], packet[3]]));
        let n = nonce(packet, index);
        let (header, rest) = packet.split_at_mut(HEADER);
        let tag = self
            .cipher
            .encrypt_inout_detached(&n, header, InOutBuf::from(&mut rest[..len - HEADER]))
            .expect("un pacchetto è molto sotto il limite di ChaCha20");
        packet[len..len + TAG].copy_from_slice(&tag);
        len + TAG
    }

    /// Apre un pacchetto sigillato: ritorna la lunghezza senza sigillo, o niente se è stato cambiato o non è nostro.
    pub fn open(&self, index: u64, packet: &mut [u8]) -> Option<usize> {
        let len = packet.len().checked_sub(TAG).filter(|&l| l >= HEADER)?;
        let n = nonce(packet, index);
        let tag = Tag::try_from(&packet[len..]).ok()?;
        let (header, rest) = packet.split_at_mut(HEADER);
        self.cipher.decrypt_inout_detached(&n, header, InOutBuf::from(&mut rest[..len - HEADER]), &tag).ok()?;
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
