//! Il ricevitore ricompone le unità NAL dai pacchetti in ordine, col codice d'inizio davanti, pronte per il
//! decodificatore. Un'unità a cui manca un pezzo si butta intera: meglio un buco che un'unità rotta.

use alloc::vec::Vec;

use crate::h264::FU_A;

const START: [u8; 4] = [0, 0, 0, 1];

#[derive(Default)]
pub struct Assembler {
    unit: Vec<u8>,
    /// Si sta ricomponendo un'unità a pezzi.
    open: bool,
    /// L'indice atteso dopo l'ultimo pacchetto.
    expect: Option<u64>,
    /// Unità buttate perché mancava un pezzo.
    pub broken: u64,
}

impl Assembler {
    /// Il contenuto del pacchetto `index` (senza intestazione né sigillo), e il segno della sua intestazione. Ritorna
    /// un'unità completa, e se chiude il quadro.
    pub fn push(&mut self, index: u64, marker: bool, payload: &[u8]) -> Option<(&[u8], bool)> {
        if self.expect.is_some_and(|e| e != index) && self.open {
            self.open = false;
            self.broken += 1;
        }
        self.expect = Some(index + 1);
        let (&first, rest) = payload.split_first()?;
        match first & 0x1f {
            1..=23 => {
                if self.open {
                    self.open = false;
                    self.broken += 1;
                }
                self.unit.clear();
                self.unit.extend_from_slice(&START);
                self.unit.extend_from_slice(payload);
                Some((&self.unit, marker))
            }
            FU_A if !rest.is_empty() => {
                let fu = rest[0];
                if fu & 0x80 != 0 {
                    if self.open {
                        self.broken += 1;
                    }
                    self.unit.clear();
                    self.unit.extend_from_slice(&START);
                    self.unit.push((first & 0xe0) | (fu & 0x1f));
                    self.open = true;
                } else if !self.open {
                    return None; // il seguito di un'unità di cui si è perso l'inizio
                }
                self.unit.extend_from_slice(&rest[1..]);
                if fu & 0x40 != 0 {
                    self.open = false;
                    return Some((&self.unit, marker));
                }
                None
            }
            _ => None,
        }
    }
}
