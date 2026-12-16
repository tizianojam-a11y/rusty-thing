//! Un'app finta, per i test del caricatore: chiama un modulo, ha tabelle di puntatori e dati da azzerare.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering};

unsafe extern "C" {
    fn module_count() -> u32;
    fn module_word(i: usize) -> *const u8;
}

fn one(n: u32) -> u32 {
    n + 1
}

fn two(n: u32) -> u32 {
    n * 2
}

static TABLE: [fn(u32) -> u32; 2] = [one, two];
static ZERO: [AtomicU32; 300] = [const { AtomicU32::new(0) }; 300];

#[unsafe(no_mangle)]
extern "C" fn _start(arg: u32) -> u32 {
    ZERO[arg as usize % 300].fetch_add(arg, Ordering::Relaxed);
    // SAFETY: le offre il modulo.
    let (n, word) = unsafe { (module_count(), *module_word(arg as usize)) };
    core::hint::black_box(&TABLE)[arg as usize % 2](n) + word as u32
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
