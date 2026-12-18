# Primo avvio della scheda: dalla scatola al primo "rusty-thing" sulla seriale

Guida per chi riceve una Guition JC1060P470C e vuole arrivare al primo programma nostro sulla seriale. I comandi sono per
PowerShell su Windows; su Linux e macOS cambiano solo i nomi delle porte.

La scheda va sulla USB-C **esterna** delle due affiancate (quella verso il bordo): è la USB-Serial/JTAG nativa del P4, la seriale di
flash. L'altra USB-C è per dopo.

## 1. Toolchain (una volta sola)
    winget install Rustlang.Rustup          # oppure da https://rustup.rs
    rustup default stable
    rustup target add riscv32imafc-unknown-none-elf
    cargo install espflash                  # flash + monitor seriale (Rust)
    pip install esptool                     # dump, chip_id, efuse (Python)
    winget install Git.Git                  # se manca

Gli stessi passi, in un colpo solo: `tools\setup-day1.bat`.

Driver USB: non c'è un ponte CH340/CP210x. La porta è il P4 stesso (`VID_303A&PID_1001`, "USB JTAG/serial debug unit") e Windows
installa da solo il driver seriale: in Gestione dispositivi compare "Dispositivo seriale USB (COMx)". Gli strumenti in `tools/`
accettano la porta con `--port` (o come argomento negli script PowerShell).

Col firmware di fabbrica la porta sparisce un paio di secondi dopo l'accensione: se esptool non la trova, tieni premuto BOOT mentre
colleghi il cavo, oppure lancia il comando subito dopo aver collegato.

## 2. Identificare la scheda
Dalla radice del repository:

    .\tools\info.ps1            # aggiungi la porta COM se non la trova da solo

Da annotare: revisione del chip (serve **v3.0 o più**: esp-hal 1.3.0 non supporta le precedenti), dimensione della flash (attesa
16 MB), PSRAM (attesa 32 MB).

## 3. Dump del firmware di fabbrica (PRIMA di qualsiasi flash)
    .\tools\dump.ps1
    .\tools\partitions.ps1

`factory\factory.bin` è il backup per tornare indietro: `python -m esptool --chip esp32p4 write-flash 0 factory\factory.bin`.
Tienine una seconda copia su un altro disco. Il dump non va nel repository (`.gitignore`).

Layout di fabbrica letto dal dump: programma d'avvio a 0x2000, tabella delle partizioni a 0x10000: nvs 0x11000 (24 KB), phy_init
0x17000 (4 KB), factory (app) 0x20000 (7 MB), storage 0x720000 (8 MB, sottotipo 0x82).

## 4. Guardare il firmware di fabbrica
Accendi e prova touch, microSD, Ethernet, altoparlante se collegato. Sulla scheda di sviluppo era una demo con quattro disegni.

## 5. Primo firmware nostro
    cd fw\hello
    cargo run --release          # compila, flasha, apre il monitor

Atteso sul monitor: `rusty-thing | ESP32-P4 | fase 0: hello` e un tick al secondo con spins/s (sulla scheda di sviluppo:
`INFO - tick N  spins/s 793650`).
Se compila ma non flasha: tieni premuto BOOT, premi RESET, rilascia BOOT, rilancia.
Esci dal monitor con Ctrl+C. Fine della fase 0.

## Da sapere
- `fw/hello` scrive il log sulla USB-Serial/JTAG (`esp_log::init_usb!`): UART0 (GPIO37) su questa scheda non arriva al PC.
- Per leggere la seriale senza resettare il chip: aprire la porta con DTR e RTS bassi.
- Un filtro `grep` senza `-a` si ferma al primo byte binario della seriale e fa sembrare bloccata la scheda.
- **Mai aspettare la seriale con le interruzioni spente**: se nessun programma sul PC legge la porta, il log può fermarsi fino a 50 ms
  e far morire il DMA del video (dettagli nel [diario](log.md), 2026-12-15).
- Sulla scheda di sviluppo la flash si è guastata il 2026-12-16 ([hardware.md](hardware.md)): da allora il sistema parte dalla
  microSD ([avvio-sd.md](avvio-sd.md)) o dal PC ([avvio-usb.md](avvio-usb.md)). Su una scheda sana i passi qui sopra valgono così.

## Se qualcosa non va
Annota il comando lanciato, l'output completo e una foto dello schermo: con questi tre si capisce quasi sempre a che livello si è fermato.
