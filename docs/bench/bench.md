# Benchmark
| data | commit | cosa | valore | condizioni |
| --- | --- | --- | --- | --- |
| 2026-12-14 | scheletro PPU | rusty-sim, 1024x600, 3 layer + 200 sprite 16x16 | ~5,8 ms/frame (170 fps) | host x86_64, 1 core, codice scalare, release |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena parallasse: 3 layer + 200 sprite 16x16, 1024x600 | ~5,1 ms/frame (196 fps), minimo 4,2 ms | PC i5-12400F, Windows 11, 1 core, codice scalare, release, media di 3 giri da 120 frame |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena mode7: cielo + pavimento affine 380 righe + 9 sprite, 1024x600 | ~4,7 ms/frame (211 fps), minimo 3,4 ms | come sopra |
| 2026-12-15 | dopo 59d670b | fw/hello sulla scheda: giri al secondo del ciclo `while t0.elapsed().as_millis() < 1000` | 793.650 spins/s, identico su 6 tick consecutivi | ESP32-P4 v3.2, esp-hal 1.3.0 con Config::default(), release, 1 core, log su USB-Serial/JTAG. Misura il costo di `Instant::now()`, non la velocità della CPU |
| 2026-12-15 | dopo bfdfefc | fw/display sulla scheda: quadri contati sul vsync del ponte DSI in finestre di 1 s (arrotonda per eccesso) | 60 quadri/s (59,06 calcolati), stabile, anche dopo 75 s a seriale chiusa | ESP32-P4 v3.2, pannello JD9165 1024x600 RGB565, 2 linee a 750 Mbps, clock pixel 48 MHz, riga 1280 x 635, un framebuffer in PSRAM, per quadro: quadrato 48x48 ridisegnato e scarico della cache di tutto il framebuffer |
| 2026-12-15 | dopo bfdfefc | fw/audit sulla scheda: PSRAM scritta e riletta per intero (32 MB) dalla CPU | scrittura 43 MB/s, lettura 29 MB/s, 0 errori, identico su 3 giri | ESP32-P4 v3.2, esp-hal 1.3.0 con Config::default(), release, 1 core, parole da 32 bit una alla volta attraverso la cache, calcolo del valore atteso compreso: è un minimo, non la banda della PSRAM |
