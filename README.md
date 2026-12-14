# Rusty-thing

Sistema operativo nativo in Rust per la Guition JC1060P470C (ESP32-P4 + ESP32-C6, 7" 1024x600 touch).
Documento funzionale: vedi `docs/` (copia del doc Claude) e il doc condiviso.

## Struttura
- `fw/hello`     primo firmware: seriale + log, verifica toolchain e scheda (fase 0)
- `factory/`     dump del firmware di fabbrica (NON committare: in .gitignore)
- `tools/`       script PowerShell per dump e flash
- `docs/`        giorno 1, log delle sessioni, ADR, benchmark

## Comandi rapidi (PowerShell, nella cartella del repo)
    .\tools\info.ps1          # identifica chip, flash, PSRAM
    .\tools\dump.ps1          # salva factory\factory.bin (tutta la flash)
    cd fw\hello; cargo run --release   # compila, flasha, apre il monitor seriale
