//! Le impostazioni fuori dalla scheda madre: su una microSD, che si può togliere e leggere altrove.
//!
//! Un file di due copie. Ognuna è un blocco di testa (sigla, numero progressivo, numero casuale, firma) e [`DATA`] byte
//! cifrati con XChaCha20-Poly1305. La chiave la dà il chip e sulla microSD non c'è. Si scrive sempre la copia più vecchia:
//! se manca la corrente a metà, la firma non torna e vale l'altra.

use crate::SECTOR;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::AeadInOut};

pub const BLOCK: usize = 512;
/// Il registro delle impostazioni e la cassaforte delle app.
pub const DATA: usize = 22 * SECTOR as usize;
pub const SLOT: usize = BLOCK + DATA;
pub const FILE: usize = 2 * SLOT;
const MAGIC: [u8; 8] = *b"RUSTYMEM";

pub type Key = [u8; 32];

/// Il numero progressivo di una copia, o zero se è vuota. `None`: non è una nostra copia, e non ci si scrive sopra.
pub fn number(head: &[u8]) -> Option<u64> {
    (head.get(..8)? == MAGIC).then(|| u64::from_le_bytes(head[8..16].try_into().expect("otto byte")))
}

/// La testa di una copia vuota: il resto del file nuovo è tutto zero.
pub fn empty(head: &mut [u8]) {
    head[..BLOCK].fill(0);
    head[..8].copy_from_slice(&MAGIC);
}

/// Cifra sul posto: i dati stanno già in `slot[BLOCK..]`. `nonce` non si ripete mai con la stessa chiave.
pub fn seal(slot: &mut [u8], key: &Key, number: u64, nonce: [u8; 24]) {
    let (head, data) = slot[..SLOT].split_at_mut(BLOCK);
    empty(head);
    head[8..16].copy_from_slice(&number.to_le_bytes());
    head[16..40].copy_from_slice(&nonce);
    let tag = XChaCha20Poly1305::new(key.into()).encrypt_inout_detached(&nonce.into(), &head[..16], data.into()).expect("lunghezza fissa");
    head[40..56].copy_from_slice(&tag);
}

/// Controlla la firma e decifra sul posto. Se non torna, `slot` contiene dati senza senso.
pub fn open(slot: &mut [u8], key: &Key) -> Option<u64> {
    let (head, data) = slot.get_mut(..SLOT)?.split_at_mut(BLOCK);
    let number = number(head).filter(|n| *n > 0)?;
    let nonce: [u8; 24] = head[16..40].try_into().expect("24 byte");
    let tag: [u8; 16] = head[40..56].try_into().expect("16 byte");
    XChaCha20Poly1305::new(key.into()).decrypt_inout_detached(&nonce.into(), &head[..16], data.into(), &tag.into()).ok()?;
    Some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot() -> Vec<u8> {
        let mut s = vec![0; SLOT];
        s[BLOCK..].iter_mut().enumerate().for_each(|(i, b)| *b = (i * 7) as u8);
        s
    }

    #[test]
    fn torna_uguale_e_non_si_legge() {
        let (plain, key) = (slot(), [9; 32]);
        let mut s = plain.clone();
        seal(&mut s, &key, 5, [3; 24]);
        assert_eq!(number(&s), Some(5));
        assert!(s[BLOCK..].windows(16).all(|w| w != &plain[BLOCK..][..16]));
        assert_eq!(open(&mut s, &key), Some(5));
        assert_eq!(s[BLOCK..], plain[BLOCK..]);
    }

    #[test]
    fn rovinata_di_un_altro_chip_o_vuota_non_si_apre() {
        let mut good = slot();
        seal(&mut good, &[9; 32], 5, [3; 24]);
        assert_eq!(open(&mut good.clone(), &[8; 32]), None);
        for at in [0, 9, 20, 45, BLOCK, SLOT - 1] {
            let mut s = good.clone();
            s[at] ^= 1;
            assert_eq!(open(&mut s, &[9; 32]), None, "byte {at}");
        }
        let mut s = vec![0; SLOT];
        assert_eq!((number(&s), open(&mut s, &[9; 32])), (None, None));
        empty(&mut s);
        assert_eq!((number(&s), open(&mut s, &[9; 32])), (Some(0), None));
        assert_eq!(open(&mut [0; 100], &[9; 32]), None);
    }
}
