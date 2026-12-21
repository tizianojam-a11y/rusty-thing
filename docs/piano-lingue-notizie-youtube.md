# Piano: sette lingue, joystick ovunque, notizie RSS, YouTube, Home Assistant

Scritto il 2026-12-19. Quattro sottopiani, in quest'ordine: prima le fondamenta che servono a tutte le app (J e L), poi le
due app nuove (N e Y). Ogni passo ha un criterio di chiusura che si prova nel simulatore e poi sulla scheda; i numeri vanno in
[bench/bench.md](bench/bench.md). Le tappe sono riassunte anche nel [piano generale](piano.md).

## Da dove si parte (2026-12-19)

| Cosa | Oggi | File |
| --- | --- | --- |
| Lingue | `enum Lang { It, En }`; alle app arriva solo `english: bool`; la scelta è salvata come `language: u8` | `crates/rusty-ui/src/strings.rs`, `crates/rusty-sdk/src/lib.rs`, `crates/rusty-abi/src/lib.rs` (`Start.lang`) |
| Testi | macro con due testi per voce: 129 nel sistema; nelle app 43 (File), 78 (Posta), 37 (Xc3l), 23 (Pr3z), 18 (W0rd), 14 (PDF); i giochi hanno due strutture `ITALIAN`/`ENGLISH`; Foto un indice su un booleano | `strings!`, `rusty_desk::words!`, `apps/src/*/src/words.rs` |
| Nomi di app e mondi | `name` e `name.en` nelle schede `.toml` | `crates/rusty-bundle` |
| Caratteri dell'interfaccia | bitmap a 4 bit, tre misure; ASCII, Latin-1 e 13 segni: niente Latin Extended, cirillico e cinese; indirizzi a 16 bit (64 KB per misura) | `crates/rusty-ui/src/font.rs`, `tools/fontgen` |
| Caratteri dei documenti | TrueType vero (`rusty-type`), Inter con latino esteso, greco e cirillico; niente cinese | `crates/rusty-type`, `tools/typegen.py` |
| Tastiera a schermo | QWERTY e una pagina di accenti | `crates/rusty-ui/src/keyboard.rs` |
| Controller | lo usano la home e i tre giochi; File, Foto, Posta, PDF, W0rd, Xc3l, Pr3z e le impostazioni solo col dito | `crates/rusty-ui/src/steer.rs`, `crates/rusty-sdk` `input()` |
| Rete per le app | TCP e TLS 1.3 sì; **nessun client HTTP** (tappa D1), solo pezzi nella Posta | `crates/rusty-tls`, `crates/rusty-mail/src/oauth.rs` |
| XML e HTML | lettore XML generico `no_std` in `rusty-zip`; HTML semplice nella Posta | `crates/rusty-zip/src/xml.rs`, `crates/rusty-mail/src/html.rs` |
| Scrittura su microSD | exFAT in lettura e scrittura (tappa B2) | `fw/sd`, `rusty-fs` |

## J. Il controller in tutte le app

Obiettivo: ogni app si usa tutta col controller, senza toccare lo schermo. Lo stesso modello servirà poi a tastiera e mouse
(tappe C2-C5).

> **Prima del codice, l'idea a parole.** Si vede che cosa è "scelto": il contorno attorno al controllo è già stato scartato per
> le impostazioni. Serve un segno originale, approvato da Tiziano prima di scriverlo.

