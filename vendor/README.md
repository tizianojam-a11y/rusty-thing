# Librerie di altri, con modifiche nostre

## esp-hal 1.3.0 (MIT oppure Apache-2.0, https://github.com/esp-rs/esp-hal)

Copia del pacchetto di crates.io, cambiata **solo** in `src/sdmmc/mod.rs` (più un avviso del compilatore zittito in `src/debugger.rs`). Ogni modifica è segnata con `rusty-thing:`.

1. **I descrittori del DMA stanno in memoria senza cache.** Il DMA li libera scrivendo in RAM, il processore leggeva la sua copia
   in cache e non se ne accorgeva: oltre 16 KB (4 tratti da 4 KB) ogni trasferimento falliva. Visto sulla scheda il 2026-12-15:
   contatore a 0x4000, e i quattro tratti ancora "occupati".
2. **Un tratto riempito in ritardo non è un errore**: il DMA si ferma e riparte, come in ESP-IDF.
3. **La maschera delle interruzioni cambia sotto un solo blocco.** Con i due slot usati da due core, una modifica poteva cancellare l'altra.

4. **Prima di una lettura si buttano le righe di cache del buffer.** Il ramo per i buffer allineati lo faceva solo dopo: una riga appena
   scritta dal processore poteva uscire dalla cache durante il trasferimento, sopra i dati del DMA. Visto sulla scheda il 2026-12-16:
   zeri al posto di 5-7 righe da 128 byte su 8 MB, e rileggendo era tutto giusto.

Al 2026-12-15 il ramo `main` di esp-hal ha ancora questi difetti. Quando una versione pubblicata li corregge: si toglie questa cartella e
la sezione `[patch.crates-io]` di `fw/system/Cargo.toml`.

Per vedere le differenze: `git diff --no-index ~/.cargo/registry/src/*/esp-hal-1.3.0/src/sdmmc vendor/esp-hal/src/sdmmc`
