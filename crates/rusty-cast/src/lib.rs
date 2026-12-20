//! La trasmissione dello schermo e del suono del tablet (piano T, `docs/piano-trasmissione.md`).
//!
//! Il tablet manda pacchetti RTP (RFC 3550) su UDP: il video H.264 a pezzi (RFC 6184), il suono L16 senza compressione
//! (RFC 3551). Ogni pacchetto è sigillato con AES-256-GCM (sulla scheda dall'AES del chip): l'intestazione resta leggibile ma non si può cambiare, il
//! contenuto è cifrato. Il tablet tiene gli ultimi pacchetti per rimandare quelli persi; il ricevitore li rimette in ordine,
//! chiede quelli che mancano (RFC 4585) e, se non arrivano in tempo, va avanti senza aspettare.
//!
//! Chi trasmette non usa memoria dinamica; il ricevitore sì (funzione `receive`).

#![no_std]

#[cfg(any(test, feature = "receive"))]
extern crate alloc;

pub mod audio;
pub mod h264;
pub mod history;
pub mod nack;
pub mod pair;
pub mod rtp;
pub mod seal;
pub mod send;
pub mod syntax;

#[cfg(feature = "receive")]
pub mod assemble;
#[cfg(feature = "receive")]
pub mod order;

/// Il pacchetto più grande, intestazione e sigillo compresi. Sta in un quadro Wi-Fi senza essere spezzato da IP
/// (1500 meno 20 di IP e 8 di UDP), con margine; è anche la misura delle prove di velocità in `docs/bench/bench.md`.
pub const PACKET: usize = 1400;

/// Il posto per il contenuto in un pacchetto.
pub const ROOM: usize = PACKET - rtp::HEADER - seal::TAG;

/// I tipi di contenuto, numeri dinamici di RTP (96-127). Non cambiano mai significato.
pub mod kind {
    /// Video H.264, orologio a 90 kHz.
    pub const H264: u8 = 96;
    /// Suono L16 stereo a 48 kHz, orologio a 48 kHz.
    pub const L16: u8 = 97;
}

/// Gli orologi dei due flussi, in tic al secondo.
pub mod clock {
    pub const VIDEO: u32 = 90_000;
    pub const AUDIO: u32 = 48_000;
}

/// L'indice intero di un pacchetto a partire dal suo numero a 16 bit: quello più vicino a `near`, l'ultimo indice
/// conosciuto. Regge i giri del contatore (ogni 65536 pacchetti, a 10 Mbit/s circa ogni 70 secondi).
pub fn extend(near: u64, seq: u16) -> u64 {
    let base = near & !0xffff;
    let candidates = [base.wrapping_sub(0x1_0000) | seq as u64, base | seq as u64, (base + 0x1_0000) | seq as u64];
    let distance = |c: u64| c.abs_diff(near);
    let mut best = candidates[1];
    for c in candidates {
        // Sotto lo zero non si va: il primo giro non ha un giro prima.
        if (c != candidates[0] || base >= 0x1_0000) && distance(c) < distance(best) {
            best = c;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::extend;

    #[test]
    fn gli_indici_reggono_i_giri_del_contatore() {
        assert_eq!(extend(0, 0), 0);
        assert_eq!(extend(0, 5), 5);
        assert_eq!(extend(0, 0xfff0), 0xfff0, "al primo giro non si torna sotto lo zero");
        assert_eq!(extend(0xfff0, 3), 0x1_0003);
        assert_eq!(extend(0x1_0003, 0xfff0), 0xfff0);
        assert_eq!(extend(0x5_0010, 0x0008), 0x5_0008);
        assert_eq!(extend(0x5_fff0, 0x0002), 0x6_0002);
    }
}
