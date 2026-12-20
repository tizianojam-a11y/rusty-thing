//! La memoria di `alloc`: TLSF, che dà e riprende in tempo costante. Un gioco non può avere un quadro lento perché la
//! memoria si è fatta a pezzetti.

use core::{
    alloc::{GlobalAlloc, Layout},
    cell::UnsafeCell,
    ptr::{NonNull, slice_from_raw_parts_mut},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use rlsf::Tlsf;
use rusty_abi::Span;

/// Fino a 64 MB, più della PSRAM che c'è. Grana 16 byte, spreco al massimo di un sedicesimo.
type Pool = Tlsf<'static, u32, u16, 22, 16>;

struct Heap {
    pool: UnsafeCell<Pool>,
    busy: AtomicBool,
}

// SAFETY: `pool` si tocca solo in `with`, uno alla volta.
unsafe impl Sync for Heap {}

/// Byte dati e non ripresi, e byte in tutto: per il registro, quando la memoria finisce.
static USED: AtomicUsize = AtomicUsize::new(0);
static TOTAL: AtomicUsize = AtomicUsize::new(0);

/// Byte in uso e byte in tutto della memoria dell'app.
pub fn usage() -> (usize, usize) {
    (USED.load(Ordering::Relaxed), TOTAL.load(Ordering::Relaxed))
}

#[global_allocator]
static HEAP: Heap = Heap { pool: UnsafeCell::new(Pool::new()), busy: AtomicBool::new(false) };

impl Heap {
    /// I due fili stanno su due core, quindi chi aspetta gira a vuoto per poco: l'altro sta lavorando.
    fn with<R>(&self, f: impl FnOnce(&mut Pool) -> R) -> R {
        while self.busy.swap(true, Ordering::Acquire) {
            core::hint::spin_loop();
        }
        // SAFETY: `busy` lascia passare uno alla volta.
        let r = f(unsafe { &mut *self.pool.get() });
        self.busy.store(false, Ordering::Release);
        r
    }
}

/// # Safety
/// `memory` è dell'app, libera, e nessun altro la usa. Una volta sola.
pub unsafe fn give(memory: Span) {
    if let Some(block) = NonNull::new(slice_from_raw_parts_mut(memory.start as *mut u8, memory.len as usize)) {
        // SAFETY: lo promette chi chiama.
        HEAP.with(|p| unsafe { p.insert_free_block_ptr(block) });
        TOTAL.fetch_add(memory.len as usize, Ordering::Relaxed);
    }
}

// SAFETY: `Tlsf` rispetta il contratto di `GlobalAlloc`, e `with` lo protegge dai due fili.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let at = self.with(|p| p.allocate(layout)).map_or(core::ptr::null_mut(), NonNull::as_ptr);
        if !at.is_null() {
            USED.fetch_add(layout.size(), Ordering::Relaxed);
        }
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: `at` viene da `alloc`, con lo stesso `layout`.
        self.with(|p| unsafe { p.deallocate(NonNull::new_unchecked(at), layout.align()) });
        USED.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: come sopra; `size` va bene con quell'allineamento, lo promette chi chiama.
        let new = self
            .with(|p| unsafe { p.reallocate(NonNull::new_unchecked(at), Layout::from_size_align_unchecked(size, layout.align())) })
            .map_or(core::ptr::null_mut(), NonNull::as_ptr);
        if !new.is_null() {
            USED.fetch_add(size, Ordering::Relaxed);
            USED.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        new
    }
}
