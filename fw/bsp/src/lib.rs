//! rusty-bsp: ciò che i firmware di Rusty-thing condividono sulla Guition JC1060P470C V3.
//! Pin e componenti: `docs/hardware.md`.

#![no_std]

pub mod backlight;
pub mod cache;
pub mod camera;
pub mod i2c;
pub mod jpeg;
pub mod pixels;
pub mod diag;
pub mod dice;
pub mod es8311;
pub mod fate;
pub mod gt911;
pub mod h264;
pub mod jd9165;
pub mod panel;
pub mod pc;
pub mod ring;
#[cfg_attr(feature = "usb-boot", path = "settings_ram.rs")]
pub mod settings;
#[cfg(not(feature = "usb-boot"))]
pub mod shelf;
pub mod stack;
pub mod usb_log;

use esp_hal::{clock::CpuClock, peripherals::Peripherals};

/// La memoria montata sulla scheda: `docs/hardware.md`.
pub const FLASH_MB: u16 = 16;
pub const PSRAM_MB: u16 = 32;

/// Prima riga di ogni firmware: CPU al massimo, cache intera e numeri imprevedibili.
pub fn init() -> Peripherals {
    let mut p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    cache::enlarge();
    // Solo la L2: quello della L1 non aggiunge niente (docs/bench/bench.md, 2026-12-20).
    cache::prefetch(false, true);
    dice::seed(p.RNG.reborrow(), p.ADC1.reborrow());
    p
}
