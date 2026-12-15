//! rusty-kernel: il nucleo di Rusty-thing, la parte che non dipende dal chip.
//!
//! Primo scheletro, tutto `no_std` e senza allocazione, provato sull'host:
//!
//! - [`executor`]: executor async a priorità fissa (0-31) con round-robin a
//!   parità; i driver espongono future, i task di sistema le attendono.
//! - [`channel`]: canali tipizzati a capacità fissa tra task.
//! - [`time`]: orologio e coda dei timer, guidati dall'interrupt del timer.
//!
//! Le sezioni critiche passano dal crate `critical-section`: sul P4 le
//! fornisce esp-hal (interrupt spenti + lock tra i due core), nei test `std`.
//!
//! Quello che ancora manca e arriva con la scheda: lo scheduler preemptive
//! con cambio di contesto RISC-V, l'allocatore a regioni, la PMP e le syscall.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod channel;
pub mod executor;
pub mod time;
pub mod waiters;
