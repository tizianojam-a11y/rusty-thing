//! Un modulo finto, per i test del caricatore: offre due funzioni e tiene un conto suo.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering};

static COUNT: AtomicU32 = AtomicU32::new(41);
static WORDS: [&str; 3] = ["zero", "uno", "due"];

#[unsafe(no_mangle)]
pub extern "C" fn module_count() -> u32 {
    COUNT.fetch_add(1, Ordering::Relaxed) + 1
}

#[unsafe(no_mangle)]
pub extern "C" fn module_word(i: usize) -> *const u8 {
    WORDS[i % 3].as_ptr()
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
