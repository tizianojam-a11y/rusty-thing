//! Orologio del kernel e coda dei timer.
//!
//! Il tempo è in microsecondi dal boot. La coda non sa da dove viene: sulla
//! scheda l'interrupt del timer chiama [`TimerQueue::advance_to`] e programma
//! il comparatore su [`TimerQueue::next_deadline`] (nessun tick periodico, i
//! core dormono finché serve); nel simulatore e nei test lo fa il ciclo
//! principale.

use core::cell::RefCell;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use critical_section::Mutex;

/// Microsecondi dal boot.
pub type Micros = u64;

/// Coda di al più `N` attese contemporanee.
pub struct TimerQueue<const N: usize> {
    inner: Mutex<RefCell<Inner<N>>>,
}

struct Inner<const N: usize> {
    now: Micros,
    next_id: u32,
    slots: [Option<Entry>; N],
}

struct Entry {
    deadline: Micros,
    /// Identifica l'attesa che occupa lo slot: gli slot si riusano.
    id: u32,
    waker: Waker,
}

impl<const N: usize> Default for TimerQueue<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> TimerQueue<N> {
    pub const fn new() -> Self {
        Self { inner: Mutex::new(RefCell::new(Inner { now: 0, next_id: 0, slots: [const { None }; N] })) }
    }

    /// L'ora corrente, aggiornata dall'ultimo [`TimerQueue::advance_to`].
    pub fn now(&self) -> Micros {
        critical_section::with(|cs| self.inner.borrow_ref(cs).now)
    }

    /// Attende fino all'istante `deadline`.
    pub fn sleep_until(&self, deadline: Micros) -> Sleep<'_, N> {
        let id = critical_section::with(|cs| {
            let mut q = self.inner.borrow_ref_mut(cs);
            q.next_id = q.next_id.wrapping_add(1);
            q.next_id
        });
        Sleep { queue: self, deadline, id, slot: None }
    }

    /// Attende `micros` microsecondi a partire da adesso.
    pub fn sleep(&self, micros: Micros) -> Sleep<'_, N> {
        self.sleep_until(self.now().saturating_add(micros))
    }

    /// Porta l'orologio a `now` (non torna mai indietro) e sveglia le attese
    /// scadute. Ritorna quante ne ha svegliate.
    pub fn advance_to(&self, now: Micros) -> usize {
        let mut woken = 0;
        loop {
            // Una scadenza per sezione critica: gli interrupt restano spenti il minimo.
            let expired = critical_section::with(|cs| {
                let mut q = self.inner.borrow_ref_mut(cs);
                if now > q.now {
                    q.now = now;
                }
                let now = q.now;
                q.slots.iter_mut().find(|s| s.as_ref().is_some_and(|e| e.deadline <= now)).and_then(Option::take)
            });
            match expired {
                Some(entry) => {
                    entry.waker.wake();
                    woken += 1;
                }
                None => return woken,
            }
        }
    }

    /// La prossima scadenza in coda, se c'è: dove programmare il timer hardware.
    pub fn next_deadline(&self) -> Option<Micros> {
        critical_section::with(|cs| self.inner.borrow_ref(cs).slots.iter().flatten().map(|e| e.deadline).min())
    }
}

/// Future di [`TimerQueue::sleep`] e [`TimerQueue::sleep_until`].
pub struct Sleep<'a, const N: usize> {
    queue: &'a TimerQueue<N>,
    deadline: Micros,
    id: u32,
    slot: Option<usize>,
}

