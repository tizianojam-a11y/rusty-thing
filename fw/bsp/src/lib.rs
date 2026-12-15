//! rusty-bsp: ciò che i firmware di Rusty-thing condividono sulla Guition JC1060P470C V3.
//! Pin e componenti: `docs/hardware.md`.

#![no_std]

pub mod backlight;
pub mod diag;
pub mod gt911;
pub mod jd9165;
pub mod panel;
pub mod stack;
pub mod usb_log;
