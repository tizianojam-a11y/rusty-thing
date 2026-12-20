//! Registratore: il microfono su file WAV (mono, 48 kHz, 16 bit) nella cartella che si sceglie, e poi tagliare,
//! normalizzare e riascoltare. Qui c'è il motore ([`engine`]); la schermata arriva quando il disegno è approvato.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod engine;
