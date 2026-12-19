# Piano T: lo schermo e il suono del tablet, trasmessi

Scritto il 2026-12-19. Richiesta di Tiziano: la strada più dura, per la qualità più alta; "un fulmine", con pochissima
latenza; subito usabile con **app di ricezione nostre**, che mostrano a schermo intero e registrano. Ricevitori: **Fire TV**
e **PC**. Viene prima di YouTube.

## Obiettivo e numeri

| Che cosa | Obiettivo |
| --- | --- |
| Quadri | 60 al secondo, 1024 × 600, come sul tablet |
| Latenza "vetro a vetro" (pixel sul tablet → pixel sul ricevitore), rete di casa | **sotto i 40 ms** sul PC, sotto i 60 ms sulla Fire TV |
| Qualità video | H.264 dal codificatore hardware del chip, 6-12 Mbit/s; il testo deve restare nitido |
| Audio | stereo 48 kHz, 16 bit, **senza compressione** (1,5 Mbit/s): nessuna perdita e nessun ritardo di codifica |
| Registrazione | il flusso così com'è, **senza ricodificare**: nessuna perdita |
| Costo sul tablet | conversione e codifica in hardware; la CPU solo per spedire i pacchetti |

Misure già fatte che contano (bench, 2026-12-15): Wi-Fi scheda → PC **33,6 Mbit/s** in TCP, 37,8 in UDP con l'1,8% persi; con la
microSD al lavoro 6,5-10 Mbit/s. Quindi la trasmissione deve stare sotto i 10 Mbit/s quando la microSD lavora, e reggere le
perdite.

## Come funziona

```
schermo (RGB565, PSRAM) ──PPA──> YUV 4:2:0 ──codificatore H.264──> fette di quadro ──┐
mixer audio (48 kHz) ──────────────────────────────────────────────> blocchi da 5 ms ─┼─> UDP, cifrato ──> app di ricezione
                                                                                       │                     decodifica in hardware
                      controllo (TCP): abbinamento col codice, richieste ◄─────────────┘                     schermo intero, registra
```

- **Cattura senza CPU.** Il quadro finito è già in PSRAM. La PPA (già usata per ruotare: [ADR 0010](adr/0010-il-verticale-lo-ruota-la-ppa.md))
  lo converte da RGB565 a YUV 4:2:0 per il codificatore, via DMA.
- **Codifica a bassa latenza.** Niente B-frame. Quadro diviso in **fette** (slice) a fasce di righe: la prima parte mentre il
  codificatore lavora sulla seconda. **Rinfresco intra graduale** al posto dei quadri chiave periodici: niente picchi di dati che
  fanno scattare. Schermo fermo: non si manda niente, o quasi.
- **Trasporto.** UDP con pacchetti come RTP (RFC 3550; video H.264 come RFC 6184, audio L16 come RFC 3551), così anche
  ffplay e VLC li leggono, per le prove. Pacchetti distribuiti nel tempo, non a raffica. Un pacchetto perso si richiede
  (NACK, il tablet tiene gli ultimi 100 ms); se se ne perdono troppi, il ricevitore chiede un rinfresco.
- **Cosa si trasmette: tutto.** Lo schermo intero, sistema operativo compreso (home, impostazioni, app, giochi): il
  codificatore legge il quadro finito dello schermo, quindi in rete va esattamente quello che si vede. Si sceglie dalle
  impostazioni se trasmettere in LAN o no (spento di serie).
