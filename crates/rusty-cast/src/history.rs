//! Gli ultimi pacchetti spediti, già sigillati, per rimandare quelli che il ricevitore non ha avuto.
//!
//! Un anello di `SLOTS` posti: il pacchetto di indice `i` sta al posto `i % SLOTS` finché non arriva quello di indice
//! `i + SLOTS`. A 10 Mbit/s passano circa 900 pacchetti al secondo: 128 posti sono circa 140 ms, più di quanto il
//! ricevitore aspetti un pacchetto perso. Sulla scheda l'anello sta in PSRAM (128 × 1400 byte, 175 KB).

use crate::PACKET;

// `repr(C)` e soli interi: tutti i byte a zero sono un anello valido, vedi `zeroed`.
#[repr(C)]
pub struct History<const SLOTS: usize> {
    data: [[u8; PACKET]; SLOTS],
    len: [u16; SLOTS],
    /// L'indice intero del pacchetto in ogni posto; `u64::MAX` se vuoto.
    index: [u64; SLOTS],
}

impl<const SLOTS: usize> History<SLOTS> {
    pub const fn new() -> Self {
        History { data: [[0; PACKET]; SLOTS], len: [0; SLOTS], index: [u64::MAX; SLOTS] }
    }

    /// Un anello costruito sul posto in `memory`, senza passare dalla pila (sulla scheda è troppo grande): `None` se la
    /// memoria è corta o non allineata a 8.
    pub fn zeroed(memory: &mut [u8]) -> Option<&mut Self> {
        let size = core::mem::size_of::<Self>();
        if memory.len() < size || !(memory.as_ptr() as usize).is_multiple_of(core::mem::align_of::<Self>()) {
            return None;
        }
        memory[..size].fill(0);
        // SAFETY: memoria lunga e allineata quanto serve, presa in prestito in esclusiva per la stessa durata; i campi
        // sono solo array di interi, per cui ogni byte a zero è un valore valido.
        let history = unsafe { &mut *memory.as_mut_ptr().cast::<Self>() };
        history.index.fill(u64::MAX);
        Some(history)
    }

    /// Il posto dove scrivere il pacchetto `index`: quello che c'era prima è dimenticato.
    pub fn slot(&mut self, index: u64) -> &mut [u8; PACKET] {
        let at = (index % SLOTS as u64) as usize;
        self.index[at] = u64::MAX;
        &mut self.data[at]
    }

    /// Il pacchetto `index` è pronto nel suo posto, lungo `len`.
    pub fn keep(&mut self, index: u64, len: usize) {
        let at = (index % SLOTS as u64) as usize;
        self.index[at] = index;
        self.len[at] = len as u16;
    }

    /// Il pacchetto col numero `seq`, se è ancora qui. `newest` è l'ultimo indice spedito.
    pub fn get(&self, seq: u16, newest: u64) -> Option<&[u8]> {
        let index = crate::extend(newest, seq);
        let at = (index % SLOTS as u64) as usize;
        (index <= newest && self.index[at] == index).then(|| &self.data[at][..self.len[at] as usize])
    }
}

impl<const SLOTS: usize> Default for History<SLOTS> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn costruito_sul_posto_e_vuoto() {
        let mut memory = alloc::vec![0xAAu64; core::mem::size_of::<History<8>>() / 8 + 1];
        // SAFETY: u64 in byte: stessa memoria, più corta nel tipo, allineata.
        let bytes = unsafe { core::slice::from_raw_parts_mut(memory.as_mut_ptr().cast::<u8>(), memory.len() * 8) };
        let h = History::<8>::zeroed(bytes).expect("allineata e lunga");
        assert!(h.get(0, 7).is_none());
        h.slot(3)[0] = 9;
        h.keep(3, 1);
        assert_eq!(h.get(3, 3), Some(&[9u8][..]));
        assert!(History::<8>::zeroed(&mut bytes[1..]).is_none(), "non allineata");
    }

    #[test]
    fn si_ritrovano_solo_gli_ultimi() {
        let mut h = History::<4>::new();
        for i in 0..6u64 {
            h.slot(i)[0] = i as u8;
            h.keep(i, 1 + i as usize);
        }
        assert_eq!(h.get(5, 5), Some(&[5u8, 0, 0, 0, 0, 0][..]));
        assert_eq!(h.get(2, 5).map(|p| p[0]), Some(2));
        assert_eq!(h.get(1, 5), None, "il posto è già di un altro");
        assert_eq!(h.get(6, 5), None, "non ancora spedito");
    }
}
