//! La staffetta: più immagini alla volta, una per filo, anche quando una serve a predire l'altra.
//!
//! Un'immagine di riferimento si può usare man mano che si decodifica: chi predice un blocco aspetta solo le righe che
//! legge, e quasi sempre ci sono già, perché il moto verticale è piccolo. Così due core lavorano sempre, qualunque sia la
//! struttura del flusso; altrimenti le immagini di riferimento, che dipendono una dall'altra, starebbero tutte su un core
//! solo, e nelle scene pesanti era quello il limite (misurato sulla scheda: docs/bench).
//!
//! Nessuno si ferma per sempre: i lavori si prendono nell'ordine di decodifica, e un'immagine aspetta solo quelle prima di
//! lei. Chi salta o abbandona un lavoro lo segna finito.

use core::sync::atomic::{AtomicUsize, Ordering};

/// Quante file di macroblocchi di un'immagine sono finite: decodificate e filtrate, salvo le ultime righe che cambia il
/// filtro della fila dopo.
pub struct Rows(AtomicUsize);

/// Tutto finito.
const ALL: usize = usize::MAX;

impl Rows {
    pub(crate) const fn all() -> Self {
        Self(AtomicUsize::new(ALL))
    }

    pub(crate) const fn none() -> Self {
        Self(AtomicUsize::new(0))
    }

    pub(crate) fn set(&self, rows: usize) {
        self.0.store(rows, Ordering::Release);
    }

    pub(crate) fn finish(&self) {
        self.set(ALL);
    }

    /// Aspetta che siano finite `rows` file, chiamando `idle` intanto.
    #[inline(always)]
    pub(crate) fn wait(&self, rows: usize, idle: fn()) {
        // Acquire: ciò che chi decodifica ha scritto prima di `set` si vede da qui in poi.
        while self.0.load(Ordering::Acquire) < rows {
            idle();
        }
    }

    /// Aspetta la riga `y` della luma (e quelle del croma che ci stanno sotto). Il filtro della fila dopo cambia le ultime
    /// tre righe di una fila: con una di margine, `n` file finite danno le prime `16·n - 4`. Oltre l'altezza si aspetta la
    /// fine dell'immagine.
    #[inline(always)]
    pub(crate) fn need(&self, y: i32, idle: fn()) {
        self.wait((y.max(0) as usize + 4) / 16 + 1, idle);
    }
}

impl Clone for Rows {
    fn clone(&self) -> Self {
        Self(AtomicUsize::new(self.0.load(Ordering::Acquire)))
    }
}
