//! Quanti tocchi hanno preso un pulsante, un interruttore, una riga di un elenco, un tasto: il sistema li conta qui e li fa
//! suonare. Chi disegna non sa niente del suono; il ciclo che ha il suono guarda se i conti sono cresciuti.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

static TAPS: AtomicU32 = AtomicU32::new(0);
static TOGGLES: AtomicU32 = AtomicU32::new(0);
static KEYS: AtomicU32 = AtomicU32::new(0);

/// Un pulsante o una riga scelti.
pub fn tap() {
    TAPS.fetch_add(1, Relaxed);
}

/// Un interruttore girato.
pub fn toggle() {
    TOGGLES.fetch_add(1, Relaxed);
}

/// Un tasto della tastiera premuto.
pub fn key() {
    KEYS.fetch_add(1, Relaxed);
}

/// I conti fino a qui: tocchi, interruttori, tasti. Crescono soltanto, e dopo quattro miliardi ricominciano da zero.
pub fn counts() -> (u32, u32, u32) {
    (TAPS.load(Relaxed), TOGGLES.load(Relaxed), KEYS.load(Relaxed))
}
