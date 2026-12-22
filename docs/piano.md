# Piano di sviluppo

Aggiornato: 2026-12-17. Si legge dall'alto: **roadmap** (dove si va), **tappe** (in che ordine), **sottopiani** (i passi di ogni
tappa), **moduli** (dove sta il codice). Le sette fasi vengono dalla specifica iniziale del progetto, di cui questo piano è il
riassunto aggiornato.

Un passo è chiuso solo quando la sua prova passa **sulla scheda** e il numero è in [`bench/bench.md`](bench/bench.md). La storia
giorno per giorno è nel [diario di sviluppo](log.md), le scelte negli [ADR](adr/).
Segni: ✅ fatto · 🔶 in parte · ⬜ da fare · 👤 serve una prova a mano o un pezzo di hardware che non c'è ancora.

**Nota sulla scheda di sviluppo.** Dal 2026-12-16 la sua flash non cancella più ([hardware.md](hardware.md)). Il sistema parte dalla
microSD ([avvio-sd.md](avvio-sd.md)) o dal PC ([avvio-usb.md](avvio-usb.md)), le impostazioni stanno cifrate sulla microSD
([ADR 0023](adr/0023-le-impostazioni-sulla-microsd-cifrate.md)). Su una scheda sana il resto vale uguale.

## 1. Roadmap: a che punto sono le sette fasi

| Fase | Criterio d'uscita | Stato | Che cosa manca |
| --- | --- | --- | --- |
| 0 Ricognizione | seriale da codice nostro | ✅ | - |
| 1 Boot e kernel | cambio di contesto sotto 2 us su due core | ✅ 1,55 us | - |
| 2 Display, touch, simulatore | 60 quadri/s, touch sotto 20 ms | ✅ 60 quadri/s, massimo 10,7 ms | - |
| 3 PPU e audio | Rusty-troopers a 60 quadri/s, audio senza scatti | 🔶 PPU fatta; giochi scritti (Rusty-troopers, Rustis, Rusty-Cat) | audio (👤 cassa); costo per quadro dei giochi misurato sul tablet |
| 4 Rete, app, launcher | app da SD | 🔶 Wi-Fi, Bluetooth LE, TLS 1.3, schermata iniziale, app isolate installate dalla microSD | Ethernet; HTTP, WebSocket, mDNS |
| 5 Media e camera | 480p a 30 quadri/s, streaming 1080p | 🔶 camera a 30 quadri/s, JPEG del chip, app Foto e Video (MJPEG, e film H.264 a 360p) | video 480p e H.264: tappa F |
| 6 Maturazione | aggiornamento con ritorno indietro, una settimana senza riavvii | 🔶 si rialza da solo dopo un errore (C8); sistema sulla microSD con la copia di prima | firme, prova lunga: tappa G |

Rispetto alla specifica iniziale cambia l'ordine, scelta del progetto (2026-12-15): **prima un sistema che si usa, i giochi dopo**.

## 2. Tappe

Ordine scelto il 2026-12-15: prima app e launcher, poi i file. La suite Office (O) si è inserita il 2026-12-16, dopo B4.

```
A App e launcher ──> B File ──> O Suite Office ──> D Sviluppo dalla rete ──> G Maturazione
                         │
                         └──> C Sistema completo
                     E Audio ─────────> F Console e media
                 (quando c'è la cassa)
```

