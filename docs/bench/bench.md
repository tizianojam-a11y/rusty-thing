# Benchmark
| data | commit | cosa | valore | condizioni |
| --- | --- | --- | --- | --- |
| 2026-12-14 | scheletro PPU | rusty-sim, 1024x600, 3 layer + 200 sprite 16x16 | ~5,8 ms/frame (170 fps) | host x86_64, 1 core, codice scalare, release |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena parallasse: 3 layer + 200 sprite 16x16, 1024x600 | ~5,1 ms/frame (196 fps), minimo 4,2 ms | PC i5-12400F, Windows 11, 1 core, codice scalare, release, media di 3 giri da 120 frame |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena mode7: cielo + pavimento affine 380 righe + 9 sprite, 1024x600 | ~4,7 ms/frame (211 fps), minimo 3,4 ms | come sopra |
