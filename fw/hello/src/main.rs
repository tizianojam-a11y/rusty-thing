//! rusty-hello: fase 0. Stampa sulla seriale, misura il clock, conta i secondi.
//! Se vedi "rusty-thing" sul monitor, toolchain e scheda sono a posto.

#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::{main, time::Instant};

esp_bootloader_esp_idf::esp_app_desc!();

#[main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default());
    // Log sulla USB-Serial/JTAG del P4: è la porta su cui è collegato il cavo (COM3 sul PC),
    // la stessa da cui si flasha. UART0 (GPIO37) su questa scheda non arriva al PC.
    esp_log::init_usb!(peripherals);

    log::info!("rusty-thing  |  ESP32-P4  |  fase 0: hello");
    log::info!("build: {} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));

    let mut tick: u32 = 0;
    loop {
        let t0 = Instant::now();
        // Busy-loop calibrato: un primo numero grezzo di cicli/secondo.
        let mut spins: u32 = 0;
        while t0.elapsed().as_millis() < 1000 {
            spins = spins.wrapping_add(1);
        }
        tick += 1;
        log::info!("tick {tick:>5}  spins/s {spins}");
    }
}
