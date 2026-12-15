//! Canali tipizzati a capacità fissa tra task.
//!
//! Il valore passa per spostamento: per i buffer grandi si manda un handle,
//! non il buffer. Un canale sta di solito in una `static` e si usa da più task
//! (e dagli interrupt con [`Channel::try_send`]).

use core::cell::RefCell;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};
use critical_section::Mutex;

use crate::waiters::{WaiterSet, Woken};

/// Coda FIFO di al più `N` valori di tipo `T`, con attesa async sui due lati.
/// Su ciascun lato possono aspettare fino a [`crate::waiters::WAITERS`] task
/// senza attesa attiva.
pub struct Channel<T, const N: usize> {
    inner: Mutex<RefCell<Inner<T, N>>>,
}

struct Inner<T, const N: usize> {
    buf: [Option<T>; N],
    head: usize,
    len: usize,
    /// Chi aspetta un valore.
    rx: WaiterSet,
    /// Chi aspetta un posto libero.
    tx: WaiterSet,
}

impl<T, const N: usize> Default for Channel<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> Channel<T, N> {
    pub const fn new() -> Self {
        Self { inner: Mutex::new(RefCell::new(Inner { buf: [const { None }; N], head: 0, len: 0, rx: WaiterSet::new(), tx: WaiterSet::new() })) }
    }

    /// Accoda senza aspettare. Se il canale è pieno restituisce il valore.
    pub fn try_send(&self, value: T) -> Result<(), T> {
        let (result, wake) = critical_section::with(|cs| {
            let mut ch = self.inner.borrow_ref_mut(cs);
            if ch.len == N {
                return (Err(value), Woken::none());
            }
            let tail = (ch.head + ch.len) % N;
            ch.buf[tail] = Some(value);
            ch.len += 1;
            (Ok(()), ch.rx.take())
        });
        // Le sveglie partono fuori dalla sezione critica: dentro si fa il minimo.
        wake.wake_all();
        result
    }

    /// Preleva senza aspettare.
    pub fn try_recv(&self) -> Option<T> {
        let (value, wake) = critical_section::with(|cs| {
            let mut ch = self.inner.borrow_ref_mut(cs);
            if ch.len == 0 {
                return (None, Woken::none());
            }
            let head = ch.head;
            let value = ch.buf[head].take();
            ch.head = (head + 1) % N;
            ch.len -= 1;
            (value, ch.tx.take())
        });
        wake.wake_all();
        value
    }

    /// Accoda, aspettando un posto se il canale è pieno.
    pub fn send(&self, value: T) -> Send<'_, T, N> {
        Send { channel: self, value: Some(value) }
    }

    /// Preleva, aspettando un valore se il canale è vuoto.
    pub fn recv(&self) -> Recv<'_, T, N> {
        Recv { channel: self }
    }

    pub fn len(&self) -> usize {
        critical_section::with(|cs| self.inner.borrow_ref(cs).len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub const fn capacity(&self) -> usize {
        N
    }
}

/// Future di [`Channel::send`].
pub struct Send<'a, T, const N: usize> {
    channel: &'a Channel<T, N>,
    value: Option<T>,
}

// Il valore in attesa viene solo spostato, mai fissato in memoria: la future
// può muoversi anche se `T` non è `Unpin`.
impl<T, const N: usize> Unpin for Send<'_, T, N> {}

impl<T, const N: usize> Future for Send<'_, T, N> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        let Some(value) = this.value.take() else { return Poll::Ready(()) };
        match this.channel.try_send(value) {
            Ok(()) => Poll::Ready(()),
            Err(value) => {
                this.value = Some(value);
                let (displaced, has_room) = critical_section::with(|cs| {
                    let mut ch = this.channel.inner.borrow_ref_mut(cs);
                    let displaced = ch.tx.register(cx.waker());
                    (displaced, ch.len < N)
                });
                displaced.wake_all();
                // Un posto si è liberato tra il tentativo e la registrazione: si riprova subito.
                if has_room {
                    cx.waker().wake_by_ref();
                }
                Poll::Pending
            }
        }
    }
}

/// Future di [`Channel::recv`].
pub struct Recv<'a, T, const N: usize> {
    channel: &'a Channel<T, N>,
}

impl<T, const N: usize> Future for Recv<'_, T, N> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        if let Some(value) = self.channel.try_recv() {
            return Poll::Ready(value);
        }
        let (displaced, has_value) = critical_section::with(|cs| {
            let mut ch = self.channel.inner.borrow_ref_mut(cs);
            let displaced = ch.rx.register(cx.waker());
            (displaced, ch.len > 0)
        });
        displaced.wake_all();
        // Un valore è arrivato tra il tentativo e la registrazione: si riprova subito.
        if has_value {
            cx.waker().wake_by_ref();
        }
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::{Executor, Task};
    use core::cell::RefCell;
    use core::pin::pin;
    use std::vec::Vec;

    #[test]
    fn try_send_and_recv_keep_fifo_order() {
        let ch: Channel<u32, 2> = Channel::new();
        assert!(ch.is_empty());
        assert_eq!(ch.try_send(1), Ok(()));
        assert_eq!(ch.try_send(2), Ok(()));
        assert_eq!(ch.try_send(3), Err(3));
        assert_eq!(ch.len(), 2);
        assert_eq!(ch.try_recv(), Some(1));
        assert_eq!(ch.try_send(3), Ok(()));
        assert_eq!(ch.try_recv(), Some(2));
        assert_eq!(ch.try_recv(), Some(3));
        assert_eq!(ch.try_recv(), None);
    }

    #[test]
    fn producer_blocks_on_full_and_consumer_on_empty() {
        static EXEC: Executor<2> = Executor::new();
        static CH: Channel<u32, 2> = Channel::new();
        let got = RefCell::new(Vec::new());
        let producer = pin!(async {
            for v in 0..10 {
                CH.send(v).await;
            }
        });
        let consumer = pin!(async {
            for _ in 0..10 {
                let v = CH.recv().await;
                got.borrow_mut().push(v);
            }
        });
        // Il produttore è più urgente: riempie il canale, poi deve aspettare il consumatore.
        let mut tasks = [Task::new(5, producer), Task::new(1, consumer)];
        assert_eq!(EXEC.run_until_stalled(&mut tasks), 0);
        assert_eq!(*got.borrow(), (0..10).collect::<Vec<u32>>());
        assert!(CH.is_empty());
    }

    #[test]
    fn two_consumers_on_one_channel_both_finish() {
        static EXEC: Executor<3> = Executor::new();
        static CH: Channel<u8, 1> = Channel::new();
        let got = RefCell::new(Vec::new());
        let consumer = || async {
            let v = CH.recv().await;
            got.borrow_mut().push(v);
        };
        let (c1, c2) = (pin!(consumer()), pin!(consumer()));
        let producer = pin!(async {
            CH.send(1).await;
            CH.send(2).await;
        });
        // I consumatori partono per primi e restano entrambi in attesa sul canale vuoto.
        let mut tasks = [Task::new(5, c1), Task::new(5, c2), Task::new(1, producer)];
        assert_eq!(EXEC.run_until_stalled(&mut tasks), 0);
        let mut got = got.into_inner();
        got.sort();
        assert_eq!(got, [1, 2]);
    }
}
