# Documentazione di Rusty-thing

**Rusty-thing** is a native, `no_std` Rust operating system for the **Guition JC1060P470C** board (**ESP32-P4** + **ESP32-C6**, 7"
1024x600 MIPI-DSI touch display). It has its own preemptive kernel on both RISC-V cores, a vector-accelerated software PPU (tile layers,
sprites, Mode 7) using the P4's PIE SIMD instructions, Wi-Fi and Bluetooth LE through the C6 over SDIO (ESP-Hosted), microSD with
exFAT read/write, apps isolated in RISC-V user mode with PMP, a two-orbit home screen with "worlds" (suites), an office suite (IMAP mail
with TLS 1.3, PDF reader, .docx, .xlsx and .pptx editors), games, a camera app with photos and MJPEG video using the hardware JPEG codec,
and a PC-side "workshop" where Claude Code builds new apps on request from the tablet. This folder holds the design documents (in Italian):
roadmap, development log, architecture decision records (ADRs), hardware notes and benchmarks.

---

Tutta la documentazione è in italiano. Per cominciare: il [piano](piano.md) dice dove si è e dove si va, il [diario](log.md) come ci
si è arrivati, gli [ADR](#le-decisioni-adr) perché.

## I documenti

| File | Che cosa contiene |
| --- | --- |
| [piano.md](piano.md) | Piano di sviluppo: le sette fasi, le tappe (A-G e la suite Office), i passi di ognuna con il loro stato, i moduli |
| [log.md](log.md) | Diario di sviluppo, dal più recente: che cosa è cambiato, misurato e rimasto aperto, giorno per giorno |
| [hardware.md](hardware.md) | Inventario della scheda: componenti, pin, guasti dell'esemplare di sviluppo, che cosa si è scoperto sulla CPU |
| [day1.md](day1.md) | Primo avvio della scheda: toolchain, identificazione, dump di fabbrica, primo firmware sulla seriale |
| [avvio-sd.md](avvio-sd.md) | Come il tablet si avvia dalla microSD, e come si aggiorna il sistema |
| [avvio-usb.md](avvio-usb.md) | Avviare il sistema dal PC via USB, senza flash, e i limiti di corrente della porta USB |
| [impostazioni.md](impostazioni.md) | Sottopiano del mondo Impostazioni: un'app per componente, audit e passi S1-S12 |
| [suite-office.md](suite-office.md) | Valutazione e compiti della suite Office (Rusty-M4il, Rusty-PDF, Rusty-W0rd, Rusty-Xc3l, Rusty-Pr3z) |
| [driver.md](driver.md) | Piano per staccare i driver del P4 (JPEG, PPU, camera, PPA) in crate indipendenti e pubblicarli |
| [posta.md](posta.md) | Collegare Rusty-M4il a Gmail, Outlook o a un qualunque server IMAP |
| [studio-accelerazioni-audio.md](studio-accelerazioni-audio.md) | Le accelerazioni del P4 per suono e trasmissione: che cosa offre il chip, che cosa conviene, misure |
| [bench/bench.md](bench/bench.md) | Tutte le misure, una riga per misura: data, commit, che cosa, valore, condizioni |
| [bench/](bench/) | Immagini di riferimento del simulatore e dell'interfaccia |

## Le decisioni (ADR)

Ogni ADR ha numero, titolo, data e stato. "Superata" vuol dire che un ADR più recente ne ha preso il posto, in tutto o in parte.

| ADR | Titolo | Data | Stato | In breve |
| --- | --- | --- | --- | --- |
| [0001](adr/0001-kernel-in-rust-no_std.md) | Kernel in Rust no_std su esp-hal | 2026-12-14 | accettata | Tutto in Rust `no_std`; il C di Espressif solo dentro librerie incapsulate |
| [0002](adr/0002-finestra-del-simulatore-con-minifb.md) | La finestra del simulatore usa minifb | 2026-12-14 | accettata | Rust puro su Windows, niente SDL da installare |
| [0003](adr/0003-ppu-vettoriale.md) | La PPU usa le istruzioni vettoriali | 2026-12-15 | accettata | Layer, sprite e Mode 7 con PIE su due core, a fasce in RAM interna |
| [0004](adr/0004-kernel-su-due-core.md) | Il kernel preemptive sui due core | 2026-12-15 | accettata | Priorità fisse, timer locale dei core, programma in PSRAM, pile sorvegliate |
| [0005](adr/0005-wifi-attraverso-il-c6.md) | Il Wi-Fi attraverso il C6 | 2026-12-15 | accettata | ESP-Hosted 2.3.2 sul C6, SDIO a 4 bit, IP sul P4 |
| [0006](adr/0006-impostazioni-nella-flash.md) | Le impostazioni sulla flash | 2026-12-15 | superata da 0023 | Registro circolare con CRC nella partizione `nvs` |
| [0007](adr/0007-bluetooth-le-scritto-in-casa.md) | Bluetooth LE con un host nostro | 2026-12-15 | accettata | Host HCI in Rust; controller Xbox e le sue trappole |
| [0008](adr/0008-un-app-e-una-cartella.md) | Un'app è una cartella | 2026-12-15 | accettata | `nome.app` e `nome.suite`; copiare installa, cancellare toglie |
| [0009](adr/0009-due-orbite-nella-megafab.md) | Due orbite nella megafab | 2026-12-15 | accettata | La schermata iniziale: mondi a sinistra, app a destra, sotto i pollici |
| [0010](adr/0010-il-verticale-lo-ruota-la-ppa.md) | Il verticale lo ruota la PPA | 2026-12-15 | accettata come strada | Rotazione di un quadro in 7,3 ms con la CPU libera |
| [0011](adr/0011-l-app-in-primo-piano-ha-la-macchina.md) | L'app in primo piano ha la macchina | 2026-12-15 | accettata | Una sola app alla volta, con i due core e quasi tutta la memoria |
| [0012](adr/0012-la-camera-senza-cpu.md) | La camera senza CPU | 2026-12-15 | accettata, modificata da 0026 | MIPI-CSI, ISP, PPA e DMA: la CPU non tocca un pixel |
| [0013](adr/0013-microsd-che-cosa-si-legge.md) | microSD, che cosa si legge | 2026-12-15 | accettata | exFAT in lettura e scrittura, FAT in lettura, niente NTFS; turni con la radio |
| [0014](adr/0014-le-app-nel-livello-utente.md) | Le app nel livello utente | 2026-12-16 | accettata | ELF nativi in user mode, PMP e PMS, chiamate di sistema con versione |
| [0015](adr/0015-i-file-per-le-app.md) | I file per le app | 2026-12-16 | accettata | Permesso `card`, una richiesta per volta, anteprime già piccole |
| [0016](adr/0016-installare-e-copiare.md) | Installare è copiare | 2026-12-16 | accettata | Cartella `App/` sulla microSD; ogni file si apre con la sua app |
| [0017](adr/0017-la-rete-delle-app.md) | La rete delle app | 2026-12-16 | accettata | Prese TCP in uscita, TLS 1.3 nell'app, numeri casuali veri, cassaforte |
| [0018](adr/0018-i-programmi-restano-nella-flash.md) | I programmi restano nella flash | 2026-12-16 | superata in parte da 0025 | I programmi delle app fuori dalla PSRAM, finché la flash era sana |
| [0019](adr/0019-le-foto-le-scioglie-il-chip.md) | Le foto le scioglie il chip | 2026-12-16 | accettata | Driver nostro del decodificatore JPEG, a fasce: 12 MP in 107 ms |
| [0020](adr/0020-i-documenti-si-riscrivono-il-meno-possibile.md) | I documenti si riscrivono il meno possibile | 2026-12-16 | accettata | Rusty-W0rd: ciò che non si capisce si ricopia byte per byte |
| [0021](adr/0021-i-conti-si-rifanno-solo-dove-serve.md) | I conti si rifanno solo dove serve | 2026-12-16 | accettata | Rusty-Xc3l: ricalcolo per dipendenze, il file resta di Excel |
| [0022](adr/0022-una-diapositiva-e-una-scena.md) | Una diapositiva è una scena | 2026-12-16 | accettata | Rusty-Pr3z: scena dipinta a strisce, il resto del file intatto |
| [0023](adr/0023-le-impostazioni-sulla-microsd-cifrate.md) | Le impostazioni sulla microSD, cifrate | 2026-12-16 | accettata | XChaCha20-Poly1305 con chiave legata al chip, senza bruciare eFuse |
| [0024](adr/0024-l-officina-delle-app.md) | L'officina delle app | 2026-12-17 | superata | Claude Code sul PC scriveva l'app; tolta il 2026-12-19, il tablet deve bastare a se stesso |
| [0025](adr/0025-i-programmi-grandi-sulla-microsd.md) | I programmi grandi sulla microSD | 2026-12-17 | accettata | I programmi dell'ufficio si caricano dalla microSD: circa 8 MB in più alle app |
| [0026](adr/0026-foto-e-video-sulla-microsd.md) | Foto e video sulla microSD | 2026-12-17 | accettata | App Foto: scatti JPEG e video MJPEG, l'anteprima resta del sistema |

## Parole che ricorrono

- **Scheda / tablet**: la Guition JC1060P470C con Rusty-thing sopra.
- **Simulatore** (`sim`, rusty-sim): lo stesso codice che gira sul PC, in una finestra 1024x600.
- **Mondo / suite**: una cartella di app, un'icona dell'orbita sinistra. **Universo**: una suite con più mondi (Foto e Video).
- **Contratto** (ABI): le chiamate di sistema delle app, con un numero di versione (`rusty-abi`).
- **Segni del piano**: ✅ fatto · 🔶 in parte · ⬜ da fare · 👤 serve una prova a mano o un pezzo di hardware.
