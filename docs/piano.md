# Piano di sviluppo

Aggiornato: 2026-12-15. Si legge dall'alto: **roadmap** (dove si va), **tappe** (in che ordine), **sottopiani** (i passi di ogni
tappa), **moduli** (dove sta il codice). Le sette fasi vengono dal documento funzionale, sezione 16.

Un passo è chiuso solo quando la sua prova passa **sulla scheda** e il numero è in `docs/bench/bench.md`.
Segni: ✅ fatto · 🔶 in parte · ⬜ da fare · 👤 serve qualcosa dall'utente.

## 1. Roadmap: a che punto sono le sette fasi

| Fase | Criterio d'uscita | Stato | Che cosa manca |
| --- | --- | --- | --- |
| 0 Ricognizione | seriale da codice nostro | ✅ | - |
| 1 Boot e kernel | cambio di contesto sotto 2 us su due core | ✅ 1,55 us | - |
| 2 Display, touch, simulatore | 60 quadri/s, touch sotto 20 ms | ✅ 60 quadri/s, massimo 10,7 ms | microSD: tappa B |
| 3 PPU e audio | Rusty-troopers a 60 quadri/s, audio senza scatti | 🔶 PPU fatta | audio (👤 cassa) e gioco: tappe E e F |
| 4 Rete, app, launcher | app da SD, ricarica al volo dal build server | 🔶 Wi-Fi, ora, impostazioni, Bluetooth | Ethernet, TLS, caricatore, launcher: tappe A e D |
| 5 Media e camera | 480p a 30 quadri/s, streaming 1080p | ⬜ | video: tappa F. La camera funziona, con anteprima a 30 quadri/s |
| 6 Maturazione | aggiornamento con ritorno indietro, una settimana senza riavvii | ⬜ | tappa G |

Rispetto al documento cambia l'ordine, per decisione dell'utente (15/12/2026): **prima un sistema che si usa, i giochi dopo**.

## 2. Tappe

Ordine scelto dall'utente il 2026-12-15: prima app e launcher, poi i file.

```
A App e launcher ──> B File ──> C Sistema completo ──> D Sviluppo dalla rete ──> G Maturazione
     (adesso)
                     E Audio ─────────> F Console e media
                 (quando c'è la cassa)
```

| Tappa | Alla fine si può | Dipende da | 👤 |
| --- | --- | --- | --- |
| **A. App e launcher** | accendere, vedere le icone, aprire e chiudere app separate dal sistema; se una sbaglia muore solo lei | - | - |
| **B. File** | leggere e sfogliare una microSD, e installare app copiandole | A | microSD |
| **C. Sistema completo** | usare la scheda anche con mouse e tastiera, e regolarla tutta | - | mouse e tastiera Bluetooth LE |
| **D. Sviluppo dalla rete** | scrivere un'app, vederla girare in pochi secondi, aggiornare il sistema | A | un PC sempre acceso |
| **E. Audio** | sentire suoni e musica | solo la cassa: si può fare quando arriva | cassa 4 Ω, connettore MX1.25 a 2 poli |
| **F. Console e media** | giocare, vedere video, usare la camera | A, E | - |
| **G. Maturazione** | fidarsi: aggiornamenti firmati, nessun riavvio | D | - |

## 3. Sottopiani

