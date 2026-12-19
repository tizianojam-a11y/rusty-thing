# Studio: le accelerazioni del P4 per il suono e la trasmissione

Dicembre 2026. Prima di scrivere codice: che cosa offre il chip, secondo il manuale (ESP32-P4 TRM v1.0) e i sorgenti
(esp-hal nella cartella `vendor/`, ESP-IDF), che cosa conviene, che cosa è stato misurato sulla scheda. Numeri completi
in [bench/bench.md](bench/bench.md).

## Dove va il tempo oggi

| Lavoro | Dove | Costo prima | Fonte |
|---|---|---|---|
| sintesi e mix di un blocco da 5 ms | core 0, task del suono | 150–190 us (3–4% del core, solo mentre suona) | log della scheda |
| sigillo di un pacchetto della trasmissione | core 1, task della rete | ChaCha20-Poly1305 software, ~0,12 us a byte: 116 us un blocco di suono, 165 us un pacchetto video pieno | `fw/system/src/aes_test.rs` |
| uscita verso la cassa | DMA AHB, canale 0 | niente CPU: anello chiuso di 4 descrittori | `fw/bsp/src/ring.rs` |

## Che cosa offre il chip

1. **AES con DMA e GCM completo in hardware** (TRM cap. 28, "GCM operation process"). Il chip fa GCTR e anche GHASH;
   al software restano H (letto da `AES_H_MEM`), J0 (scritto in `AES_J0_MEM`), il via (`AES_CONTINUE_OP_REG`) e il
   sigillo (`AES_T0_MEM`). La fine si legge dal registro di stato (`AES_STATE` = 2). esp-hal ha già il driver
   (`aes::gcm` su `aes::dma`), scritto seguendo quei passi e ESP-IDF (`esp_aes_gcm.c`).
   **Conviene**: è proprio il nostro lavoro più caro per byte.
2. **Istruzioni vettoriali PIE, estensione Xespv2p2** (TRM cap. 4). 8 registri da 128 bit, somme, prodotti e
   accumulatori su 8, 16 o 32 bit, saturazione, carico e calcolo nella stessa istruzione. Il manuale dà la codifica di
   ogni istruzione (per esempio `ESP.VADD.S16`, "Format"). Due limiti per noi: il compilatore Rust non le conosce (si
   scrivono come `.insn` con la codifica del manuale), e lavorano su interi, mentre il nostro sintetizzatore lavora in
   virgola mobile (67 punti con `f32` in `rusty-audio`). **Per ora no**: servirebbe riscrivere il mix in interi a 16 bit
   per guadagnare una parte dei 150–190 us, cioè l'1–2% di un core, e solo mentre suona. Da riprendere se il suono
   diventa più denso (più voci, effetti).
3. **I2S** (TRM cap. 51): TDM e PDM, conversione PCM↔PDM solo su I2S0, compressione A-law e µ-law. Niente che serva a
   un'uscita PCM verso un codec: il nostro I2S fa già tutto da solo col DMA.
4. **I registri del DMA AHB per l'anello** (TRM, registri del GDMA-AHB): `OUT_DSCR_BF0` è il descrittore pre-letto
   adesso, `OUT_DSCR_BF1` quello prima, `OUT_DSCR` il **successivo**. La descrizione corta del PAC ("Current transmit
   descriptor address") faceva pensare al corrente. Letti sulla scheda ogni 1,7 ms, i tre sono sempre tre blocchi di fila
   (2, 3, 0 e poi 3, 0, 1). **Corretto**: l'anello ora legge BF0 e scrive solo i due blocchi dopo, mai BF0 né BF1.
   Prima, leggendo `OUT_DSCR`, poteva scrivere su BF1, un blocco forse ancora in uscita. Senza cassa non si poteva
   sentire.
5. **Il DSP dell'ES8311** (equalizzatore, compressore, rampa del volume): il datasheet del codec non è nel manuale del
   P4. Scaricarlo chiede il permesso. Servirebbe per il volume nelle impostazioni, non per la CPU.

## Che cosa è stato fatto: AES-256-GCM del chip per la trasmissione

- **Protocollo**: il sigillo di ogni pacchetto passa da ChaCha20-Poly1305 ad AES-256-GCM (NIST SP 800-38D). Il numero
  usato una volta resta lo stesso: il flusso (dall'intestazione) e l'indice intero del pacchetto. Video e suono hanno
  flussi diversi per forza. La chiave nasce a caso a ogni accensione.
- **Scheda** (`fw/net/src/seal.rs`): l'AES del chip col DMA AXI, canale 2. **Ricevitore e prove**
  (`crates/rusty-cast/src/seal.rs`): `aes-gcm` in software, che sul PC usa le istruzioni AES del processore.
- **Controllo incrociato sulla scheda** (`aes-test`): il vettore noto di McGrew e Viega (caso 14) è giusto. Su 600
  pacchetti delle misure vere il chip e il software danno byte identici. Lo stesso vettore è una prova di
  `rusty-cast`. Dalla scheda al PC: 0 sigilli rifiutati.
- **Misure** (scheda, dati in PSRAM, 200 giri):

  | Pacchetto | Chip | ChaCha20 software | AES-GCM software sul P4 |
  |---|---|---|---|
  | 16 byte | 32 us | — | 47 us |
  | 960 byte (blocco di suono) | 57 us | 116 us | 519 us |
  | 1372 byte (video pieno) | 63 us | 165 us | 755 us |

  Il chip costa circa 32 us fissi più 0,021 us a byte, contro 0,12 del ChaCha. Il pareggio è sui 300 byte, e i nostri
  pacchetti sono tutti più grandi. Nella trasmissione vera il suono passa da 137–200 a 82–93 us a blocco (sigillo e
  consegna).

## Due cose trovate nei sorgenti di esp-hal, misurate

- **L'interruzione dell'AES lavorava sulla pila degli altri.** Il gestore chiama `AES_WORK_QUEUE.process()`: chiude
  l'operazione e apre la successiva dentro l'interruzione. Per `tools/stacks.py` sono più di 850 byte, più le funzioni
  della cache in ROM, sopra il quadro del cambio di contesto. Facendo dormire il task della rete durante il lavoro del
  chip, l'interruzione cadeva sul task del disegno, che a runtime ha pochi byte liberi: pila finita, tre riavvii.
  **Corretto in esp-hal** (`AesDmaBackend::set_polled`): il gestore non si collega e la fine si legge dal registro di
  stato, nel task che aspetta. L'attesa gira (32–63 us), ma solo nel task della rete, che ha 2,5 KB di margine.
- **Il driver si ricreava a ogni operazione.** Quando la coda si svuota esp-hal butta il driver, per risparmiare
  energia, e l'operazione dopo rifà reset e configurazione del DMA. Con `set_polled` il driver resta pronto: il costo
  fisso scende da 39 a 32 us.

## Prossimi passi possibili

- **Una pila propria per le interruzioni nel nucleo**, come ESP-IDF (`xIsrStack`). Toglierebbe il KB lasciato alle
  interruzioni da ogni task (più RAM interna alle app). Permetterebbe anche di far dormire il task della rete mentre il
  chip sigilla, invece di girare.
- **Il sigillo mentre il codificatore lavora**: il chip potrebbe sigillare un pacchetto mentre la CPU prepara il
  successivo (due operazioni in coda).
- **PIE per il mix**, se il suono diventa più denso (vedi sopra).
