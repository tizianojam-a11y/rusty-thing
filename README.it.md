# Rusty-thing: un sistema operativo in Rust per un tablet ESP32-P4

**Rusty-thing** è un sistema operativo completo per un tablet touch da 7" con ESP32-P4, scritto da zero in **Rust `no_std`, senza ESP-IDF e senza FreeRTOS**. Ha un suo kernel su due core e una grafica accelerata dall'hardware. Le app sono isolate nel livello utente. Ci sono una suite da ufficio, la camera e giochi a 60 quadri al secondo, su un microcontrollore.

Scheda: **Guition JC1060P470C** (ESP32-P4 + ESP32-C6, schermo 1024×600 MIPI-DSI, touch GT911, camera OV02C10, 32 MB di PSRAM).

> 🇬🇧 [English README](README.md)

![La schermata iniziale di Rusty-thing: i mondi a sinistra, le app a destra](docs/img/home.png)

## Che cosa c'è dentro

- **Kernel nostro:** esecutore async a priorità su due core e preemption. Il cambio di contesto dura **1,55 µs**, misurato sulla scheda ([benchmark](docs/bench/bench.md)).
- **App isolate:** ogni app è un programma RISC-V a parte, in una cartella. Gira nel livello utente protetta dalla PMP, con la sua quota di memoria e di pila. Parla col sistema attraverso un'ABI piccola e con versione ([`rusty-abi`](crates/rusty-abi), [`rusty-sdk`](crates/rusty-sdk)). Se un'app cade, muore solo lei.
- **PPU come le console:** layer di tile, Mode 7, sprite, palette. È vettorizzata con le istruzioni **PIE** del P4: 3 layer di parallasse più 200 sprite in **5 ms a quadro**.
- **Motori del chip pilotati da Rust:** JPEG (12 megapixel in 107 ms), PPA, 2D-DMA, camera MIPI-CSI con ISP, Wi-Fi e Bluetooth LE attraverso il C6 (**33,6 Mbit/s** in TCP).
- **File system e formati:** FAT32 ed exFAT in lettura e scrittura, PDF, DOCX, XLSX con le formule, ZIP, TLS per le app (rustls e RustCrypto).
- **Simulatore sul PC:** le stesse app e la stessa interfaccia girano sul PC. Le provano oltre 20 prove automatiche, con un dito guidato dal programma.

## Le app

| Mondo | App |
| --- | --- |
| **Ufficio** | Rusty-M4il (posta IMAP/SMTP; Gmail, Outlook/Hotmail con OAuth2) · Rusty-PDF · Rusty-W0rd · Rusty-Xc3l · Rusty-Pr3z |
| **Foto** | Foto: camera, autoscatto, galleria, zoom · Video: riprese MJPEG sulla microSD, lettore con barra |
| **Giochi** | Rusty-troopers · Rustis · Rusty-Cat |
| **SD** | File: sfogliare, copiare, spostare, rinominare, cancellare |
| **Impostazioni** | Wi-Fi, Bluetooth LE (gamepad), schermo, lingua, camera, memoria, sistema |
| **Sandbox** | Progetti: chiedi un'app dal tablet; Claude Code sul PC la scrive, la prova e la installa ([ADR 0024](docs/adr/0024-l-officina-delle-app.md)) |

## Per cominciare

Il simulatore sul PC:

```sh
cargo run --release -p rusty-sim -- --ui
cargo test
```

Sulla scheda:

```sh
rustup target add riscv32imafc-unknown-none-elf
cargo install espflash
cd fw/system
cargo run --release
```

Si può avviare anche dalla microSD o via USB direttamente in RAM: [docs/avvio-sd.md](docs/avvio-sd.md), [docs/avvio-usb.md](docs/avvio-usb.md).

## Documentazione

L'indice di tutti i documenti è [docs/README.md](docs/README.md). Lì trovi:
- le 26 decisioni di architettura (ADR);
- il piano;
- l'inventario dell'hardware;
- i benchmark;
- il diario di sviluppo.

## Stato

È un sistema **sperimentale**, sviluppato all'aperto. Mancano ancora l'audio in uscita, l'Ethernet, gli aggiornamenti firmati e il risparmio energetico.

## Licenza

**MIT** oppure **Apache-2.0**, a scelta. Il codice in `vendor/` ha le sue licenze, il carattere Inter la licenza OFL.

## Autore

Ideato e sviluppato da [@tizianojam-a11y](https://github.com/tizianojam-a11y), insieme a [Claude Code](https://claude.com/claude-code).