impl<const N: usize> Future for Sleep<'_, N> {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let (deadline, id, held) = (self.deadline, self.id, self.slot);
        // Ok = scaduta; Err(slot) = in attesa, con lo slot occupato in coda (se c'era posto).
        let outcome: Result<(), Option<usize>> = critical_section::with(|cs| {
            let mut q = self.queue.inner.borrow_ref_mut(cs);
            if q.now >= deadline {
                return Ok(());
            }
            // Lo slot è ancora nostro: basta aggiornare chi svegliare.
            if let Some(i) = held {
                if let Some(e) = q.slots[i].as_mut().filter(|e| e.id == id) {
                    if !e.waker.will_wake(cx.waker()) {
                        e.waker = cx.waker().clone();
                    }
                    return Err(Some(i));
                }
            }
            match q.slots.iter().position(Option::is_none) {
                Some(i) => {
                    q.slots[i] = Some(Entry { deadline, id, waker: cx.waker().clone() });
                    Err(Some(i))
                }
                None => Err(None),
            }
        });
        match outcome {
            Ok(()) => {
                self.slot = None;
                Poll::Ready(())
            }
            Err(slot) => {
                self.slot = slot;
                // Coda piena: si ripiega sull'attesa attiva, lenta ma corretta
                // (sulla scheda il tempo avanza da interrupt, quindi termina).
                if slot.is_none() {
                    cx.waker().wake_by_ref();
                }
                Poll::Pending
            }
        }
    }
}

impl<const N: usize> Drop for Sleep<'_, N> {
    fn drop(&mut self) {
        // Un'attesa abbandonata libera il suo slot, se è ancora suo.
        if let Some(i) = self.slot {
            critical_section::with(|cs| {
                let mut q = self.queue.inner.borrow_ref_mut(cs);
                if q.slots[i].as_ref().is_some_and(|e| e.id == self.id) {
                    q.slots[i] = None;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::{Executor, Task};
    use core::cell::RefCell;
    use core::pin::pin;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::boxed::Box;
    use std::sync::Arc;
    use std::task::Wake;
    use std::vec::Vec;

    #[test]
    fn sleeps_wake_in_deadline_order() {
        static EXEC: Executor<3> = Executor::new();
        static TIMERS: TimerQueue<4> = TimerQueue::new();
        let log = RefCell::new(Vec::new());
        let sleeper = |name: char, micros: Micros| {
            let log = &log;
            async move {
                TIMERS.sleep(micros).await;
                log.borrow_mut().push((name, TIMERS.now()));
            }
        };
        let (a, b, c) = (pin!(sleeper('a', 300)), pin!(sleeper('b', 100)), pin!(sleeper('c', 200)));
        let mut tasks = [Task::new(1, a), Task::new(1, b), Task::new(1, c)];
        // L'idle fa quello che farà l'interrupt del timer: salta alla prossima scadenza.
        EXEC.run(&mut tasks, || {
            let next = TIMERS.next_deadline().expect("task fermi senza timer in coda");
            TIMERS.advance_to(next);
        });
        assert_eq!(*log.borrow(), [('b', 100), ('c', 200), ('a', 300)]);
        assert_eq!(TIMERS.next_deadline(), None);
    }

    /// Waker che conta le sveglie, per pilotare le future a mano.
    struct Count(AtomicUsize);
    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn dropped_sleep_frees_its_slot() {
        let timers: TimerQueue<1> = TimerQueue::new();
        let count = Arc::new(Count(AtomicUsize::new(0)));
        let waker = Waker::from(count.clone());
        let mut cx = Context::from_waker(&waker);
        let mut sleep = Box::pin(timers.sleep(100));
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
        assert_eq!(timers.next_deadline(), Some(100));
        drop(sleep);
        assert_eq!(timers.next_deadline(), None);
        assert_eq!(timers.advance_to(100), 0);
        assert_eq!(count.0.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn full_queue_falls_back_to_polling() {
        let timers: TimerQueue<1> = TimerQueue::new();
        let count = Arc::new(Count(AtomicUsize::new(0)));
        let waker = Waker::from(count.clone());
        let mut cx = Context::from_waker(&waker);
        let mut first = Box::pin(timers.sleep(100));
        let mut second = Box::pin(timers.sleep(50));
        // Il primo prende l'unico posto e dorme; il secondo non ne trova e chiede di essere richiamato.
        assert!(first.as_mut().poll(&mut cx).is_pending());
        assert_eq!(count.0.load(Ordering::SeqCst), 0);
        assert!(second.as_mut().poll(&mut cx).is_pending());
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert_eq!(timers.advance_to(100), 1);
        assert_eq!(count.0.load(Ordering::SeqCst), 2);
        assert!(second.as_mut().poll(&mut cx).is_ready());
        assert!(first.as_mut().poll(&mut cx).is_ready());
    }
}
