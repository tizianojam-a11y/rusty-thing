//! Executor async a priorità fissa, senza allocazione.
//!
//! Un [`Executor`] vive in una `static` e possiede solo le bandierine di
//! "pronto" dei suoi task; le future stanno dove le mette chi le crea (di
//! solito sullo stack del task di sistema che ospita l'executor) e gli vengono
//! prestate per la durata dell'esecuzione.
//!
//! ```ignore
//! static EXEC: Executor<8> = Executor::new();
//! let a = core::pin::pin!(async { /* ... */ });
//! let b = core::pin::pin!(async { /* ... */ });
//! let mut tasks = [Task::new(10, a), Task::new(3, b)];
//! EXEC.run(&mut tasks, || wfi());
//! ```

use core::future::Future;
use core::marker::PhantomData;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use core::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

/// Priorità massima: 31 è la più urgente, 0 la meno.
pub const MAX_PRIO: u8 = 31;

/// Una future con la sua priorità, prestata a un [`Executor`].
pub struct Task<'a> {
    prio: u8,
    started: bool,
    /// `None` quando la future è arrivata in fondo.
    fut: Option<Pin<&'a mut (dyn Future<Output = ()> + 'a)>>,
}

impl<'a> Task<'a> {
    /// `prio` oltre [`MAX_PRIO`] viene riportata a [`MAX_PRIO`].
    pub fn new(prio: u8, fut: Pin<&'a mut (dyn Future<Output = ()> + 'a)>) -> Self {
        Self { prio: if prio > MAX_PRIO { MAX_PRIO } else { prio }, started: false, fut: Some(fut) }
    }

    pub fn is_done(&self) -> bool {
        self.fut.is_none()
    }
}

/// Come riattivare chi ospita un executor quando arriva una sveglia e lui sta dormendo.
pub trait Host: 'static {
    /// `host` è il valore dato a [`Executor::set_host`]. Può essere chiamata da un'interruzione.
    fn wake(host: usize);
}

/// Nessuno da svegliare: chi ospita l'executor si accorge da sé delle sveglie.
pub struct NoHost;

impl Host for NoHost {
    fn wake(_: usize) {}
}

struct Slot {
    ready: AtomicBool,
    host: AtomicUsize,
}

/// Executor per al più `N` task.
pub struct Executor<const N: usize, H: Host = NoHost> {
    slots: [Slot; N],
    _host: PhantomData<fn(H)>,
}

impl<const N: usize, H: Host> Default for Executor<N, H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize, H: Host> Executor<N, H> {
    pub const fn new() -> Self {
        Self { slots: [const { Slot { ready: AtomicBool::new(false), host: AtomicUsize::new(0) } }; N], _host: PhantomData }
    }

    /// Chi avvisare a ogni sveglia. Da chiamare prima di eseguire i task.
    pub fn set_host(&'static self, host: usize) {
        for slot in &self.slots {
            slot.host.store(host, Ordering::Relaxed);
        }
    }

    /// Esegue i task finché ce n'è almeno uno pronto: sempre il più urgente,
    /// a turno tra quelli di pari priorità. Ritorna quanti task non hanno
    /// ancora finito (0 = tutti arrivati in fondo).
    ///
    /// Un task non viene mai interrotto a metà di un `poll`: la preemption
    /// vera è compito dello scheduler, qui si coopera agli `.await`.
    ///
    /// # Panics
    /// Se `tasks` ha più di `N` elementi.
    pub fn run_until_stalled(&'static self, tasks: &mut [Task<'_>]) -> usize {
        assert!(tasks.len() <= N, "più task ({}) dei posti dell'executor ({N})", tasks.len());
        let n = tasks.len();
        let mut cursor = 0;
        loop {
            // Il più urgente tra i pronti; a parità vince il primo dopo l'ultimo eseguito.
            let mut pick: Option<usize> = None;
            for off in 0..n {
                let i = (cursor + off) % n;
                let t = &tasks[i];
                let runnable = t.fut.is_some() && (!t.started || self.slots[i].ready.load(Ordering::Acquire));
                if runnable && pick.is_none_or(|p| t.prio > tasks[p].prio) {
                    pick = Some(i);
                }
            }
            let Some(i) = pick else { break };

            // La bandierina si abbassa prima del poll: una sveglia che arriva
            // durante il poll (da un interrupt o dall'altro core) non va persa.
            self.slots[i].ready.store(false, Ordering::Release);
            tasks[i].started = true;
            let waker = self.waker(i);
            let mut cx = Context::from_waker(&waker);
            if let Some(fut) = tasks[i].fut.as_mut() {
                if fut.as_mut().poll(&mut cx).is_ready() {
                    tasks[i].fut = None;
                }
            }
            cursor = i + 1;
        }
        tasks.iter().filter(|t| !t.is_done()).count()
    }

    /// Esegue i task fino in fondo. Quando nessuno è pronto chiama `idle`:
    /// sulla scheda è l'attesa di un interrupt (WFI), nei test fa avanzare il tempo.
    pub fn run(&'static self, tasks: &mut [Task<'_>], mut idle: impl FnMut()) {
        while self.run_until_stalled(tasks) > 0 {
            idle();
        }
    }

    fn waker(&'static self, index: usize) -> Waker {
        let slot: &'static Slot = &self.slots[index];
        // SAFETY: il puntatore viene da un riferimento `'static` a uno `Slot`, quindi resta valido
        // per qualunque clone del waker, anche se sopravvive ai task; le funzioni della vtable lo
        // usano solo come `&Slot`, fatto di atomici, e non possiedono nulla da liberare.
        unsafe { Waker::from_raw(RawWaker::new(slot as *const Slot as *const (), vtable::<H>())) }
    }
}

