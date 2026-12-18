# ADR 0026: foto e video sulla microSD

Data: 2026-12-17. Stato: **accettata e fatta**. Un'app Foto che riusa il driver della camera per scattare foto e girare video sulla microSD.
Modifica l'[ADR 0012](0012-la-camera-senza-cpu.md), che teneva l'immagine sul tablet senza che la CPU la toccasse.

## La decisione
- **Due chiamate nuove** (ABI 9): `CAMERA (x, y, modo)` accende la camera e chiede al sistema di mettere l'anteprima in un rettangolo dello schermo
  dell'app; `SNAP (memoria, lunghezza, qualità)` aspetta il prossimo quadro intero e lo comprime col chip JPEG nella memoria dell'app. Le ha solo un'app
  con `camera = yes` nella scheda.
- L'anteprima resta del sistema: la mette il DMA2D a ogni quadro mostrato, e l'app non ne vede i punti. Ciò che lascia il tablet sono solo i JPEG che
  chi lo usa scatta, scritti dove sceglie.
- La camera si spegne quando l'app si chiude o lo schermo si spegne, e si riaccende quando torna la luce.
- **Foto** è un universo con due mondi, Foto e Video (`apps/foto.suite`), con lo stesso codice (`apps/src/foto`): camera, galleria e vista a tutto schermo.
  I video sono MJPEG in AVI; l'intestazione si riscrive a fine ripresa con `Draft::patch` (nuova `file::PATCH`).
