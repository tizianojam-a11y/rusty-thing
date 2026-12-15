//! La rete: il chip radio ESP32-C6 visto dal P4.
//!
//! [`link`] porta le cornici sul filo, [`wifi`] dà i comandi. Tutto è di un task solo, che dorme
//! finché il chip non chiama: le funzioni qui fermano il task, mai il core.

#![no_std]

pub mod link;
pub mod wifi;
