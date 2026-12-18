# ADR 0001: kernel in Rust no_std su esp-hal, C solo incapsulato

Data: 2026-12-14. Stato: accettata.

Decisione: kernel, driver, motori e app in Rust `no_std`, target riscv32imafc-unknown-none-elf, toolchain stable.
esp-hal 1.x come base dei driver dove maturo; driver dal TRM altrove. Componenti C di Espressif (esp_hosted, esp_video, esp_h264)
compilati come librerie statiche e nascosti dietro tratti Rust. Motivazione: sicurezza di memoria senza MMU, stesso codice su simulatore e scheda.
