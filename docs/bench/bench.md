# Benchmark
| data | commit | cosa | valore | condizioni |
| --- | --- | --- | --- | --- |
| 2026-12-14 | scheletro PPU | rusty-sim, 1024x600, 3 layer + 200 sprite 16x16 | ~5,8 ms/frame (170 fps) | host x86_64, 1 core, codice scalare, release |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena parallasse: 3 layer + 200 sprite 16x16, 1024x600 | ~5,1 ms/frame (196 fps), minimo 4,2 ms | PC i5-12400F, Windows 11, 1 core, codice scalare, release, media di 3 giri da 120 frame |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena mode7: cielo + pavimento affine 380 righe + 9 sprite, 1024x600 | ~4,7 ms/frame (211 fps), minimo 3,4 ms | come sopra |
| 2026-12-15 | dopo 59d670b | fw/hello sulla scheda: giri al secondo del ciclo `while t0.elapsed().as_millis() < 1000` | 793.650 spins/s, identico su 6 tick consecutivi | ESP32-P4 v3.2, esp-hal 1.3.0 con Config::default(), release, 1 core, log su USB-Serial/JTAG. Misura il costo di `Instant::now()`, non la velocità della CPU |
| 2026-12-15 | dopo bfdfefc | fw/display sulla scheda: quadri contati sul vsync del ponte DSI in finestre di 1 s (arrotonda per eccesso) | 60 quadri/s (59,06 calcolati), stabile, anche dopo 75 s a seriale chiusa | ESP32-P4 v3.2, pannello JD9165 1024x600 RGB565, 2 linee a 750 Mbps, clock pixel 48 MHz, riga 1280 x 635, un framebuffer in PSRAM, per quadro: quadrato 48x48 ridisegnato e scarico della cache di tutto il framebuffer |
| 2026-12-15 | dopo bfdfefc | fw/audit sulla scheda: PSRAM scritta e riletta per intero (32 MB) dalla CPU | scrittura 43 MB/s, lettura 29 MB/s, 0 errori, identico su 3 giri | ESP32-P4 v3.2, esp-hal 1.3.0 con Config::default(), release, 1 core, parole da 32 bit una alla volta attraverso la cache, calcolo del valore atteso compreso: è un minimo, non la banda della PSRAM |
| 2026-12-15 | dopo 1b72111 | schermo vero, scena parallasse (3 layer + 200 sprite) | **60 quadri/s**, PPU 14,6 ms a quadro (partenza: 12 quadri/s, 85,4 ms) | ESP32-P4 v3.2 a 400 MHz, esp-hal 1.3.0, fw/demo, release, pannello acceso a 60 Hz, 2 core, fasce di 8 righe, copia via AXI-GDMA |
| 2026-12-15 | dopo 1b72111 | schermo vero, scena Mode 7 (cielo + pavimento 378 righe + 9 sprite) | **60 quadri/s**, PPU 14,8-15,6 ms a quadro (partenza: 11 quadri/s, 90,9 ms) | come sopra |
| 2026-12-15 | dopo 1b72111 | effetto della sorveglianza dello stack di esp-hal (`STACK_GUARD_MONITORING`) | 8 letture + ciclo: 26 cicli accesa, 10 spenta; PPU parallasse 74,9 -> 47,8 ms | ESP32-P4 v3.2 a 400 MHz, esp-hal 1.3.0, fw/demo, release, pannello acceso a 60 Hz. Usa un watchpoint hardware sui dati: rallenta ogni load e store. Spenta in fw/demo |
| 2026-12-15 | dopo 1b72111 | effetto di Zba/Zbb/Zbs nel compilatore | PPU su 1 core: parallasse 30,3 -> 28,0 ms, Mode 7 35,6 -> 32,3 ms | ESP32-P4 v3.2 a 400 MHz, esp-hal 1.3.0, fw/demo, release, pannello acceso a 60 Hz |
| 2026-12-15 | dopo 1b72111 | copia SRAM -> PSRAM fatta dalla CPU | 87 MB/s (14 ms a quadro): per questo la fa il DMA | come sopra, memcpy attraverso la cache |
| 2026-12-15 | dopo 1b72111 | pixel sbagliati nel framebuffer con 2 core + DMA | 0 su 614.400, in entrambe le scene | confronto con la composizione riga per riga della CPU, a ogni avvio di fw/demo |
| 2026-12-15 | dopo 1b72111 | PWM della retroilluminazione letto sul piedino GPIO23 | duty 4,9 / 20,0 / 49,9 / 80,0 / 100% per 5 / 20 / 50 / 80 / 100%, 20 kHz | fw/demo `--features probe`, 50 ms di campioni per livello |
| 2026-12-15 | dopo 1b72111 | rusty-sim --bench dopo la riscrittura della PPU | 0,72 ms parallasse, 0,71 ms Mode 7 (prima ~4,1 e ~2,8) | PC i5-12400F, 1 core, media di 120 frame |
| 2026-12-15 | dopo 23631e7 | PPU vettoriale (PIE), scena parallasse (3 layer + 200 sprite) | **5,0 ms a quadro** (14,6 con codice normale, 85,4 alla partenza); 9,3 ms su 1 core | ESP32-P4 v3.2 a 400 MHz, fw/demo, release, 2 core, AXI-GDMA, pannello acceso a 60 Hz |
| 2026-12-15 | dopo 23631e7 | PPU vettoriale, scena Mode 7 (cielo + pavimento 378 righe + 9 sprite) | **5,4-5,6 ms a quadro** (14,8-15,6 con codice normale, 90,9 alla partenza); 10,2 ms su 1 core | come sopra |
| 2026-12-15 | dopo 23631e7 | PPU vettoriale, carico massimo: 8 layer a tutto schermo + 200 sprite | 10,8 ms a quadro: ancora 60 quadri/s | come sopra, media di 10 quadri |
| 2026-12-15 | dopo 23631e7 | pavimento Mode 7, cicli per pixel | 6,2, uguale da fermo all'orizzonte (prima da 12 a 94) | 1 core, dati in RAM interna, sfondo compreso |
| 2026-12-15 | dopo 23631e7 | stabilità della demo | 86 letture su 86 a 60 quadri/s, 0 underrun del DSI, quadro più lento 5,7 ms | 90 s di registrazione, scene alternate |
| 2026-12-15 | dopo 23631e7 | scene casuali identiche alla PPU di riferimento | 1000 su 1000 | eseguite sulla scheda, codice vettoriale |
| 2026-12-15 | dopo 23631e7 | pila mai usata | core 0: 85 KB, core 1: 10 KB su 24 | dopo 90 s di demo con `probe` |

Nota: fw/hello, fw/display, fw/audit e fw/audio usano `Config::default()`, che sul P4 vuol dire **100 MHz**, non 400.
