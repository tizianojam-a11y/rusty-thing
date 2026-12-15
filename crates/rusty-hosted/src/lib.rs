//! ESP-Hosted: il protocollo con cui il P4 usa Wi-Fi e Bluetooth del chip radio ESP32-C6.
//!
//! Qui c'è solo ciò che si prova sul PC: cornici ([`frame`]), comandi del Wi-Fi ([`wifi`]) e Bluetooth
//! ([`hci`] per cercare, [`peer`] per collegarsi). Il filo (SDIO)
//! sta in `fw/net`.
//!
//! Fonte: github.com/espressif/esp-hosted-mcu v2.13.1 (`common/esp_hosted_header.h`,
//! `common/proto/esp_hosted_rpc.proto`, `host/drivers/`, `slave/main/`), riscontrata con il crate
//! `esp-hosted` 0.1.14 (MIT). Letti, non copiati.

#![cfg_attr(not(test), no_std)]

pub mod frame;
pub mod hci;
pub mod pb;
pub mod peer;
pub mod wifi;
