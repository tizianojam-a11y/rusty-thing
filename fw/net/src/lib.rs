//! La rete: il chip radio ESP32-C6 visto dal P4.
//!
//! [`link`] porta le cornici sul filo, [`wifi`] dà i comandi, [`ip`] parla con internet, e
//! [`service`] è il task che tiene insieme tutto e parla con l'interfaccia. Il task dorme finché
//! il chip non chiama: le funzioni qui fermano lui, mai il core.

#![no_std]

#[cfg(feature = "cast")]
pub mod cast;
#[cfg(feature = "cast")]
pub mod seal;
pub mod ip;
pub mod link;
pub mod service;
pub mod sockets;
pub mod turns;
#[cfg(feature = "speed-test")]
mod speed;
pub mod wifi;
