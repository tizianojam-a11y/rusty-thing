//! La camera, per le app che nella loro scheda hanno `camera = yes`.
//!
//! [`on`] la accende e chiede al sistema di mettere l'anteprima nello schermo dell'app, in un rettangolo di [`PREVIEW`]
//! che l'app lascia libero: ce la mette l'hardware a ogni quadro mostrato, e l'app non ne vede i punti. [`snap`] comprime
//! col chip un quadro intero, [`WIDTH`] × [`HEIGHT`], in JPEG. Si spegne da sola quando l'app si chiude o lo schermo si
//! spegne, e si riaccende quando torna la luce.

use crate::sys;
pub use rusty_abi::Error;
pub use rusty_abi::camera::{HEIGHT, WIDTH};

/// La misura dell'anteprima.
pub const PREVIEW: (usize, usize) = (rusty_abi::camera::PREVIEW.0 as usize, rusty_abi::camera::PREVIEW.1 as usize);

/// Accende, con l'anteprima in `(x, y)`; `mirror` come in uno specchio. `true` se l'immagine è già pronta, `false`
/// mentre si accende: si può richiamare a ogni quadro. [`Error::Gone`] se la camera non risponde.
pub fn on(x: usize, y: usize, mirror: bool) -> Result<bool, Error> {
    let mode = rusty_abi::camera::ON | if mirror { rusty_abi::camera::MIRROR } else { 0 };
    sys::camera(x as u32, y as u32, mode).map(|s| s == rusty_abi::camera::LIVE)
}

pub fn off() {
    let _ = sys::camera(0, 0, 0);
}

/// Aspetta il prossimo quadro e lo comprime in `to`, con qualità da 1 a 100: dice quanti byte. `to` comincia a un multiplo
/// di 128 byte, come un [`Buffer`](crate::files::Buffer); se ne usa la parte che è un multiplo di 128.
/// [`Error::Full`] se non ci sta, [`Error::Busy`] se la camera non dà ancora immagini. Si può chiamare dal secondo filo.
pub fn snap(to: &mut [u8], quality: u8) -> Result<usize, Error> {
    let len = to.len() & !127;
    sys::snap(&mut to[..len], quality.clamp(1, 100))
}
