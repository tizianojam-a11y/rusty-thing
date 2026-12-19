//! Il sigillo dei pacchetti con l'AES del chip: AES-256-GCM tutto in hardware, GHASH compreso (TRM v1.0, capitolo 28,
//! "GCM operation process"). Il driver è quello di esp-hal (`aes::gcm`), che segue i passi del manuale: H dal chip, J0
//! scritto, il resto dal DMA. Il ricevitore apre in software ([`rusty_cast::seal::Seal`]): stessa chiave, stesso numero
//! usato una volta, stesso risultato (provato sulla scheda contro il software, `fw/system/src/aes_test.rs`).
//!
//! Costo misurato sulla scheda: 32 us fissi più 0,021 us a byte, contro 0,12 us a byte di ChaCha20-Poly1305 in
//! software. Il motore AES lo avvia `main` una volta sola, prima della rete.
//!
//! Il motore va senza interruzione (`set_polled` in `main`) e qui si aspetta girando: la fine si legge dal registro di
//! stato. Col gestore dell'interruzione, esp-hal chiudeva un'operazione e apriva la successiva dentro l'interruzione,
//! sulla pila del task interrotto: oltre 850 byte più la ROM della cache, e il task del disegno, che ne ha meno liberi,
//! finiva la pila (provato sulla scheda). Far dormire il task mentre il chip lavora tornerà con una pila propria delle
//! interruzioni nel nucleo.

use esp_hal::aes::gcm::AesGcmContext;
use rusty_cast::rtp::HEADER;
use rusty_rt as rt;
use rusty_cast::seal::{Close, TAG, nonce};

pub struct Hard {
    gcm: AesGcmContext,
    /// Pacchetti che il chip non ha sigillato: partono col sigillo a zero e il ricevitore li butta.
    pub failed: u32,
    /// Pacchetti sigillati e il loro tempo, dall'ultima lettura ([`Hard::take`]).
    sealed: u32,
    took: u64,
}

impl Hard {
    pub fn new(key: &[u8; 32]) -> Self {
        Hard { gcm: AesGcmContext::new(*key), failed: 0, sealed: 0, took: 0 }
    }

    /// Pacchetti sigillati e microsecondi spesi dall'ultima volta, e si riparte da zero.
    pub fn take(&mut self) -> (u32, u64) {
        let out = (self.sealed, self.took);
        (self.sealed, self.took) = (0, 0);
        out
    }
}

impl Close for Hard {
    fn close(&mut self, index: u64, packet: &mut [u8], len: usize) -> usize {
        let n = nonce(packet, index);
        let (header, rest) = packet.split_at_mut(HEADER);
        let (body, rest) = rest.split_at_mut(len - HEADER);
        let tag: &mut [u8; TAG] = (&mut rest[..TAG]).try_into().expect("il posto del sigillo c'è sempre");
        let start = rt::now();
        let result = self.gcm.encrypt_in_place(&n, header, body, tag).map(|h| h.wait_blocking());
        (self.sealed, self.took) = (self.sealed + 1, self.took + (rt::now() - start));
        if !matches!(result, Ok(Ok(()))) {
            if self.failed == 0 {
                log::error!("trasmissione: l'AES del chip non ha sigillato un pacchetto ({result:?})");
            }
            self.failed += 1;
            rest[..TAG].fill(0);
        }
        len + TAG
    }
}
