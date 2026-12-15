# Piano di sviluppo

Aggiornato: 2026-12-15. Si legge dall'alto: **roadmap** (dove si va), **tappe** (in che ordine), **sottopiani** (i passi di ogni
tappa), **moduli** (dove sta il codice). Le sette fasi vengono dal documento funzionale, sezione 16.

Un passo è chiuso solo quando la sua prova passa **sulla scheda** e il numero è in `docs/bench/bench.md`.
Segni: ✅ fatto · 🔶 in parte · ⬜ da fare · 👤 serve qualcosa dall'utente.

## 1. Roadmap: a che punto sono le sette fasi

| Fase | Criterio d'uscita | Stato | Che cosa manca |
| --- | --- | --- | --- |
| 0 Ricognizione | seriale da codice nostro | ✅ | - |
| 1 Boot e kernel | cambio di contesto sotto 2 us su due core | ✅ 1,55 us | isolamento delle app (PMP) e memoria per app: servono alla tappa C |
| 2 Display, touch, simulatore | 60 quadri/s, touch sotto 20 ms | ✅ 60 quadri/s, massimo 10,7 ms | microSD: tappa B |
| 3 PPU e audio | Paratrooper a 60 quadri/s, audio senza scatti | 🔶 PPU fatta | audio (👤 cassa) e gioco: tappe E e F |
| 4 Rete, app, launcher | app da SD, ricarica al volo dal build server | 🔶 Wi-Fi, ora, impostazioni, Bluetooth | Ethernet, TLS, caricatore, launcher: tappe B, C, D |
| 5 Media e camera | 480p a 30 quadri/s, streaming 1080p | ⬜ | tutto; il sensore della camera c'è e risponde: tappa F |
| 6 Maturazione | aggiornamento con ritorno indietro, una settimana senza riavvii | ⬜ | tappa G |

Rispetto al documento cambia l'ordine, per decisione dell'utente (15/12/2026): **prima un sistema che si usa, i giochi dopo**.

## 2. Tappe

```
A Sistema usabile ──> B File ──> C App e launcher ──> D Sviluppo dalla rete ──> G Maturazione
      (adesso)                         │
                     E Audio ──────────┴──> F Console e media
                 (quando c'è la cassa)
```

| Tappa | Alla fine si può | Dipende da | 👤 |
| --- | --- | --- | --- |
| **A. Sistema usabile** | usare la scheda con dito, mouse, tastiera e gamepad, e regolarla tutta | - | mouse e tastiera Bluetooth LE |
| **B. File** | leggere e scrivere una microSD, sfogliarla a schermo | - | microSD |
| **C. App e launcher** | avviare un'app dalla microSD; se sbaglia muore solo lei | B | - |
| **D. Sviluppo dalla rete** | scrivere un'app, vederla girare in pochi secondi, aggiornare il sistema | C | un PC sempre acceso |
| **E. Audio** | sentire suoni e musica | solo la cassa: si può fare quando arriva | cassa 4 Ω, connettore MX1.25 a 2 poli |
| **F. Console e media** | giocare, vedere video, usare la camera | C, E | - |
| **G. Maturazione** | fidarsi: aggiornamenti firmati, nessun riavvio | D | - |

## 3. Sottopiani

### A. Sistema usabile (tappa in corso)

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| ✅ A0 | Wi-Fi, impostazioni salvate, luminosità, lingua, ricerca Bluetooth, controller Xbox | `rusty-hosted` `fw/net` `rusty-ui` `rusty-settings` | fatto, provato dall'utente |
| ⬜ A1 | **Ritmo del Bluetooth.** Oggi domanda e risposta col controller: 60 ms di mediana, fino a 179. Si prova una causa alla volta: ritmo del collegamento, Wi-Fi acceso o spento, risparmio energetico | `rusty-hosted::peer` `fw/net` | mediana sotto 20 ms col Wi-Fi in uso, e Wi-Fi che non perde più del 10% |
| ⬜ A2 | **Dispositivi qualunque, non solo Xbox.** Si legge la descrizione che ogni dispositivo dà di sé (HID report map) invece di conoscerlo a memoria | nuovo `rusty-hid`, `rusty-hosted::peer` | le descrizioni di un mouse, una tastiera e il controller Xbox si leggono in una prova sul PC |
| ⬜ A3 | **Mouse.** Freccia a schermo, clic, rotella; si ridisegna solo dove passa | `rusty-hid` `rusty-ui` `fw/gfx` | il mouse dell'utente muove la freccia a 60 quadri/s |
| ⬜ A4 | **Ingressi in un posto solo.** Dito, mouse, gamepad e tastiera diventano gli stessi eventi; le pagine si usano anche coi tasti | nuovo `rusty-input`, `rusty-ui` | tutte le impostazioni si usano col solo controller |
| ⬜ A5 | **Abbinamento sicuro** (curva ellittica P-256), obbligatorio prima delle tastiere: da lì passano le password | `rusty-hosted::smp` | esempi della specifica giusti sul PC, poi un dispositivo vero |
| ⬜ A6 | **Tastiera**, e più dispositivi insieme (oggi uno) | `rusty-hid` `rusty-hosted` `rusty-settings` | si scrive la password del Wi-Fi con la tastiera vera, col mouse collegato |
| ⬜ A7 | **Impostazioni complete**: ora e fuso, schermo che si abbassa e si spegne da solo, Spegni e Riavvia che lasciano la rete con ordine, pagina "Informazioni" | `rusty-ui` `rusty-time` `fw/system` | ogni voce resta dopo lo spegnimento |
| ⬜ A8 | **Rete alla prova**: ricezione lenta con un altro router o col telefono; i due rimedi mai visti scattare (indirizzo che non arriva, password forse cambiata) | `fw/net` | ogni caso provocato e superato sulla scheda |

