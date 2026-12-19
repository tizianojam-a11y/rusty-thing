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

## Il codec ES8311: che cosa fa da solo

Fonti: il foglio dati di Everest con le tabelle dei registri (ES8311 DS, copia su
[files.waveshare.com](https://files.waveshare.com/wiki/common/ES8311.DS.pdf)), la User Guide Rev 1.11 di settembre 2018
([files.waveshare.com](https://files.waveshare.com/wiki/common/ES8311.user.Guide.pdf)) e il foglio dati rev 7.0 di
Espressif ([dl.espressif.com](https://dl.espressif.com/dl/schematics/Audio_ES8311.pdf), senza mappa dei registri).

- **Il DAC è mono.** Prende un solo canale dall'I2S: il sinistro, se 0x09 bit 7 (`SDP_IN_SEL`) è 0 (User Guide 11.1).
  Prima la cassa perdeva la parte destra del mix: rullante e piatti, che i brani spostano a destra, uscivano più
  piano. **Fatto:** il task del suono manda la media dei due canali in tutti e due gli slot, e la cassa sente tutto.
  La trasmissione resta stereo.
- **La rampa del volume** (0x37, bit 7:4 `DAC_RAMPRATE`): il codec porta il volume a destinazione a passi di 0,25 dB,
  senza schiocchi, e vale anche per il compressore. **Fatto:** 0,25 dB ogni 32 campioni (0x48: l'equalizzatore resta
  escluso). Avanza solo col clock dell'I2S: a DMA fermo resta dov'è.
- **Il compressore (DRC)** (0x34 e 0x35, soglie da −30,1 a −6 dB). Quando è acceso, il volume del DAC diventa il suo
  guadagno massimo. Serve da limitatore quando ci sarà un volume regolabile. Con il volume fisso di oggi (−10 dB) non
  farebbe niente, e resta spento.
- **L'equalizzatore** (0x38–0x43, un filtro del primo ordine). Il formato dei coefficienti non è pubblicato: il foglio
  dati rimanda a uno strumento di Everest. Senza formato non si usa ("il modello non inventa registri").
- **Il ritorno digitale** (0x44 bit 6:4 `ADCDAT_SEL` = 6, User Guide 10.4) rimanda su ASDOUT quello che il codec
  riceve, prima del volume e del compressore. Su questa scheda ASDOUT arriva al P4 (DIN, GPIO 48). **Fatto:** la prova
  `cassa-test` confronta campione per campione quello che torna col mix atteso. È la prova della cassa senza cassa.
- **La rilettura dei registri.** Dopo l'avvio si rileggono 6 registri chiave (formato, mute, volume, rampa, ritorno).
  Se uno è sbagliato lo dice il log.

Che cosa ha insegnato la prova ad anello, misurato sulla scheda:

| Che cosa | Risultato |
|---|---|
| Ricevitore con un clock suo | campioni sfasati di 2 bit (letti come finestre a cavallo di due parole) |
| Ricevitore sul BCK e WS del trasmettitore (`I2S_SIG_LOOPBACK`, TRM cap. 51) | allineato |
| Registrazione in un colpo solo, descrittori letti per intero | i primi 410 campioni giusti, poi tutto sfalsato: l'I2S non riempie sempre un descrittore (uno aveva 62 byte su 4032) |
| Flusso ricomposto dalla parte scritta di ogni descrittore | **15 360 su 15 360 giusti, in due giri** |
| Dal calcolo del blocco al codec | **12,7 ms** (12 708–12 729 us) |

## Prossimi passi possibili

- **Una pila propria per le interruzioni nel nucleo**, come ESP-IDF (`xIsrStack`). Toglierebbe il KB lasciato alle
  interruzioni da ogni task (più RAM interna alle app). Permetterebbe anche di far dormire il task della rete mentre il
  chip sigilla, invece di girare.
- **Il sigillo mentre il codificatore lavora**: il chip potrebbe sigillare un pacchetto mentre la CPU prepara il
  successivo (due operazioni in coda).
- **PIE per il mix**, se il suono diventa più denso (vedi sopra).
