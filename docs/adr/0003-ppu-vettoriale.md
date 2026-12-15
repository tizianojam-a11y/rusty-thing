# ADR 0003: la PPU sul P4 usa le istruzioni vettoriali, non l'acceleratore PPA

Data: 2026-12-15. Stato: accettata.

## Decisione
- I layer, gli sprite e il Mode 7 si compongono con l'estensione vettoriale PIE (8 pixel per istruzione) e i cicli hardware,
  su entrambi i core, a fasce di 8 righe in RAM interna. L'AXI-GDMA copia ogni fascia in PSRAM mentre si compone la successiva.
- Il codice vettoriale sta in `crates/rusty-ppu/src/pie.rs`, dietro la feature `esp32p4`. Senza, la PPU usa Rust normale: è ciò
  che gira nel simulatore.
- Le app convertono tile e mappe una volta sola (`DirectTiles`, `PlaneTiles`). Senza conversione tutto funziona, più lentamente.

## Perché
- La tavolozza costa una lettura per pixel e il P4 non ha letture indicizzate a 16 bit: con i tile già in RGB565 sparisce.
- PPA: secondo misure altrui (non nostre) ogni operazione ha 60-70 us di preparazione e un layer a tutto schermo costa circa 15 ms
  (esp-iot-solution issue 741, chip v1.0; lvgl issue 9590, chip v1.3). Un nostro layer costa circa 2 ms su un core solo. Il PPA può
  tornare utile per ingrandire un'immagine più piccola mentre la CPU fa altro.

## Conseguenze
- Le codifiche valgono **solo per chip dalla revisione 3.0** (xespv 2.2). `enable_vectors` controlla la revisione e si ferma se è più vecchia.
- I tile convertiti occupano 128 byte l'uno, la mappa di un Mode 7 da 128x128 ne occupa 64 KB. Cambiare tavolozza richiede di riconvertire.
- Nei tile convertiti il magenta puro (0xF81F) vuol dire trasparente: come colore vero diventa 0xF81E.
- Il kernel, quando sospenderà un task a metà, dovrà salvare q0-q7, SAR, SAR_BYTES e i registri dei cicli hardware.
- La correttezza si prova in due posti: 4000 scene casuali nei test sul PC, 1000 sulla scheda (`fw/demo --features probe`).

## Lavoro altrui consultato
Nessuna PPU a tile vettoriale per il P4 e nessun codice PIE in Rust trovati in rete. Codifiche: github.com/espressif/llvm-project, ramo
`release/esp_22.x`. Uso delle istruzioni: esp-dl (MIT), bitbank2/AnimatedGIF (Apache-2.0), giltal/ESP32_P4_3D_Engine (MIT), che usa anche
lui fasce in RAM interna su due core. Letti, non copiati.