| Tappa | Alla fine si può | Stato | Dipende da | 👤 |
| --- | --- | --- | --- | --- |
| **A. App e launcher** | accendere, vedere le icone, aprire e chiudere app separate dal sistema; se una sbaglia muore solo lei | 🔶 quasi chiusa | - | prova col controller |
| **B. File** | leggere e sfogliare una microSD, e installare app copiandole | 🔶 quasi chiusa | A | - |
| **C. Sistema completo** | usare la scheda anche con mouse e tastiera, e regolarla tutta | 🔶 | - | mouse e tastiera Bluetooth LE |
| **D. Sviluppo dalla rete** | scrivere un'app, vederla girare in pochi secondi, aggiornare il sistema | 🔶 | A | un PC acceso |
| **E. Audio** | sentire suoni e musica | 🔶 sintetizzatore, suoni di sistema, uscita I2S a 48 kHz e trasmissione fatti | solo la cassa | cassa 4 Ω, connettore MX1.25 a 2 poli |
| **F. Console e media** | giocare, vedere video, usare la camera | 🔶 | A, E | - |
| **G. Maturazione** | fidarsi: aggiornamenti firmati, nessun riavvio | ⬜ | D | - |
| **O. Suite Office** | scrivere, fare conti, presentare, leggere PDF e posta | 🔶 quasi chiusa | A, B | - |

## 3. Sottopiani

### A. App e launcher

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| 🔶 A1 | **Schermata iniziale**: due orbite sotto i pollici dentro una megafab, mondi a sinistra e app a destra ([ADR 0009](adr/0009-due-orbite-nella-megafab.md)). Ogni icona è una **cartella**, la pressione lunga ne mostra il contenuto ([ADR 0008](adr/0008-un-app-e-una-cartella.md)). Sulla scheda. Funzionano i mondi Impostazioni, SD, Ufficio, Giochi e Foto; Home Assistant e YouTube si vedono e dicono che cosa manca. I tocchi si mettono in fila, e le icone si prendono anche un po' da lontano (2026-12-17) | `rusty-bundle`, `rusty-ui` `fw/system` `apps/` | disegno approvato; dall'accensione si entra e si esce col dito |
| 🔶 A2 | **Si guida anche col controller**: levetta sinistra o frecce su e giù per i mondi, levetta destra per le app, A apre, X il mondo, Y la cartella, B indietro. ✅ Nella schermata iniziale, provato con i test; 👤 non ancora col controller vero. Manca muoversi dentro le pagine delle impostazioni: serve un segno di dove si è, da approvare | `rusty-ui::steer` | tutte le impostazioni si usano senza toccare lo schermo |
| ✅ A3 | **Memoria a regioni**: ogni app la sua, restituita intera | `rusty-mem` | ✅ un giorno simulato di apri e chiudi senza perdere un byte |
| ✅ A4 | **Chiamate di sistema**: elenco, versioni, controllo dei parametri | `rusty-abi`, `rusty-kernel` | ✅ 173 cicli, 0,43 us. Oggi il contratto è alla versione 10 (file, rete, JPEG, camera, fuso, caratteri condivisi, sette lingue) |
| ✅ A5 | **Isolamento**: l'app vede solo la sua memoria (PMP) | `fw/rt` | ✅ un'app che scrive dove non deve muore sola, e il sistema va avanti: 21 sbagli diversi, sui due core. Riprovato il 2026-12-16 dentro al sistema intero: 29 divieti per core, tutti fermati (app `jail`) |
| 🔶 A6 | **Caricatore**: avvia il programma di una cartella e gli collega i moduli della sua `lib/`, poi quelli in comune della suite. Le app arrivano dal firmware o dalla microSD ([ADR 0016](adr/0016-installare-e-copiare.md), [ADR 0025](adr/0025-i-programmi-grandi-sulla-microsd.md)) | `rusty-loader`, `rusty-bundle` | ✅ 100 aperture su 100 sulla scheda. Manca: i moduli di `lib/`, che il caricatore sa già collegare (provato sul PC) ma il sistema non cerca ancora |
| 🔶 A7 | **SDK in Rust**, la stessa app sul PC e sulla scheda | `rusty-sdk`, `sim` | lo stesso programma gira nei due posti. Manca: confrontare i pixel, e aprire le app dalla finestra del simulatore |

