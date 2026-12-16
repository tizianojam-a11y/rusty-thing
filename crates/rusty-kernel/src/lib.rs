//! rusty-kernel: il nucleo di Rusty-thing, la parte che non dipende dal chip.
//!
//! Tutto `no_std` e senza allocazione, provato sull'host:
//!
//! - [`executor`]: executor async a priorità fissa (0-31) con round-robin a
//!   parità; i driver espongono future, i task di sistema le attendono.
//! - [`pipe`]: byte tra due task, senza che nessuno aspetti l'altro.
//! - [`channel`]: canali tipizzati a capacità fissa tra task.
//! - [`sched`]: lo scheduler preemptive dei task con pila propria, un core alla volta; il cambio
//!   di contesto per il P4 sta in `fw/rt`.
//! - [`watch`]: chi è bloccato, e come ripartire dopo un errore.
//! - [`time`]: orologio e coda dei timer, guidati dall'interrupt del timer.
//!
//! Le sezioni critiche passano dal crate `critical-section`: sul P4 le
//! fornisce esp-hal (interrupt spenti + lock tra i due core), nei test `std`.
//!
//! Quello che ancora manca: l'allocatore a regioni, la PMP e le syscall.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod channel;
pub mod executor;
pub mod pipe;
pub mod sched;
pub mod time;
pub mod waiters;
pub mod watch;
