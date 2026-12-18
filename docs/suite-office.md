# La suite Office: valutazione e divisione dei compiti

Data: 2026-12-16, aggiornata il 2026-12-17. Stato: **quasi completa**. Fatti la posta (Rusty-M4il), il lettore PDF (Rusty-PDF), la
scrittura (Rusty-W0rd), i fogli (Rusty-Xc3l) e le presentazioni (Rusty-Pr3z); mancano ePub e sincronizzazione. Nessuna app è ancora
stata usata a lungo a mano.

Parte da una specifica iniziale della suite: quattro app (Scrittura, Fogli, Presentazioni, Lettore), tutto senza rete, file che si
aprono su qualunque PC.

## Che cosa cambia rispetto alla specifica

| La specifica diceva | La nostra scheda |
| --- | --- |
| schermo forse 1280 x 800 | 1024 x 600 |
| 16 MB di PSRAM, 10-12 per l'app | 32 MB, **fino a 22 per l'app**, più 180 KB di RAM interna |
| ESP32-S3 per la radio | ESP32-C6 |
| file manager pronto | ✅ Sfoglia apre ogni file con la sua app ([ADR 0016](adr/0016-installare-e-copiare.md)) |
| tastiera a schermo del sistema | ✅ usabile dalle app (compito O3) |
| l'app dichiara la memoria, il sistema rifiuta | ✅ fatto |
| si cambia app e si ritrova tutto | ✅ chi passa la mano lascia fino a 1 KB per ritrovarsi (ADR 0016) |
| `embedded-graphics`, `noline`, `tinybmp` | non servono: `rusty-ui`, `rusty-compose` e `rusty-image` fanno già di più |

## Gli acceleratori

- **JPEG.** Il chip sa comprimere e sciogliere. esp-hal 1.3.0 ha solo la compressione: la lettura è un **driver nostro**
  ([ADR 0019](adr/0019-le-foto-le-scioglie-il-chip.md)). Una foto da 12 megapixel si scioglie in 107 ms, a fasce, con pochi KB di
  memoria: il driver di Espressif vorrebbe in memoria l'immagine intera (24 MB), che non ci sta.
  - Legge solo JPEG normali, non progressivi: per quelli, e per i file rovinati, resta `rusty-image` (12 megapixel in 1,06 s).
- **2D.** Lo schermo intero si ricompone in meno di 5 ms con le istruzioni vettoriali, e le copie le fa il DMA: lo scorrimento non ha bisogno d'altro.
- **La PMP ferma la CPU, non il DMA.** Un'app non tocca mai un acceleratore: lo chiede al sistema, che controlla gli indirizzi.

## I compiti

Le ore sono la stima fatta all'inizio, sul ritmo di lavoro visto fino ad allora (i file per le app e Sfoglia: circa due ore, prove
sulla scheda comprese). Il 👤 segna una scelta di disegno o di formato da fare prima del codice.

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
| O9 | ⬜ **Lettore, ePub** | app | O1 O3 O8, disegno 👤 | sì | 2-3 |
| O10 | ✅ **Presentazioni** | app | O1 O3, meglio con O4; disegno 👤 | sì | 2-3 |
| O11 | ✅ **Lettore, PDF** | nuovo `rusty-pdf` | O1 O9 | sì | 5-10 |
| O12 | ✅ **.docx**, **.xlsx**, **.pptx** si leggono e si scrivono | nelle app | O8 e le app | no | 3-5 |
| O13 | ⬜ **Sincronizzazione** | servizio di sistema | tappa D1 | sì | dopo D1 |

- **Primo traguardo: si scrive e si fanno i conti** (O1-O3, O5-O7): stimato 12-19 ore.
- **La suite intera** (fino a O11): stimata 24-41 ore. Il PDF da solo ne prendeva fino a un quarto, ed era la stima meno sicura: ogni file
  porta dentro i suoi caratteri e il formato è enorme. Si è partiti da testo e immagini, e ciò che non si sa disegnare si dice.

**In parallelo** possono andare i compiti senza scheda: O1, O6 e O8 non si toccano fra loro e si provano sul PC. Quelli con la scheda
vanno uno alla volta.

Le scelte di ogni app sono negli ADR: [0020](adr/0020-i-documenti-si-riscrivono-il-meno-possibile.md) (Rusty-W0rd),
[0021](adr/0021-i-conti-si-rifanno-solo-dove-serve.md) (Rusty-Xc3l), [0022](adr/0022-una-diapositiva-e-una-scena.md) (Rusty-Pr3z),
[0017](adr/0017-la-rete-delle-app.md) (rete e TLS della posta), [0025](adr/0025-i-programmi-grandi-sulla-microsd.md) (memoria dei
programmi grandi). Come collegare la posta: [posta.md](posta.md).

## Scelte

1. **Alfabeti.** Oggi `rusty-type` copre quasi tutti gli alfabeti europei, con quattro tagli di Inter. Arabo e hindi sono un lavoro a
   parte: le lettere cambiano forma secondo le vicine, e l'arabo va da destra a sinistra.
2. **Formato di Fogli.** ✅ `.xlsx` scritto da noi, invece di CSV più un file di formule, che si perdono di vista. Excel e LibreOffice lo
   aprono con le formule dentro. CSV per importare ed esportare.
3. **Licenze.** Indicazione: niente codice GPL nelle dipendenze, così la licenza del progetto si può scegliere liberamente.
4. **Sincronizzazione.** Si decide alla fine.
5. **Il disegno** di ogni app, prima del codice.