### A. App e launcher (tappa in corso)

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| 🔶 A1 | **Schermata iniziale**: due orbite sotto i pollici dentro una megafab, mondi a sinistra e app a destra (ADR 0009). Ogni icona è una **cartella**, la pressione lunga ne mostra il contenuto (ADR 0008). Sulla scheda. Oggi funziona il mondo Impostazioni; Sandbox, Home Assistant, YouTube, Giochi e SD si vedono ma sono da costruire | nuovo `rusty-bundle`, `rusty-ui` `fw/system` `apps/` | l'utente approva il disegno; dall'accensione si entra e si esce col dito |
| 🔶 A2 | **Si guida anche col controller**: levetta sinistra e destra girano le due orbite, A apre, B torna. ✅ Nella schermata iniziale (anche frecce su e giù per i mondi, X apre il mondo, Y la cartella) e B indietro ovunque. Manca muoversi dentro le pagine delle impostazioni: serve un segno di dove si è, da approvare | `rusty-ui::steer` | tutte le impostazioni si usano senza toccare lo schermo |
| ✅ A3 | **Memoria a regioni**: ogni app la sua, restituita intera | nuovo `rusty-mem` | ✅ un giorno simulato di apri e chiudi senza perdere un byte |
| ✅ A4 | **Chiamate di sistema**: elenco, versioni, controllo dei parametri | nuovo `rusty-abi`, `rusty-kernel` | ✅ 173 cicli, 0,43 us. Dodici chiamate, due per i file ([ADR 0015](adr/0015-i-file-per-le-app.md)) |
| ✅ A5 | **Isolamento**: l'app vede solo la sua memoria (PMP) | `fw/rt` | ✅ un'app che scrive dove non deve muore sola, e il sistema va avanti: 21 sbagli diversi, sui due core. Riprovato il 2026-12-16 dentro al sistema intero: 29 divieti per core, tutti fermati (app `jail`) |
| 🔶 A6 | **Caricatore**: avvia il programma di una cartella e gli collega i moduli della sua `lib/`, poi quelli in comune della suite. Dalla flash interna finché non c'è la microSD | nuovo `rusty-loader`, `rusty-bundle` | ✅ 100 aperture su 100 sulla scheda. Manca: i moduli di `lib/`, che il caricatore sa già collegare (provato sul PC) ma il sistema non cerca ancora |
| 🔶 A7 | **SDK in Rust**, la stessa app sul PC e sulla scheda | nuovo `rusty-sdk`, `sim` | lo stesso programma gira nei due posti. Manca: confrontare i pixel, e aprire le app dalla finestra del simulatore |

Le regole che A3-A6 devono rispettare, e come si verificano, sono in `docs/adr/0011`: **l'app in primo piano ha la macchina**.

