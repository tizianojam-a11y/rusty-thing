//! L'insieme dei task in attesa di un evento (un valore in un canale, un posto libero...).

use core::task::Waker;

/// Quanti task possono aspettare lo stesso evento senza costi extra.
pub const WAITERS: usize = 4;

/// Fino a [`WAITERS`] waker registrati; all'evento si svegliano tutti e
/// ciascuno riprova (chi resta a mani vuote si registra di nuovo).
///
/// Ogni task occupa un posto solo anche se si registra più volte. Se i task
/// in attesa superano i posti, il nuovo arrivato sfratta tutti gli altri, che
/// vengono svegliati e si rimettono in coda: resta corretto, ma diventa
/// un'attesa attiva. Chi ha davvero più di [`WAITERS`] task sullo stesso lato
/// di un canale deve dare loro un canale a testa.
pub(crate) struct WaiterSet {
    slots: [Option<Waker>; WAITERS],
}

/// Waker tolti da un [`WaiterSet`], da svegliare fuori dalla sezione critica.
#[must_use = "i waker vanno svegliati con wake_all()"]
pub(crate) struct Woken([Option<Waker>; WAITERS]);

impl Woken {
    pub(crate) const fn none() -> Self {
        Self([const { None }; WAITERS])
    }

    pub(crate) fn wake_all(self) {
        for w in self.0.into_iter().flatten() {
            w.wake();
        }
    }
}

impl WaiterSet {
    pub(crate) const fn new() -> Self {
        Self { slots: [const { None }; WAITERS] }
    }

    /// Registra `waker`. Ritorna i waker sfrattati (nessuno, salvo quando i posti sono finiti).
    pub(crate) fn register(&mut self, waker: &Waker) -> Woken {
        if self.slots.iter().flatten().any(|w| w.will_wake(waker)) {
            return Woken::none();
        }
        if let Some(free) = self.slots.iter_mut().find(|s| s.is_none()) {
            *free = Some(waker.clone());
            return Woken::none();
        }
        let evicted = self.take();
        self.slots[0] = Some(waker.clone());
        evicted
    }

    /// Svuota l'insieme e restituisce i waker da svegliare.
    pub(crate) fn take(&mut self) -> Woken {
        Woken(core::mem::replace(&mut self.slots, [const { None }; WAITERS]))
    }
}
