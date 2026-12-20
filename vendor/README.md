# Librerie di altri, con modifiche nostre

## esp-hal 1.3.0 (MIT oppure Apache-2.0, https://github.com/esp-rs/esp-hal)

Copia del pacchetto di crates.io, cambiata **solo** in `src/sdmmc/mod.rs` e in `src/interrupt/mod.rs` (più un avviso del compilatore zittito in `src/debugger.rs`). Ogni modifica è segnata con `rusty-thing:`.

1. **I descrittori del DMA stanno in memoria senza cache.** Il DMA li libera scrivendo in RAM, il processore leggeva la sua copia
   in cache e non se ne accorgeva: oltre 16 KB (4 tratti da 4 KB) ogni trasferimento falliva. Visto sulla scheda il 2026-12-15:
   contatore a 0x4000, e i quattro tratti ancora "occupati".
2. **Un tratto riempito in ritardo non è un errore**: il DMA si ferma e riparte, come in ESP-IDF.
3. **La maschera delle interruzioni cambia sotto un solo blocco.** Con i due slot usati da due core, una modifica poteva cancellare l'altra.

4. **Prima di una lettura si buttano le righe di cache del buffer.** Il ramo per i buffer allineati lo faceva solo dopo: una riga appena
   scritta dal processore poteva uscire dalla cache durante il trasferimento, sopra i dati del DMA. Visto sulla scheda il 2026-12-16:
   zeri al posto di 5-7 righe da 128 byte su 8 MB, e rileggendo era tutto giusto.
5. **Le interruzioni oltre la 132 si riconoscono.** Il terzo canale di ricezione del 2D-DMA (133) compare nel bit 0 dell'ultimo registro di
   stato, ed esp-hal lo cercava nel bit 5: nessuno rispondeva, e il core restava dentro l'interruzione per sempre. Visto sulla scheda il
   2026-12-16 accendendo a mano un errore su ognuno dei tre canali.

Al 2026-12-15 il ramo `main` di esp-hal ha ancora questi difetti. Quando una versione pubblicata li corregge: si toglie questa cartella e
la sezione `[patch.crates-io]` di `fw/system/Cargo.toml`.

6. **Avvio dal PC** (`usb-boot`, spenta di solito): il programma arriva via USB invece che dalla flash, e qui si fa ciò che di norma fa il programma d'avvio.
   `src/psram/usb_boot.rs`, e `docs/avvio-usb.md` per il perché. Accetta anche i pezzi già messi in PSRAM da `fw/boot` (`docs/avvio-sd.md`).

7. **Ricezione I2S a blocchi uguali** (`I2sRx::read_with_eof`, in `src/i2s/master/mod.rs`): `read` scrive `usize::MAX` in
   `RX_EOF_NUM`, che ha 12 bit, e i descrittori si chiudono dove capita (visto con `cassa-test`: uno con 62 byte su 4032). Con
   la fine ogni tante parole quanto un blocco, ogni descrittore si riempie tutto: serve all'anello del microfono.

Per vedere le differenze: `git diff --no-index ~/.cargo/registry/src/*/esp-hal-1.3.0/src/sdmmc vendor/esp-hal/src/sdmmc`

## hayro-interpret 0.10.0 e hayro-font 0.6.0 (Apache-2.0 oppure MIT, https://github.com/LaurenzV/hayro)

Leggono i PDF e dicono che cosa disegnare; `crates/rusty-pdf` disegna. Copie dei pacchetti di crates.io, cambiate per girare senza libreria standard:

1. **`#![no_std]`**, con `rusty-std` al posto di `std`: offre contenitori, puntatori contati e conti agli stessi nomi.
2. **Colori CMYK**: il profilo ICC originale voleva una libreria intera. Al suo posto una griglia di 5x5x5x5 colori presa da quel profilo
   (`assets/cmyk.bin`, licenza in `assets/CGATS_LICENSE.txt`). Scarto medio 1,64 su 255, massimo 39.
3. **Altri profili ICC**: si guarda solo quanti colori hanno, e si trattano come grigio, RGB o CMYK comuni.
4. `StencilImage::paint()`, per avere il colore di uno stampino senza scioglierlo.

I caratteri di riserva (`vendor/hayro-font/assets`, Foxit) hanno la loro licenza accanto, `LICENSE_FOXIT`.

`hayro-syntax`, `hayro-cmap` e i decodificatori delle immagini si usano come sono.

## miniz_oxide 0.9.1 (MIT, Zlib oppure Apache-2.0, https://github.com/Frommi/miniz_oxide)

Comprime e scioglie gli zip dei documenti. Una modifica, segnata `rusty-thing:` in `src/deflate/core.rs`: la tabella da 64 KB del
compressore sta nella memoria libera su ogni macchina, e non solo sul web. Dentro alla struttura passava dalla pila, che nelle app è
più piccola: salvare un documento le avrebbe chiuse. Visto sulla scheda il 2026-12-16, prima che l'app esistesse.

## rusty-std (nostro)

Il poco di libreria standard che serve alle due qui sopra.