Le regole che A3-A6 rispettano, e come si verificano, sono nell'[ADR 0011](adr/0011-l-app-in-primo-piano-ha-la-macchina.md):
**l'app in primo piano ha la macchina**; come sono chiuse, nell'[ADR 0014](adr/0014-le-app-nel-livello-utente.md).

### B. File

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| 🔶 B1 | **Lettura e scrittura**: 4 bit con DMA, lettura a 18,3 MB/s, scrittura a 7,5 MB/s, e convive col Wi-Fi, che sta sullo stesso controller ([ADR 0013](adr/0013-microsd-che-cosa-si-legge.md)). Manca il confronto con un Wi-Fi a piena velocità | `fw/sd`, `fw/net::turns` | lettura e scrittura misurate, con il Wi-Fi a piena velocità |
| 🔶 B2 | **File system**: **exFAT** in lettura e scrittura, con formattazione veloce, anche sulla scheda vera; Windows apre i file scritti dalla scheda (2026-12-15). FAT32/FAT16 in sola lettura; schede GPT, MBR o senza tabella; NTFS no. "Formatta" e "Rimuovi" nelle impostazioni, con conferma. Manca la scrittura in FAT | `rusty-fs` | una cartella scritta dalla scheda si legge sul PC, e viceversa, anche in FAT |
| ✅ B3 | Installare le app copiando una cartella, e aprire ogni file con la sua app ([ADR 0016](adr/0016-installare-e-copiare.md)) | `rusty-catalog`, `rusty-ui` `rusty-sdk` | ✅ provata sulla scheda: compare in 26 ms, si apre, e si torna dov'era |
| ✅ B4 | **Sfoglia**: cartelle, anteprima di foto e testi, copia, sposta, rinomina, elimina ([ADR 0015](adr/0015-i-file-per-le-app.md)) | `apps/src/files`, `rusty-files` `rusty-image` | ✅ foto da 12 megapixel letta dalla microSD in 1,06 s col programma, 107 ms col JPEG del chip ([ADR 0019](adr/0019-le-foto-le-scioglie-il-chip.md)). 👤 Da provare a lungo col dito |
| ⬜ B5 | **Lettore di schede USB**: collegata a un PC, la scheda mostra la sua microSD come un disco. Serve il driver USB da dispositivo, che non c'è, e prima si verifica a quale presa arrivano i fili. Mentre il PC la usa, il sistema non la tocca: due padroni insieme la rovinano | nuovo `fw/usb`, `apps/` | il PC apre un file, e "espelli" restituisce la microSD al sistema |

