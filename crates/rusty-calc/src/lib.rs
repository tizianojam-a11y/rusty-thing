//! I fogli di calcolo.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod book;
pub mod chain;
pub mod date;
pub mod eval;
pub mod format;
pub mod formula;
pub mod func;
mod csv;
pub mod load;
mod paint;
pub mod place;
mod save;
pub mod style;
pub mod value;
pub mod work;

pub use book::{Band, Book, Cell, Sheet};
pub use load::Trouble;
pub use place::{Area, At};
pub use style::{Across, Down, Look, Side};
pub use value::{Fault, Tongue, Value};
pub use work::{Clip, No};
