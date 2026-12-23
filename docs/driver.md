# Driver Rust per ESP32-P4: piano per staccarli da Rusty-thing

Data: 2026-12-18. Autore: [@tizianojam-a11y](https://github.com/tizianojam-a11y). Stato: **in corso**.

## In breve

Si pubblicano per primi i driver che nessun altro ha ancora, come pacchetti che funzionano da soli, senza Rusty-thing. Chi cerca come usare il decodificatore JPEG del P4 in Rust deve trovare un crate pronto, non un sistema operativo da smontare.

1. Decodifica JPEG con il chip.
2. Motore grafico vettoriale.
3. Camera a colori con l’ISP.
4. PPA che lavora mentre la CPU dorme.
5. I difetti di esp-hal: una segnalazione sola, senza proposte di codice.
6. Annuncio, quando il primo crate è online.

## Punto di partenza

I driver stanno quasi tutti in `fw/bsp` (3.124 righe) e poggiano su esp-hal 1.3.0. Sono legati alla scheda Guition e ad altri crate di Rusty-thing, come `rusty-hal`, `rusty-abi` e `rusty-camera`: per riusarli oggi bisogna prendere tutto il sistema.

Confronto con il ramo `main` di esp-hal, letto al commit `c292eb9` del 17 dicembre 2026:

| Parte | In Rusty-thing | Fuori, oggi | Primi? |
| --- | --- | --- | --- |
| JPEG, decodifica con il chip | `jpeg.rs`, 12 MP in 107 ms | esp-hal comprime soltanto; la decodifica è [tra le cose mancanti](https://github.com/esp-rs/esp-hal/issues/7135) | Sì, nessun altro trovato |
| Motore a livelli e sprite con SIMD | `rusty-ppu`, 200 sprite in 5 ms | Esistono [funzioni SIMD per il P4](https://github.com/Remade-With-Rust/rusty_esp_dsp), non un motore così | Sì, nessun altro trovato |
| Camera con ISP a colori | `camera/`, RAW10, 30 quadri/s | [Proposta in bozza](https://github.com/esp-rs/esp-hal/pull/6739) per esp-hal e altri progetti, solo immagine grezza RAW8 o altri chip | Sì per l’ISP e l’OV02C10, no per la cattura |
| PPA e copia 2D-DMA senza attesa | `pixels.rs`, la CPU dorme | La PPA c’è in esp-hal, ma tiene occupata la CPU | Sì per la versione async |
| Wi-Fi e BLE via ESP32-C6 | `rusty-hosted` e `fw/net` | Il crate [esp-hosted](https://docs.rs/crate/esp-hosted/latest) ha i messaggi; [esp32-os](https://github.com/isthaison/esp32-os) ha Wi-Fi e BLE completi, ma dentro il suo sistema | No; utile come crate |
| Display MIPI-DSI | `panel.rs`, `jd9165.rs` | Il driver DSI è già in esp-hal | Solo l’avvio del pannello JD9165 |
| Touch GT911, codec ES8311 | `gt911.rs` | Esistono già i crate [gt911](https://crates.io/crates/gt911) ed [es8311](https://crates.io/crates/es8311) | No |

«Nessun altro trovato» vale per le ricerche del 18 dicembre 2026 su crates.io, GitHub e web: si ripetono il giorno della pubblicazione, prima di scrivere «primo» in un README.

[esp32-os](https://github.com/isthaison/esp32-os) è un altro sistema operativo in Rust per il P4, aggiornato ogni giorno. Non ha la decodifica JPEG del chip né il motore vettoriale. Non ha una licenza, quindi il suo codice non si può riusare.

## Che cosa va dove

Ogni driver diventa un crate che si aggiunge a qualunque progetto esp-hal. Se più avanti esp-hal vorrà prenderne uno, il codice sarà già pronto e provato.

| Crate, nome provvisorio | Contenuto | Lavoro per staccarlo |
| --- | --- | --- |
| `esp32p4-jpeg` | Decodifica JPEG, anche a fasce per le foto grandi | Medio: oggi usa `rusty-abi`, `pixels.rs` e `cache.rs` |
| `rusty-ppu` | Livelli, sprite e Mode 7 con SIMD | Basso: nessuna dipendenza |
| `esp32p4-isp` | Da RAW10 a colori, con le misure per esposizione e bianco | Medio: separare registri e scelte |
| `ov02c10` | Sensore da 2 MP, solo I2C | Medio: passare a `embedded-hal-async` |
| `esp32p4-ppa` | Rotazione, riduzione e copia in async | Medio |
| `jd9165` | Avvio del pannello 1024×600 | Basso |

Il Wi-Fi via C6 viene dopo. Legge fino a 30 KB per volta, e con esp-hal ufficiale i trasferimenti oltre 16 KB falliscono: prima serve la correzione, o letture più corte.

Rusty-thing resta il banco di prova: userà questi crate come chiunque altro.

## Ricerche prima delle fasi

**2026-12-18, fase 1 (JPEG).** Cercato: proposte aperte di esp-hal con «jpeg», `gh search repos "esp32p4 jpeg"`, crates.io «esp32p4 jpeg» ed «esp32-p4». Il `main` di esp-hal è ancora al commit `c292eb9`.
- **Trovata la [proposta #7010](https://github.com/esp-rs/esp-hal/pull/7010)**, «jpeg: add hardware baseline decoding», aperta il 2026-12-02 e aggiornata il 2026-12-05, in attesa di revisione. Ha 1.832 righe e porta in esp-hal la decodifica col chip del P4 e dell'S31: JPEG baseline, uscita in grigi, RGB o YCbCr attraverso il 2D-DMA, 7 prove HIL sulla scheda EV. Una foto 1280×720 si decodifica in 8-16 ms. Dichiara l'aiuto di un'AI.
- **Che cosa fa la nostra in più:** decodifica **a fasce**, con il 2D-DMA che si ferma a ogni fascia: una foto da 12 MP passa in due fasce da circa 250 KB invece dei 24 MB dell'immagine intera. Regge i campionamenti del colore 4:2:2 e 4:2:0 (il chip non rimpicciolisce l'immagine). Passa al decodificatore software i file che il chip non regge: progressivi, colori Adobe, file rovinati.
- **Crate su crates.io per la decodifica JPEG del P4:** nessuno trovato.
- Quindi **niente «primo»** per la decodifica. La fase 1 come è scritta va ripensata: lo decide lo sviluppatore (vedi «Decisioni da prendere»).
- **Risposta di chi ha aperto la #7010, il 2026-12-18:** l'uscita a fasce è benvenuta come proposta successiva, sopra il suo `Decoder`, dopo l'unione della #7010. Deve coprire P4 e S31, e si offre di provarla su entrambi.

**2026-12-18, fase 2 (`rusty-ppu`).** Cercato su GitHub: «esp32p4 ppu», «esp32-p4 sprite engine rust», «esp32 tile sprite engine rust no_std», «PIE SIMD esp32p4 rust graphics»: nessun risultato. Su crates.io: «ppu», «sprite engine no_std», «tile engine embedded». Escono emulatori della PPU di NES, SNES e Game Boy (`emu198x-*`, `nes-ppu`), un motore pixel-art per un core (`nyxel`), driver di schermi SPI e motori ECS: niente con livelli di tile, sprite e Mode 7 `no_std` accelerati dal SIMD del P4. Il nome `rusty-ppu` su crates.io è libero.

**2026-12-18, fase 3 (camera).** Cercato: proposte di esp-hal con «csi», «isp», «camera», «ov02c10»; crates.io «ov02c10», «esp32p4 isp», «mipi csi», «isp»; GitHub «ov02c10» (repository e codice Rust).
- **esp-hal.** La [#6739](https://github.com/esp-rs/esp-hal/pull/6739) (alirana01) è tornata bozza il 2026-11-24: i revisori l'hanno chiesta a pezzi. Ne sono nate la [#6911](https://github.com/esp-rs/esp-hal/pull/6911) (infrastruttura MIPI comune, aperta, in attesa di revisione) e la [#6916](https://github.com/esp-rs/esp-hal/pull/6916) (esempio camera → schermo); la #6912 (driver CSI) è stata chiusa in attesa della #6911. Il loro driver riceve **RAW8 con l'ISP in bypass** e fa i colori a software (`demosaic.rs`), con un sensore SC2336. Nessuna proposta per l'ISP a colori né per l'OV02C10.
- **crates.io.** Nessun crate per l'ISP del P4 né per l'OV02C10.
- **GitHub.** Un driver OV02C10 in Rust in [narf](https://github.com/hodgesds/narf), sotto **GPL-2.0**, derivato da quello di Linux: non se ne può prendere niente per un crate MIT/Apache. Altri sono in C, per Linux o per ESP-IDF.
- **Provenienza della nostra tabella.** `fw/bsp/src/camera/table.rs` è stata letta dal firmware di fabbrica, ma il nome del formato e i valori sono quelli di `esp_cam_sensor` di Espressif (`sensors/ov02c10/private_include/ov02c10_settings.h`, `ov02c10_input_24M_MIPI_1lane_raw10_1288x728_30fps`), sotto **Apache-2.0**. Prima di pubblicare `ov02c10` la fonte va citata così, con l'avviso Apache, e i commenti su esposizione e guadagni, che oggi citano Linux (GPL), vanno ricontrollati su `esp_cam_sensor`.

## Controllo del 21 dicembre 2026: serve pubblicare altro?

- `rusty-ppu`, `ov02c10` ed `esp32p4-isp` non sono cambiati dopo la 0.1.0: nessuna versione nuova.
- `rusty-h264` e `rusty-aac` non possono uscire con questi nomi: su crates.io ci sono già `rusty_h264` 0.19.0 e `rusty_aac` 2.3.1,
  di altri, e trattino e trattino basso contano come lo stesso nome. Sono anche più completi dei nostri.
- La parte che può servire ad altri è la decodifica H.264 con le istruzioni vettoriali e i due core del P4. Fra i crate trovati
  cercando `esp32p4` e `h264 no_std` non ce n'è una. Prima di pubblicarla servono un nome nuovo, documentazione in inglese, un
  esempio che giri senza Rusty-thing e un'interfaccia ferma: quella di oggi è appena cambiata.
- Una versione pubblicata su crates.io non si può cancellare, solo ritirare: meglio una volta sola e bene.

## Fasi

Ogni fase si chiude quando passa la sua prova sulla scheda. Nessuna blocca Rusty-thing, che continua a usare la sua copia finché la versione nuova non è pronta.

**Il piano si segue così com’è:**

- le fasi vanno in ordine, e una prova non passata ferma la fase
- nessun passo si salta perché sembra ovvio, nemmeno la ricerca prima di pubblicare
- un cambiamento al piano lo decide lo sviluppatore, e si scrive qui con la data e il motivo

**Prove senza rischi per la scheda**

La flash della scheda di sviluppo è guasta: ogni cancellazione la blocca. Le prove quindi non devono mai toccarla.

- [ ] **Mai `cargo run` con espflash**, che scrive in flash. I programmi si caricano in RAM dal PC, come spiega `docs/avvio-usb.md`
- [ ] Portare sul `main` di esp-hal solo l’avvio in RAM (`usb_boot.rs`), senza le correzioni: altrimenti si prova la copia già corretta
- [ ] Usare una microSD da 8 GB sacrificabile, senza dati: le prove di scrittura la sovrascrivono
  *2026-12-18: lo sviluppatore indica come sacrificabile la microSD già nel tablet.*
- [ ] Controllarla prima sul PC con H2testw, o con f3 su Linux. Se dà errori, si cambia scheda
- [ ] Luce bassa e radio spenta, per evitare le cadute di corrente già viste dalla USB del PC
- [ ] Ripetere ogni prova almeno 20 volte e con una seconda microSD

Come distinguere il codice dalla scheda:

| Che cosa si vede | Causa probabile |
| --- | --- |
| Fallisce sempre nello stesso modo, e con la correzione mai | Codice |
| Va e viene, o cambia con microSD, cavo o alimentazione | Hardware |
| Fallisce anche con la correzione | Da capire prima di segnalare |

Nella segnalazione si scrive che la scheda ha la flash guasta e si chiede a chi ha un altro P4 di ripetere la prova. Se una prova non si può fare in sicurezza, si segnala lo stesso, dicendo che non è stata riverificata.

**Fase 1. `esp32p4-jpeg`** (*cambiata il 2026-12-18*: si fa dopo la fase 2, come proposta successiva alla #7010 di esp-hal, sopra il suo `Decoder`, dopo l'unione: vedi «Ricerche»)

Da verificare prima di scrivere la proposta:

- [ ] Pause tra una fascia e l'altra più lunghe di 3 ms: il chip regge l'attesa o la decodifica si rompe?
- [ ] Il timeout di decodifica del chip, che oggi non configuriamo
- [ ] Coprire P4 e S31: chi ha aperto la #7010 si offre di provarla su entrambi

- [ ] Togliere da `jpeg.rs` le dipendenze dal sistema, e provarlo con esp-hal ufficiale, non con la copia corretta
- [ ] Interfaccia semplice: entrano i byte di un JPEG, esce l’immagine. Le fasce e l’async come seconda strada
- [ ] Un esempio completo che apre una foto, e un README in inglese con misure e limiti
- [ ] Fare i controlli obbligatori, pubblicarlo, poi scrivere nella [segnalazione #7135](https://github.com/esp-rs/esp-hal/issues/7135) che esiste

Prova: un progetto vuoto, fuori dal repository, decodifica una foto seguendo solo il README. Il risultato è identico a quello di oggi, e i 400 JPEG rovinati non bloccano niente.

**Fase 2. `rusty-ppu`**

- [x] Documentazione ed esempi in inglese, con una scena che gira sul PC e sulla scheda
- [x] Versione senza SIMD per chi non ha un P4 (c'era già: senza la feature `esp32p4` il codice è Rust normale; provata su riscv32imac e thumbv7em)

Prova: la scena con 200 sprite resta a 5 ms per quadro.

*2026-12-18: passata.* App Prova nel sistema caricato dalla microSD in RAM, Wi-Fi spento e luce bassa: parallasse 4,95 ms di media in 15 giri da 600 quadri (peggiore 5,06 ms), Mode 7 5,50-5,55 ms in 14 giri, sempre 60 quadri al secondo ([bench](bench/bench.md)). Giri sotto i 20 per scena, e una sola microSD: lo scarto fra i giri è di 5 µs.

*2026-12-18: pubblicato.* [`rusty-ppu` 0.1.0](https://crates.io/crates/rusty-ppu) su crates.io, dallo sviluppatore, dopo la sua rilettura.

**Fase 3. Camera: `esp32p4-isp` e `ov02c10`**

- [x] Scrivere all’autore della [proposta #6739](https://github.com/esp-rs/esp-hal/pull/6739): lui la cattura, qui l’ISP e il sensore. Pubblicato il 2026-12-18
- [x] Bozza del messaggio in inglese pronta (2026-12-18), da pubblicare dallo sviluppatore
- [x] `drivers/ov02c10` (2026-12-18): sopra `embedded-hal-async`, non tiene il bus. Licenza **Apache-2.0** e file NOTICE, perché la tabella viene da `esp_cam_sensor` di Espressif; confrontata con uno script, registro per registro, è identica (più «flusso spento» in testa e in coda). Esposizione e guadagni ricontrollati sugli indirizzi di Espressif: niente viene più da Linux. Cinque prove sul PC con un I2C finto.
- [x] `drivers/esp32p4-isp` (2026-12-18): configura l'ISP e legge le misure, senza la cattura (resta a esp-hal). Licenza MIT o Apache-2.0. Prende il tipo `ISP` del PAC, perché esp-hal 1.3 non ne ha uno. La curva si controlla mentre si compila.
- [x] Rusty-thing usa i due crate (`fw/bsp/src/camera/sensor.rs` e `isp.rs` sono diventati un sottile strato). Pila della camera invariata, 2.736 byte su 6.144. Installato sul tablet il 2026-12-18
- [x] Prova sulla scheda in buona luce (2026-12-18), superata: **un quadro ogni 33,3-33,6 ms, cioè 30 al secondo**, 2 persi su 479. Esposizione 1.052 righe, sotto il massimo di 1.156, quindi il quadro non si allunga. Una foto compressa in 11,2 ms. Colori giudicati «perfetti» dallo sviluppatore
- [ ] Esempio di anteprima a schermo: deciso di farlo quando esiste la cattura di esp-hal, perché un esempio con la nostra cattura (`fw/bsp/src/camera/csi.rs`) sarebbe codice che nessuno può riusare
- [x] Pubblicati su crates.io il 2026-12-18, `ov02c10` 0.1.0 e `esp32p4-isp` 0.1.0, su richiesta dello sviluppatore, senza aspettare la risposta dell'autore della #6739: se chiederà un'altra interfaccia per l'ISP, uscirà una 0.2

Prova: 30 quadri al secondo a colori sulla Guition.

**Fase 4. `esp32p4-ppa`**

- [ ] Versione async, con il rimedio al difetto DIG-734 del chip
- [ ] Usare il canale 1 del 2D-DMA: il 2 richiede una correzione a esp-hal

Prova: nessun lavoro rimasto a metà su 3.200.

*2026-12-23: cambio di strada.* esp-hal ha ora la PPA bloccante, con lo stesso rimedio al DIG-734 (`<=`), e il riempimento; la fusione è in revisione (#7160). Le mancanze sono nelle liste ufficiali: PPA async in [#6772](https://github.com/esp-rs/esp-hal/issues/6772), copie da memoria a memoria e lavori async del 2D-DMA in [#7137](https://github.com/esp-rs/esp-hal/issues/7137). Quindi niente crate a parte: la versione async si propone dentro esp-hal, riscritta sopra il loro `Srm`. Lo sviluppatore ha chiesto sulla #6772 se qualcuno ci lavora già, offrendo la nostra ([commento del 2026-12-23](https://github.com/esp-rs/esp-hal/issues/6772)). Si aspetta la risposta prima di scrivere codice.

**Fase 5. Difetti di esp-hal, facoltativa**

Una sola segnalazione, scritta dallo sviluppatore, con il link alle correzioni in `vendor/esp-hal`. Nessuna proposta di codice. Vi si dice che la scheda ha la flash guasta e che serve una conferma da altri. I difetti sono quattro:

- [ ] Interruzioni: il terzo canale di ricezione del 2D-DMA (numero 133) non viene riconosciuto e blocca il core. Si vede già leggendo il codice
- [ ] SDMMC: i trasferimenti oltre 16 KB falliscono, per i descrittori tenuti in cache
- [ ] SDMMC: dati rovinati in lettura, se la cache si svuota durante il trasferimento
- [ ] SDMMC: la maschera delle interruzioni si può perdere usando i due slot da due core

**Fase 6. Diffusione**

- [ ] Presentare il primo crate nella stanza Matrix `#esp-rs:matrix.org`
- [ ] Proporre i crate per [awesome-esp-rust](https://github.com/esp-rs/awesome-esp-rust), e quelli non legati al P4 per [awesome-embedded-rust](https://github.com/rust-embedded/awesome-embedded-rust)
- [x] Nel README di Rusty-thing, una tabella dei driver riusabili (2026-12-18)

**Fase 7. Dopo i primi quattro**

- [ ] `jd9165`, l’avvio del pannello
- [ ] Wi-Fi e BLE via C6, quando esp-hal è corretto o con letture sotto i 16 KB. Prima si scrive all’autore di [esp-hosted](https://docs.rs/crate/esp-hosted/latest)
- [ ] Audio: nessun crate nuovo, si usa o si migliora [es8311](https://crates.io/crates/es8311)

**Controlli obbligatori prima di ogni pubblicazione**

Valgono per ogni crate e si fanno lo stesso giorno. Se uno manca, non si pubblica.

- [ ] **Rifare la ricerca** su crates.io, lib.rs, GitHub e nel `main` di esp-hal, proposte aperte comprese. Cercare il nome del crate, il blocco del chip e la funzione, per esempio «ESP32-P4 JPEG decoder Rust»
- [ ] Scrivere nel diario data, parole cercate e risultati
- [ ] Se non c’è nessuno: nel README si può scrivere «il primo che conosciamo», con la data della ricerca
- [ ] Se c’è già qualcuno: niente «primo». Si legge il suo lavoro, si scrive che cosa cambia, e si valuta di contribuire al suo
- [ ] Se esp-hal lo ha aggiunto nel frattempo: fermarsi e chiedere allo sviluppatore
- [ ] La prova della fase è passata sulla scheda, caricando il programma in RAM
- [ ] Il README dice: revisione del chip richiesta, versione di esp-hal, limiti, misure e come sono state prese
- [ ] Il README dichiara che il codice è stato scritto con l’aiuto di un’AI
- [ ] Commenti e documentazione in inglese, licenze nel pacchetto, fonti citate
- [ ] Nessuna password, rete o indirizzo nei file, e nessun accenno a progetti non ancora annunciati
- [ ] Lo sviluppatore ha riletto e dato il via libera

**Come si pubblica un crate**

1. I driver di un componente esterno, come il sensore, si scrivono sopra `embedded-hal` e `embedded-hal-async`: così funzionano su qualsiasi microcontrollore.
2. Nel `Cargo.toml` si toglie `publish = false` e si completano descrizione, licenza e parole chiave: `esp32p4`, `jpeg`, `no-std`. È da lì che la gente li trova.
3. Si fissa la versione di esp-hal: le parti usate sono ancora instabili e cambiano.
4. `cargo publish --dry-run`, poi `cargo publish`. La documentazione compare da sola su docs.rs.
5. Una versione pubblicata si può ritirare ma non cancellare: si parte da 0.1.0, e solo quando la prova passa.

## Commenti in inglese

I commenti in italiano tengono lontano chi potrebbe usare o correggere il codice. Sono circa 9.400 righe in 402 file Rust, quindi si traducono a gruppi, seguendo le fasi:

- [ ] Prima i file che escono: `fw/bsp`, `fw/net`, `rusty-hosted`, `rusty-ppu`, `rusty-camera`
- [ ] Poi gli altri crate, il resto di `fw`, le app, il simulatore e gli strumenti
- [x] Correggere `CONTRIBUTING.md`, che indicava l’italiano come lingua del progetto (fatto il 2026-12-18)
- [ ] Tradurre in 7 lingue tutta `docs/`, circa 32.000 parole. Vedi la sezione sotto

Regole: un commit per gruppo con sole traduzioni, nessuna modifica al codice insieme. I testi che l’utente vede nelle app restano in due lingue.

Prova: il programma compilato non cambia e tutte le prove automatiche passano.

## Documentazione in 7 lingue

Tutta la documentazione esce in 7 lingue; i commenti nel codice restano in una sola, l’inglese. Contando l’italiano tra le 7, sono 6 traduzioni da circa 32.000 parole, quasi 200.000 in tutto.

- [ ] Preparare le 7 lingue scelte: italiano, inglese, spagnolo, francese, tedesco, portoghese e cinese semplificato
- [ ] Una cartella per lingua, `docs/en/`, `docs/es/` e così via, con gli stessi nomi di file
- [ ] L’inglese diventa l’originale: si corregge quello, e le altre lingue si rigenerano da lì
- [ ] Ogni traduzione porta in testa il commit dell’originale da cui viene, e l’avviso che è automatica
- [ ] Un controllo automatico segnala le traduzioni rimaste indietro
- [ ] Un glossario comune: nomi di registri, funzioni, comandi e numeri non si traducono

Ordine: README, indice, hardware e misure; poi piano e decisioni; il diario per ultimo, perché cambia a ogni sessione.

Prova: stessi titoli, tabelle, numeri e link in ogni lingua, verificati da uno script. Le traduzioni non si ritoccano a mano: chi trova un errore lo segnala, si corregge l’originale o il glossario e si rigenera.

## Per la sessione che sviluppa il progetto

Questo piano sta in `docs/driver.md`, così ogni sessione futura lo trova. Prima di cominciare:

1. Leggere `docs/README.md`, `docs/piano.md` e le decisioni in `docs/adr/`.
2. Ricontrollare il `main` di esp-hal, perché le tabelle qui sopra valgono per il 17 dicembre 2026.
3. Partire dalla fase 1 e fermarsi alla sua prova.
4. Preparare codice e testi, ma lasciare allo sviluppatore la rilettura, l’apertura e le risposte su GitHub, e ogni `cargo publish`.

## Regole da rispettare

**L’uso dell’AI va dichiarato, e le segnalazioni le apre una persona.** esp-hal lo scrive nelle sue [regole per le proposte](https://github.com/esp-rs/esp-hal/blob/main/documentation/PULL-REQUESTS.md):

- una segnalazione aperta in automatico da un agente viene chiusa senza essere letta
- una riga della descrizione deve dire che una parte importante l’ha scritta un’AI
- chi propone risponde di tutto: rilegge e prova prima di chiedere la revisione
- testi brevi, in inglese semplice, senza raccontare il codice riga per riga

**Lingua.** Nei crate pubblicati, nomi, commenti e documentazione sono in inglese. Anche i commenti di Rusty-thing passano in inglese, un gruppo di file alla volta: vedi la sezione dedicata.

**Licenza.** MIT oppure Apache-2.0, come già oggi e come esp-hal. Molti registri vengono dalla lettura di ESP-IDF: la fonte resta citata in ogni file.

**Codice `unsafe`.** Ogni blocco spiega perché è corretto, come già si fa in `fw/bsp`.

**Chip.** esp-hal supporta il P4 solo dalla revisione 3.0. Va scritto in testa a ogni README, perché in giro ci sono schede con la 1.3.

## Rischi e decisioni aperte

| Rischio | Come si riduce |
| --- | --- |
| esp-hal si muove in fretta: in un mese e mezzo sono entrati PPA, JPEG e camera parallela per il P4 | Ricontrollare il `main` prima di ogni fase e annunciare il lavoro prima di farlo |
| Una sola scheda di prova, con la flash guasta | Prove dalla RAM via USB; chiedere riscontri a chi ha la scheda ufficiale Espressif |
| I difetti sono stati confrontati leggendo il codice, non provati sul `main` di oggi | La segnalazione lo dice apertamente |
| Tenere aggiornati più crate porta via tempo al sistema | Pubblicarne pochi; ciò che entra in esp-hal lo mantiene anche la comunità |

Decisioni da prendere (le tre di partenza prese il 2026-12-18: lo sviluppatore ha lasciato la scelta alla sessione di sviluppo, che ha adottato le proposte):

- [x] I crate stanno nel repository di Rusty-thing o in uno separato? **Deciso il 2026-12-18:** nello stesso, in una cartella `drivers/`, finché sono pochi; `rusty-ppu` resta in `crates/`.
- [x] Si tiene il prefisso `rusty-`? **Deciso il 2026-12-18:** no per i componenti (`jd9165`, `ov02c10`, `esp32p4-*`); sì per `rusty-ppu`, che è un motore nostro.
- [x] Chi risponde alle revisioni su GitHub, e con quale frequenza? **Deciso il 2026-12-18:** risponde lo sviluppatore, una volta a settimana; le risposte e le correzioni le prepara la sessione di sviluppo, lui le rilegge e le invia.
- [x] Fase 1 dopo la proposta #7010: **deciso il 2026-12-18**: prima la fase 2 (`rusty-ppu`); per il JPEG un commento dello sviluppatore sulla #7010 che offre la decodifica a fasce come aggiunta dopo l'unione. Motivo: la decodifica intera la porta già esp-hal, la nostra differenza sono le fasce.
  Commento inviato dallo sviluppatore il 2026-12-18 ([link](https://github.com/esp-rs/esp-hal/pull/7010#issuecomment-7835174862)): si aspetta la risposta. *Risposta del 2026-12-18:* chi ha aperto la #7010 accetta le fasce come seconda PR dopo l'unione, chiede di coprire P4 e S31 e di provare le pause con il timeout di decodifica, e si offre di provarle sulle sue schede. *2026-12-23:* propone di dividere la #7010 in due (riordino del codificatore, poi il `Decoder`); lo sviluppatore è d'accordo: le fasce aspettano la seconda.

## Fonti

Codice di [Rusty-thing](https://github.com/tizianojam-a11y/rusty-thing) al commit `ca22305` e di [esp-hal](https://github.com/esp-rs/esp-hal) al commit `c292eb9`. Pagine lette: [proposta #6739](https://github.com/esp-rs/esp-hal/pull/6739), [esp-hosted 0.1.14](https://docs.rs/crate/esp-hosted/latest), [awesome-esp-rust](https://github.com/esp-rs/awesome-esp-rust). Della segnalazione [#7135](https://github.com/esp-rs/esp-hal/issues/7135) è stato letto solo l’estratto.

Per il confronto: codice di [esp32-os](https://github.com/isthaison/esp32-os) letto il 18 dicembre 2026 ed estratto di ricerca su [rusty\_esp\_dsp](https://github.com/Remade-With-Rust/rusty_esp_dsp).
