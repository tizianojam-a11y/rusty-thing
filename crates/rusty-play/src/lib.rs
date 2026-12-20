//! Il lettore dei video del sistema: lo usano YouTube e, per i file MP4, le app che li aprono.
//!
//! [`Video`] prende i campioni H.264 di un MP4 a frammenti (`rusty-mp4`), li dà al decodificatore (`rusty-h264`) con le
//! immagini non di riferimento al secondo core, e tiene i quadri pronti in ordine di visione col loro tempo. Quando è
//! ora, [`Video::show`] li mette a schermo col PPA (`rusty_sdk::video`), ingranditi e centrati.

#![no_std]

extern crate alloc;

pub mod video;

pub use video::Video;
