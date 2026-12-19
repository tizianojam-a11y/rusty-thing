//! La richiesta dei pacchetti persi: il NACK generico di RTCP (RFC 4585 §6.2.1).
//!
//! Ogni voce è un numero di pacchetto (PID) e 16 bit per i 16 numeri dopo (BLP): una voce copre una raffica di perdite.

pub const KIND: u8 = 205; // RTPFB, riscontri del trasporto
pub const FORMAT: u8 = 1; // NACK generico

/// Voci al più in un messaggio: 16 × 17 numeri bastano per una raffica lunga.
pub const MAX: usize = 16;

/// Scrive in `out` la richiesta dei numeri `seqs` (in ordine crescente, come li dà il ricevitore). Ritorna i byte scritti.
/// `out` deve avere almeno `12 + 4 * MAX` byte; i numeri oltre `MAX` voci restano per il messaggio dopo.
pub fn write(from: u32, to: u32, seqs: &[u16], out: &mut [u8]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < seqs.len() && n < MAX {
        let pid = seqs[i];
        let mut blp = 0u16;
        i += 1;
        while i < seqs.len() {
            let d = seqs[i].wrapping_sub(pid);
            if d == 0 || d > 16 {
                break;
            }
            blp |= 1 << (d - 1);
            i += 1;
        }
        let at = 12 + 4 * n;
        out[at..at + 2].copy_from_slice(&pid.to_be_bytes());
        out[at + 2..at + 4].copy_from_slice(&blp.to_be_bytes());
        n += 1;
    }
    out[0] = 0x80 | FORMAT;
    out[1] = KIND;
    out[2..4].copy_from_slice(&((2 + n) as u16).to_be_bytes()); // parole da 32 bit meno una
    out[4..8].copy_from_slice(&from.to_be_bytes());
    out[8..12].copy_from_slice(&to.to_be_bytes());
    12 + 4 * n
}

/// Legge una richiesta: il flusso a cui si riferisce e i numeri chiesti, passati uno alla volta a `each`.
pub fn read(data: &[u8], mut each: impl FnMut(u16)) -> Option<u32> {
    if data.len() < 12 || data[0] != 0x80 | FORMAT || data[1] != KIND {
        return None;
    }
    let words = u16::from_be_bytes([data[2], data[3]]) as usize + 1;
    let end = (words * 4).min(data.len());
    for e in data[12..end].as_chunks::<4>().0 {
        let pid = u16::from_be_bytes([e[0], e[1]]);
        let blp = u16::from_be_bytes([e[2], e[3]]);
        each(pid);
        for b in 0..16 {
            if blp & 1 << b != 0 {
                each(pid.wrapping_add(b + 1));
            }
        }
    }
    Some(u32::from_be_bytes([data[8], data[9], data[10], data[11]]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn le_perdite_a_raffica_stanno_in_poche_voci() {
        let lost = [10u16, 11, 12, 26, 27, 40, 0xffff, 0, 3];
        let mut b = [0u8; 12 + 4 * MAX];
        let n = write(1, 2, &lost, &mut b);
        // 10 copre fino a 26; 27 apre la sua voce e prende 40; 0xffff prende 0 e 3 passando il giro.
        assert_eq!(n, 12 + 4 * 3);
        let mut back = Vec::new();
        assert_eq!(read(&b[..n], |s| back.push(s)), Some(2));
        assert_eq!(back, lost);
        assert_eq!(read(&b[..8], |_| ()), None);
    }
}