### B. File

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| 🔶 B1 | **La lettura c'è**: 4 bit con DMA, 18,3 MB/s, e convive col Wi-Fi, che sta sullo stesso controller. Manca la scrittura, e un Wi-Fi a piena velocità con cui confrontarla | `fw/sd`, `fw/net::turns` | lettura e scrittura misurate, con il Wi-Fi a piena velocità |
| 🔶 B2 | Lettura fatta. **Scrittura e formattazione veloce in exFAT** fatte, anche sulla scheda vera (7,5 MB/s). Windows apre i suoi file (provato dall'utente il 2026-12-15). "Formatta" è nelle impostazioni, con conferma (👤 da premere sulla scheda: cancella tutto). Manca la scrittura in FAT. File system: **exFAT** e FAT32/FAT16 in lettura e scrittura, schede GPT, MBR o senza tabella; NTFS no ([ADR 0013](adr/0013-microsd-che-cosa-si-legge.md)). Togliere la scheda senza danni | nuovo `rusty-fs` | una cartella scritta dalla scheda si legge sul PC, e viceversa |
| ✅ B3 | Installare le app copiando una cartella, e aprire ogni file con la sua app ([ADR 0016](adr/0016-installare-e-copiare.md)) | nuovo `rusty-catalog`, `rusty-ui` `rusty-sdk` | ✅ provata sulla scheda: compare in 26 ms, si apre, e si torna dov'era |
| ✅ B4 | **Sfoglia**: cartelle, anteprima di foto e testi, copia, sposta, rinomina, elimina ([ADR 0015](adr/0015-i-file-per-le-app.md)) | `apps/src/files`, nuovi `rusty-files` `rusty-image` | ✅ foto da 12 megapixel letta dalla microSD in 1,06 s. 👤 Da provare col dito |
| ⬜ B5 | **Lettore di schede USB** (idea dell'utente, 2026-12-15): collegata a un PC, la scheda mostra la sua microSD come un disco. Serve il driver USB da dispositivo, che non c'è, e prima si verifica a quale presa arrivano i fili. Mentre il PC la usa, il sistema non la tocca: due padroni insieme la rovinano | nuovo `fw/usb`, `apps/` | il PC apre un file, e "espelli" restituisce la microSD al sistema |

### C. Sistema completo

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| ✅ C0 | Wi-Fi, impostazioni salvate, luminosità, lingua, ricerca Bluetooth, controller Xbox | `rusty-hosted` `fw/net` `rusty-ui` `rusty-settings` | fatto, provato dall'utente |
| ⬜ C1 | **Ritmo del Bluetooth.** Oggi domanda e risposta col controller: 60 ms di mediana, fino a 179. Si prova una causa alla volta: ritmo del collegamento, Wi-Fi acceso o spento, risparmio energetico | `rusty-hosted::peer` `fw/net` | mediana sotto 20 ms col Wi-Fi in uso, e Wi-Fi che non perde più del 10% |
| ⬜ C2 | **Dispositivi qualunque, non solo Xbox.** Si legge la descrizione che ogni dispositivo dà di sé (HID report map) invece di conoscerlo a memoria | nuovo `rusty-hid`, `rusty-hosted::peer` | le descrizioni di un mouse, una tastiera e il controller Xbox si leggono in una prova sul PC |
| ⬜ C3 | **Mouse.** Freccia a schermo, clic, rotella; si ridisegna solo dove passa | `rusty-hid` `rusty-ui` `fw/gfx` | il mouse dell'utente muove la freccia a 60 quadri/s |
| ⬜ C4 | **Abbinamento sicuro** (curva ellittica P-256), obbligatorio prima delle tastiere: da lì passano le password | `rusty-hosted::smp` | esempi della specifica giusti sul PC, poi un dispositivo vero |
| ⬜ C5 | **Tastiera**, e più dispositivi insieme (oggi uno) | `rusty-hid` `rusty-hosted` `rusty-settings` | si scrive la password del Wi-Fi con la tastiera vera, col mouse collegato |
| 🔶 C6 | **Impostazioni complete**: ogni componente la sua app. Audit, passi S1-S12 e che cosa aspetta l'hardware in **[impostazioni.md](impostazioni.md)** | `rusty-ui` `rusty-settings` `fw/system` | ogni voce resta dopo lo spegnimento |
| ⬜ C7 | **Rete alla prova**: ricezione lenta con un altro router o col telefono; i due rimedi mai visti scattare (indirizzo che non arriva, password forse cambiata) | `fw/net` | ogni caso provocato e superato sulla scheda |
| ✅ C8 | **Si rialza da solo.** Un errore salva il perché in una memoria che il riavvio non tocca, e la scheda riparte; la guardia trova chi non si ferma mai, il watchdog del chip i blocchi totali; dopo 3 cadute di fila avvio prudente, dopo 5 ci si ferma. Provato sulla scheda con cinque guasti (`fall-test`, `overflow-test`, `hang-test`, `lock-test`, `mute-test`). Resta: far vedere il messaggio intero a chi lo vuole leggere senza PC | `fw/bsp` `fw/rt` `fw/system` | fatto il 2026-12-15: riparte da sola e dice perché |
| ⬜ C9 | **Prove automatiche sulla scheda** (audit del 2026-12-15): una sola riga di comando carica i programmi di prova, legge i numeri e li confronta con `bench.md` | nuovo `tools/board-check` | si accorge di un peggioramento messo apposta |

### D. Sviluppo dalla rete

| Passo | Che cosa | Moduli |
| --- | --- | --- |
| ⬜ D1 | TLS 1.3, HTTP, WebSocket, ricerca in rete locale (mDNS) | nuovo `rusty-web` |
| ⬜ D2 | Ethernet, preferita al Wi-Fi quando c'è il cavo | `fw/net` |
| ⬜ D3 | Aggiornamento in due copie, con ritorno indietro | nuovo `fw/ota` |
| 🔶 D4 | Build server sul PC, app ricaricata al volo, log e immagine dello schermo di ritorno ([ADR 0024](adr/0024-l-officina-delle-app.md)). Fatto: Claude Code scrive, l'officina prova, il filo cifrato, Progetti sul tablet. Manca la prova sul tablet | `tools/build-server` `crates/rusty-link` `apps/src/projects` |
| ⬜ D5 | App "AI coder" | nuovo `apps/coder` |
| ⬜ D6 | **Senza cavo** (idea dell'utente, 2026-12-15): messaggi di debug e programmi nuovi via Wi-Fi, così la scheda sta su un alimentatore. Solo da un PC abbinato: altrimenti chiunque in rete potrebbe cambiarle il programma. Si appoggia a D3 e D4 | `fw/ota` `tools/build-server` |

### E. Audio · F. Console e media · G. Maturazione

Solo i titoli: i passi si scrivono quando la tappa si avvicina, sui numeri di quel momento.

- **E**: uscita I2S con DMA, mixer a 32 canali vettoriale, volume nelle impostazioni, tracker, microfono. Moduli: `rusty-audio`, `fw/bsp`.
- **F**: Paratrooper RT; camera ✅ ([ADR 0012](adr/0012-la-camera-senza-cpu.md)); JPEG del chip; video 480p; H.264; **webcam USB** (idea dell'utente, 2026-12-15), un'app che
  fa vedere la camera al PC. Usa il driver USB di B5 e il JPEG del chip. Va contro la regola "l'immagine resta sulla scheda" (ADR 0012): parte solo
  se la si apre, e si vede che è accesa. Moduli: `apps/*`, `rusty-media`.
- **G**: firme, orologio a batteria, consumi e batteria, core a basso consumo, una settimana senza riavvii. **Nessun eFuse** sulla
  scheda di sviluppo.

### O. Suite Office (proposta, 2026-12-16)

Scrittura, Fogli, Presentazioni e Lettore, già sul tablet alla prima accensione. Valutazione, acceleratori e tredici compiti: **[suite-office.md](suite-office.md)**.

### I mondi della schermata iniziale: da che cosa dipendono

| Mondo | Che cosa serve | Passi |
| --- | --- | --- |
| Impostazioni | - | ✅ |
| Sandbox (progettare e provare software) | caricatore, SDK, build server sul PC | A3-A7, D4 |
| Primi giochi: 🔶 Rusty-troopers (scritto, da provare sulla scheda), poi un gioco di gatti nei vicoli, tutto nostro | caricatore e controller. Senza audio finché non c'è la cassa | A2-A7, poi F |
| SD | driver microSD e file system | B1-B4 |
| Home Assistant | HTTP e WebSocket in rete locale, e un server Home Assistant in casa 👤 | D1 |
| YouTube | Il P4 non ha un decoder H.264 hardware: serve un PC in casa che converta i video in un formato che la scheda regge. Da verificare anche le regole di YouTube | D1, D4, F |

## 4. Moduli

| Strato | Ci sono | Da creare (tappa) |
| --- | --- | --- |
| App | `apps/settings` (le altre suite sono schede vuote) | `apps/coder` (D), giochi e lettori (F) |
| Interfaccia | `rusty-ui` | - |
| Motori | `rusty-ppu` `fw/gfx` | `rusty-audio` (E), `rusty-media` (F) |
| Servizi | `rusty-settings` `rusty-time` `fw/net` `rusty-hosted` `rusty-fs` | `rusty-input` (A), `rusty-hid` (C), `rusty-web` `fw/ota` (D) |
| Nucleo | `rusty-kernel` `fw/rt` `rusty-bundle` | `rusty-mem` `rusty-abi` `rusty-loader` (A) |
| Scheda | `rusty-hal` `fw/bsp` `fw/sd` | driver USB (B), codifica e decodifica video (F) |
| Sul PC | `sim` `tools/*` | `rusty-sdk` (A), `tools/build-server` (D) |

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
