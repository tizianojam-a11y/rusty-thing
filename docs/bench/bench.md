# Benchmark
| data | commit | cosa | valore | condizioni |
| --- | --- | --- | --- | --- |
| 2026-12-14 | scheletro PPU | rusty-sim, 1024x600, 3 layer + 200 sprite 16x16 | ~5,8 ms/frame (170 fps) | host x86_64, 1 core, codice scalare, release |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena parallasse: 3 layer + 200 sprite 16x16, 1024x600 | ~5,1 ms/frame (196 fps), minimo 4,2 ms | PC i5-12400F, Windows 11, 1 core, codice scalare, release, media di 3 giri da 120 frame |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena mode7: cielo + pavimento affine 380 righe + 9 sprite, 1024x600 | ~4,7 ms/frame (211 fps), minimo 3,4 ms | come sopra |
| 2026-12-15 | dopo 59d670b | fw/hello sulla scheda: giri al secondo del ciclo `while t0.elapsed().as_millis() < 1000` | 793.650 spins/s, identico su 6 tick consecutivi | ESP32-P4 v3.2, esp-hal 1.3.0 con Config::default(), release, 1 core, log su USB-Serial/JTAG. Misura il costo di `Instant::now()`, non la velocità della CPU |