### C. Sistema completo

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| ✅ C0 | Wi-Fi, impostazioni salvate, luminosità, lingua, ricerca Bluetooth, controller Xbox | `rusty-hosted` `fw/net` `rusty-ui` `rusty-settings` | fatto e provato sulla scheda |
| ⬜ C1 | **Ritmo del Bluetooth.** Oggi domanda e risposta col controller: 60 ms di mediana, fino a 179. Si prova una causa alla volta: ritmo del collegamento, Wi-Fi acceso o spento, risparmio energetico | `rusty-hosted::peer` `fw/net` | mediana sotto 20 ms col Wi-Fi in uso, e Wi-Fi che non perde più del 10% |
| ⬜ C2 | **Dispositivi qualunque, non solo Xbox.** Si legge la descrizione che ogni dispositivo dà di sé (HID report map) invece di conoscerlo a memoria | nuovo `rusty-hid`, `rusty-hosted::peer` | le descrizioni di un mouse, una tastiera e il controller Xbox si leggono in una prova sul PC |
| ⬜ C3 | **Mouse.** Freccia a schermo, clic, rotella; si ridisegna solo dove passa | `rusty-hid` `rusty-ui` `fw/gfx` | un mouse Bluetooth LE muove la freccia a 60 quadri/s |
| ⬜ C4 | **Abbinamento sicuro** (curva ellittica P-256), obbligatorio prima delle tastiere: da lì passano le password | `rusty-hosted::smp` | esempi della specifica giusti sul PC, poi un dispositivo vero |
| ⬜ C5 | **Tastiera**, e più dispositivi insieme (oggi uno) | `rusty-hid` `rusty-hosted` `rusty-settings` | si scrive la password del Wi-Fi con la tastiera vera, col mouse collegato |
| 🔶 C6 | **Impostazioni complete**: ogni componente la sua app. Audit, passi S1-S12 e che cosa aspetta l'hardware in **[impostazioni.md](impostazioni.md)**. Fatti anche Data e ora (fusi, ora legale) e le impostazioni cifrate sulla microSD | `rusty-ui` `rusty-settings` `fw/system` | ogni voce resta dopo lo spegnimento |
| ⬜ C7 | **Rete alla prova**: ricezione lenta con un altro router o col telefono; i due rimedi mai visti scattare (indirizzo che non arriva, password forse cambiata) | `fw/net` | ogni caso provocato e superato sulla scheda |
| ✅ C8 | **Si rialza da solo.** Un errore salva il perché in una memoria che il riavvio non tocca, e la scheda riparte; la guardia trova chi non si ferma mai, il watchdog del chip i blocchi totali; dopo 3 cadute di fila avvio prudente, dopo 5 ci si ferma. Provato sulla scheda con cinque guasti (`fall-test`, `overflow-test`, `hang-test`, `lock-test`, `mute-test`). Resta: far vedere il messaggio intero senza PC | `fw/bsp` `fw/rt` `fw/system` | fatto il 2026-12-15: riparte da sola e dice perché |
| ⬜ C9 | **Prove automatiche sulla scheda**: una sola riga di comando carica i programmi di prova, legge i numeri e li confronta con `bench.md` | nuovo `tools/board-check` | si accorge di un peggioramento messo apposta |

### D. Sviluppo dalla rete

| Passo | Che cosa | Moduli |
| --- | --- | --- |
| 🔶 D1 | ✅ TLS 1.3 nelle app, con i certificati controllati ([ADR 0017](adr/0017-la-rete-delle-app.md)). Da fare: HTTP, WebSocket, ricerca in rete locale (mDNS) | `rusty-tls`, nuovo `rusty-web` |
| ⬜ D2 | Ethernet, preferita al Wi-Fi quando c'è il cavo | `fw/net` |
| 🔶 D3 | **Aggiornamento con ritorno indietro.** Con la flash guasta il sistema sta sulla microSD: il nuovo si scrive accanto e il vecchio resta come `sistema-prima.bin`, che parte se il nuovo non si legge ([avvio-sd.md](avvio-sd.md)). Mancano firme e aggiornamento dalla rete | `fw/boot`, `tools/sdimage.py`, nuovo `fw/ota` |
| ❌ D4 | **Officina**: tolta il 2026-12-19 ([ADR 0024](adr/0024-l-officina-delle-app.md)), dipendeva da un PC | - |
| ❌ D5 | **App "AI coder"**: era Progetti, tolta con l'officina | - |
| ⬜ D6 | **Senza cavo**: messaggi di debug e programmi nuovi via Wi-Fi, così la scheda sta su un alimentatore. Solo da un PC abbinato: altrimenti chiunque in rete potrebbe cambiarle il programma. Si appoggia a D3 | `fw/ota` |

### E. Audio · F. Console e media · G. Maturazione

I passi si scrivono quando la tappa si avvicina, sui numeri di quel momento.

- **E** 🔶: fatti il sintetizzatore chiptune con brani a strati (`crates/rusty-audio`), i suoni del sistema, l'uscita I2S a
  48 kHz su un anello DMA (`fw/bsp/src/ring.rs`, codec in `es8311.rs`, task in `fw/system/src/sound.rs`) e il suono nella
  trasmissione; le banche dei suoni delle app (`SOUND/BANK`) e le musiche dei giochi di 32 battute; il microfono
  (`fw/system/src/mic.rs`) e il nastro per riascoltare (`tape.rs`), ABI 12; il motore del registratore (`apps/src/rec`),
  provato sulla scheda. Restano, da approvare a parole prima del codice: la schermata del Registratore, il volume nelle
  impostazioni.