- **Sicurezza.** Lo schermo mostra posta, reti, impostazioni. La trasmissione si accende solo dalle impostazioni; il tablet
  mostra un segno finché è accesa; il ricevitore si abbina con un **codice di 4 cifre** che compare sul tablet, e da lì ogni
  pacchetto è **cifrato** (AES-256-GCM, fatto dall'AES del chip: [studio](studio-accelerazioni-audio.md)).
- **La camera resta sul tablet.** Regola di Tiziano: le immagini della camera non lasciano mai la scheda. Nella
  trasmissione la finestra della camera è **sempre nera**.
- **Trovarsi.** mDNS (`_rusty-cast._udp`): le app vedono il tablet da sole. Lo stesso mDNS serve a Home Assistant (H2).

## Le app di ricezione

- **PC (Windows per primo)**: in Rust. Decodifica in hardware con Media Foundation (DXVA), schermo intero con Direct3D 11,
  audio con WASAPI a bassa latenza. Registra in **Matroska** (`.mkv`): H.264 e audio PCM così come arrivano, si apre con VLC.
  Tasti: schermo intero, registra, statistiche (quadri, latenza, perdite, Mbit/s).
- **Fire TV**: un'app Android piccola (Kotlin). Decodifica con MediaCodec in modalità a bassa latenza, `SurfaceView` a
  schermo intero, audio con `AudioTrack` a bassa latenza. Registra in Matroska sulla memoria della Fire TV. Col telecomando:
  OK registra, freccia giù le statistiche.
  - Per costruirla serve l'Android SDK sul PC (scaricarlo chiede il permesso di Tiziano: nome, fonte, grandezza).
  - Per installarla, Tiziano attiva sulla Fire TV le opzioni sviluppatore e il debug via rete; poi la si manda con ADB.
- Il disegno delle due app: idea a parole, approvata, prima del codice.

## Passi

| Passo | Che cosa | Chiuso quando |
| --- | --- | --- |
| T0 | 🔶 **Verifiche prima del codice** (manuale letto: [verifica-h264.md](verifica-h264.md); il chip regge 1024×608 a 60 quadri, il 60% della sua capacità; restano le prove sulla scheda e la Fire TV): il codificatore H.264 del P4 è descritto nel manuale del chip (registri) o solo nella libreria di Espressif (`esp_h264`, permessa da [ADR 0001](adr/0001-kernel-in-rust-no_std.md) dietro un tratto Rust)? La PPA scrive YUV 4:2:0 adatto al codificatore? Modello e versione di Fire TV OS (Android 9 o 11: cambia la bassa latenza di MediaCodec) | pagina di verifica con le fonti |
| T1 | 🔶 **Codificatore** (provati sulla scheda: quadro I 8,7 ms, quadro P 11,3 ms, 0,12 Mbit/s a schermo fermo; mancano fette e bitrate; con un gioco pesante la trasmissione toglie il 18% dei suoi quadri: da ridurre): driver, PPA → YUV, fette, rinfresco intra, controllo del bitrate. Prova: 600 quadri del tablet salvati in `.h264`, si guardano in VLC | tempo di codifica per quadro misurato, bitrate misurato, testo nitido nella foto |
| T2 | **Rete**: UDP distribuito nel tempo, pacchetti RTP, NACK, controllo TCP, abbinamento col codice, cifratura, mDNS | prova sul PC con perdite simulate: niente si rompe; ffplay legge il flusso di prova |
| T3 | 🔶 **App per PC** (`crates/rusty-cast-pc`: riceve, riordina, chiede i persi, mostra con ffplay, registra): ricezione, decodifica in hardware, schermo intero, statistiche | il tablet si vede sul PC a 60 quadri |
| T4 | **Latenza**: fette, buffer contro i ritardi della rete adattivo (5-20 ms), orologi allineati; misura vetro a vetro (il tablet mostra un contatore, il PC rimanda quando l'ha mostrato) | sotto i 40 ms, scritto in `docs/bench/bench.md` |
| T5 | **Audio**: il mixer del sistema (`rusty-audio`, parte della tappa E) con la trasmissione come prima uscita, la cassa dopo; audio e video a tempo; i primi suoni (giochi, interfaccia) | audio e video a tempo entro 10 ms |
| T6 | **App per Fire TV** | il tablet si vede e si sente sulla Fire TV |
| T7 | **Registrazione** nelle due app, senza ricodificare | un'ora registrata, si apre in VLC |
| T8 | **Impostazioni**: pagina "Trasmissione" (trasmetti in LAN sì/no, codice, qualità), segno a schermo, camera nera | idea approvata, poi sulla scheda |
| T9 | **Prove lunghe**: un'ora di fila, Wi-Fi disturbato, microSD al lavoro, giochi a 60 quadri | nessuno scatto oltre quelli misurati; memoria e CPU in bench |

## Decisioni aperte di Tiziano

- [ ] Modello della Fire TV, e versione del sistema (Impostazioni → La mia Fire TV → Informazioni).
- [ ] Il PC: solo Windows, o anche altro.
- [ ] Il permesso di scaricare l'Android SDK, quando si arriva a T6.
- [ ] Il disegno delle due app e della pagina "Trasmissione".
