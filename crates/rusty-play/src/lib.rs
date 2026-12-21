//! Il lettore dei video del sistema: lo usano YouTube e, per i file MP4, le app che li aprono.
//!
//! [`Video`] prende i campioni H.264 di un MP4 a frammenti (`rusty-mp4`), li dà al decodificatore (`rusty-h264`) con le
//! immagini non di riferimento al secondo core, e tiene i quadri pronti in ordine di visione col loro tempo. Quando è
//! ora, [`Video::show`] li mette a schermo col PPA (`rusty_sdk::video`), ingranditi e centrati. [`Audio`] fa lo stesso
//! col suono AAC: lo decodifica (`rusty-aac`), lo porta a 48 kHz ([`resample`]) e lo suona sul nastro del sistema, e il
//! suo tempo è l'orologio dei quadri.
//!
//! [`Player`] li tiene insieme: prende i pezzi da una sorgente, che per YouTube è la rete e per i file è la microSD
//! ([`card`]), si ferma, riparte, salta, e mette i comandi dell'app sopra i quadri.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod audio;
pub mod card;
pub mod player;
pub mod resample;
mod stage;
pub mod video;

pub use audio::Audio;
pub use player::Player;
pub use video::Video;