| Passo | Che cosa | Chiuso quando |
| --- | --- | --- |
| J1 | **Il segno del fuoco**: proposta a parole (forma, colore, movimento fra un controllo e l'altro), poi una foto dal simulatore | Tiziano approva |
| J2 | **Fuoco comune** in `rusty-desk`: ogni controllo dice dove sta; frecce e levetta vanno al più vicino in quella direzione; `Steer` (ripetizione 400/130 ms) usato anche dalle app | prova: da ogni controllo si arriva a ogni altro |
| J3 | **Tasti uguali ovunque**: A conferma, B indietro, X e Y azioni della pagina, LB e RB pagine o schede, grilletti scorrono o ingrandiscono, MENU menu dell'app, HOME alla home | tabella nella guida dell'SDK |
| J4 | **Impostazioni** col controller (tappa A2) | tutte le pagine senza dito |
| J5 | **Tastiera a schermo** col controller: frecce sui tasti, A scrive, B cancella, grilletti cambiano pagina | si scrive una password del Wi-Fi col controller |
| J6 | **Le app, una per una**: File, Foto e Video, Posta, PDF, W0rd, Xc3l, Pr3z | per ognuna una prova nel simulatore che la attraversa tutta col solo controller |
| J7 | **Prova di sistema**: dall'accensione a ogni app e ritorno, solo col controller | prova verde nel simulatore e sulla scheda |

## L. Sette lingue: italiano, inglese, tedesco, francese, spagnolo, cinese, russo

Obiettivo: il sistema e ogni app in sette lingue, con caratteri, tastiere, date e numeri giusti per ognuna.

| Passo | Che cosa | Chiuso quando |
| --- | --- | --- |
| ✅ L1 | **Il modello** (2026-12-19; fatto così: `lang` resta 0 o 1, e il campo nuovo `Start::language`, in fondo, ha la lingua vera; nelle impostazioni si scelgono solo le lingue di `Lang::READY`): `Lang` con sette voci; alle app arriva il numero della lingua al posto di `english` (`Start.lang` c'è già: cambia il significato, quindi una versione nuova del contratto); impostazione salvata con le vecchie che restano valide | le app vecchie vedono ancora italiano o inglese |
| ✅ L2 | **Testi in tabelle** per lingua (2026-12-19: `rusty-ui/src/strings/`, un file per lingua) al posto delle coppie: un file per lingua, controllato da una prova (nessuna voce mancante, nessun segno che il carattere non ha) | stessa uscita di oggi in italiano e inglese |
| ✅ L3 | **Caratteri latini e cirillici** (2026-12-19: U+0100-017F e U+0400-045F, 432 glifi per misura; il resto del blocco cirillico, come Ґ, quando servirà) per l'interfaccia: Latin Extended-A, virgolette tedesche e francesi, cirillico (U+0400-04FF), nelle tre misure; indirizzi a 32 bit | ogni testo di tedesco, francese, spagnolo e russo si disegna senza U+FFFD |
| L4 | **Caratteri cinesi**: i circa 3.500 caratteri più usati (lista ufficiale da scegliere), dalla microSD in PSRAM solo quando la lingua è il cinese; stima da misurare: 1-1,5 MB per misura | tutte le voci cinesi si disegnano; avvio in cinese misurato |
| L5 | **Le traduzioni**: circa 360 voci per 5 lingue nuove, più giochi e nomi delle app. Bozza di Claude, poi **rilettura di una persona madrelingua** per lingua | 5 riletture fatte |
| L6 | **Spazio**: il tedesco è più lungo, il cinese più stretto. Una prova misura ogni testo nel suo posto, in ogni lingua | nessun testo tagliato, nelle foto delle sette lingue |
| L7 | **Tastiere**: QWERTZ con dieresi, AZERTY, spagnola con ñ, russa ЙЦУКЕН, cinese col pinyin (parola scritta in lettere, scelta fra i caratteri proposti; dizionario sulla microSD) | si scrive in ogni lingua; il pinyin propone i caratteri giusti per le 500 parole più comuni |
| L8 | **Date, ore, numeri**: giorni e mesi, primo giorno della settimana, virgola o punto, formato della data | prove per lingua |
| L9 | **Giochi**: testi in tabelle; il carattere Bangers è solo latino, per russo e cinese serve un carattere da fumetto con licenza libera, o Inter/Noto | i tre giochi nelle sette lingue |
| L10 | **Licenze**: un carattere cinese libero (per esempio Noto Sans SC, licenza OFL) va scritto in `THIRD-PARTY.md` | elenco aggiornato |

## N. Notizie RSS: l'app "Notizie"

Obiettivo: un lettore di notizie tutto nostro. Si aggiungono le fonti, si leggono i titoli con le immagini, si apre l'articolo,
si segna letto o da tenere. Funziona col dito e col controller, in sette lingue.

| Passo | Che cosa | Chiuso quando |
| --- | --- | --- |
| 🔶 N1 | **`rusty-web`, il client HTTP** (2026-12-19: fatto e provato sul PC contro un server finto e sul web vero; manca la prova dalla scheda e il passaggio della Posta) (tappa D1): GET su TLS 1.3, rinvii, risposte a pezzi (chunked), gzip (`miniz_oxide` c'è già), tempi massimi, limite di grandezza, `ETag` e `If-Modified-Since` per non riscaricare ciò che non è cambiato. La Posta passa a usarlo | prove contro un server finto sul PC; poi un sito vero dalla scheda |
| 🔶 N2 | **Lettore dei feed** in un crate `no_std` (2026-12-19: `rusty-feed`, provato su feed veri di YouTube, ANSA, BBC e The Verge; mancano feed rotti veri salvati come esempi: sono testi di altri, si scrivono a mano): RSS 2.0, Atom 1.0, RSS 1.0; date RFC 822 e RFC 3339; testo HTML nella descrizione (dalla Posta); immagini da `enclosure` e `media:thumbnail`; codifiche UTF-8 e ISO-8859-1 | prove su feed veri salvati come esempi, anche rotti |
| N3 | **Dove si tiene**: elenco delle fonti, articoli letti e salvati, in un file sulla microSD (exFAT); importa ed esporta OPML | si spegne e si riaccende senza perdere niente |
| N4 | **Disegno dell'app**: idea a parole, approvata, poi foto dal simulatore | Tiziano approva |
| N5 | **L'app**: fonti, elenco degli articoli con immagini (JPEG col decodificatore del chip; gli altri formati si saltano), lettura con `rusty-type`, aggiornamento a mano e all'apertura | si leggono 5 fonti vere sulla scheda |
| N6 | **Controller e lingue**: J e L applicati | prove J e L verdi |
| N7 | **Aggiornamento in sottofondo**: il sistema scarica le novità e la home mostra quante sono | misura dei consumi e della memoria |

## Y. YouTube: un'app nostra

Obiettivo: cercare, sfogliare e organizzare i video con un'interfaccia tutta nostra: iscrizioni, preferiti, playlist, "da
vedere dopo", cronologia.

**Le strade che usano i lettori di YouTube esistenti** (tecniche note e documentate):

- I canali si seguono coi **feed RSS pubblici di YouTube**, senza chiavi e senza quota:
  `youtube.com/feeds/videos.xml?channel_id=UC…`. La playlist `UULF` + l'ID senza `UC` dà solo i video lunghi, senza Shorts
  né dirette. È lo stesso lettore di feed dell'app Notizie (N2): un pezzo di codice per due app.
- Un video si conferma con **oEmbed** (`youtube.com/oembed`), pubblico: titolo, autore, miniatura.
- Le **miniature** sono JPEG (`i.ytimg.com/vi/ID/mqdefault.jpg`, 320×180): le apre il decodificatore JPEG del chip.
- **Gruppi di canali** (gaming, notizie, musica…), e una **playlist mista**: a giri dal più recente, al
  massimo 2 video per canale, così uno che pubblica tanto non copre gli altri.
- La **ricerca** legge i dati JSON nascosti nella pagina dei risultati (`ytInitialData`): funziona ma è la parte contro le
  condizioni d'uso, e cambia quando YouTube rifà la pagina.
- La **riproduzione** consentita è il lettore ufficiale incorporato (`youtube-nocookie.com/embed`) in una vista web: su un
  telefono o un tablet col browser si può, qui no.

Quindi l'app parte **senza account**: iscrizioni come feed, gruppi, preferiti, "dopo" e playlist nostre sulla microSD. L'account
Google (API) serve solo per cercare e per sincronizzare le playlist di YouTube.

**Due vie per cercare e guardare, da scegliere (decisione Y0 di Tiziano):**

- **Con l'API ufficiale (YouTube Data API v3)**: ricerca, dati dei video, miniature (JPEG), playlist, iscrizioni, "mi piace".
  Accesso con OAuth "per TV e dispositivi con input limitato": il tablet mostra un codice e un QR, si conferma dal telefono.
  - Il progetto Google Cloud e le sue chiavi li crea Tiziano, non Claude.
  - Le chiavi si scrivono sul tablet o in un file sulla microSD, e restano cifrate come le altre impostazioni ([ADR 0023](adr/0023-le-impostazioni-sulla-microsd-cifrate.md)).
  - Limite: l'API **non dà il video**, e il permesso d'uso chiede di riprodurlo col lettore di YouTube, che qui non può girare.
- **Leggendo le pagine di YouTube** (le anteprime a griglia, le "storyboard", o i flussi video): si vedrebbero anche le
  immagini del video, ma **va contro le condizioni d'uso di YouTube**. Per un sistema da proporre alle aziende è un rischio
  serio: va deciso consapevolmente, non di nascosto.

**Il video in sé**: il P4 ha un codificatore H.264 nel chip, ma per quanto risulta non un decodificatore. Riprodurre un video
vorrebbe dire decodificarlo in software: è da misurare (tappa F), e realisticamente si parla di risoluzioni basse. Una via
pulita: "guarda su" il telefono o la TV, con un QR o un invio dal tablet.

| Passo | Che cosa | Chiuso quando |
| --- | --- | --- |
| ✅ Y0 | **Scelta della via** (2026-12-19, Tiziano: si leggono le pagine e i dati interni di YouTube, come fanno NewPipe e Invidious, sapendo che è contro le condizioni d'uso; niente account Google né chiavi). Come si guarda il video resta da misurare (Y6) | Tiziano decide |
| 🔶 Y1a | **Senza account** (2026-12-19: `rusty-tube` cerca dalle richieste interne e legge i canali dai feed, provato dal PC; mancano gruppi, playlist mista, preferiti e "dopo" sulla microSD, e la prova dalla scheda): iscrizioni dai feed dei canali (N2), gruppi, playlist mista, oEmbed, miniature, preferiti e "dopo" sulla microSD | si seguono 20 canali veri sulla scheda, senza chiavi |
| Y1 | **Verifiche prima del codice**: condizioni d'uso dell'API, scope permessi col codice da telefono, costi della quota (oggi 10.000 unità al giorno, una ricerca ne costa 100: da ricontrollare sulla documentazione) | pagina di verifica con le fonti |
| Y2 | **Accesso**: codice e QR, gettoni salvati cifrati, rinnovo automatico, uscita | si entra e si esce dalla scheda |
| Y3 | **Client dell'API** su `rusty-web` (N1): ricerca, video, canali, playlist, iscrizioni; risposte JSON lette a flusso; cache sulla microSD per risparmiare quota | prove con risposte salvate |
| Y4 | **Disegno dell'app**, idea a parole approvata, poi foto | Tiziano approva |
| Y5 | **L'app**: home con le iscrizioni, ricerca, pagina del video (miniatura grande, titolo, canale, descrizione), playlist (vedere, creare, aggiungere), preferiti e "dopo" anche senza account, cronologia locale | tutto sulla scheda col controller |
| Y6 | **Guardare**: la via scelta in Y0 | misura di quadri al secondo, o invio funzionante |
| Y7 | **Lingue e controller**: J e L | prove verdi |

## H. Home Assistant: la casa dal tablet

**Da dove si parte (verificato il 2026-12-19 sulla rete di Tiziano):** il server di casa risponde in rete locale, in HTTP
semplice (senza TLS), con l'accesso "Home Assistant Local" (nome utente e password). Le API senza accesso rispondono 401,
come devono. La suite `house.suite` esiste e dice "Manca il dialogo col server di casa". L'indirizzo del server non va nel
repository.

Come parla Home Assistant (API documentate e pubbliche):
- **Accesso**: il flusso di login (`/auth/login_flow`, poi `/auth/token`) dà un *refresh token* che dura; con quello si
  chiedono i token brevi. Nome utente e password li scrive Tiziano sulla tastiera del tablet, una volta sola; sulla microSD
  resta solo il refresh token, mai la password. In alternativa, un token a lunga durata creato da Tiziano nel suo profilo.
- **Dati e comandi**: la WebSocket `/api/websocket`: `get_states` per lo stato di tutto, `subscribe_events` per i
  cambiamenti in tempo reale, `call_service` per accendere, spegnere, regolare. La REST `/api/` per le cose semplici.
- **Trovare il server**: annuncio mDNS `_home-assistant._tcp` nella rete; se non arriva, l'indirizzo scritto a mano.
- **Immagini delle telecamere**: `/api/camera_proxy/…` dà JPEG, che apre il decodificatore del chip.

| Passo | Che cosa | Chiuso quando |
| --- | --- | --- |
| H1 ✅ | **WebSocket** sopra `rusty-web` (N1), fatto il 2026-12-20 in `crates/rusty-web/src/ws.rs`: handshake, cornici, ping, senza TLS in rete locale e con TLS fuori | prove contro un server finto sul PC |
| H2 | **Trovare il server** con mDNS, o indirizzo a mano nelle impostazioni | la scheda trova il server di casa da sola |
| H3 🔶 | **Accesso**: flusso di login dalla tastiera del tablet, refresh token nella memoria della scheda, rinnovo da solo, "esci" che lo cancella | si entra una volta e alla riaccensione si è ancora dentro |
| H4 ✅ | **Disegno dell'app**, approvato a parole prima del codice: stanze, preferiti, schede per tipo (luci, prese, clima, tapparelle, sensori, telecamere, scene) | Tiziano approva |
| H5 🔶 | **Stato in tempo reale** e **comandi**: tocco o controller, risposta in meno di 300 ms sulla rete di casa | luci e prese vere accese e spente dal tablet |
| H6 | **Telecamere** in JPEG, **grafici** dei sensori dalla cronologia | un'immagine e un grafico veri |
| H7 | **Lingue e controller**: J e L | prove verdi |

H3 e H5 sono fatti e provati sul tablet con una casa finta (2026-12-21): manca la prova con la casa vera.

## Ordine e dipendenze

1. **J1** (idea del fuoco) e **L1-L3** (modello, tabelle, caratteri latini e cirillici): fondamenta, si fanno insieme.
2. **J2-J5** e **L5-L8**: fuoco comune, impostazioni, tastiera; traduzioni, tastiere, formati.
3. **N1** (HTTP), che serve a N, Y e H; intanto **Y0-Y1** (decisione e verifiche).
4. **N2-N6**: l'app Notizie.
5. **L4** (cinese) e **J6-J7** (tutte le app).
6. **H1-H7**: Home Assistant, subito dopo N1 se Tiziano lo vuole prima.
7. **Y2-Y7**: YouTube.

## Decisioni aperte di Tiziano

- [ ] J1: come si vede il controllo scelto (idea da approvare).
- [ ] L5: chi rilegge le traduzioni, una persona per lingua.
- [ ] L4: quanti caratteri cinesi (3.500 o di più).
- [ ] Y0: API ufficiale o pagine di YouTube; e dove si guarda il video.
- [x] H3: accesso con nome utente e password dal tablet, e refresh token (2026-12-20).
- [ ] H: prima o dopo Notizie.
