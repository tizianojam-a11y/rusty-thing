//! rusty-bsp: ciò che i firmware di Rusty-thing condividono sulla Guition JC1060P470C V3.
//! Pin e componenti: `docs/hardware.md`.

#![no_std]

pub mod backlight;
pub mod cache;
pub mod diag;
pub mod gt911;
pub mod jd9165;
pub mod panel;
pub mod settings;
pub mod stack;
pub mod usb_log;

use esp_hal::{clock::CpuClock, peripherals::Peripherals};

/// Prima riga di ogni firmware: CPU al massimo e cache intera.
pub fn init() -> Peripherals {
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    cache::enlarge();
    p
}
