# Rusty-thing

Sistema operativo nativo in Rust per la Guition JC1060P470C (ESP32-P4 + ESP32-C6, 7" 1024x600 touch).
Documento funzionale: il doc condiviso "Rusty-thing — Documento Funzionale".

## Struttura
- `crates/rusty-hal`     tratti HAL (`Display`, `Touch`): li implementano il simulatore e la scheda
- `crates/rusty-bundle`  un'app è una cartella: come si legge; le app del sistema sono in `apps/`
- `crates/rusty-files`   risponde alle richieste sui file delle app, con una microSD vera o finta
- `crates/rusty-image`   JPEG, PNG e BMP, già ridotti alla misura che serve
- `crates/rusty-hosted`  il protocollo verso il chip radio ESP32-C6 (Wi-Fi e Bluetooth LE), senza hardware
- `crates/rusty-kernel`  nucleo del kernel: scheduler, executor async a priorità, canali, coda dei timer
- `crates/rusty-demo`    le scene di prova (parallasse e Mode 7), le stesse sul simulatore e sulla scheda
- `crates/rusty-ppu`     PPU software: layer di tile, layer affini (Mode 7), sprite, palette RGB565
- `sim/`                 rusty-sim: il sistema sul PC, finestra 1024x600 e mouse al posto del touch
- `fw/hello`             primo firmware: seriale + log, verifica toolchain e scheda (fase 0)
- `fw/display`           secondo firmware: accende il pannello 1024x600 via MIPI-DSI (fase 1)
- `fw/audit`             inventario dell'hardware: interroga i componenti via USB (esito in `docs/hardware.md`)
- `fw/bsp`               driver della scheda: pannello, touch, luminosità, log USB
- `fw/rt`                il kernel sul P4: cambio di contesto, timer, avvio dei due core
- `fw/kernel`            prove e misure del kernel sulla scheda (`--features overflow`: prova della pila finita)
- `crates/rusty-time`    data, ora legale, ora da internet
- `crates/rusty-ui`      l'interfaccia a tocco: caratteri, tastiera, impostazioni e Wi-Fi
- `crates/rusty-settings` le impostazioni che restano dopo lo spegnimento
- `tools/fontgen`        prepara i caratteri per rusty-ui
- `fw/system`            **il sistema**: schermo, touch e rete insieme
- `fw/gfx`               composizione dei quadri a fasce, su due core
- `fw/net`               la rete: collegamento SDIO col C6 e Wi-Fi
- `fw/sd`                la microSD, per ora in sola lettura
- `vendor/esp-hal`       la libreria del chip con tre correzioni nostre (`vendor/README.md`)
- `fw/radio`             prove del Wi-Fi sulla scheda
- `fw/demo`              la PPU sul pannello vero, su due core, con touch (`--features probe` per le misure)
- `fw/audio`             prova audio: suona due note e ascolta dal microfono
- `fw/turn`              misura della rotazione per il modo verticale (`docs/adr/0010`)
- `factory/`             dump del firmware di fabbrica (NON committare: in .gitignore)
- `tools/`               script per setup, dump e flash
- `docs/piano.md`        **il piano**: roadmap, tappe, sottopiani, moduli
- `docs/`                giorno 1, log delle sessioni, ADR, benchmark

## Comandi rapidi (PowerShell, nella cartella del repo)
    cargo test                                    # tutti i test, sull'host
    cargo run --release -p rusty-sim              # simulatore: [1] parallasse, [2] Mode 7, mouse = touch, [Esc] esce
    cargo run --release -p rusty-sim -- --bench   # benchmark della PPU, PNG in target\sim
    .\tools\info.ps1          # identifica chip, flash, PSRAM
    .\tools\dump.ps1          # salva factory\factory.bin (tutta la flash)
    cd fw\hello; cargo run --release   # compila, flasha, apre il monitor seriale
