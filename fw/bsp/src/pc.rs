//! Se la scheda prende la corrente da un PC: una porta USB ne dà meno di quanta ne chiedono insieme luce e radio a tutta
//! potenza, e la scheda si spegne (docs/hardware.md).
//!
//! Un PC manda un segno ogni millisecondo, e il chip ne tiene il numero (`FRAM_NUM`, TRM capitolo USB Serial/JTAG); un
//! alimentatore no.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use esp_hal::peripherals::USB_DEVICE;

/// Da chiamare più volte, a qualche millisecondo di distanza. Visto una volta vale fino allo spegnimento: dal cavo arriva
/// anche la corrente, e cambiarlo spegne la scheda.
pub fn feeds_us() -> bool {
    static LAST: AtomicU32 = AtomicU32::new(u32::MAX);
    static SEEN: AtomicBool = AtomicBool::new(false);
    let now = USB_DEVICE::regs().fram_num().read().bits();
    let last = LAST.swap(now, Relaxed);
    if last != u32::MAX && last != now {
        SEEN.store(true, Relaxed);
    }
    SEEN.load(Relaxed)
}
