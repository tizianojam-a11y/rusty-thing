//! Le presentazioni (`.pptx`): leggerle, disegnarle, cambiarle.
//!
//! [`deck::Deck`] tiene il documento, [`stage`] legge una diapositiva e ne fa una [`scene::Scene`], che si disegna da sola, a
//! fasce, anche da due core insieme. Tutte le misure sono in punti.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub use rusty_zip::Trouble;

pub mod blank;
pub mod body;
mod chart;
pub mod color;
pub mod deck;
mod diagram;
pub mod flow;
pub mod geom;
pub mod look;
pub mod node;
pub mod patch;
pub mod scene;
pub mod stage;
mod table;
