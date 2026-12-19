//! H.264 nei pacchetti (RFC 6184, modo non interlacciato).
//!
//! Il codificatore scrive un flusso "Annex B": unità NAL separate da `00 00 01` o `00 00 00 01`. Un'unità che entra in un
//! pacchetto viaggia da sola (§5.6); una più grande si divide in pezzi FU-A (§5.8): due byte davanti a ogni pezzo dicono il
//! tipo dell'unità, se è il primo pezzo e se è l'ultimo.

/// Tipo FU-A nel primo byte di un pezzo.
pub const FU_A: u8 = 28;

/// Le unità NAL di un flusso Annex B, senza i codici d'inizio.
pub fn units(stream: &[u8]) -> Units<'_> {
    Units { stream, at: start_after(stream, 0) }
}

pub struct Units<'a> {
    stream: &'a [u8],
    /// Il primo byte dell'unità che viene, se c'è.
    at: Option<usize>,
}

/// Dove finisce il prossimo codice d'inizio `00 00 01` cercato da `from`.
fn start_after(s: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 3 <= s.len() {
        // Salto veloce: se il terzo byte non è né 0 né 1, nessun codice comincia nei prossimi tre.
        match s[i + 2] {
            1 if s[i] == 0 && s[i + 1] == 0 => return Some(i + 3),
            0 | 1 => i += 1,
            _ => i += 3,
        }
    }
    None
}

impl<'a> Iterator for Units<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let begin = self.at?;
        let next = start_after(self.stream, begin);
        let mut end = next.map_or(self.stream.len(), |n| n - 3);
        // Gli zeri prima del codice seguente (il quarto byte di `00 00 00 01`, o riempimento) non sono dell'unità.
        while end > begin && self.stream[end - 1] == 0 {
            end -= 1;
        }
        self.at = next;
        Some(&self.stream[begin..end])
    }
}

/// I pezzi di un'unità, ciascuno al più `room` byte.
pub struct Fragments<'a> {
    unit: &'a [u8],
    room: usize,
    /// Quanto dell'unità è già partito; per i pezzi FU-A si parte da 1, il primo byte viaggia nell'intestazione FU.
    at: usize,
}

pub fn fragments(unit: &[u8], room: usize) -> Fragments<'_> {
    assert!(room > 2 && !unit.is_empty());
    Fragments { unit, room, at: 0 }
}

impl Fragments<'_> {
    /// Scrive il prossimo pezzo in `out` (almeno `room` byte). Ritorna quanti byte ha scritto e se è l'ultimo pezzo.
    pub fn next_into(&mut self, out: &mut [u8]) -> Option<(usize, bool)> {
        let unit = self.unit;
        if self.at == 0 && unit.len() <= self.room {
            out[..unit.len()].copy_from_slice(unit);
            self.at = unit.len();
            return Some((unit.len(), true));
        }
        if self.at >= unit.len() {
            return None;
        }
        let first = self.at == 0;
        if first {
            self.at = 1;
        }
        let take = (unit.len() - self.at).min(self.room - 2);
        let last = self.at + take == unit.len();
        out[0] = (unit[0] & 0xe0) | FU_A; // la priorità dell'unità, e il tipo FU-A
        out[1] = (first as u8) << 7 | (last as u8) << 6 | (unit[0] & 0x1f);
        out[2..2 + take].copy_from_slice(&unit[self.at..self.at + take]);
        self.at += take;
        Some((2 + take, last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn le_unita_si_trovano_coi_due_codici_d_inizio() {
        let s = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 9, 0, 0, 0, 1, 0x65, 0, 0, 3, 7];
        let u: [&[u8]; 3] = [&[0x67, 1, 2], &[0x68, 9], &[0x65, 0, 0, 3, 7]];
        assert!(units(&s).eq(u));
        assert_eq!(units(&[1, 2, 3]).count(), 0, "senza codice d'inizio non c'è niente");
    }

    #[test]
    fn un_unita_grande_va_a_pezzi_e_una_piccola_da_sola() {
        let mut out = [0u8; 16];
        let small = [0x41, 1, 2, 3];
        let mut f = fragments(&small, 16);
        assert_eq!(f.next_into(&mut out), Some((4, true)));
        assert_eq!(&out[..4], &small);
        assert_eq!(f.next_into(&mut out), None);

        // 1 byte di tipo + 30 di dati, pezzi da 10: 8 di dati ciascuno, quindi 4 pezzi.
        let mut big = [0u8; 31];
        big[0] = 0x65; // priorità 3, tipo 5 (quadro chiave)
        for (i, b) in big.iter_mut().enumerate().skip(1) {
            *b = i as u8;
        }
        let mut f = fragments(&big, 10);
        let mut rebuilt = Vec::from([big[0]]);
        let mut flags = Vec::new();
        while let Some((n, last)) = f.next_into(&mut out) {
            assert_eq!(out[0], 0x60 | FU_A);
            assert_eq!(out[1] & 0x1f, 5);
            flags.push(out[1] & 0xc0);
            rebuilt.extend_from_slice(&out[2..n]);
            assert_eq!(last, out[1] & 0x40 != 0);
        }
        assert_eq!(flags, [0x80, 0, 0, 0x40]);
        assert_eq!(rebuilt, big);
    }
}
