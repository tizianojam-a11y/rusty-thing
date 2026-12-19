//! Prova dell'AES-GCM del chip (TRM v1.0, capitolo 28: GCM completo in hardware, GHASH compreso), il sigillo della
//! trasmissione. Prima un vettore noto (McGrew e Viega, "The Galois/Counter Mode of Operation", caso 14: chiave
//! AES-256 di zeri, IV di zeri, 16 byte di zeri), poi sulle misure dei pacchetti veri, nella PSRAM come l'anello della
//! trasmissione: tempi del chip contro lo stesso AES-GCM in software, e i due risultati devono essere identici.
//! Il motore AES lo avvia `main`.

use esp_hal::aes::gcm::AesGcmContext;
use log::{error, info};
use rusty_cast::{ROOM, rtp::HEADER, seal::{Seal, TAG, nonce}};
use rusty_rt as rt;

/// La PSRAM che serve: due pacchetti con l'intestazione e il sigillo.
pub const MEMORY: usize = 4096;
const ROUNDS: u32 = 200;

pub fn run(memory: &'static mut [u8]) {
    rt::sleep(3_000_000);

    let mut gcm = AesGcmContext::new([0u8; 32]);
    let (mut text, mut tag) = ([0u8; 16], [0u8; 16]);
    let kat = gcm.encrypt_in_place(&[0; 12], &[], &mut text, &mut tag).map(|h| h.wait_blocking());
    const C: [u8; 16] = [0xce, 0xa7, 0x40, 0x3d, 0x4d, 0x60, 0x6b, 0x6e, 0x07, 0x4e, 0xc5, 0xd3, 0xba, 0xf3, 0x9d, 0x18];
    const T: [u8; 16] = [0xd0, 0xd1, 0xc8, 0xa7, 0x99, 0x99, 0x6b, 0xf0, 0x26, 0x5b, 0x98, 0xb5, 0xd4, 0x8a, 0xb9, 0x19];
    match kat {
        Ok(Ok(())) if text == C && tag == T => info!("aes: vettore noto giusto (GCM caso 14)"),
        other => error!("aes: vettore noto SBAGLIATO: {other:?}, testo {text:02x?}, sigillo {tag:02x?}"),
    }

    let key = [7u8; 32];
    let mut gcm = AesGcmContext::new(key);
    let seal = Seal::new(&key);
    let (hard, soft) = memory.split_at_mut(2048);
    for (name, len) in [("16 byte", 16), ("blocco di suono", 960), ("pacchetto video pieno", ROOM)] {
        let (mut chip, mut chip_worst, mut software, mut same) = (0u64, 0u64, 0u64, 0u32);
        for i in 0..ROUNDS {
            let index = 0x1_0000 + i as u64;
            for p in [&mut *hard, &mut *soft] {
                p[..HEADER].copy_from_slice(&[0x80, 97, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4]);
                p[2..4].copy_from_slice(&(index as u16).to_be_bytes());
                for (k, b) in p[HEADER..HEADER + len].iter_mut().enumerate() {
                    *b = (k as u32 * 31 + i) as u8;
                }
            }
            let n = nonce(hard, index);
            let (header, rest) = hard.split_at_mut(HEADER);
            let (body, rest) = rest.split_at_mut(len);
            let tag: &mut [u8; TAG] = (&mut rest[..TAG]).try_into().unwrap();
            let start = rt::now();
            let result = gcm.encrypt_in_place(&n, header, body, tag).map(|h| h.wait_blocking());
            let took = rt::now() - start;
            if !matches!(result, Ok(Ok(()))) {
                error!("aes: {name}: errore {result:?}");
                break;
            }
            (chip, chip_worst) = (chip + took, chip_worst.max(took));

            let start = rt::now();
            let sealed = seal.close(index, soft, HEADER + len);
            software += rt::now() - start;
            same += u32::from(hard[..sealed] == soft[..sealed]);
        }
        let r = ROUNDS as u64;
        info!(
            "aes: {name}: chip {} us medi (il più caro {chip_worst}), software {} us; uguali {same} su {ROUNDS}",
            chip / r,
            software / r
        );
    }
}