- **F** 🔶:
  - ✅ camera ([ADR 0012](adr/0012-la-camera-senza-cpu.md)); ✅ JPEG del chip ([ADR 0019](adr/0019-le-foto-le-scioglie-il-chip.md));
    ✅ **Foto e Video**: scatti in JPEG, video MJPEG in AVI sulla microSD, galleria e lettore ([ADR 0026](adr/0026-foto-e-video-sulla-microsd.md)).
    Foto da 380 KB compressa in 23 ms sul tablet.
  - 🔶 **Rusty-troopers** (`apps/src/troopers`): regole, disegni, dito e gamepad, record; provato nel simulatore e installato.
    Mancano suono, joystick vero e costo per quadro sul tablet.
  - 🔶 **Rustis** (`apps/src/rustis`) e **Rusty-Cat** (`apps/src/rusty-cat`, sette piani di parallasse sulla PPU): provati nel
    simulatore e installati sul tablet. Da provare a mano tasti, gesti e costo per quadro.
  - 🔶 **Rusty-Cat a tre livelli** (2026-12-19): ogni livello sale fino alla sua velocità massima (7,0, 7,6, 8,2 punti a passo,
    prima arrivava a 10), poi il traguardo e il cartello del livello dopo; dopo il terzo il gatto è a casa. Il quadro si disegna
    fra due passi del gioco, secondo l'ora. Mancano gli scenari nuovi dei livelli 2 e 3 (da approvare a parole) e le misure sul tablet.
  - ⬜ **Un quarto gioco pensato per il gamepad**, non per il tocco, dopo i tre di oggi.
  - 🔶 film H.264 dalla microSD: fluidi a 360p, a 480p metà dei quadri; registrazioni AVI a 30 quadri al secondo; ⬜ **webcam USB**, un'app che fa vedere la camera al PC (usa il driver USB di B5 e il JPEG del chip; parte solo
    se la si apre, e si vede che è accesa). Moduli: `apps/*`, `rusty-media`.
- **G** ⬜: firme, orologio a batteria, consumi e batteria, core a basso consumo, una settimana senza riavvii. **Nessun eFuse** sulla
  scheda di sviluppo.

### O. Suite Office

Rusty-M4il (posta), Rusty-PDF, Rusty-W0rd, Rusty-Xc3l e Rusty-Pr3z sono fatti, nel mondo Ufficio; manca il lettore ePub e la
sincronizzazione. Valutazione, acceleratori e tredici compiti: **[suite-office.md](suite-office.md)**. Come collegare la posta:
[posta.md](posta.md). I programmi grandi della suite si caricano dalla microSD ([ADR 0025](adr/0025-i-programmi-grandi-sulla-microsd.md)).

### J, L, N, Y. Controller ovunque, sette lingue, Notizie, YouTube

Il controller in tutte le app (J), sette lingue con i loro caratteri e tastiere (L), un lettore di notizie RSS (N) e un'app
YouTube nostra (Y): passi, criteri e decisioni in **[piano-lingue-notizie-youtube.md](piano-lingue-notizie-youtube.md)**.

### T. Lo schermo e il suono del tablet, trasmessi

Il tablet trasmesso su Fire TV e PC, audio e video, con app di ricezione nostre che mostrano a schermo intero e registrano: H.264
dal chip, UDP cifrato, latenza sotto i 40 ms. Viene prima di YouTube. Passi in **[piano-trasmissione.md](piano-trasmissione.md)**.

### I mondi della schermata iniziale: da che cosa dipendono