### B. File

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| ⬜ B1 | microSD a 4 bit con DMA. Il controller è lo stesso del chip radio: prima si verifica che convivano | nuovo `fw/sd`, `fw/net` | lettura e scrittura misurate, con il Wi-Fi a piena velocità |
| ⬜ B2 | File system FAT/exFAT, togliere la scheda senza danni | nuovo `rusty-fs` | una cartella scritta dalla scheda si legge sul PC, e viceversa |
| ⬜ B3 | Memoria a regioni: ogni app la sua, restituita intera | nuovo `rusty-mem` | un giorno simulato di apri e chiudi senza perdere un byte |
| ⬜ B4 | Sfogliare i file, con le immagini | `rusty-ui` | si apre una foto dalla microSD |

### C. App e launcher

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| ⬜ C1 | Chiamate di sistema: elenco, versioni, controllo dei parametri | nuovo `rusty-abi`, `rusty-kernel` | costo di una chiamata misurato |
| ⬜ C2 | Isolamento: l'app vede solo la sua memoria (PMP) | `fw/rt` | un'app che scrive dove non deve muore sola, e il sistema va avanti |
| ⬜ C3 | Caricatore ELF | nuovo `rusty-loader` | un'app parte dalla microSD, si chiude e riparte cento volte |
| ⬜ C4 | SDK in Rust, la stessa app sul PC e sulla scheda | nuovo `rusty-sdk`, `sim` | la stessa app dà gli stessi pixel nei due posti |
| ⬜ C5 | Launcher: icone, barra di stato, gesti; le impostazioni diventano un'app | nuovo `apps/launcher` | dall'accensione si apre e chiude un'app solo col dito, e solo col controller |

### D. Sviluppo dalla rete

| Passo | Che cosa | Moduli |
| --- | --- | --- |
| ⬜ D1 | TLS 1.3, HTTP, WebSocket, ricerca in rete locale (mDNS) | nuovo `rusty-web` |
| ⬜ D2 | Ethernet, preferita al Wi-Fi quando c'è il cavo | `fw/net` |
| ⬜ D3 | Aggiornamento in due copie, con ritorno indietro | nuovo `fw/ota` |
| ⬜ D4 | Build server sul PC, app ricaricata al volo, log e immagine dello schermo di ritorno | nuovo `tools/build-server` |
| ⬜ D5 | App "AI coder" | nuovo `apps/coder` |

### E. Audio · F. Console e media · G. Maturazione

Solo i titoli: i passi si scrivono quando la tappa si avvicina, sui numeri di quel momento.

- **E**: uscita I2S con DMA, mixer a 32 canali vettoriale, volume nelle impostazioni, tracker, microfono. Moduli: `rusty-audio`, `fw/bsp`.
- **F**: Paratrooper RT; camera OV02C10 (MIPI-CSI e ISP); JPEG del chip; video 480p; H.264. Moduli: `apps/*`, `rusty-media`, `fw/camera`.
- **G**: firme, orologio a batteria, consumi e batteria, core a basso consumo, una settimana senza riavvii. **Nessun eFuse** sulla
  scheda di sviluppo.

## 4. Moduli

| Strato | Ci sono | Da creare (tappa) |
| --- | --- | --- |
| App | - | `apps/launcher` (C), `apps/coder` (D), giochi e lettori (F) |
| Interfaccia | `rusty-ui` | - |
| Motori | `rusty-ppu` `fw/gfx` | `rusty-audio` (E), `rusty-media` (F) |
| Servizi | `rusty-settings` `rusty-time` `fw/net` `rusty-hosted` | `rusty-input` `rusty-hid` (A), `rusty-fs` (B), `rusty-web` `fw/ota` (D) |
| Nucleo | `rusty-kernel` `fw/rt` | `rusty-mem` (B), `rusty-abi` `rusty-loader` (C) |
| Scheda | `rusty-hal` `fw/bsp` | `fw/sd` (B), `fw/camera` (F) |
| Sul PC | `sim` `tools/*` | `rusty-sdk` (C), `tools/build-server` (D) |

Regola: `crates/` non tocca l'hardware e si prova sul PC; `fw/` è solo ciò che tocca la scheda. Un modulo nuovo nasce quando serve al
passo in corso, non prima.

## 5. Come si lavora su un passo

1. Si sceglie il prossimo passo aperto della tappa in corso. Uno alla volta.
2. Prima il codice in `crates/` con le prove sul PC, poi la scheda.
3. Se qualcosa non va si scende a livelli: si verifica ogni livello coi dati grezzi e si corregge solo ciò che i dati mostrano.
4. Numero in `bench.md`, due righe in `log.md`, un ADR se c'è stata una scelta, ✅ qui, commit.
5. L'utente prova una volta, quando tutto il resto è già verificato.

## 6. Da decidere o procurare (utente)

- 👤 Mouse e tastiera: devono essere Bluetooth **LE** (la scheda non vede quelli "classici").
- 👤 microSD (tappa B), cassa (tappa E), misuratore USB di corrente (consumi), batteria.
- Seconda copia di `factory/factory.bin`, su un altro disco: oggi è una sola.
