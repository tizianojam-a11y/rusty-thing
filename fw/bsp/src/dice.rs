//! Numeri imprevedibili: per le chiavi, i nonce, i numeri di sequenza.
//!
//! Il generatore del chip è davvero casuale solo se lo alimenta un rumore fisico: la radio, o il convertitore analogico (TRM,
//! capitolo "Random Number Generator"). Sul P4 la radio non c'è: sta sul C6. Qui il convertitore si accende una volta
//! all'avvio, il tempo di raccogliere 256 bit, e si rispegne: non consuma più niente. Da quel seme in poi i numeri li fa
//! ChaCha20, e a ogni richiesta ci si mescola anche ciò che dà il generatore del chip.

use core::cell::RefCell;
use critical_section::Mutex;
use esp_hal::{
    delay::Delay,
    peripherals::{ADC1, RNG},
    rng::{Rng, TrngSource},
};
use rand_chacha::{
    ChaCha20Rng,
    rand_core::{RngCore, SeedableRng},
};

static DICE: Mutex<RefCell<Option<ChaCha20Rng>>> = Mutex::new(RefCell::new(None));

/// Letture mescolate in ogni parola del seme, e pausa tra l'una e l'altra: il rumore deve avere il tempo di entrare.
const READS: usize = 16;
const PAUSE_US: u32 = 10;

pub(crate) fn seed(rng: RNG, adc: ADC1) {
    let source = TrngSource::new(rng, adc);
    let chip = Rng::new();
    let delay = Delay::new();
    // I primi campioni del convertitore non contano: si sta ancora accendendo.
    delay.delay_micros(200);
    let mut seed = [0; 32];
    for word in seed.as_chunks_mut::<4>().0 {
        let mut mix = 0u32;
        for _ in 0..READS {
            mix = mix.rotate_left(7) ^ chip.random();
            delay.delay_micros(PAUSE_US);
        }
        *word = mix.to_le_bytes();
    }
    drop(source);
    critical_section::with(|cs| *DICE.borrow_ref_mut(cs) = Some(ChaCha20Rng::from_seed(seed)));
}

/// Riempie `to`. A pezzi corti: gli interrupt aspettano al massimo 64 byte, qualche microsecondo.
///
/// # Panics
/// Prima di [`crate::init`].
pub fn fill(to: &mut [u8]) {
    let chip = Rng::new();
    for piece in to.chunks_mut(64) {
        critical_section::with(|cs| DICE.borrow_ref_mut(cs).as_mut().expect("rusty_bsp::init").fill_bytes(piece));
        for bytes in piece.chunks_mut(4) {
            for (b, r) in bytes.iter_mut().zip(chip.random().to_le_bytes()) {
                *b ^= r;
            }
        }
    }
}

pub fn number() -> u64 {
    let mut b = [0; 8];
    fill(&mut b);
    u64::from_le_bytes(b)
}
