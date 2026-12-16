//! Disegnare forme a pezzi, in RGB565: [`pen`] fa le spezzate da curve e linee, [`cells`] i pixel coperti, [`ink`] i colori.
//!
//! Tutti i conti sono interi o in singola precisione: la doppia, il P4 la fa a programma.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cells;
pub mod ink;
pub mod pen;

pub use cells::{Area, Cells};
pub use ink::{Flat, Glass};
pub use pen::{Cap, El, Join, Move, P, Pen};
