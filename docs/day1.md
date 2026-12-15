# Giorno 1: dalla scatola al primo "rusty-thing" sulla seriale

Tutto in PowerShell su Windows. La scheda va sulla USB-C **full-speed** (quella vicino al connettore UART1, n. 7 nella foto Guition): è la seriale di flash. L'altra USB-C (high-speed) è l'USB 2.0 del P4, per dopo.

## 1. Toolchain (una volta sola)
    winget install Rustlang.Rustup          # oppure da https://rustup.rs
    rustup default stable
    rustup target add riscv32imafc-unknown-none-elf
    cargo install espflash                  # flash + monitor seriale (Rust)
    pip install esptool                     # dump, chip_id, efuse (Python)
    winget install Git.Git                  # se manca

Driver USB: la full-speed di solito è un ponte CH340/CP210x: Windows lo installa da solo. In Gestione dispositivi compare "COMx".

## 2. Identificare la scheda
    cd E:\PROGETTI\rusty-thing
    .\tools\info.ps1            # aggiungi COMx se non la trova da solo

Da annotare in docs/log.md: chip revision, dimensione flash (attesa 16 MB), PSRAM (attesa 32 MB), MAC.

## 3. Dump del firmware di fabbrica (PRIMA di qualsiasi flash)
    .\tools\dump.ps1
    .\tools\partitions.ps1

factory.bin è il backup per tornare indietro: `python -m esptool --chip esp32p4 write-flash 0 factory\factory.bin`.

## 4. Fotografare il firmware di fabbrica
Accendi, prova touch, SD, Ethernet, speaker se collegato. Foto di ogni schermata in docs/factory-photos/.

## 5. Primo firmware nostro
    cd fw\hello
    cargo run --release          # compila, flasha, apre il monitor

Atteso sul monitor: `rusty-thing | ESP32-P4 | fase 0: hello` e un tick al secondo con spins/s.
Se compila ma non flasha: tieni premuto BOOT, premi RESET, rilascia BOOT, rilancia.
Esci dal monitor con Ctrl+C. Fine della fase 0.

## 6. Se qualcosa non va
Manda a Claude: comando lanciato, output completo, foto dello schermo. Mai "non va".
