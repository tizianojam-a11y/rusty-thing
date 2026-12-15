//! L'ora esatta da internet: un pacchetto di 48 byte, andata e ritorno (RFC 4330).

use crate::UnixMicros;

pub const PORT: u16 = 123;
pub const PACKET: usize = 48;
/// Secondi tra il 1900, da cui conta NTP, e il 1970.
const EPOCH: i64 = 2_208_988_800;

/// La richiesta. `nonce` torna nella risposta: così si scarta chi non ha visto la domanda.
pub fn request(nonce: u64) -> [u8; PACKET] {
    let mut p = [0; PACKET];
    p[0] = 4 << 3 | 3; // versione 4, cliente
    p[40..].copy_from_slice(&nonce.to_be_bytes());
    p
}

/// L'ora a metà tra arrivo e partenza della risposta dal server, o `None` se non è valida.
pub fn parse(reply: &[u8], nonce: u64) -> Option<UnixMicros> {
    let p = reply.first_chunk::<PACKET>()?;
    let (leap, mode, stratum) = (p[0] >> 6, p[0] & 7, p[1]);
    if leap == 3 || mode != 4 || stratum == 0 || stratum > 15 || p[24..32] != nonce.to_be_bytes() {
        return None;
    }
    let time = |at: usize| {
        let v = u64::from_be_bytes(p[at..at + 8].try_into().ok()?);
        // Dal 7 febbraio 2036 il conto di NTP riparte da zero: un numero piccolo è del giro dopo.
        let seconds = (v >> 32) as i64 + if v >> 63 == 0 { 1 << 32 } else { 0 };
        let micros = (v & 0xFFFF_FFFF) * 1_000_000 >> 32;
        (v != 0).then_some((seconds - EPOCH) * 1_000_000 + micros as i64)
    };
    let (received, sent) = (time(32)?, time(40)?);
    Some(received + (sent - received) / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(nonce: u64, seconds: u32) -> [u8; PACKET] {
        let mut p = [0; PACKET];
        (p[0], p[1]) = (4 << 3 | 4, 2);
        p[24..32].copy_from_slice(&nonce.to_be_bytes());
        for at in [32, 40] {
            p[at..at + 4].copy_from_slice(&seconds.to_be_bytes());
            p[at + 4] = 0x80;
        }
        p
    }

    #[test]
    fn reads_a_good_reply_and_rejects_the_rest() {
        let good = reply(77, (EPOCH + 1_000_000_000) as u32);
        assert_eq!(parse(&good, 77), Some(1_000_000_000_500_000));
        assert_eq!(parse(&good, 78), None);
        assert_eq!(parse(&good[..47], 77), None);
        // "Vattene" (stratum 0), server non sincronizzato, e la nostra stessa richiesta.
        assert_eq!(parse(&{ let mut p = good; p[1] = 0; p }, 77), None);
        assert_eq!(parse(&{ let mut p = good; p[0] |= 0xC0; p }, 77), None);
        assert_eq!(parse(&request(77), 77), None);
    }

    #[test]
    fn survives_2036() {
        assert_eq!(parse(&reply(1, 10), 1), Some(((1i64 << 32) - EPOCH + 10) * 1_000_000 + 500_000));
    }
}