| Mondo | Che cosa c'è | Che cosa serve ancora | Passi |
| --- | --- | --- | --- |
| Impostazioni | ✅ Wi-Fi, Bluetooth, Schermo, Lingua, Memoria, Camera, Sistema; pagina Data e ora | vedi [impostazioni.md](impostazioni.md) | C6 |
| SD | ✅ Sfoglia | scrittura in FAT | B1-B4 |
| Ufficio | ✅ posta, PDF, W0rd, Xc3l, Pr3z | ePub, sincronizzazione | O |
| Giochi | 🔶 Rusty-troopers, Rustis, Rusty-Cat | audio, prova a mano | A2-A7, E, F |
| Foto | ✅ Foto e Video | - | F |
| Home Assistant | 🔶 app pronta e provata sul tablet con una casa finta (2026-12-21); provata con la casa vera, che va molto bene; dal 22/12 sposta dispositivi ed entità fra le aree. Niente dispositivi nuovi, per scelta. Sotto-piano H in [piano-lingue-notizie-youtube.md](piano-lingue-notizie-youtube.md) | HTTP e WebSocket in rete locale | D1 |
| YouTube | ⬜ si vede, e dice che cosa manca | il P4 non ha un decodificatore H.264 in hardware: servirebbe un PC che converta i video in un formato che la scheda regge, e una cassa. Da verificare anche le regole di YouTube | D1, D4, E, F |

## 4. Moduli

| Strato | Ci sono | Da creare (tappa) |
| --- | --- | --- |
| App | `apps/src/*`: Sfoglia, posta, PDF, W0rd, Xc3l, Pr3z, Progetti, Foto, giochi; pagine delle impostazioni in `apps/settings.suite` | lettori e video (F) |
| Interfaccia | `rusty-ui` `rusty-type` `rusty-compose` `rusty-fx` `rusty-desk` | - |
| Documenti | `rusty-zip` `rusty-word` `rusty-calc` `rusty-show` `rusty-pdf` `rusty-pen` `rusty-image` `rusty-mail` | - |
| Motori | `rusty-ppu` `rusty-camera` `fw/gfx` | `rusty-audio` (E), `rusty-media` (F) |
| Servizi | `rusty-settings` `rusty-time` `fw/net` `rusty-hosted` `rusty-fs` `rusty-files` `rusty-catalog` `rusty-tls` | `rusty-hid` (C), `rusty-web` `fw/ota` (D) |
| Nucleo | `rusty-kernel` `fw/rt` `rusty-bundle` `rusty-mem` `rusty-abi` `rusty-loader` | - |
| Scheda | `rusty-hal` `fw/bsp` `fw/sd` `fw/boot` | driver USB (B), codifica e decodifica video (F) |
| Sul PC | `sim` `rusty-sdk` `tools/*` | `tools/board-check` (C) |

Regola: `crates/` non tocca l'hardware e si prova sul PC; `fw/` è solo ciò che tocca la scheda. Un modulo nuovo nasce quando serve al
passo in corso, non prima.

## 5. Come si lavora su un passo

1. Si sceglie il prossimo passo aperto della tappa in corso. Uno alla volta.
2. Prima il codice in `crates/` con le prove sul PC, poi la scheda.
3. Se qualcosa non va si scende a livelli: si verifica ogni livello coi dati grezzi e si corregge solo ciò che i dati mostrano.
4. Numero in `bench.md`, due righe in `log.md`, un ADR se c'è stata una scelta, ✅ qui, commit.
5. La prova a mano viene una volta, quando tutto il resto è già verificato.

## 6. Hardware per le prove

- 👤 Mouse e tastiera: devono essere Bluetooth **LE** (la scheda non vede quelli "classici").
- 👤 Cassa 4 Ω con connettore MX1.25 a 2 poli (tappa E), misuratore USB di corrente (consumi), batteria, alimentatore da 5 V e 2 A.
- Una microSD in exFAT (o FAT32 in sola lettura).
- Il dump di fabbrica (`factory/factory.bin`) va tenuto in due copie, fuori dal repository.