fn vtable<H: Host>() -> &'static RawWakerVTable {
    const { &RawWakerVTable::new(|p| RawWaker::new(p, vtable::<H>()), wake::<H>, wake::<H>, |_| {}) }
}

/// # Safety
/// `p` è il puntatore a uno `Slot` che vive per sempre: lo garantisce [`Executor::waker`], l'unico che crea queste sveglie.
unsafe fn wake<H: Host>(p: *const ()) {
    // SAFETY: `p` è il puntatore a uno `Slot` `'static` creato in `Executor::waker`.
    let slot = unsafe { &*(p as *const Slot) };
    slot.ready.store(true, Ordering::Release);
    H::wake(slot.host.load(Ordering::Relaxed));
}

/// Cede il passo una volta: gli altri task pronti girano prima che questo riprenda.
pub fn yield_now() -> impl Future<Output = ()> {
    struct YieldNow(bool);
    impl Future for YieldNow {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.0 {
                return Poll::Ready(());
            }
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
    YieldNow(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;
    use core::pin::pin;
    use std::vec::Vec;

    #[test]
    fn runs_by_priority_then_round_robin() {
        static EXEC: Executor<4> = Executor::new();
        let log = RefCell::new(Vec::new());
        let worker = |name: char| {
            let log = &log;
            async move {
                for step in 0..2 {
                    log.borrow_mut().push((name, step));
                    yield_now().await;
                }
            }
        };
        let (a, b, c) = (pin!(worker('a')), pin!(worker('b')), pin!(worker('c')));
        let mut tasks = [Task::new(1, a), Task::new(1, b), Task::new(9, c)];
        assert_eq!(EXEC.run_until_stalled(&mut tasks), 0);
        // 'c' è il più urgente e finisce per primo; 'a' e 'b' si alternano.
        assert_eq!(*log.borrow(), [('c', 0), ('c', 1), ('a', 0), ('b', 0), ('a', 1), ('b', 1)]);
        assert!(tasks.iter().all(Task::is_done));
    }

    #[test]
    fn stalls_until_woken() {
        static EXEC: Executor<2> = Executor::new();
        static GATE: AtomicBool = AtomicBool::new(false);
        struct WaitGate<'a>(&'a RefCell<Option<Waker>>);
        impl Future for WaitGate<'_> {
            type Output = ();
            fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
                if GATE.load(Ordering::Acquire) {
                    return Poll::Ready(());
                }
                *self.0.borrow_mut() = Some(cx.waker().clone());
                Poll::Pending
            }
        }
        let parked = RefCell::new(None);
        let fut = pin!(WaitGate(&parked));
        let mut tasks = [Task::new(0, fut)];
        assert_eq!(EXEC.run_until_stalled(&mut tasks), 1);
        // Nessuna sveglia: l'executor non lo rimette in coda da solo.
        assert_eq!(EXEC.run_until_stalled(&mut tasks), 1);
        GATE.store(true, Ordering::Release);
        parked.borrow_mut().take().expect("waker registrato").wake();
        assert_eq!(EXEC.run_until_stalled(&mut tasks), 0);
    }
}
