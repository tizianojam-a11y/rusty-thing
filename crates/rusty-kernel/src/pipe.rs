//! Un tubo di byte tra due task, anche su core diversi: uno ci mette, l'altro toglie, e nessuno aspetta l'altro.

use core::{
    ptr::null_mut,
    sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::*},
};

pub struct Pipe {
    room: AtomicPtr<u8>,
    /// Quanti byte contiene al massimo: una potenza di due.
    size: AtomicU32,
    /// Byte messi e tolti da sempre. La differenza è ciò che c'è dentro, anche quando i contatori ripartono da zero.
    put: AtomicU32,
    taken: AtomicU32,
    /// Qualcuno sta mettendo, qualcuno sta togliendo.
    putting: AtomicBool,
    taking: AtomicBool,
}

impl Default for Pipe {
    fn default() -> Self {
        Self::new()
    }
}

impl Pipe {
    /// Senza memoria: finché non la si dà non ci passa niente.
    pub const fn new() -> Self {
        Self { room: AtomicPtr::new(null_mut()), size: AtomicU32::new(0), put: AtomicU32::new(0), taken: AtomicU32::new(0), putting: AtomicBool::new(false), taking: AtomicBool::new(false) }
    }

    /// # Panics
    /// Se la memoria c'è già, o se non è lunga una potenza di due.
    pub fn give(&self, room: &'static mut [u8]) {
        assert!(room.len().is_power_of_two() && self.size.load(Acquire) == 0);
        self.room.store(room.as_mut_ptr(), Release);
        self.size.store(room.len() as u32, Release);
    }

    /// Byte che aspettano.
    pub fn len(&self) -> usize {
        self.put.load(Acquire).wrapping_sub(self.taken.load(Acquire)) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn free(&self) -> usize {
        self.size.load(Acquire) as usize - self.len()
    }

    /// Ci mette ciò che `f` scrive in un pezzo di memoria libero, e ne dice la lunghezza. Se il posto gira intorno alla fine
    /// il pezzo è solo il primo: si richiama finché dà qualcosa. Zero se non c'è posto, o se un altro sta già mettendo.
    pub fn put(&self, f: impl FnOnce(&mut [u8]) -> usize) -> usize {
        if self.putting.swap(true, Acquire) {
            return 0;
        }
        let (size, put) = (self.size.load(Acquire), self.put.load(Relaxed));
        let free = size - put.wrapping_sub(self.taken.load(Acquire));
        let at = if size == 0 { 0 } else { put & (size - 1) };
        let len = free.min(size - at);
        let n = if len == 0 {
            0
        } else {
            // SAFETY: memoria data per sempre. Questi byte sono liberi: chi toglie non li guarda finché `put` non avanza, e
            // `putting` tiene fuori chiunque altro metta.
            let room = unsafe { core::slice::from_raw_parts_mut(self.room.load(Relaxed).add(at as usize), len as usize) };
            f(room).min(room.len())
        };
        self.put.store(put.wrapping_add(n as u32), Release);
        self.putting.store(false, Release);
        n
    }

    /// Toglie: `f` guarda un pezzo e dice quanti byte ne ha presi. Come in [`Pipe::put`], il pezzo può non essere tutto.
    pub fn take(&self, f: impl FnOnce(&[u8]) -> usize) -> usize {
        if self.taking.swap(true, Acquire) {
            return 0;
        }
        let (size, taken) = (self.size.load(Acquire), self.taken.load(Relaxed));
        let full = self.put.load(Acquire).wrapping_sub(taken);
        let at = if size == 0 { 0 } else { taken & (size - 1) };
        let len = full.min(size - at);
        let n = if len == 0 {
            0
        } else {
            // SAFETY: come in `put`: questi byte sono pieni, e chi mette non li tocca finché `taken` non avanza.
            let room = unsafe { core::slice::from_raw_parts(self.room.load(Relaxed).add(at as usize), len as usize) };
            f(room).min(room.len())
        };
        self.taken.store(taken.wrapping_add(n as u32), Release);
        self.taking.store(false, Release);
        n
    }

    /// Quanti byte di `from` ci stanno.
    pub fn write(&self, mut from: &[u8]) -> usize {
        let mut all = 0;
        // Due pezzi al massimo, prima e dopo il giro.
        for _ in 0..2 {
            let n = self.put(|to| {
                let n = to.len().min(from.len());
                to[..n].copy_from_slice(&from[..n]);
                n
            });
            (from, all) = (&from[n..], all + n);
        }
        all
    }

    /// Quanti byte ha messo in `to`.
    pub fn read(&self, to: &mut [u8]) -> usize {
        let mut all = 0;
        for _ in 0..2 {
            all += self.take(|from| {
                let n = from.len().min(to.len() - all);
                to[all..all + n].copy_from_slice(&from[..n]);
                n
            });
        }
        all
    }

    /// Butta ciò che contiene. Lo chiama chi sa che l'altro non c'è.
    pub fn clear(&self) {
        while self.take(|all| all.len()) > 0 {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{boxed::Box, thread, vec, vec::Vec};

    fn pipe(size: usize) -> &'static Pipe {
        let p = Box::leak(Box::new(Pipe::new()));
        p.give(vec![0; size].leak());
        p
    }

    #[test]
    fn bytes_come_out_as_they_went_in() {
        let p = pipe(8);
        assert_eq!((p.write(b"ciao"), p.len(), p.free()), (4, 4, 4));
        let mut to = [0; 3];
        assert_eq!((p.read(&mut to), &to), (3, b"cia"));
        // Gira intorno alla fine.
        assert_eq!(p.write(b"1234567890"), 7);
        assert_eq!(p.write(b"x"), 0);
        let mut to = [0; 20];
        assert_eq!((p.read(&mut to), &to[..8]), (8, &b"o1234567"[..]));
        assert_eq!(p.read(&mut to), 0);
        p.write(b"via");
        p.clear();
        assert!(p.is_empty());
        assert_eq!((Pipe::new().write(b"a"), Pipe::new().read(&mut to), Pipe::new().free()), (0, 0, 0));
    }

    #[test]
    fn counters_can_wrap() {
        let p = pipe(16);
        p.put.store(u32::MAX - 3, Relaxed);
        p.taken.store(u32::MAX - 3, Relaxed);
        for n in 0..20u8 {
            assert_eq!(p.write(&[n; 11]), 11);
            let mut to = [99; 16];
            assert_eq!((p.read(&mut to), &to[..11]), (11, &[n; 11][..]));
        }
    }

    #[test]
    fn two_threads_lose_nothing() {
        let p = pipe(64);
        const ALL: usize = 300_000;
        let writer = thread::spawn(move || {
            let (mut sent, mut x) = (0, 1usize);
            while sent < ALL {
                x = x * 31 % 101;
                let piece: Vec<u8> = (sent..(sent + x).min(ALL)).map(|i| (i % 251) as u8).collect();
                let n = p.write(&piece);
                sent += n;
                if n == 0 {
                    thread::yield_now();
                }
            }
        });
        let (mut got, mut to) = (0, [0; 37]);
        while got < ALL {
            let n = p.read(&mut to);
            for b in &to[..n] {
                assert_eq!(*b, (got % 251) as u8);
                got += 1;
            }
            if n == 0 {
                thread::yield_now();
            }
        }
        writer.join().unwrap();
        assert!(p.is_empty());
    }
}
