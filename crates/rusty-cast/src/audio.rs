//! Il suono senza compressione: L16 (RFC 3551 §4.5.11), campioni a 16 bit col byte alto prima, stereo alternato.
//!
//! Un blocco da 5 ms a 48 kHz stereo è 240 coppie, 960 byte: sta in un pacchetto. Niente codifica vuol dire niente
//! ritardo e niente perdita; costa 1,5 Mbit/s, poco rispetto al video.

/// Coppie di campioni in un blocco: 5 ms a 48 kHz.
pub const BLOCK: usize = 240;

/// Scrive i campioni (sinistro, destro, sinistro, …) in `out`; ritorna i byte scritti.
pub fn pack(samples: &[i16], out: &mut [u8]) -> usize {
    for (s, o) in samples.iter().zip(out.as_chunks_mut::<2>().0) {
        o.copy_from_slice(&s.to_be_bytes());
    }
    samples.len() * 2
}

/// Rilegge i campioni; ritorna quanti ne ha letti.
pub fn unpack(data: &[u8], out: &mut [i16]) -> usize {
    let mut n = 0;
    for (d, o) in data.as_chunks::<2>().0.iter().zip(out.iter_mut()) {
        *o = i16::from_be_bytes([d[0], d[1]]);
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i_campioni_viaggiano_col_byte_alto_prima() {
        let s = [0x1234i16, -2, i16::MIN, i16::MAX];
        let mut b = [0u8; 8];
        assert_eq!(pack(&s, &mut b), 8);
        assert_eq!(&b[..4], &[0x12, 0x34, 0xff, 0xfe]);
        let mut back = [0i16; 4];
        assert_eq!(unpack(&b, &mut back), 4);
        assert_eq!(back, s);
        const { assert!(BLOCK * 2 * 2 <= crate::ROOM, "un blocco sta in un pacchetto") };
    }
}
