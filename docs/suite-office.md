# La suite Office: valutazione e divisione dei compiti

Data: 2026-12-16. Stato: **in corso**, con il via dell'utente: fatti la posta, il lettore PDF, la scrittura e i fogli. Parte dal suo documento "Suite Office per il tablet ESP32" (16/12/2026):
quattro app (Scrittura, Fogli, Presentazioni, Lettore), tutto senza rete, file che si aprono su qualunque PC.

## Che cosa cambia rispetto al documento

| Il documento dice | La nostra scheda |
| --- | --- |
| schermo forse 1280 x 800 | 1024 x 600 |
| 16 MB di PSRAM, 10-12 per l'app | 32 MB, **22 per l'app**, più 180 KB di RAM interna |
| ESP32-S3 per la radio | ESP32-C6 |
| file manager pronto | c'è Sfoglia, ma non sa ancora aprire un file in un'altra app |
| tastiera a schermo del sistema | c'è, ma dentro le impostazioni: va resa usabile dalle app |
| l'app dichiara la memoria, il sistema rifiuta | ✅ fatto |
| si cambia app e si ritrova tutto | da fare: oggi un'app chiusa non salva niente |
| `embedded-graphics`, `noline`, `tinybmp` | non servono: `rusty-ui`, `rusty-compose` e `rusty-image` fanno già di più |

## Gli acceleratori

- **JPEG.** Il chip sa comprimere e sciogliere. esp-hal 1.3.0 ha solo la compressione (`src/jpeg.rs`): **la lettura è un driver da scrivere**.
  I registri ci sono già (`esp32p4` 0.5.0, `jpeg/decoder_*`), e la sequenza si legge in ESP-IDF, `components/esp_driver_jpeg/jpeg_decode.c`.
  - Espressif dichiara 48 immagini al secondo a 1920 x 1080. Da noi è da misurare.
  - Legge solo JPEG normali, non progressivi: per quelli resta `rusty-image`.
  - Il driver di Espressif vuole in memoria l'immagine intera. Una foto da 12 megapixel sono 24 MB: **non ci sta**. Prima prova da fare: farsela dare a fasce
    e rimpicciolirle al volo. Se non si può, le foto grandi restano al software (oggi 1,06 s) e il chip fa quelle fino a circa 5 megapixel.
- **2D.** Lo schermo intero si ricompone in meno di 5 ms con le istruzioni vettoriali, e le copie le fa il DMA: lo scorrimento non ha bisogno d'altro.
- **La PMP ferma la CPU, non il DMA.** Un'app non tocca mai un acceleratore: lo chiede al sistema, che controlla gli indirizzi. È una chiamata nuova.

## I compiti

Ore di lavoro di Claude, stimate sul ritmo visto qui (i file per le app e Sfoglia: circa due ore, prove sulla scheda comprese). Non contano l'attesa
di approvazioni e prove dell'utente.

| | Compito | Che cosa produce | Dipende da | Scheda | Ore |
| --- | --- | --- | --- | --- | --- |
| O1 | ✅ **Caratteri**: più corpi, grassetto, corsivo, altri alfabeti, dai contorni e non da immagini | nuovo `rusty-type` | alfabeti 👤 | no | 2-3 |
| O2 | ✅ **Testo**: a capo, cursore, selezione, annulla | `rusty-type`, `rusty-word` | O1 per le larghezze | no | 2-3 |
| O3 | ✅ **Apri e salva**: Sfoglia apre un file nell'app giusta; tastiera per le app; chi si chiude ritrova il suo stato | `rusty-abi` `rusty-sdk` Sfoglia | - | sì | 2-3 |
| O4 | ✅ **JPEG del chip** | driver, chiamata di sistema | - | sì | 2-4 |
| O5 | ✅ **Scrittura** | app | O1 O2 O3, disegno 👤 | sì | 2-4 |
| O6 | ✅ **Conti**: celle, formule, ordinamento, CSV | `rusty-calc` | formato 👤 | no | 2-3 |
| O7 | ✅ **Fogli** | app | O3 O6, disegno 👤 | sì | 2-3 |
| O8 | ✅ **Archivi**: zip e XML letti a pezzi | nuovo `rusty-zip` | - | no | 1-2 |
| O9 | **Lettore, ePub** | app | O1 O3 O8, disegno 👤 | sì | 2-3 |
| O10 | ✅ **Presentazioni** | app | O1 O3, meglio con O4; disegno 👤 | sì | 2-3 |
| O11 | ✅ **Lettore, PDF** | nuovo `rusty-pdf` | O1 O9 | sì | 5-10 |
| O12 | **.docx** ✅ **.xlsx** ✅ (si leggono e si scrivono), **.pptx** ✅ | nelle app | O8 e le app | no | 3-5 |
| O13 | **Sincronizzazione** | servizio di sistema | tappa D1 (TLS), dove 👤 | sì | dopo D1 |

- **Primo traguardo: si scrive e si fanno i conti** (O1-O3, O5-O7): 12-19 ore.
- **La suite del documento** (fino a O11): 24-41 ore. Il PDF da solo ne prende fino a un quarto, ed è la stima meno sicura: ogni file porta dentro i suoi caratteri e il
  formato è enorme. Si parte da testo e immagini, e ciò che non si sa disegnare si dice.

**In parallelo** possono andare i compiti senza scheda: O1, O6 e O8 non si toccano fra loro e si provano sul PC. Quelli con la scheda vanno uno alla volta: ce n'è una.

## Che cosa decide l'utente

1. **Alfabeti.** Oggi solo l'Europa occidentale. Consiglio: tutto il latino (anche africano e vietnamita), greco e cirillico. Arabo e hindi sono un lavoro a parte:
   le lettere cambiano forma secondo le vicine, e l'arabo va da destra a sinistra.
2. **Formato di Fogli.** Consiglio: `.xlsx` semplice, scritto da noi, invece di CSV più un file di formule, che si perdono di vista. Excel e LibreOffice lo aprono con
   le formule dentro. CSV per importare ed esportare.
3. **Licenza.** Consiglio: niente codice GPL, così si può scegliere dopo.
4. **Sincronizzazione.** Si può decidere alla fine.
5. **Il disegno** di ogni app, prima del codice.
