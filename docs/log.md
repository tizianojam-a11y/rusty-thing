# Diario di sviluppo

La storia del progetto, giorno per giorno, dalla più recente. Ogni voce dice che cosa è cambiato, che cosa è stato misurato e che cosa
resta da provare. I numeri completi sono in [bench/bench.md](bench/bench.md), le scelte negli [ADR](adr/), lo stato d'insieme nel
[piano](piano.md).

"Provato nel simulatore" vuol dire sul PC, con un dito guidato dal programma; "sulla scheda" o "sul tablet" vuol dire sull'hardware vero.

## 2026-12-24: il sistema di nuovo dentro la RAM che il programma d'avvio carica

- Passando la pila del suono da 3 a 4 KB (voce sotto) la RAM interna caricata finiva a `0x4FFA01BC`, 444 byte oltre `0x4FFA0000`, dove comincia il programma d'avvio. `tools/sdimage.py` l'ha fermata prima di scrivere: sul tablet non è andato niente. Il controllo era stato fatto prima di cambiare la pila, non dopo: errore mio.
- La pila delle cuffie passa da 8 a 7 KB: il calcolo ne conta 5008, ne avanzano 1136. Il sistema torna a finire 580 byte sotto il limite, la pila principale torna a 57 860.

## 2026-12-23: le cuffie nel sistema normale, collegate alla pagina Suono

Dopo la prova con le EarPods, lo sviluppatore ha detto di metterle nel sistema di tutti i giorni.

- **Sempre dentro**: `cuffie` è ora la feature predefinita di `fw/system` (`default = ["cuffie"]`). Lo stesso comando di
  sempre (`--features usb-boot,cast`) le comprende; senza: `--no-default-features`.
- **La pagina Suono non sapeva delle cuffie.** Le funzioni c'erano in `volume.rs`, ma il task delle cuffie non le chiamava:
  il compilatore lo diceva (tre funzioni mai usate). Ora, appena preparate, le cuffie si annunciano (`cuffie::announce`):
  nome, uscita, microfono, volume e guadagno in percentuale della loro scala (`rusty_uac::scale`). Il gestore
  dell'endpoint 0 (`manage`) prende il volume e il guadagno chiesti dalla pagina e rimanda alla pagina i livelli nuovi,
  anche quando cambiano con i tasti. Il registro scrive una riga "nella pagina Suono" con nome e livelli.
- **Un muto solo**: il tasto del muto delle cuffie cambia il muto del sistema (quello che si salva e che la pagina mostra),
  e il task delle cuffie lo mette sulle cuffie. Prima il tasto aveva un muto suo, che la pagina non vedeva.
- **Pila del suono da 3 a 4 KB.** Con le cuffie `tools/stacks.py` conta 2288 byte, con una ricorsione che non sa misurare,
  e sulla scheda ne restavano liberi 196 su 3072: troppo poco per il sistema di tutti i giorni. Ora avanzano 784 byte nel
  calcolo; la RAM interna per le app scende di 1 KB (pila principale 56 836 byte).
- Pila delle cuffie: 5008 byte su 8192 nel calcolo (4768 prima di questa voce).
- **Non ancora provato sul tablet**: la pagina con le cuffie collegate, il volume dalla pagina, il muto dal tasto.

## 2026-12-23: video, il suono comincia col primo quadro; il microfono delle cuffie e le soste della microSD

Sul tablet, col microfono del tablet: il microfono non perde niente (200 blocchi al secondo, 0 persi), ma il video aveva 10,4 s di
suono su 11,7 di immagini, e il suono era avanti. La camera scatta appena si preme, l'app intanto apriva il file e solo dopo
accendeva il microfono, buttando ciò che aveva sentito: i quadri in fila restavano senza suono. Ora (`apps/src/foto/src/capture.rs`)
il microfono si accende per primo; al primo quadro si tiene il suono dall'istante dello scatto (silenzio davanti se il microfono
non c'era ancora); se il microfono tace il suono si allunga di silenzio fino al tempo vero; in fondo si taglia ciò che va oltre
l'ultimo quadro. Misurato: 10,71 s di suono su 10,70; 37,25 su 37,20. Senza l'ora (acceso senza rete) il nome è "senza data"
invece dei millisecondi dall'accensione.

Nuove righe nel registro: le scritture oltre 150 ms (scatto, KB, posizione), apertura del file, e i campioni del microfono persi
perché l'app non li prendeva. Trovato:

- La microSD a volte si ferma circa 2 s su uno dei primi scatti (1992 ms e 1879 ms, 2 riprese su 4; nelle altre al più 152 ms). La
  coda del microfono tiene 2 s: al limite, e il suono gracchia. Da fare: coda più lunga e capire la sosta (forse la ricerca dello
  spazio libero), o il riscaldamento della scheda prima di girare.
- Col microfono delle cuffie, nel video arrivavano 44 075 campioni al secondo invece di 48 000, e i buchi diventavano silenzio
  (1844 ms su 24,9 s). Le EarPods sanno 44,1 e 48 kHz (richiesta RANGE nuova, `setup::rate_range`), e nella prova `cuffie-test`
  ne mandano 48 000 al secondo: la differenza col video è ancora da capire.
- La pila del task del suono ha 196 byte liberi: da guardare.

Prove: rusty-uac 16 (con la nuova RANGE), foto 5.

## 2026-12-23: video, suono a tempo e riproduzione che si muove; pagina Impostazioni → Suono

Prima i dati grezzi: la prova nuova `scarica` (feature del sistema) manda nel registro, in base64, i due video più recenti
della microSD, e `tools/videodump.py` li rimette in file sul PC (442 KB/s; se il PC perde righe si rifà e si uniscono i
registri, il CRC-32 dice se il file è intero). Nessun nome di file nel registro.

- **Il suono si accorciava.** Nel video A mancava 1 s di suono su 11,6 s: i campioni persi sparivano senza dirlo, e il
  suono finiva prima delle immagini. Adesso `mic::take` dà al loro posto altrettanti zeri (fino a 10 s), e lo stesso fa il
  task del suono se l'anello del DMA gira a vuoto. Con la prova `gira-test`: **suono 15 195-15 365 ms su 15 299-15 399 ms**
  di video, in sei riprese.
- **Il lettore faceva ripartire il suono a ogni lettura.** Dopo aver messo i campioni sul nastro guardava quanto restava
  con il numero di prima: il suono sembrava 0,25 s avanti e ripartiva. **3363 ripartenze in 15 s** (e ognuna una lettura in
  coda davanti ai quadri), adesso **0-1**; il nastro resta vuoto una volta, la lettura più lenta 28-44 ms. Si legge di nuovo
  sotto mezzo secondo di nastro, non più sotto un quarto.
- **La riproduzione restava ferma sul primo quadro.** Dopo la ripresa all'app restano 4,7 MB liberi su 11, ma non un pezzo
  per la seconda memoria del quadro (1288 × 728): `Memory`, e il quadro si buttava, sempre (2867 su 2868). Adesso con una
  memoria sola si scioglie in quella a schermo appena il PPA l'ha copiata: **257 quadri mostrati, 5 saltati**, 8,7 ms a
  quadro.
- La ripresa scrive nel registro quanto suono ha e la scrittura più lenta dei primi 30 scatti (50-524 ms: la microSD,
  appena acceso, a volte si ferma mezzo secondo; i quadri aspettano in coda, nessuno perso).
- **Impostazioni → Suono** (`rusty_ui::sound`): uscita (cassa o cuffie USB col nome), volume col muto, microfono (quale
  ascolta, guadagno, barra del livello dal vivo: acceso solo finché la pagina è aperta), suoni di sistema. Tre icone nuove
  (cuffie, microfono, campanello). Volume, muto e guadagno del tablet vanno nel codec e nelle impostazioni salvate.
  Da fare: le cuffie non dicono ancora alla pagina che ci sono, né ne prendono volume e guadagno.

## 2026-12-23: cuffie staccate e riattaccate senza riavviare

- **Il difetto**: dopo una ripresa video con le cuffie, lo sviluppatore le ha staccate e ha registrato col microfono
  del tablet. Il task non l'ha saputo: ha chiesto il microfono alle cuffie che non c'erano **323 volte**, ogni 10 ms
  (sempre `Timeout`), il flusso verso di loro si è fermato, e riattaccandole non è successo niente. Serviva riavviare.
- **La causa**, letta in `embassy-usb-synopsys-otg` 0.5.0 (`host.rs`): lo stacco arriva ai canali (`EV_DISCONNECT`)
  solo da `wait_for_device_event`, e il task, mentre le cuffie lavoravano, guardava soltanto i loro canali.
- **La correzione**: `cuffie::watch` guarda la porta insieme ad `attach` (`select`): allo stacco si lascia tutto, e un
  dispositivo nuovo si prende subito. Il microfono che non si accende si riprova al più 3 volte, una al secondo, poi
  ascolta quello del tablet; al primo errore il registro scrive i registri grezzi del controllore (code, quadro, porta,
  canali accesi).
- **La prova `cuffie-test`** (feature nuova): il microfono si accende e si spegne da solo 30 volte, 2 s e 2 s, e ogni
  sessione dice i suoi pacchetti. Sul tablet: **29 accensioni su 29, in circa 2 ms l'una; 1984-1994 pacchetti a sessione,
  al più 1 errore**. Stacco con il microfono acceso: subito "staccato"; riattacco: cuffie riconosciute e preparate da capo,
  suono sentito dallo sviluppatore, la prova riparte.
- Intanto, per la pagina Suono: le regolazioni del suono nelle impostazioni salvate (`rusty_settings::Sound`, 10 prove),
  la scala in percentuale del volume UAC (`rusty_uac::scale`), volume del DAC e guadagno del microfono scritti dal task
  principale (`volume::apply`), interruttore dei suoni di sistema. La pagina ancora no.

## 2026-12-23: prima prova delle cuffie sul tablet, con le EarPods USB-C

- **Funzionano al primo colpo**, dopo una correzione fatta prima di installare. Uscita, microfono e tasti, collegate
  direttamente alla seconda USB-C; tablet alimentato dal PC su una porta USB-A.
- **La correzione: la pila del task `cuffie`.** Il calcolo di `tools/stacks.py` dava **21 712 byte su 12 288**. La future del
  driver (circa 10 KB, con 7 KB di buffer dei pacchetti) stava due volte sulla pila: in `serve` e copiata in `run`. Ora
  i buffer stanno in PSRAM (`cuffie::Work`, nella memoria che il task riceve già) e `run` prende la future già fissata:
  **4768 byte**, e la pila scende a 8 KB. Sulla scheda ne restano liberi 3208. Così il sistema con le cuffie torna anche
  nella RAM interna: prima la superava di 3260 byte e `sdimage.py` lo rifiutava.
- **Enumerazione**: 05ac:110b "Apple, Inc." "EarPods", **piena velocità** (12 Mbit/s), endpoint 0 da 64 byte, 3
  configurazioni. Uscita UAC2 "cuffie col microfono" (0x0402), interfaccia 1 alternativa 2, stereo a 16 bit, 192 byte
  sincroni ogni 1000 µs, nessun ritorno: come la prova ricostruita in `rusty-uac`. Frequenza riletta: 48000 Hz.
- **Il dubbio sul periodo è sciolto** per la piena velocità: **1000 pacchetti al secondo**, 48,000 quadri l'uno, 47 998 quadri
  al secondo contati con l'orologio del sistema. Ad alta velocità resta da provare.
- **Ascolto**: suono pulito, detto dallo sviluppatore. In 3 minuti con suoni di sistema, musica e un video di YouTube: **0
  quadri tolti, 0 persi**. Quando un suono finisce e il tubo si vuota, 5-10 quadri ripetuti ogni 10 s: è previsto.
- **Costo del task**: circa 2100 risvegli al secondo, **2,8-3,6 per cento di un core** a riposo o coi suoni di sistema,
  **5,8-6,1 per cento** mentre gira un video di YouTube. I risvegli restano uguali, ogni giro costa di più. Da capire se pesano
  la PSRAM condivisa col video o i buffer ora in PSRAM.
- **Volume**: all'arrivo −8,0 dB (da −60 a 0), lasciato com'è. Microfono a +29 dB (da −3 a +32). Descrittore dei tasti:
  interfaccia HID 3, pagina Consumer, play, volume su e giù e comando vocale, un bit ciascuno. L'interfaccia 4 è di Apple
  e non ha tasti. **Volume su e giù funzionano**: un passo di 3,7 dB a pressione (rapporti 01 02 00 e 01 04 00). Il tasto
  centrale nel registro non è ancora arrivato.
- **Microfono delle cuffie col Registratore**: **1000 pacchetti e 47 998 campioni al secondo, 0 vuoti, 0 errori, 0 persi**,
  picco della voce 10 919. Registrazioni pulite. Col microfono del tablet, invece, c'era rumore di fondo. All'accensione il
  microfono del tablet parte per un attimo prima che lo prendano le cuffie, ma non dà blocchi.
- **Il registro senza riavviare**: aprire la USB-Serial/JTAG con DTR e RTS spenti non fa ripartire il chip. Così si
  legge il registro a sistema acceso.
- **Corrente**: dalla porta USB-C del portatile, attraverso la dock, il tablet non si accendeva e i dati non passavano;
  dalla porta USB-A sì.
- Da fare: la pagina Impostazioni → Suono (uscita, volume, microfono, livello dal vivo), da descrivere e approvare
  prima. Il tasto centrale. Le registrazioni che non si aprono da Sfoglia. Le cuffie ad alta velocità.

## 2026-12-23: cuffie USB-C col microfono, pronte per la prima prova

- **La seconda USB-C è la USB 2.0 ad alta velocità del P4**: lo dice lo schema della Guition ("High speed USB", pin
  ESP_USB_P/N), letto la sera stessa ([hardware.md](hardware.md#le-due-usb-c)). Il VBUS delle due porte è la stessa linea a 5 V:
  con la scheda alimentata dal PC le cuffie hanno corrente. La porta esterna resta la USB-Serial/JTAG del log.
- **Controllato nel driver**: forza il modo host, accende il PHY ad alta velocità, mette le resistenze verso massa su D+ e
  D−, dà corrente alla porta; con cuffie a piena velocità (le più comuni) imposta il quadro da 1 ms. La FIFO dei
  trasferimenti periodici è di 224 parole (896 byte): un pacchetto a 48 kHz stereo 16 bit ne usa 196.
- **esp-hal ha già il driver host** per quella porta (`usb::otg::embassy_usb_host`, sopra `embassy-usb-synopsys-otg`),
  con i trasferimenti isocroni. Gli serve un orologio `embassy-time`: ora c'è, sopra `rusty_rt`, in `cuffie.rs`.
- **`crates/rusty-uac`**, nuovo, senza hardware: dalle richieste SETUP alla scelta dell'uscita audio (UAC1 e UAC2:
  terminali, unità del volume, orologio, impostazione alternativa stereo a 16 bit a 48 kHz, endpoint del ritorno), il
  passo dei pacchetti col ritorno delle cuffie asincrone (10.14 e 16.16) e la conversione a 24 e 32 bit. Costanti e campi
  controllati sulle intestazioni del kernel Linux (`ch9.h`, `audio.h`, `audio-v2.h`). 9 prove sul PC, con due
  configurazioni costruite a mano (cuffie UAC1 col microfono, cuffie UAC2 asincrone).
- **Il task `cuffie`** (feature `cuffie`, non ancora nel sistema normale): guarda la porta, enumera, scrive nel log
  produttore, prodotto e cosa ha capito, toglie il muto senza toccare il volume, chiede 48 kHz e manda il suono di
  sistema. Il suono passa da un tubo in PSRAM con 15 ms di anticipo; mentre le cuffie suonano la cassa tace. Ogni 10 s
  il log dice pacchetti e quadri al secondo, silenzi, quadri tolti o ripetuti e ritorni.
- **Un dubbio del driver**: confronta il periodo in quadri con il contatore del controllore, che ad alta velocità conta
  i microquadri. Il periodo gli si dà già convertito; i pacchetti al secondo nel log diranno se è giusto.
- **Cuffie Apple** (quelle della prima prova): EarPods USB-C 05ac:110b e adattatore 05ac:110a hanno la stessa
  configurazione 1, letta da due `lsusb -v` pubblici su linux-hardware.org. UAC2 a piena velocità, tre configurazioni (la
  2 e la 3 sono UAC3: si usa la 1), uscita "cuffie col microfono" (0x0402), volume prima di un mixer, orologio 9
  programmabile, 16 bit stereo in pacchetti sincroni da 192 byte, nessun ritorno. Ricostruita come prova in `rusty-uac`:
  la sceglie giusta (10 prove su 10). Il volume dell'hardware non si tocca: se all'inizio è al minimo, lo dirà il log.
- **Anche il microfono delle cuffie**: `rusty_uac::microphone` trova il flusso che va verso l'USB (un'uscita di tipo
  streaming, con la catena all'indietro fino al microfono e alla sua unità del volume), `unpack` lo porta a mono 16 bit.
  Nelle Apple: interfaccia 2, mono a 16 bit, pacchetti sincroni da 96 byte, orologio 10, unità 5. Nel task `cuffie` un
  terzo pezzo aspetta che un'app voglia ascoltare (il Registratore), accende il flusso, e i campioni passano da un tubo
  di 4 KB al task del suono, che resta l'unico a scrivere nella coda del microfono; intanto quello del tablet tace.
  Quando l'app smette, impostazione 0. 12 prove sul PC su `rusty-uac`; le due versioni del sistema compilano pulite.
- **Volume e tasti.** Il sistema non ha un volume generale (ogni app dà il volume ai suoi suoni): con le cuffie conta
  il loro volume dell'hardware. Si lascia com'è, ma se all'arrivo è al minimo va a metà della scala. I tasti delle cuffie
  arrivano da un'interfaccia HID: `rusty_uac::hid` la trova, legge il suo descrittore dei rapporti (HID 1.11, tasti della
  pagina Consumer a bit o a elenco, con o senza numero di rapporto) e dice volume su, giù, muto e play. Su e giù spostano
  il volume di un sedicesimo della scala, muto lo inverte, play per ora va solo nel registro. I tasti si leggono ogni
  16 ms invece che a ogni quadro: 16 volte meno interruzioni. Il registro scrive i descrittori dei rapporti, così con le
  Apple vere si vede subito come sono fatti.
- **Ognuno se c'è**: uscita, microfono e tasti partono solo se il dispositivo li ha. Un microfono USB senza uscita ora si
  usa; cuffie senza microfono o senza tasti vanno lo stesso. Un solo pezzo parla con l'endpoint 0 dopo l'avvio (volume,
  muto, microfono acceso e spento), così due richieste non si incrociano.
- **Il costo si misura**: ogni 10 s il registro dice quante volte il task si è svegliato e quanti microsecondi ha usato.
  Il driver di esp-hal non usa il DMA del controllore USB: ogni pacchetto passa dalla FIFO col processore. Sono 192 byte
  al millisecondo in uscita e 96 in entrata, e per conversioni così piccole le istruzioni vettoriali non servono. Prima
  si guarda il numero.
  15 prove sul PC su `rusty-uac`.
- Da provare: tutto sulla scheda. Un rischio solo: la corrente. Dal PC la scheda era già al limite (vedi
  [hardware.md](hardware.md#guasti)); le cuffie aggiungono qualche decina di mA. Nella prova: porta USB 3 del PC e luce bassa.
  Un hub in mezzo non va: il driver non parla con gli hub.

## 2026-12-23: la camera registra tutti i quadri a qualità piena, provato da un dito finto

- **La prova automatica** (`gira-test`): un dito finto apre Video, tocca il tasto rosso, dopo 15 s lo ritocca, apre il video
  dalla galleria, lo guarda e ne esce; due volte, poi chiude l'app. Nel log i quadri registrati, la qualità, i quadri
  ripetuti nel file e quelli mostrati dal lettore. I due video restano nella galleria.
- **Dove andava il tempo**: in registrazione la microSD mandava i dati a 3,5 MB/s, al banco senza camera a 9 (contatori
  nuovi in `esp-hal::sdmmc`, dati e attesa della scheda separati). Non era la catena dei descrittori DMA (con 64 invece
  di 4 identico). Il banco con la camera: accesa 7,4 MB/s, che comprime 6,7. Il resto lo prendeva lo schermo: mentre si
  gira il punto rosso pulsa, e l'app segnava come cambiato tutto lo schermo a ogni giro, 1,2 MB di sfondo letti e
  riscritti 30 volte al secondo nella stessa PSRAM da cui la microSD prende i quadri. Ora rifà solo la testata, e la riga
  sotto il mirino una volta al secondo.
- **Scritture più lunghe** (`rusty-sd`, `rusty-net::turns`): i pezzi da 256 KB valevano solo se la radio dormiva da 100 ms,
  ma si sveglia ogni 100 ms circa per il router; ora per le scritture basta che dorma in quel momento (le letture come
  prima). Al banco 8,0 → 9,1 MB/s.
- **Risultato sul tablet**: con poca luce la camera dà un quadro ogni 58 ms; li registra tutti (254), a qualità 72 per
  tutta la ripresa (206 KB l'uno), e il lettore li mostra tutti. Prima: 10,6 quadri al secondo, poi 16 ma con la qualità
  giù fino a 40. Subito dopo l'avvio la microSD va piano per una ventina di MB e la qualità a volte scende.
- **Da fare**: con molta luce la camera dà 30 quadri al secondo, che a qualità piena sono 6 MB/s; lì la qualità scenderà.
  Capire se il "gracchiare" è nel suono o nell'immagine.

## 2026-12-22: i video della camera scritti a blocchi interi, con la coda più lunga e la qualità che segue la scheda

- **Misurato prima di correggere** (app `carico` con `BANCO`: file da 8 MB a pezzi come quelli della camera, poi tolti). La
  microSD da sola scrive quadri da 200 KB a 7,1 MB/s se sono a misura di blocco, 5,8 con 2 byte in più, 5,2 col suono in
  mezzo: alla camera ne servono 3,4 a 17 quadri al secondo. La radio Wi-Fi, che divide il controller con la microSD, si è presa
  2 ms su 49 MB (`Tally::radio`, nuovo): non è lei. Rallentano invece i primi ~20 MB dopo l'avvio, qualunque forma abbiano:
  2,7-3,7 MB/s e una scrittura ferma fino a mezzo secondo, mentre la scheda fa pulizia; cambiando l'ordine delle prove lo
  stesso pezzo da 256 KB va a 3,7 o a 8 MB/s.
- **Blocchi interi** (`foto::avi`): dopo ogni quadro e ogni pezzo di suono un pezzo `JUNK`, che il formato prevede e i lettori
  saltano, porta il prossimo a un multiplo di 512 byte. Ogni scrittura va dritta dalla memoria dell'app alla scheda, senza
  passaggio e senza l'ultimo blocco a metà. Costa meno di 512 byte a quadro.
- **Coda più lunga**: da 6 a 16 memorie da 256 KB, se la memoria libera lo consente: quasi un secondo a 17 quadri al secondo.
- **La qualità segue la scheda** (`capture::pace`): se aspetta più di metà della coda il JPEG scende di 4, mai sotto 40; con
  la coda vuota risale di 1 fino a 72. Il log del video dice ora la scrittura più lenta e la qualità più bassa usata.
- Provato sul PC (test di `foto` e il simulatore `foto_video`, che legge il video col riempitivo, suono compreso).
- **Da fare**: provarlo sul tablet con una registrazione vera, guardando i quadri ripetuti nell'indice; poi il tasto di
  registrazione che risponde poco mentre si gira, e capire se il "gracchiare" è nel suono o nell'immagine.

## 2026-12-22: il PDF non si chiude più ingrandendo, le cadute restano sulla microSD, i video si scrivono più in fretta

- **PDF**: ingrandendo si chiudeva per memoria finita, in due punti, visti nel log del tablet. Le tessere (i pezzi di pagina
  già disegnati) contavano su 14 MB, ma il programma letto dalla microSD ne prende 3,3 dei 12 delle app: ora prendono la memoria
  libera col documento aperto meno 3 MB per disegnare, fino a 6 MB (sul tablet 5 MB su 8,1 liberi). Poi un'immagine dentro la
  pagina chiedeva 1,1 MB senza guardare se c'erano (`rusty-pdf`, `Shrink::new`): ora se non ci sono quell'immagine non si
  disegna e l'app resta aperta. Provato sul tablet dall'utente: non si chiude più.
- **Le cadute sulla microSD** (`fw/system/src/falls.rs`): lontano dal PC il motivo di un riavvio si perdeva. Ora dopo una caduta,
  o un riavvio che nessuno ha chiesto (calo di tensione, watchdog), si aggiunge una riga a `rusty-thing/cadute.txt`, e a ogni
  avvio il log mostra le ultime tre. La prima versione, dentro `storage::run`, ha finito la pila del task (16 KB) e il tablet è
  ripartito tre volte: ora è fuori riga, e la pila libera è quella di prima.
- **Home Assistant**: lo spostamento di un'entità senza nome suo il server lo rifiuta ("An entity without a name of its own
  cannot have an area of its own", `homeassistant/helpers/entity_registry.py`): è l'entità principale del suo dispositivo, e
  sta dove sta lui. Ora "Cambia area" su di lei sposta il dispositivo, come la pagina web; si riconosce perché nel registro non
  ha `en`. Provato sul tablet dall'utente: funziona. Il motivo di un rifiuto ora va nel log.
- **Video della camera**: scattavano per colpa della registrazione, non del lettore. I file avevano 193 quadri ripetuti su 247:
  scrivere un quadro (206 KB) sulla microSD costava 248 ms, e la camera intanto ne dava uno ogni 59 ms. I quadri cominciano
  a indirizzi non multipli di 4, e il DMA della microSD non li legge da lì: passavano da un passaggio di 4 KB, 8 blocchi per
  richiesta. Ora il passaggio è di 64 KB in PSRAM (`rusty-sd`): 93 ms a quadro, e in un video di 14 s 154 quadri veri invece
  di circa 60 (da 4 a 10,6 al secondo). Le app hanno 63 KB di PSRAM in meno, la RAM interna 4 KB in più.
- **Da fare**: la microSD scrive ancora a 2 MB/s (16 MB in 555 richieste dritte, 17 dal passaggio in 401), contro i 7,5 di
  una scrittura lunga; servono richieste più grandi. Con questa luce la camera dà 17 quadri al secondo. Il tasto di
  registrazione risponde poco mentre si gira.

## 2026-12-22: Home Assistant sposta le cose fra le aree; Foto non si chiude più ingrandendo

- **Home Assistant: le aree si cambiano dal tablet** (`rusty-house::model`, app `house`). Dentro un dispositivo il primo
  riquadro è la sua area, "Cambia area": si apre la griglia delle aree, con quella di adesso accesa, e "Senza area". Nella
  scheda di un'entità c'è la riga "Area": per un'entità con un dispositivo la prima scelta è "Come il dispositivo", al posto
  di "Senza area", perché per Home Assistant sono la stessa cosa. Comandi `config/device_registry/update` e
  `config/entity_registry/update` col campo `area_id`, letti nel codice del server; li accetta solo un amministratore, e
  l'app lo dice in chiaro. La casa si aggiorna al sì del server. Aggiungere dispositivi nuovi: no, deciso così.
- **Foto si chiudeva ingrandendo una foto grande.** Con lo zoom la foto si ricaricava fino a 4096 × 4096 punti: una da 12
  megapixel di un telefono sono 24 MB, il doppio se va girata, e l'app ne ha 11. La memoria finiva e l'app con lei. Ora la
  misura la sceglie la memoria che resta (`rusty_sdk::memory`): il file intero, 4 byte a punto e un MB di margine. Le foto
  della camera si ingrandiscono ancora intere; mentre si è ingranditi le vicine si lasciano, e si riprendono dopo.
- **Da capire sul tablet**: il PDF che si chiude ingrandendo (codice diverso, a riquadri con un tetto di memoria) e i video
  della camera che si incastrano. Nuova riga del registro all'apertura di un video: quanti quadri l'indice ripete (la camera
  ne ha persi) e quanto pesano. Il formato dei JPEG della camera è escluso: la loro intestazione, rifatta identica sul PC, il
  controllo del chip la accetta.
- Provato sul PC: il robot sposta un dispositivo e poi una sua entità, e il server finto riceve i due comandi giusti; prove
  di `rusty-house`, `house`, `foto` e del simulatore. Non ancora sul tablet, che non era collegato.

## 2026-12-21: le registrazioni del tablet a 30 quadri al secondo

- **Da 4 a 30 quadri al secondo.** Stesso file, 1288×728 in MJPEG con l'audio, 18 s: il lettore di prima mostrava 70 quadri su 540,
  questo 540 su 540. Coi comandi in vista, una pausa e un salto: 615 mostrati, nessuno saltato.
- **I quadri non passano più dalla CPU** (`apps/src/foto/src/reel.rs`): li scioglie il chip JPEG in 12 ms, li rimpicciolisce il PPA,
  e intanto la microSD legge il prossimo. Prima il rimpicciolimento lo faceva la CPU.
- **Sistema**: `call::VIDEO` accetta anche quadri in RGB565 (`video::POINTS`), e quelli li può rimpicciolire. Il contratto delle app
  sale alla versione 15. Nella SDK c'è `jpeg::Sheet`, un'immagine intera sciolta dal chip in un colpo, da riusare.
- **Comandi**: gli stessi dei film, disegnati sopra il quadro del PPA.
- **Cambia un poco l'inquadratura**: il PPA va a sedicesimi, così il video riempie la larghezza dello schermo e perde 14 punti su
  1288 per lato. La copertina, che non passa di lì, è intera.
- **Una misura sbagliata, corretta**: il primo file di prova era in un 4:2:2 scritto in un modo raro, che il chip non legge. Un file così
  si vede ancora a 2 quadri al secondo, sciolto dal programma; la camera del tablet scrive 4:2:0.
- **Da capire**: in un giro su otto un quadro ci ha messo 0,2 s invece di 12 ms, e se ne sono persi 5. Non è più successo, nemmeno
  cercandolo.
- Provato con un file fatto sul PC nel formato della camera; non ancora con una registrazione vera.

## 2026-12-21: i film della microSD

- **L'app Video apre i film** `.mp4`, `.m4v` e `.mov` in H.264 (CABAC, fino al profilo High) col lettore di YouTube, che adesso è
  uno solo (`rusty-play`). Da Sfoglia si aprono toccandoli; anche le foto JPEG, nell'app Foto. In galleria i film hanno la loro
  copertina.
- **A 360p e 25 quadri al secondo**, sulla scheda: il primo quadro dopo 0,33 s, dopo un salto 0,3 s, suono a posto. Persi 17
  quadri su 472 in 18 s, quasi tutti nei primi 4. A 30 quadri al secondo se ne perdono 67 su 546.
- **Coi comandi in vista** i quadri escono anche nel mezzo di una decodifica (`stage::dressing`): in un giro con comandi, pausa e
  salto si perdono 14 quadri su 383, prima 151 su 593. Disegnarli costa 11 ms a quadro, prima 17.
- **A 854×480 si apre ma non è fluido**: 227 quadri mostrati su 448. I punti sono 1,8 volte quelli del 360p e le sole immagini di
  riferimento riempiono i due core: le altre si saltano.
- **Memoria**: i fondi delle schermate (2,7 MB) si fanno quando servono e si lasciano a un film che si apre; se non basta vanno via
  anche le miniature. Le differenze dei vettori (`mvd`) stanno in due file di macroblocchi invece che in ogni quadro: 100 KB in meno
  a quadro, a 854×480.
- **Errori trovati e corretti**: con poca memoria il lettore aspettava quattro quadri pronti quando ce ne stanno due, e non partiva
  mai; il sistema scartava un tocco a ogni quadro mandato a schermo, e nelle app lente se ne perdevano di interi; la pila del
  sistema traboccava passando un file da un'app a un'altra; il triangolo del tasto play non si era mai visto.
- **Non si aprono, e l'app lo dice**: film più grandi di 854×480, a frammenti, o in H.264 semplice (CAVLC). I video girati di
  lato col telefono non si raddrizzano.
- **Ancora lente le registrazioni del tablet** (AVI in MJPEG): accelerate lo stesso giorno, qui sopra.
- Provato con filmati fatti apposta, e nel simulatore con tutte le sue prove; non ancora con un film vero dell'utente.

## 2026-12-21: YouTube a 360p, le scene pesanti

- **Da 20,2 a 24,3 quadri al secondo** in un minuto dello stesso video pesante; i quadri persi scendono dal 19% al 3%. Non sono
  ancora 25 fissi: ogni tanto una scena ne perde qualcuno (al peggio 10 in 2 secondi, causa non ancora cercata).
- **In fretta invece che saltata** (`Job::light`): un'immagine che nessun'altra usa, se ha meno di due quadri di anticipo, si
  decodifica senza il filtro dei bordi. In quel minuto è toccato a 294 quadri su 1425. La differenza si nota poco (PSNR 50,5 dB di
  mediana, 42,4 al peggio) e finisce lì. È uguale, bit per bit, al `skip_loop_filter noref` di ffmpeg.
- **Decodifica più veloce del 13%**, a parità di immagine: filtro dei bordi riscritto attorno ai vettori, moto diretto del
  macroblocco in un colpo, pesi calcolati solo quando cambiano i riferimenti, azzeramenti vettoriali, meno copie.
- **Provato e scartato**: il precaricamento automatico della cache delle istruzioni. Rallenta: da 26,1 ms a quadro a 27,1–33,4.
- **Profilatore**: un campione ogni 2,5 ms invece di 1, così la memoria basta per circa un minuto. Prima si riempiva a metà e
  sembrava che un core lavorasse meno.
- Da fare: i pochi quadri che mancano; provare video a 30 quadri al secondo; il lettore anche per i video della microSD.

## 2026-12-21: YouTube a 360p

- **Il lettore sceglie 360p** (prima 240p). A parità di video si passa da 16,0 a 20,6 quadri al secondo con uno pesante e da 18,4 a
  23,7 con uno medio. Le scene normali vanno a 25 pieni; in quelle pesanti i due core sono tutti e due pieni e se ne salta qualcuno.
  Per i 25 fissi ovunque manca ancora circa un quarto di velocità.
- **Staffetta** (`rusty-h264/src/relay.rs`): ogni core decodifica un'immagine intera, anche quando una serve a predire l'altra. Chi
  predice aspetta solo le righe che legge. Prima le immagini di riferimento stavano tutte su un core, ed erano il limite. Un primo
  tentativo (il secondo core che filtra i bordi delle immagini del primo) rendeva meno ed è stato tolto.
- **Quadri a orologio** (`rusty-play/src/stage.rs`): il lettore guardava l'ora solo fra una decodifica e l'altra. Con immagini da
  50-100 ms scadevano due quadri alla volta, si credeva in ritardo e buttava lavoro buono. Adesso guarda a ogni fila di
  macroblocchi. Un'immagine si salta prima di cominciarla, e solo se non può finire in tempo.
- **Il suono prima del video**: si decodificava solo se il video lasciava tempo, e il nastro si vuotava. Da 34 vuoti a 1.
- **Istruzioni vettoriali** per bordi, copie, medie, mezzi campioni, pesi e formato del PPA (tre registri intrecciati con
  un'istruzione sola). Ogni pezzo si prova contro la formula, sulla scheda, in `cinema`.
- **Memoria**: a 360p col suono il lettore finiva la memoria al primo quadro. Le miniature si liberano prima di cominciare, i
  quadri di riferimento lasciano subito la copia per lo schermo, e i pezzi scaricati sono contati.
- **Rete** (`rusty-web`): i collegamenti restano aperti fra una richiesta e l'altra, al più due per app; se il server ne chiude uno
  si riprova da capo. Lo usano tutte le app che vanno in rete.
- **Profilatore**: i nomi delle funzioni erano di un altro programma. Con `samples` la scheda usa proprio quello coi simboli.
- Da fare: le scene pesanti; provare video a 30 quadri al secondo; il lettore anche per i video della microSD.

## 2026-12-21: Home Assistant, la prima versione dell'app

- **Una sola app** (`apps/src/house`) al posto delle tre finte Luci, Clima e Sensori. Si entra con indirizzo, nome utente e
  password, col modulo ufficiale di Home Assistant (anche in due passi); senza porta si provano 8123 e 80. La password va
  solo al server; il sistema tiene l'indirizzo e il refresh token, nella memoria della scheda e non sulla microSD, che si
  può sfilare. "Scollega" li cancella e lo dice al server.
- Aree, dispositivi, tipi, automazioni, scene e script, dal vivo. Come sul web: l'icona agisce subito, il resto del riquadro
  apre la scheda coi comandi (interruttore, luminosità, bianco, colore, temperatura, modi, tapparelle, volume...) e tutti gli
  attributi. Lo stato nuovo si vede subito, e torna indietro se il server rifiuta o tace per 4 secondi. Se il collegamento cade
  si riprova da solo, fra 2 e 30 secondi. Anche col controller.
- Il dialogo col server sta in `crates/rusty-house`, senza schermo: accesso, WebSocket, modello della casa, comandi, parole.
  Il lettore JSON è passato da `rusty-tube` a `rusty-web`.
- Prove sul PC: `sim/tests/house.rs` usa l'app intera su prese vere, dalla tastiera alla luce accesa.
- **Sul tablet**, con un dito finto (`--features house-test`) e una casa finta da 800 entità e 20 cambi al secondo
  (`tools/fakehouse.py`): dall'inizio del collegamento a tutto letto 0,9–1,0 s, 337 KB di stati letti in 65 ms, 1,3 MB di
  memoria su 10; comando e conferma 3–43 ms; un cambio di stato 0,15 ms; una schermata intera 7,1–7,4 ms di disegno su 16.
- Non provato: la casa vera, che ha bisogno della password di chi ci abita; il collegamento https; il server cercato da solo
  (mDNS), telecamere e grafici non ci sono ancora.

## 2026-12-21: decodifica AAC 3,4 volte più veloce

- Banco sulla scheda: sempre gli stessi 200 blocchi veri di YouTube (solo in locale), 12 giri, il tempo più breve di ogni blocco.
  **Da 1293 a 380 µs a blocco** (due canali, 23,2 ms di suono). Il "più breve" del lettore, 1,1 ms, era solo un blocco
  facile. Il banco era provvisorio e non è nel progetto.
- Misurate le istruzioni della FPU: ognuna parte in un ciclo, ma somme e prodotti danno il risultato dopo 4, `fmadd` dopo 5.
- **Trasformata e finestre** (563 + 201 + 139 di uscita → 240 µs): FFT in base 8, tre passate invece di nove, con
  `fmadd`; si calcola solo la metà di mezzo dei valori, il resto è lo specchio; rotazione finale, finestra, somma e
  arrotondamento a 16 bit in un giro solo.
- **Spettro** (213 → 77 µs): un accesso ai bit per simbolo, valori già pronti in tabella, un giro per ogni famiglia di
  libri; i dati si copiano con qualche zero in fondo, così non c'è un caso particolare per la fine. **TNS** (101 → 22 µs): forma
  trasposta, tutto nei registri. Testa 49 → 24 µs, coppia M/S 32 → 22 µs.
- I due canali vanno al ricampionatore separati, senza mescolarli e ridividerli.
- Uguale a ffmpeg entro 1 sugli stessi 8 file, con SNR 3–5 dB più alto (100,8–111,8 dB). Prove nuove contro le formule:
  ogni simbolo di ogni libro coi segni e le fughe, gli impulsi (che ffmpeg non genera), il TNS, tutti i passaggi fra
  finestre lunghe e corte.
- Ipotesi provate e sbagliate: la cache non c'entra (tabelle 8 volte più piccole, o lo stesso spettro letto due volte di
  fila: stesso tempo); `cfg(target_feature = "f")` sul Rust stabile è sempre falso, quindi le istruzioni si accendono con
  la nostra opzione `p4`.
- Le app si compilano con `target-cpu=sifive-e24`: stesse istruzioni, ordine adatto a un processore che aspetta la FPU.
  Trasformata -5%, blocco -3%. `sifive-e76` invece peggiora la trasformata.
- Nel lettore, con le interruzioni: da 1744 a 645–670 µs in media (tre giri). Il tempo di decodifica del video cambia
  da 16 a 26 s fra due giri uguali: su quello non si conclude niente.
- Il suono di prova `crates/rusty-aac/tests/data/prova.aac` è fatto così:
  `ffmpeg -f lavfi -i "aevalsrc='0.4*sin(2*PI*(200+3000*t)*t)+if(lt(mod(t\,0.4)\,0.006)\,random(0)-0.5\,0)|0.3*sin(2*PI*440*t)+0.3*sin(2*PI*(200+3000*t)*t)':d=2:s=44100" -f lavfi -i "anoisesrc=d=2:c=pink:r=44100:a=0.15" -filter_complex "[1]asplit[n1][n2];[n2]adelay=2[n3];[n1][n3]amerge[nn];[0][nn]amix=inputs=2:normalize=0" -c:a aac -aac_is 1 -aac_pns 1 -b:a 48k -f adts prova.aac`

## 2026-12-21: ricampionatore vettoriale, 3,9 volte più veloce

- Le 32 moltiplicazioni di un canale ora sono quattro istruzioni `esp.vmulas.s16.xacc` (otto prodotti a 16 bit sommati
  nell'accumulatore a 40 bit); i campioni dei due canali stanno in due piani separati e allineati, le finestre non
  allineate si leggono con `ld.128.usar` e `src.q` come nel filtro del video. Codifiche dall'esempio ufficiale di
  `xespv2p2-valid.s` (provate nel test `codifiche`); a ogni avvio il ricampionatore confronta 512 finestre a caso, a ogni
  allineamento e con i valori estremi, con la versione in Rust, e usa le istruzioni solo se tutte sono uguali.
- Sul tablet il confronto passa; **cambio di frequenza di un blocco: da 1181 a 300 µs** (il più breve), in media da 1362
  a 404 µs. Stesso suono bit per bit. La decodifica AAC (1,1 ms a blocco) ora è il pezzo più caro del suono.

## 2026-12-21: il suono dei video di YouTube, decodificatore AAC nostro

- **Nuovo crate `rusty-aac`**: decodificatore AAC-LC senza std, scritto da zero con tutti gli strumenti del profilo (sezioni,
  fattori di scala, impulsi, TNS, PNS, M/S, intensità, finestre lunghe e corte a seno e KBD, IMDCT con una FFT complessa da N/4).
  Solo le tabelle dello standard (Huffman e bande) vengono da symphonia-codec-aac 0.6.1, in `tables.rs` con la sua licenza
  MPL-2.0 e l'attribuzione.
- **Uguale a ffmpeg entro 1 su ogni campione** (solo l'arrotondamento): 7 suoni sintetici fatti con ffmpeg (seno, glissando
  stereo, colpi a 48 kHz, rumore rosa, PNS, intensità, 22 kHz a 32 kbit/s) e 5318 blocchi veri di un video di YouTube
  (itag 140, solo sul PC, mai nel progetto), SNR 97–108 dB. Il rumore del PNS è uguale bit per bit perché il generatore è lo
  stesso di ffmpeg. Dove lo standard parla di rumore "correlato" fra i canali con M/S, ffmpeg e symphonia fanno rumore
  indipendente: si fa come loro (59 bande su 5318 blocchi, all'orecchio nessuna differenza). Gli impulsi non sono provati: né
  ffmpeg né YouTube li usano. Prova permanente `tests/ffmpeg.rs`: un suono sintetico di 2 s e le impronte di ffmpeg per blocco.
- **Nastro di sistema stereo** (chiamata nuova `TAPE_STEREO`): il suono dei video arriva stereo anche alla trasmissione verso il
  PC; la chiamata mono resta com'era (registratore, foto).
- **`rusty-play::Audio`**: decodifica, porta a 48 kHz con un filtro polifase (32 prese, Kaiser, taglio a 20 kHz, conti interi a
  16/32 bit, SNR 83 dB su un seno) e suona sul nastro; il suo tempo è l'orologio del video. Senza dati il suono si ferma e il
  video aspetta con lui; se il suono manca o finisce, l'orologio torna alla scheda da dove era.
- **YouTube col suono**: il lettore scarica a turno pezzi del video e del suono (un collegamento alla volta: due insieme finivano
  la memoria), dà la precedenza a chi ha meno secondi pronti e parte quando ci sono due quadri e 200 ms di suono. Sul tablet
  (robot, 240p): primo quadro col suono in 1,0–1,5 s, pezzi alternati senza fame, 0 blocchi rotti, nastro vuoto 3 volte in 55 s.
- Costo misurato a blocco (23,2 ms di suono) col tempo più breve, quello senza interruzioni: **decodifica 1,12 ms, cambio di
  frequenza 1,18 ms**. Il profilatore metteva il ricampionatore al 18–25% del core 0 e dava valori molto diversi fra due giri
  uguali per le funzioni piccole: per queste vale la misura diretta. Il ricampionatore costa 13 cicli a presa, quanto le sue
  istruzioni: la strada è il vettoriale (PIE, `vmulas.s16`), da fare con le codifiche ufficiali. Passare da float a interi e
  scrivere una parola per coppia non ha cambiato il costo: l'ipotesi "scritture in PSRAM" era sbagliata.
- Da provare: il suono sul PC con la trasmissione; il confronto dei quadri saltati con e senza suono.

## 2026-12-20: Wi-Fi in ingresso lento, misure a strati

- **Sul tablet i pezzi 9 e 10 arrivano** col cliente `IOS_PRODUCER`: il blocco del primo minuto è superato anche sul dispositivo.
- Dieci avvii misurati, ognuno con la rete locale (`tools/netspeed.py`) e con YouTube (robot `tube-test`). Il quadro è sempre lo
  stesso: dal tablet al PC 13–21 Mbit/s; **dal PC al tablet in TCP solo 1,7–6 Mbit/s, con pause di 300–410 ms**; in UDP lo stesso
  verso porta 18 Mbit/s (7–10% persi a 20). Segnale -37/-38 dBm, canale 11, tre punti d'accesso con lo stesso nome sul canale.
- Contatori provvisori sui pacchetti come arrivano dal chip radio (porta 5001): **nessun buco nella sequenza TCP e nessun pacchetto
  ripetuto**; le nostre conferme partono entro 4 ms e la finestra annunciata non scende mai sotto 11,7 KB. Quindi il tablet riceve
  tutto e risponde subito: è il PC che manda a raffiche (800–900 pacchetti in un secondo) e poi rallenta (120–170).
- Scartati, misurando: finestra AMPDU 8 invece di 16 (uguale), risparmio energetico del Wi-Fi spento (uguale: le pause non sono
  multipli dei 102,4 ms dei beacon), il secondo filo dell'app che toglie tempo alla rete (gira già sotto, priorità 9 contro 10).
  Windows nel frattempo rispedisce poco (20 segmenti in tutta la prova, comprese altre connessioni).
- **Radio a piena potenza** (20 dBm, con un alimentatore in più sulla seconda porta): dal PC al tablet 5,1 e 1,6 / 4,0 e 3,4 Mbit/s
  in due avvii, pause di 300–800 ms. Come a 11 dBm: la potenza non c'entra.
- Da provare: chi tiene i pacchetti fermi fra PC e tablet (router o ripetitori sullo stesso canale: si vede il tablet a -38 dBm ma
  non a quale dei tre è agganciato) e una cattura dal lato del PC.

## 2026-12-20: YouTube oltre il primo minuto, filtro di sblocco a file

- **Lo stop a ~50 s era un limite del cliente ANDROID**, non del tempo: senza gettone di prova (PO token) il server rifiuta
  (403) ogni richiesta che parte oltre i primi ~2,7 MB del file, anche con pause o partendo a metà (provato dal PC con
  `examples/guarda.rs`, `GUARDA_PEZZI`, `GUARDA_PAUSA`, `GUARDA_SALTO`). `rusty-tube::watch::details` ora si presenta prima
  come **`IOS_PRODUCER`** (l'app dei creatori per iPhone, da `INNERTUBE_CLIENTS` di yt-dlp, luglio 2026: niente gettone per i
  flussi, solo H.264 e AAC) e torna ad ANDROID se non va: dal PC lo stesso video si scarica anche a 100 MB dall'inizio. Sul
  tablet risponde (8 flussi) e nessun pezzo è stato rifiutato; oltre il nono pezzo sul tablet non è ancora stato visto, perché
  la rete era lenta.
- **Filtro di sblocco a file**: la slice filtra la fila di macroblocchi sopra appena ne finisce una (`deblock::rows`), con una
  fila di ritardo per la predizione intra; `Picture.filtered/copied` tengono il segno. Identico a ffmpeg. Il guadagno è poco
  (prova `cinema`, un core: 57,3 → 57,0 ms a quadro): il filtro ora non aspetta più la memoria ma fa conti, ed è ancora il 36%
  del primo core nel lettore a 360p. Il prossimo passo è farlo con le istruzioni vettoriali.
- **Pezzi in posti fissi**: con la rete veloce un pezzo nuovo arrivava mentre si decodificava il vecchio e l'app finiva la
  memoria (`alloc.rs:699`). Ora il lettore prende due posti grandi quanto il pezzo più grosso prima dei quadri e li riusa
  (`rusty_web::Options::room`); `SPARE` del video da 1500 a 900 KB. Memoria ferma a 7958 KB per tutto il video.
- **La rete del tablet cambia da un avvio all'altro**: un collegamento solo porta 60–75 KB/s in certi avvii e più del triplo
  in altri (dal PC lo stesso server dà ~375 KB/s). Contatori provvisori: un pacchetto per lettura dal chip radio, nessuna
  richiesta di rallentare; 75 contro 220 pacchetti al secondo. Da capire: la riconnessione all'ingresso (motivo 8) e la radio
  a 11 dBm quando il tablet prende corrente dal PC. Due metà in parallelo per pezzo: fuori memoria, tolte.
- Il TLS cede il turno all'app solo durante l'apertura, non più a ogni boccone di dati.
- Il lettore resta a 240p finché il 360p non regge i 25 quadri.

## 2026-12-20: il lettore di YouTube, fluido a 240p

- Il lettore va a **25 quadri al secondo a 240p**. Tre regole nuove in `rusty-play`: il primo core, quando non ha altro,
  prende i quadri B in coda per il secondo; quando si è in ritardo i quadri B non si decodificano proprio (`Job::skip`);
  la coda dei quadri pronti è lunga quanto la memoria riservata, che si sceglie dalla memoria libera dell'app.
- A 360p no: metà dei quadri sono di riferimento e costano 81 ms l'uno sul primo core, troppo per 25 al secondo. Per ora si
  sceglie il 240p; il 360p torna quando il filtro di sblocco (un terzo del tempo) userà le istruzioni vettoriali.
- **Le app aperte dalla microSD hanno 1,6 MB in più**: il file del programma, letto prima di dare la memoria all'app, ora sta
  in cima e poi lascia il posto all'app (`rusty-mem`: `take_top`, `grow`). Vale per YouTube, ufficio, PDF e posta.
- **Limite di YouTube**: dal decimo pezzo (~50 s) il server risponde 403. Il cliente ANDROID ora chiede un gettone di
  provenienza (PO token) che si fa solo col JavaScript di Google (BotGuard); un indirizzo nuovo non serve. Secondo la guida
  di yt-dlp (luglio 2026) gli unici clienti senza gettone sono `tv` (flussi cifrati senza account) e `web_embedded`
  (serve il JavaScript del sito); `ANDROID_VR` riceve 403 da agosto. Il lettore ora si ferma pulito a quel punto.
- Visto una volta su sei prove: il sistema ripartito da solo con un salto all'indirizzo 0 all'apertura di YouTube, subito
  dopo l'avvio (indirizzo di ritorno in `programs::to_card`). Non si è più ripetuto; da capire.

## 2026-12-20: il lettore di YouTube

- **YouTube ha il suo lettore**: "Guarda" sceglie il flusso H.264 fino a 360p, scarica testa e indice, poi i pezzi
  uno dopo l'altro, e li mostra col decodificatore nostro sui due core e il PPA. Il lettore sta in un crate nuovo,
  `rusty-play`, pensato anche per l'app Video e i file aperti da Sfoglia. Provato sul tablet con un video di
  Barbascura: primo quadro dopo 2–5 s, 53 s senza cadere, ma circa 10 quadri al secondo sullo schermo. Manca ancora l'audio (AAC).
- La memoria era il problema: 7,8 MB per l'app, quasi 1 MB a quadro. Ora i quadri che nessuno usa come riferimento
  tengono solo la copia per il PPA (`Decoder::slim`), quella dei quadri si riserva tutta all'apertura e si riusa
  (`Decoder::reserve`), e chi decodifica si ferma a 2 quadri in uscita. Prova sul PC: magri o no, il formato del PPA esce identico.
- `rusty-web` prende subito lo spazio del corpo quando ne conosce la lunghezza: prima cresceva a raddoppi e spezzava la
  memoria. Vale per tutte le app che scaricano.

## 2026-12-20: il precaricamento della cache

- `rusty_bsp::cache::prefetch`: a ogni riga di PSRAM mancata la cache L2 va a prendere da sé le successive. Acceso
  all'avvio per tutto il sistema; decodifica 59,4 → 57,1 ms a quadro. Quello della L1 non aggiunge niente.

## 2026-12-20: la miscela pesata e il profilatore riga per riga

- `pie::weigh`: la miscela delle due predizioni coi pesi (impliciti nei B, scritti nelle slice) su 16 campioni, con uno
  scarto che tiene i conti in 16 bit; `pie::weights` dice quando i conti ci stanno (provato sul PC su 200000 casi e
  sulla scheda). Per la media semplice non conviene: resta quella a parole.
- `tools/campioni.py` col quarto argomento mostra i punti caldi dentro una funzione con le righe del sorgente.
- Scoperta: ora il decodificatore aspetta soprattutto la memoria esterna, non i conti.

## 2026-12-20: il croma con le istruzioni vettoriali

- `pie::bilinear`: tutte le righe di un blocco croma in un solo giro di istruzioni vettoriali, la riga orizzontale di
  prima tenuta in un registro. Stesso numero della formula a quattro pesi, in 16 bit.
- Sulla scheda: 0 righe sbagliate su 20000 blocchi, impronta uguale a ffmpeg; un core 59,8 ms a quadro, due core 22
  quadri al secondo.

## 2026-12-20: il filtro del moto con le istruzioni vettoriali

- `crates/rusty-h264/src/pie.rs` (funzione `pie`): il filtro a 6 tappe su 16 campioni alla volta, con istruzioni
  semplici (letture non allineate, allargamento a 16 bit, somme, spostamenti, massimo e minimo). I conti stanno in 16 bit
  senza segno grazie a uno scarto fisso; le codifiche vengono dagli esempi di LLVM di Espressif, e i test le rifanno.
- Piani e finestra hanno 32 byte in più in fondo: si leggono blocchi interi da 16 byte.
- Sulla scheda: 0 sbagliati su 20000 casi contro il filtro in Rust, impronta dei quadri uguale a ffmpeg; un core da 71,2
  a 64,0 ms a quadro, due core 20 quadri al secondo.

## 2026-12-20: il decodificatore senza azzeramenti né memcpy

- **Profilatore che dice chi chiama**: le righe ora si stampano con 3 ms fra l'una e l'altra (il registro via USB ne perdeva
  la metà). `memcpy` veniva dal croma e dalla somma del residuo, `memset` dal residuo.
- **Residuo**: un bit per blocco dice se ha coefficienti, e le tabelle (600 byte a macroblocco) non si azzerano più; i
  blocchi col solo DC sommano `(dc + 32) >> 6` a tutti i punti, come la trasformata intera.
- **Copie a parole** con istruzioni esplicite: scritte in Rust, il compilatore le trasformava in chiamate a `memcpy`.
- **Misure sulla scheda**: un core da 80,7 a 71,2 ms a quadro, due core 19 quadri al secondo; l'app `cinema` ha un giro di
  verifica che calcola l'impronta dei quadri sulla scheda: uguale a ffmpeg.

## 2026-12-20: i video li disegna il PPA

- **Servizio di sistema per i video** (strada A): la chiamata `VIDEO` (ABI 13, `rusty_abi::video`) prende un quadro YUV
  4:2:0 nel formato del PPA (`OUYY_EVYY`: colore e due luminosità per coppia di punti, il blu sulle righe pari e il rosso
  sulle dispari), un ritaglio, la posizione e l'ingrandimento in sedicesimi. Il PPA converte in RGB565 e ingrandisce nel
  framebuffer dell'app mentre lei va avanti; `SHOW` aspetta che abbia finito. Valori dei registri da ESP-IDF (`ppa_ll.h`,
  `ppa_srm.c`, `dma2d_types.h`): modo 8, pezzi da 36 × 36, 1,5 byte per punto, il rimedio DIG-734 generalizzato alla scala.
  PPA e camera la usano a turno (`pixels::hold`). Sul PC il PPA finto converte con la CPU.
- **Il decodificatore scrive il formato del PPA** (`Decoder::packed`, `rusty_h264::packed`) dentro il filtro dei bordi, una
  fila di macroblocchi alla volta: finita la fila *n* le righe fino a 16·(n+1)−4 non cambiano più. Anche i quadri del
  secondo core. Legge anche `matrix_coefficients` per scegliere BT.709.
- **Prove**: all'avvio di `cinema-test` il sistema fa convertire quattro strisce di colori noti e le rilegge: esatte. Sul PC
  la clip a 360p esce con la stessa impronta del file di ffmpeg (nuova prova `come_youtube_360p`), e ogni riga del formato
  del PPA è giusta, anche a due core.
- **Copia composta in memoria interna** (`packed::Mover`): il decodificatore riempie a turno due metà della RAM interna
  dell'app e il DMA di ogni filo (`call::COPY`) le porta in PSRAM, senza che la cache rilegga le righe. Sul PC un DMA finto
  controlla allineamenti e lunghezze.
- **Misure**: disegno da 14,7 a 0,9 ms a quadro; scrivere la copia costava 4,4 ms, ora 3,5, e sono quasi tutti conti; a due
  core 90 quadri in 5,18 s, **17 al secondo** (erano 13). Prossimo: i filtri del moto con le istruzioni vettoriali.

## 2026-12-20: la trasmissione si abbina una volta sola; il decodificatore H.264 più veloce

- **Abbinamento** (`rusty-cast::pair`): X25519 con un impegno, come ZRTP e il confronto numerico del Bluetooth. Il
  ricevitore manda l'impronta della sua chiave, il tablet la sua chiave, il ricevitore la sua; tutti e due mostrano lo
  stesso codice di 4 cifre e sul tablet si tocca "Abbina". Chi ascolta il Wi-Fi non ricava la chiave, chi si mette in
  mezzo indovina il codice una volta su 10.000. Prove sul PC col vettore della RFC 7748.
- La chiave resta nella cassaforte del sistema (con le password del Wi-Fi) e in `%APPDATA%\rusty-cast\abbinamento` sul
  PC. I sigilli usano una chiave di sessione nuova a ogni accensione (chiave e sale a caso, il sale nel saluto): con
  la stessa chiave per sempre i numeri usati una volta di GCM prima o poi si ripeterebbero. Prima di un abbinamento il
  tablet non risponde ai saluti, e la chiave di prova non va più nel log.
- Il riquadro sul tablet (`fw/system/src/abbina.rs`) sta sopra a home e app, anche ferme: si disegna nei framebuffer
  come il lampo, i pixel coperti tornano al loro posto prima che l'app ridisegni in quel buffer, e finché c'è i tocchi
  sono suoi. Collegamento "Ricevitore Rusty-Thing" sul desktop; `--abbina` per rifarlo.
- **Profilatore a campioni** (`samples`, `tools/campioni.py`): ogni millisecondo l'istruzione dell'app e il suo
  chiamante, classifica per funzione. Ha mostrato `memset` all'11,5% (memoria di lavoro azzerata a ogni blocco) e
  `memcpy` al 10% (macroblocchi costruiti sulla pila e copiati): ora non si azzera e si scrive sul posto. Decodifica
  80,1 → 75,5 ms a quadro a 360p su un core; uscita sempre identica a ffmpeg.
- Da fare: il disegno (25%) col PPA, poi i filtri del moto (`half_h`, `half_v`, `chroma`, un terzo del tempo); la
  trasmissione stabile con i giochi accesi.

## 2026-12-20: la ricerca di YouTube va oltre la seconda pagina

- Dalla seconda pagina in poi YouTube mette nella risposta, prima del gettone della pagina dopo, i gettoni dei filtri
  ("Shorts", "Più recenti"). Si prendeva il primo: la terza pagina era un'altra ricerca, senza video, e l'app ne
  chiedeva altre all'infinito, 300-500 kB ciascuna, intasando il Wi-Fi (anche il suono trasmesso al PC perdeva pezzi).
  Ora conta solo il gettone di `continuationItemRenderer`, e una pagina senza video nuovi chiude la ricerca.
- Misurato dal PC con `examples/pagine.rs` (stampa solo numeri): prima 20, 20, 0, 0 video; ora 20 a pagina fino alla
  sesta, un solo doppione. Prova automatica con un filtro scritto a mano davanti al gettone vero.

## 2026-12-20: il ricevitore sul PC non resta appeso

- `rusty-cast-pc` restava acceso con la finestra ferma quando il tablet smetteva di trasmettere, e la finestra non si
  chiudeva: `ffplay` fermo a leggere un ingresso vuoto non esce. Ora la finestra si apre al primo quadro chiave, si chiude
  da sola dopo 2 s di silenzio del tablet (che, quando qualcuno guarda, manda quadri di continuo) e se ne apre un'altra
  quando riprende. Chiudere la finestra chiude il ricevitore, che chiude sempre anche il `ffplay` del suono (prima restava
  acceso senza finestra). Le misure si scrivono solo quando arriva qualcosa.
- `examples/finto.rs`: un finto tablet sul PC (clip H.264, chiave di prova). Provato: trasmissione 5 s, silenzio, finestra
  chiusa dopo 2 s, ripresa con finestra nuova, chiusura con la X: ricevitore uscito in 0,1 s, nessun `ffplay` rimasto.

## 2026-12-20: il decodificatore H.264 e il lettore MP4

- **`rusty-h264`**: decodificatore H.264 scritto da zero, senza `std`, per il profilo Main a quadri interi col CABAC
  (quello dei video di YouTube): macroblocchi I, P e B, predizione intra 4x4 e 16x16, vettori, modo diretto spaziale e
  temporale, predizione pesata esplicita e implicita, filtro dei bordi, buffer dei quadri con l'ordine di uscita. Le
  tabelle (contesti del CABAC, scansione, QP della croma, soglie del filtro) sono prese dalla norma ITU-T H.264
  (06/2026), scaricata con il permesso di Tiziano e tenuta fuori dal progetto.
- **`rusty-mp4`**: legge gli MP4 a frammenti come i flussi DASH di YouTube (testa, indice `sidx`, pezzi `moof`/`mdat`),
  senza copiare.
- Prove: sul PC un video vero di YouTube a 360p esce **identico a ffmpeg byte per byte per 1670 quadri**, a 144p per
  131. Nel progetto tre clip nostre (quadri P, B temporali, piramide di B con pesi) con l'impronta dei quadri di ffmpeg.
- Resta: renderlo veloce per la scheda (ora 4 ms a quadro a 360p sul PC), il suono AAC, e il lettore nell'app.

## 2026-12-20: YouTube sulla scheda; i programmi grandi viaggiano compressi

- **L'app YouTube** (una sola, al posto di "Cerca" e "Guarda" finte), come nella proposta: a sinistra Per te, Cerca,
  Canali, Dopo, Preferiti, Visti; griglia di miniature 256×144 con durata, canale, data e visualizzazioni; ricerca con
  la tastiera a schermo (risultati nella lingua del sistema, altre pagine scorrendo); pagina del video con la miniatura
  grande, la descrizione intera e i tasti Segui il canale, Guarda, Manda alla TV, Dopo, Preferito. "Per te" è la
  playlist mista dei canali seguiti (dai feed pubblici, al massimo 2 video per canale), coi gruppi in alto; nei Canali
  si cambia gruppo e si smette di seguire. Dito e controller (frecce, A, B, LB/RB i gruppi, Y la ricerca).
- Canali e liste in `YouTube/youtube.txt` sulla microSD, testo a righe: la cartella nasce solo la prima volta che c'è
  qualcosa da ricordare (`rusty-thing` è del sistema e le app non ci scrivono: il primo tentativo era rifiutato).
- `rusty-tube::watch`: dettagli e flussi dalla richiesta `player` col cliente Android (gli altri chiedono l'accesso o il
  JavaScript del sito), scelta del flusso H.264 e AAC, playlist mista, "2 ore fa".
- Le prese di rete di un'app sono 4: con 5 richieste insieme le miniature restavano ferme 6–10 s. Ora un tetto comune, i
  dettagli del video passano davanti, e una miniatura non arrivata si riprova.
- **I programmi grandi (Posta, PDF, Word, Excel, Presentazioni, YouTube) viaggiano compressi** nell'immagine del sistema:
  YouTube non ci stava (11,5 MB pieni). `build.rs` li comprime e ne calcola l'impronta; all'avvio il sistema li scioglie
  sulla microSD, dove già li copiava. 4,4 MB liberati, l'avvio legge 10,8 MB invece di 12,7.
- Prove: un dito finto (`tube-test`) apre YouTube, cerca "rust", apre il primo video, scorre ed esce: tempi nel
  [banco](bench/bench.md). Non preme i tasti che salvano. Restano: **Guarda** (serve un decodificatore H.264 "Main" e AAC
  in software: il chip non li ha) e **Manda alla TV**.

## 2026-12-20: i video hanno il suono

- **Girando**, l'app Video (ora con `mic = yes`) accende il microfono e scrive il suono nello stesso AVI come secondo
  flusso: PCM mono 48 kHz 16 bit, a pezzi `01wb` di un quarto di secondo fra i quadri, senza la corrente continua. Il
  suono comincia col primo quadro (ciò che si è sentito prima si butta). L'intestazione resta di 512 byte; un video
  senza suono resta com'era. Senza permesso o microfono il video si gira muto.
- **Guardando**, il lettore mette il suono sul nastro del sistema mezzo secondo avanti, legato al tempo del video: se si
  ferma, si salta o si riparte, il suono ricomincia da lì (oltre 0,15 s di scarto).
- Prove: un AVI col suono si regge byte per byte (due flussi, indice coi pezzi al loro posto); nel simulatore il suono
  di un video arriva tutto al nastro. Sulla scheda l'app si apre come prima; una ripresa vera non l'ho girata, perché
  scriverebbe nella cartella Video della scheda.

## 2026-12-20: le icone sono chip veri; il Registratore ha le sue schermate

- **Chip della home** (disegno approvato da Tiziano): resina in rilievo, piedini di metallo con la punta in luce, l'icona
  nella finestrella del die, il segno del piedino 1, la riga colorata del mondo; col fuoco piedini d'oro e un alone tondo;
  chi è da costruire ha i piedini corti e spenti; premuto affonda di un pixel. `Painter::shade` copre ciò che c'è già.
- **Registratore** (`rusty.foto.rec`, nel mondo Foto, disegno approvato): a sinistra tempo, onda dal vivo, livello e il
  tasto rotondo; a destra le registrazioni della cartella, le più nuove in alto, col nome di data e ora. Toccandone una:
  l'onda intera con due maniglie, Ascolta col punto che si sente, Normalizza (dice di quanti dB alza), Tutto, Elimina
  (due tocchi), Salva copia o Sostituisci. La cartella si sceglie navigando e si ricorda; nasce con la prima
  registrazione, così aprire l'app non scrive niente. Sulla scheda si apre in 21 ms, pila usata 4 KB su 24.
- Mancano, perché chiedono la tastiera: rinominare e creare una cartella nuova.

## 2026-12-20: WebSocket per Home Assistant (H1); il suono rimisurato

- **`rusty_web::ws`** (passo H1): stretta di mano HTTP con la chiave verificata (SHA-1 e base64 nostri, controllati
  sull'esempio della RFC 6455), cornici mascherate del client, lunghezze corte, medie e lunghe, messaggi a pezzi
  rimessi insieme, ping risposti da soli, chiusura educata. Chi legge non si fida: cornici mascherate dal server,
  codici riservati, comandi spezzati, testo non UTF-8 e messaggi oltre il limite sono errori, mai panico. Quattro prove
  contro un server finto che consegna un byte alla volta, sette o 4096.
- **Suono rimisurato** col robot, senza la feature `ram`: 4,6–7,1% di un core, 0 ritardi, Rusty-Cat 248 quadri in
  8,9 s con la trasmissione accesa (come prima); RAM interna per le app 53 KB.

## 2026-12-20: il motore del registratore, provato sulla scheda

- **`apps/src/rec`** (la schermata arriva quando il disegno è approvato): `Take` registra il microfono in un WAV mono
  48 kHz 16 bit, a pezzi da 64 KB scritti mentre si continua ad ascoltare, col passa-alto contro la corrente continua;
  l'intestazione sta in un blocco da 512 byte (`wav::block_header`, un pezzo `JUNK` riempie) e si riscrive alla fine
  senza toccare il suono; se il nome c'è già diventa "nome 2". `cut` tiene un pezzo, lo porta a mono 48 kHz, lo
  normalizza a -1 dB (guadagno al più ×64: il silenzio resta silenzio) e sfuma 5 ms ai tagli, in un file nuovo o al
  posto del vecchio (o resta il vecchio, o c'è il nuovo). `Player` riascolta qualunque WAV PCM dal nastro del sistema e
  dice che istante si sente.
- **Provato sulla scheda** (`rec-test`, app di prova `voice`): 6 s registrati in `rusty-prova/Registrazioni`, salvati in
  27–42 ms, il passo più lungo dell'app 0,2 ms; taglio normalizzato di 4 s in 259–290 ms, picco esatto 29204; riascolto
  di 3999 ms in 4022 ms, il punto d'ascolto 24 ms dietro al tempo.
- **Trovato coi dati**: il primo riascolto finiva 637 ms prima. Lo stop del nastro, visto dal sistema solo al blocco
  dopo, buttava anche i primi pezzi arrivati subito dopo. Ora butta solo ciò che c'era quando è stato chiesto.

## 2026-12-20: musiche lunghe, scritte con le tecniche dei chip

- **Perché non i MIDI dei classici**: le musiche dei giochi NES e Game Boy hanno ancora i diritti dei loro autori, e i
  giochi di Rusty sono nostri. Si prende il mestiere, non le note: forma, strumenti e trucchi dei compositori a 8 bit.
- **Il sintetizzatore impara due cose dei chip**: la larghezza della quadra a passi (`Instrument::duty`, `duty_ms`: la
  melodia attacca piena e si fa nasale dopo 24 ms, il suono tipico delle console) e la dinamica scritta nel testo (nota
  con l'iniziale minuscola piano, con `!` accentata: note fantasma, accenti della parata, l'eco finta). Banca `RSB2`. Le
  musiche di prima escono identiche bit per bit col formato nuovo.
- **Cinque musiche riscritte, 32 battute l'una** in forma A-A-B-A (prima giravano su 4-8 battute): da 55 a 77 secondi
  prima di ripetersi. Il vicolo con un ponte in Do maggiore e un assolo blues, i tetti con un ponte in Sol maggiore, il
  porto con un ponte in Si minore, Rustis con le corse di semicrome e una parte che spinge, la marcia di Troopers con un
  trio in Fa minore. Bassi che camminano e si avvicinano di un semitono, accordi con le note guida (terza e settima), due
  voci che non vanno mai all'unisono, una seconda voce sotto la melodia nello strato intenso, il giro del rullante ogni
  otto battute. Melodie controllate battuta per battuta contro gli accordi (solo note dell'accordo, none, tredicesime e
  note di passaggio sui tempi forti). Nessun campione tagliato, neanche con gli effetti sopra.
- **Da sentire**: sul tablet, e se piacciono si fanno anche le sigle.

## 2026-12-20: il microfono si sente; le app possono ascoltarlo e riascoltare

- **Il microfono**: il codec ES8311 manda il suo ADC su ASDOUT, che arriva al P4 su GPIO48; il ricevitore I2S prende i
  clock dal trasmettitore della cassa, quindi mentre qualcuno ascolta la cassa gira coi suoi zeri e l'amplificatore resta
  spento. Il DMA riempie un anello di otto blocchi da 5 ms (`InRing` in `fw/bsp/src/ring.rs`, aggiunto `read_with_eof`
  all'esp-hal: quello di serie chiede una fine ogni 4095 parole, troppo poche per un anello). Il task del suono prende i
  blocchi nuovi e ne mette un canale in una coda di due secondi.
- **Trovato coi dati grezzi** (prova `mic-test`, che accende il microfono 12 s all'avvio): con una fine ogni `2 * BLOCK`
  parole da 16 bit, come dice il manuale per `RX_EOF_NUM`, arrivavano 400 fini al secondo e metà di ogni blocco era
  memoria vecchia (picchi a 32768). Il contatore va a parole di 32 bit: con `4 * BLOCK`, 200 blocchi al secondo, 0 persi,
  i due canali uguali, rumore di fondo 76–171 di media e picchi di 300–900 in una stanza quieta.
- **ABI 12**: `LISTEN`, `HEARD`, `LEVEL` per il microfono, solo per le app col permesso `mic = yes` (si spegne da sé
  quando l'app si chiude); `TAPE`, `TAPE_LEFT`, `TAPE_STOP` per suonare campioni così come sono (mono 48 kHz, un secondo in
  coda), mescolati agli altri suoni verso la cassa e la trasmissione. Nell'SDK `sound::listen`, `heard`, `level`, `tape`;
  sul PC un microfono finto che i test riempiono.
- **`rusty-audio::wav`**: intestazione e lettura dei WAV (anche stereo, 8 bit, altre frequenze, portati a mono 48 kHz),
  passa-alto contro la corrente continua del microfono, normalizzazione a -1 dB, dissolvenze dove si taglia, forma
  dell'onda per lo schermo. 10 test.
- **Il suono costa meno**: nel ciclo delle voci attacco, decadimento e rilascio si calcolano una volta a blocco invece che
  con una divisione a campione, e la forma d'onda si sceglie fuori dal ciclo. Le musiche escono identiche bit per bit.
  Provato a mettere il sintetizzatore nella RAM interna: 4% in meno di costo, ma le app perdevano 8 KB di RAM interna e le
  pile dei giochi finivano in PSRAM; resta in PSRAM (la feature `ram` c'è per chi la vuole).
- **Pila dell'aiutante** da 5 a 6 KB: con le musiche ne restavano 148–200 byte; ora 1172.
- **Da fare**: l'app Registratore (il disegno va approvato a parole), e misurare sulla scheda il costo del suono con il
  ciclo nuovo.

## 2026-12-20: il suono di tutte le app e i giochi; la trasmissione si sceglie

- **Banche dei suoni, come i driver delle console**: un'app consegna una volta strumenti, effetti e brani
  (`SOUND/BANK`, formato `RSB1` in `rusty-audio/src/bank.rs`, letto senza fidarsi: 2000 banche rovinate a caso rifiutate),
  il sistema li copia in PSRAM e poi li suona per numero, mescolati coi suoni del sistema verso la cassa e la
  trasmissione. Ogni effetto ha volume, lato e trasposizione; i brani hanno strati (calmo, pieno, intenso) e sigle che
  suonano una volta; un'eco a ping-pong a tempo col brano (un ottavo puntato), con un filtro nel ritorno. All'uscita
  dell'app i suoi suoni sfumano e la banca si dimentica.
- **Musiche nostre** (chiptune, scritte come righe di tracker): Rusty-Cat ha un brano per mondo (il vicolo jazz in swing,
  i tetti lenti con la campanella e tanta eco, il porto in dodici ottavi) e tre sigle (traguardo, fine, a casa); Rustis
  una musica in Re minore che diventa intensa quando i blocchi arrivano a sei righe dalla cima, righe piene che salgono
  di un semitono a ogni combo; Troopers una marcia col rullante e la tromba a ogni ondata. Gli effetti si sentono dal
  lato dove succedono.
- **Le app**: le app d'ufficio fanno un clic quando un tocco cambia qualcosa e un tic a ogni tasto (lo vede `rusty-desk`
  da solo), salvataggio, errore; la Posta invio, posta nuova, cestino; la Foto scatto, ripresa, stop, cestino; i File
  fatto, cestino, fermato, errore. Diciannove suoni del sistema numerati (`Cue`) che ogni app può chiedere.
- **Il sistema**: pulsanti, righe, interruttori e tasti di `rusty-ui` si contano (`clicks`) e suonano; Wi-Fi e gamepad
  che si collegano o si staccano, e la password sbagliata.
- **Trasmissione** (approvata a parole: "puoi scegliere trasmettere audio video nessuno entrambi"): nelle impostazioni,
  Audio e video, Solo video, Solo audio, Niente. Il menu ha otto righe.
- **Misurato sulla scheda** (robot del lampo, trasmissione accesa): 11 app su 11; banche caricate in 1,1–2,8 ms; suono
  300–366 us a blocco da 5 ms coi brani (6–7% di un core); 668–1000 blocchi di suono trasmessi in 5 s coi giochi. Sul PC:
  nessun campione tagliato, neanche con gli effetti sopra al brano intenso. Costo: sul titolo dei giochi 7–11% di quadri
  in meno.
- **Da provare**: sentire le musiche con le orecchie (cassa o PC); la scelta della trasmissione premuta sul tablet.

## 2026-12-20: le app d'ufficio si riaprono; YouTube mette davanti la lingua del sistema

- **Trovato coi dati** (Tiziano: "tutte le app non giochi danno errore"): un dito finto (`lampo-test`, ora apre tutte le
  11 app) ha mostrato che Posta, PDF, Word, Excel e Presentazioni chiedevano due pile da 64-80 KB nella RAM interna, e
  con trasmissione, suono e AES ne restano 55-58 KB. **Corretto**: quando non entrano, le pile vanno in PSRAM, in fondo
  alla memoria dell'app, sotto il programma; sotto la pila 2 c'è memoria che l'app non vede, fra le due un vuoto
  vietato, e la pila 1 tocca il codice, così costano una voce della PMP in meno (col PDF erano finite: 20 su 19).
  Sulla scheda, trasmissione accesa: 11 app su 11 si aprono e si chiudono, l'ufficio con 18 voci della PMP su 19.
- **YouTube nella lingua del sistema**: la ricerca chiede a YouTube lingua e paese del sistema (cinese con Singapore:
  col paese CN la ricerca torna vuota, provato), poi mette davanti i video nella lingua del sistema, riconosciuta dal
  titolo (alfabeto per cinese e russo, parole brevi per le altre). Nelle risposte la lingua non c'è; misurato: lingua
  riconosciuta in 17-20 video su 20. Limite: alcuni titoli YouTube li traduce da sé (3 su 17 in una prova), e
  sembrano nella lingua del sistema.

## 2026-12-19: YouTube senza account, la ricerca (Y0 deciso, Y1a avviato)

- **Y0, decisione di Tiziano**: YouTube si legge dalle richieste interne del sito, come fanno NewPipe e Invidious, sapendo
  che è contro le condizioni d'uso. Niente account Google, niente chiavi.
- **Studio prima del codice**, dalle fonti aperte (yt-dlp `_base.py`, `_search.py`, `_tab.py`; NewPipeExtractor
  `YoutubeParsingHelper`, `ClientsConstants`, `YoutubeSearchExtractor`), poi una risposta vera guardata coi dati grezzi:
  oggi le voci sono `videoRenderer`, 20 a pagina, e la pagina dopo arriva con un gettone.
- **`rusty-web`** sa spedire un corpo (`POST`, intestazioni in più; dopo 301-303 si continua con `GET`, dopo 307 e 308 si
  rispedisce il corpo).
- **`rusty-tube`**: ricerca (anche nella forma nuova `lockupViewModel`), canali dai feed pubblici (anche solo video
  lunghi), miniature JPEG 320×180. Il JSON si legge senza copie e in un passaggio: 0,7 ms per una pagina da 650 KB sul
  PC. Dal PC: 20 video a pagina in mezzo secondo, con titolo, canale, durata e visualizzazioni.
- Nelle prove solo risposte scritte a mano: le risposte vere sono testi di altri e portano l'IP di chi chiede.
- Da fare per chiudere Y1a: gruppi di canali, playlist mista, preferiti e "dopo" sulla microSD, prova dalla scheda.

## 2026-12-19: il client HTTP e il lettore dei feed (N1 e N2, verso YouTube)

Primo passo di YouTube senza account (Y1a): le iscrizioni ai canali sono feed Atom, e servono un client HTTP e un
lettore di feed. Sono gli stessi pezzi dell'app Notizie.

- **`rusty-web`**: GET HTTP/1.1 su TLS, rinvii (anche relativi, RFC 3986 5.2), risposte a lunghezza nota, a pezzi o
  fino alla chiusura, gzip con controllo di CRC e lunghezza, limite di grandezza, tempo massimo, `ETag` e
  `If-Modified-Since`. Non sa che cos'è una rete: parla con un `Connect`. Sulla scheda è `net::Net` (presa di
  `rusty-sdk`, `rusty-tls` sopra). 13 prove contro un server finto che consegna 7 byte per volta.
- **`rusty-feed`**: RSS 2.0, Atom e RSS 1.0 con l'XML di `rusty-zip`. Date RFC 822 e RFC 3339, testo HTML reso semplice,
  immagine da `media:`, `enclosure` o prima `<img>`, campi di YouTube (`yt:videoId`, `yt:channelId`, visualizzazioni),
  ISO-8859-1 e windows-1252. Un feed tagliato dà le voci lette fino al taglio.
- **Sul web vero, dal PC**: il feed di un canale YouTube arriva in 73–122 ms e si legge in 0,24 ms. Vanno anche la
  playlist dei soli video lunghi (UULF), oEmbed e le miniature; la seconda richiesta con l'ETag risponde 304. Letti
  anche ANSA, BBC e The Verge.
- Tutti e due compilano per la scheda. Manca la prova dalla scheda, che verrà con l'app.

## 2026-12-19: la cassa sente tutto il mix; prova della cassa senza cassa

Con i fogli dati del codec scaricati (Everest ES8311 DS e User Guide, Espressif rev 7.0), lo studio è in
[studio-accelerazioni-audio.md](studio-accelerazioni-audio.md), sezione sul codec.

- **Il DAC dell'ES8311 è mono** e prendeva solo il canale sinistro: rullante e piatti, spostati a destra, uscivano
  più piano. Ora la cassa riceve la media dei due canali; la trasmissione resta stereo.
- **Rampa del volume nel codec** (0x37): 0,25 dB ogni 32 campioni, niente schiocchi quando il volume cambierà.
- **Rilettura di 6 registri** dopo l'avvio: 6 su 6 giusti.
- **Prova ad anello (`cassa-test`).** Il codec rimanda su ASDOUT quello che riceve, il P4 lo registra da GPIO 48 e lo
  confronta campione per campione: 15.360 su 15.360 giusti, in due giri, 12,7 ms dal calcolo al codec. Trovato
  coi dati: il ricevitore deve usare il clock del trasmettitore (`I2S_SIG_LOOPBACK`), altrimenti legge 2 bit fuori
  fase; e l'I2S non riempie sempre un descrittore di ricezione, quindi la registrazione si ricompone dalla parte
  scritta di ognuno.
- Compressore ed equalizzatore studiati: il primo servirà col volume regolabile, il secondo non si usa perché il formato
  dei coefficienti non è pubblicato.

## 2026-12-19: l'AES del chip sigilla la trasmissione; l'anello della cassa letto come dice il manuale

Prima lo studio, poi il codice: [studio-accelerazioni-audio.md](studio-accelerazioni-audio.md) passa in rassegna
l'AES (TRM cap. 28), le istruzioni vettoriali PIE (cap. 4), l'I2S (cap. 51) e i registri del DMA AHB, con le fonti.

- **Sigillo AES-256-GCM dal chip.** Il P4 fa GCM tutto in hardware, GHASH compreso. Il sigillo della trasmissione passa
  da ChaCha20-Poly1305 ad AES-256-GCM: sulla scheda l'AES del chip (`fw/net/src/seal.rs`, driver di esp-hal), sul PC
  `aes-gcm` in software (`rusty-cast`, tratto `Close`). Il numero usato una volta resta flusso + indice; i due flussi
  ora hanno per forza numeri diversi. Pacchetto pieno 63 us contro 165, blocco di suono 57 contro 116. Chip e software
  danno byte identici su 600 pacchetti, il vettore noto (McGrew e Viega, caso 14) è giusto sia sul chip sia nella prova
  di `rusty-cast`. Dalla scheda al PC 0 sigilli rifiutati.
- **Trovato coi dati: l'interruzione dell'AES lavorava sulla pila degli altri.** Facendo dormire il task della rete
  mentre il chip sigillava, il task del disegno ha finito la pila tre volte (riavvio prudente). Nel codice di esp-hal il
  gestore chiude e apre le operazioni dentro l'interruzione: oltre 850 byte, più la ROM della cache. Corretto in
  `vendor/esp-hal` con `AesDmaBackend::set_polled`: nessun gestore, la fine si legge dal registro di stato, e il driver
  resta pronto invece di rinascere a ogni pacchetto (costo fisso da 39 a 32 us). L'attesa ora gira nel task della rete,
  che ha 2,5 KB di margine. Dopo: 90 s col robot, nessun errore.
- **L'anello della cassa** (`fw/bsp/src/ring.rs`): per il manuale `OUT_DSCR` è il descrittore *successivo*, non il
  corrente (lo è `OUT_DSCR_BF0`, `OUT_DSCR_BF1` il precedente). Letti sulla scheda, i tre sono sempre tre blocchi di
  fila. Ora la posizione è BF0 e si scrivono solo i due blocchi dopo. Prima si poteva scrivere su BF1, forse ancora in
  uscita: un errore che senza cassa non si sentiva. Anche dopo un buco si azzerano solo quei due.
- **Misure**: suono nella trasmissione 82–93 us a blocco (prima 137–200); Rusty-Cat 254–306 quadri in 8,9 s (prima
  247), Rustis 250. Il motore AES occupa 1,4 KB di RAM interna. Nella build di prova il robot passa da 6 a 3 KB di pila
  (ne usa 0,4), così Rusty-Cat ha ancora i suoi 52 KB.
- **Non adesso**: PIE per il mix (il sintetizzatore è in virgola mobile, il guadagno sarebbe l'1–2% di un core mentre
  suona); il DSP dell'ES8311 (serve il datasheet, da scaricare col permesso). Prossimo passo di nucleo: una pila propria
  per le interruzioni, che toglierebbe il KB di riserva da ogni task e permetterebbe di dormire durante il sigillo.

## 2026-12-19: la cassa (tappa E): ES8311 a 48 kHz su un anello DMA

- **Il codec** (`fw/bsp/src/es8311.rs`): la sequenza di `fw/audio`, già provata sulla scheda a 16 kHz, portata a 48 kHz
  con MCLK a 12,288 MHz. Dalla tabella dei clock di Espressif (esp-adf `es8311.c`) la riga 12288000/48000 differisce
  dalla 16 kHz solo per `dac_osr` (registro 0x04 = 0x10). Si configura dal bus I2C del touch, un registro alla volta;
  all'avvio risponde con l'identità 83 11.
- **L'uscita** (`fw/system/src/sound.rs`): I2S0 col canale 0 del DMA AHB, amplificatore su GPIO11 acceso solo mentre
  suona (spento dopo mezzo secondo di silenzio, l'anello parte pieno di zeri contro lo schiocco). Mentre suona l'orologio
  è il DMA: si calcola un blocco quando ne ha liberato uno, 2 blocchi davanti, 10–15 ms tra il calcolo e la cassa.
  Buffer, mixer e blocco in PSRAM: alle app non si toglie RAM interna, tranne 64 byte di descrittori.
- **Trovato coi dati, un livello alla volta.** Col flusso DMA di esp-hal (`DmaTxStreamBuf`) il DMA si fermava 2–5 volte
  al minuto "15 ms dopo l'ultimo blocco", con il posto libero fermo a 960 byte. Nel codice di esp-hal: a ogni blocco la
  CPU invalida la riga dei descrittori, li modifica e la riscrive tutta. Se nel frattempo il DMA segna "finito" un
  descrittore vicino, la riscrittura lo cancella e quel posto sembra occupato per sempre. Con la PSRAM le righe sono da
  128 byte. Prima ho provato i descrittori nella RAM senza cache, ma il DMA AHB non accetta quegli indirizzi
  (DescriptorError). Poi la soluzione di ESP-IDF, un driver nuovo: `fw/bsp/src/ring.rs`, un anello chiuso di 4
  descrittori scritti una volta sola, senza controllo del proprietario né riscrittura dal DMA; la posizione si legge da
  `OUT_DSCR` del canale (PAC `ahb_dma::ch`), e la volta prima lascia un valore vecchio che si ignora finché il DMA non è
  sul blocco 0 o 1. Risultato: 0 ritardi su 12 partenze in 95 s col robot e la trasmissione accesa.
- **Misure**: sintesi 150–190 us a blocco sul core 0 (3–4% di un core, solo mentre suona; sul core 1 erano 82–98 us: il
  core 0 divide la PSRAM col codificatore); pila del suono 2,0 KB su 3. Rusty-Cat 247 quadri con trasmissione e suono,
  come senza suono.
- **Non provato**: sentirlo. La scheda non ha una cassa collegata; il percorso I2S→codec era provato in `fw/audio` con
  la copia interna del DAC.

## 2026-12-19: il suono nella trasmissione (T5): dalla scheda al PC, e niente pacchetti nel silenzio

- **Sulla scheda** (`fw/system/src/sound.rs`): un task a priorità 24 calcola un blocco da 5 ms con `rusty-audio` e lo
  consegna alla trasmissione. Gli effetti si chiedono da ogni parte con `sound::effect`: accensione (la firma), app
  aperta, chiusa, chiusa per un errore, arrivo di chi guarda. Mixer e blocco stanno in PSRAM; la pila è 3 KB (ne usa
  1,4: il seno di `libm` ne voleva 700 per ridurre angoli grandi, ora c'è un seno nostro con errore sotto 0,001 e un test).
  Per non togliere RAM interna alle app la pila del lampo scende da 4 a 3 KB e quella del log da 3 a 2 (misurate).
- **Nella trasmissione** (`fw/net/src/cast.rs`): un secondo flusso RTP, L16 (tipo 97), con la sua sorgente, il suo
  anello in PSRAM (64 blocchi, 320 ms da rimandare) e una coda da 8 blocchi tra il task del suono e la rete. Il suono
  passa prima del video e non aspetta il passo dei quadri. I NACK vanno al flusso giusto guardando la sorgente; il saluto
  porta i due indici.
- **Sul PC** (`rusty-cast-pc`): secondo ordinatore con richieste dei persi, un `ffplay` senza finestra per il suono
  (`--senza-audio` per spegnerlo), la registrazione in `<file>.s16be` accanto al video.
- **Misurato, e corretto coi dati**: col suono sempre acceso ogni blocco costava 137–200 us a sigillarlo (ChaCha20 in
  software) più un giro di rete, 200 volte al secondo, e Rusty-Cat perdeva un altro 13% (da 246 a 212 quadri). Lo stato
  dell'arte per il suono su RTP è non spedire il silenzio (DTX, RFC 3551): ora nel silenzio non si calcola e non si
  spedisce niente, e il primo blocco dopo porta il bit `marker`. Dal vivo il PC suona subito; nella registrazione la
  pausa si riempie contando dai tempi RTP. Risultato: Rusty-Cat torna a 236–248 quadri, la rete al costo di prima.
  Trovato anche un errore vero: un effetto appena chiesto non contava come "suona" e il task, addormentato, non partiva.
- **Da fare**: la cassa (ES8311, I2S); la musica dei giochi passa ancora dal costo pieno (2,7% di un core per il sigillo):
  il sigillo AES-GCM col DMA del chip la toglierà a video e suono insieme; nella registrazione unire suono e video (MKV).

## 2026-12-19: il suono di Rusty, il motore (tappa E, T5)

- **`crates/rusty-audio`**, senza sistema operativo e senza memoria dinamica: sintetizzatore chiptune con quadra a larghezza variabile e dente di sega corretti con PolyBLEP (niente armoniche che rimbalzano), triangolo, rumore da registro a 15 bit (normale e metallico), forma a tabella da 32 punti; inviluppo ADSR, vibrato con ritardo, arpeggio, glissato, quadra che si allarga. Mixer a 48 kHz stereo a blocchi da 5 ms (quelli della trasmissione), posizione a potenza costante, passa-alto a 10 Hz, saturazione morbida invece del taglio.
- **Brani a strati** scritti come righe di tracker (`C4`, `.`, `-`, `x`), letti mentre suonano: calma, piena, intensa; il cambio arriva a fine battuta. Gli effetti hanno voci loro (3 insieme, ognuno con uno strato sotto), il più vecchio cede il posto.
- **I suoni** (`sounds.rs`), approvati a parole: la firma Mi–Si–La–Mi all'accensione e alla trasmissione; tocco, apertura, chiusura, notifica, errore, rete collegata e persa, batteria; tutti in Mi. Il primo tema in Mi minore a 112 bpm, otto tracce su tre strati.
- **Misure** (`cargo run --release -p rusty-audio --example ascolta -- <cartella>`): 51 s di tema in 73 ms sul PC (0,14% di un core); tema a -13,7 LUFS, picco -2,5 dB; col tema intenso e tutti gli effetti sopra picco -1,7 dB, mai un taglio. 11 prove.
- **Da fare**: il suono sulla scheda (task, cassa ES8311), nella trasmissione e sul PC; quanto costa sul P4.


## 2026-12-19: la trasmissione coi giochi aperti; due pile su misura per le app

- **Provata in movimento** dal robot del lampo (`--features cast,lampo-test`): apre tre volte Rusty-Cat, poi Rustis e Rusty-troopers, mentre il PC riceve e registra. Prima i giochi non partivano: "Si è chiusa per un errore", perché con il riferimento del codificatore (72 KB) alle app restavano 44 KB di RAM interna, e Rusty-Cat ne chiedeva 2 × 36.
- **Pile su misura.** Ogni app ha due fili, e il secondo, l'aiutante, scende molto meno: nuova chiave `stack.helper` nella scheda (`rusty-bundle`), usata dal sistema per disporre le pile e da `tools/stacks.py` per verificarle. Misure statiche: Rusty-Cat 27,9 e 15,3 KB (ora 32 e 20), Rusty-troopers 26,3 e 13,8 (32 e 20), Rustis 13,2 e 1,2 (24 e 4). Pile dei task, misurate allo stesso modo: aiuto 8 → 5 KB, trasmissione 8 → 3, memoria 6 → 4, guardia 4 → 3. Con la trasmissione restano 55 KB per le app, senza 138.
- **Quadri buttati per niente.** Con un gioco aperto il codificatore "si fermava" 14 volte in 90 s: era il task, alla priorità più bassa, tenuto fuori dal core più di 200 ms; l'attesa guardava l'orologio prima del registro. Ora il registro si riguarda dopo la scadenza, e il task sta sopra lo schermo (`PRIO_CAST`, 23): ogni quadro gli costa pochi milionesimi. Il controllo dell'invio ogni 1 ms invece che 200 us. Dopo: 0 fermate.
- **Misure coi giochi**: 30 quadri/s fissi; con Rusty-Cat e il lampo 1,5–3,6 Mbit/s, quadro P 12–13,5 ms, raccolta sul PC 7–8,5 ms (mediana), 18–44 ms al 95%; 0–1 pacchetti persi ogni 5 s, recuperati col quadro chiave. Registrazione decodificata senza errori, gioco e lampo nitidi.
- **Il costo per il gioco**: Rusty-Cat fa 293–305 quadri in 8,9 s senza trasmissione, 244–248 con: −18%. Probabile causa la banda della PSRAM (lo schermo letto 30 volte al secondo, il riferimento in PSRAM). Da studiare.


## 2026-12-19: quadri P, la trasmissione scende da 13 a 0,12 Mbit/s

- **Quadri P nel codificatore** (`fw/bsp/src/h264.rs`, `encode`): sequenza del §37.7.1 passo 3 e di Espressif (esp-h264-component, letto e non copiato). Il GOP non finisce mai (`gop_num` 0); un quadro chiave rifà tutto e dà l'impulso `sys_rst_pulse`; un quadro P fa ripartire solo l'ingresso, il flusso, i dati del deblocking e l'intermedio; il riferimento continua da solo, ad anello.
- **Il blocco al primo quadro P**: il chip si fermava tutto e il watchdog lo riavviava. Un segnalino nella RAM LP (`h264::STEP`, sopravvive al riavvio) ha detto il passo: 209, codificatore al lavoro. La causa: il riferimento in RAM interna era di `3 × 16 × 16` byte per colonna, la finestra che il manuale dà per TX1. Ma RX5 ci scrive luma e croma, `3 × 16 × 24` (misura di Espressif): 24 KB scritti oltre la fine. Ora 72 KB, e il bit EOF sui canali in uscita come Espressif. Le attese di reset dei canali hanno un limite di 2 ms e dicono il canale e il suo stato.
- **Quadri chiave quando servono**: all'arrivo del ricevitore, quando lui ne chiede uno (`RCSI`, dopo un pezzo perso per sempre), dopo un errore e ogni 5 s. Il ricevitore intanto tiene ferma l'ultima immagine buona, invece di mostrare un quadro rovinato.
- **Misure** (schermo fermo sulla Home, 30 quadri/s): quadro P 11,3 ms, 460–840 byte; banda 112–200 kbit/s invece di 13 Mbit/s; sigillo 80 us a quadro invece di 7,6 ms; raccolta del quadro sul PC 6 ms di mediana, 14 ms al 95% (prima 18 e 75); 0 persi. 752 quadri P e 7 chiave registrati: ffmpeg li decodifica senza errori e l'immagine è pulita.
- **Da fare**: misure con lo schermo che si muove (giochi, scorrimento), controllo del bitrate, audio (T5).

## 2026-12-19: il tablet si vede sul PC (T1 provato, primi pezzi di T2 e T3)
- **Codificatore provato sulla scheda.** Il quadro di prova (un colore generato dal chip) e lo schermo vero escono H.264 validi: ffprobe li legge come Constrained Baseline 1024×600 livello 4.1, ffmpeg li decodifica senza errori. Schermo in **8,7 ms** a quadro, 47–53 KB a QP 26.
- **Trovato sulla scheda, un livello alla volta, coi registri grezzi:**
  - il chip non scrive né il codice d'inizio né l'intestazione NAL: comincia dall'intestazione di fetta. I byte anti-emulazione invece li mette lui;
  - i bit avanzati dell'intestazione (`SLICE_REMAIN_BIT`) stanno in alto nel loro campo da 8: col 17° bit messo in basso il chip scriveva 0;
  - `H264_DMA_PBYTE` (nel PAC, non nel manuale) dice i byte per pixel: col valore d'avvio (1,5) l'RGB565 si leggeva a righe sfalsate;
  - HB del canale TX0 è 96 / byte per pixel: 48 per RGB565, non il "16 × 4" del manuale (che vale per YUV420). Con 64 il quadro non finiva. Confermato dal codice aperto di Espressif (esp-h264-component, Apache-2.0), letto e non copiato;
  - le finestre di memoria del DMA restano ai valori d'avvio (tutta la memoria). Con quelle scritte da noi i descrittori erano rifiutati; la causa esatta non è isolata.
- **Trasmissione** (`fw/net/src/cast.rs`, feature `cast`): il ricevitore saluta sulla porta 5004, la scheda codifica il quadro sullo schermo (`panel::FRONT`, nuovo) e lo spedisce sigillato. L'anello di 512 pacchetti in PSRAM fa da coda e da memoria per i NACK, e un quadro nuovo parte solo quando il precedente è uscito tutto. Al saluto la scheda risponde con l'indice attuale, così un ricevitore arrivato tardi apre i sigilli.
- **Ricevitore per PC** (`crates/rusty-cast-pc`): riordino, NACK, ricomposizione, ffplay a schermo intero in bassa latenza, registrazione `.h264`, misure ogni 5 s. Per ora la chiave di prova si legge nel log seriale; l'abbinamento col codice la sostituirà.
- **Misure** in bench: 30 quadri/s, 12,6 Mbit/s, raccolta del quadro 17 ms (mediana). A tratti perdite e cali (6–22 quadri/s): con solo quadri I da 52 KB il Wi-Fi è al limite. Prossimo: quadri P.
- **Il ritardo che cresceva** (visto sul PC: "funziona ma iperlagga"): il flusso grezzo non porta i tempi, ffplay lo mostrava a 25 quadri/s (ffprobe: `avg_frame_rate=25`) mentre ne arrivavano 30, e la coda cresceva di 5 quadri ogni secondo. Ora `setpts=0`: ogni quadro appena decodificato. E la scheda spedisce un pacchetto ogni 450 us invece che a raffica: da 4–30 quadri/s con fino a 933 persi in 5 s, a 28–30 quadri/s stabili con 0–73 persi.
- **Rete:** dietro un ripetitore Wi-Fi il PC non raggiunge la scheda (ARP irrisolto); sulla rete principale sì.
- Deciso: si trasmette tutto lo schermo, sistema compreso; un interruttore nelle impostazioni sceglie se trasmettere in LAN.

## 2026-12-19: il codificatore H.264 nostro, scritto (T1, da provare sulla scheda)
- **Intestazioni nostre** (`rusty-cast::syntax`): SPS, PPS, intestazione della fetta, exp-Golomb, byte anti-emulazione. Baseline vincolato 4.1, un solo riferimento, `pic_order_cnt_type` 2, `frame_num` su 4 bit, 8 righe tagliate in fondo per 1024×600. 4 prove; `ffmpeg` legge SPS e PPS senza errori.
- **Driver** (`fw/bsp/src/h264.rs`), dai registri del manuale, senza la libreria di Espressif: orologio dal PLL a 240 MHz, finestre di memoria del DMA, 9 canali coi descrittori a 4 parole (figura 37.5-3 estratta dal PDF: il testo non dà la posizione dei bit), sequenza del quadro I del §37.7.1, attese che dicono dove si ferma, registri grezzi in caso di blocco.
- **Scoperta**: il codificatore accetta anche RGB565 (`A_ORI_COLOR_SPACE` = 1, nel PAC ma non nel riassunto del manuale): lo schermo entra senza la PPA e senza copie. E il canale TX0 ha un modo di prova che genera un colore: primo collaudo senza toccare la memoria.
- **Prova** `h264-test` (fw/system): un quadro di prova e uno dello schermo, il flusso nel log in esadecimale; `tools/h264dump.py` lo rimette in file e lo passa a ffprobe.
- **Da fare**: la scheda non era collegata al PC; prova, poi quadri P, poi la misura del tempo per quadro.

## 2026-12-19: la trasmissione, il protocollo (piano T, parte di T2)
- **Piano T** ([piano-trasmissione.md](piano-trasmissione.md)): il tablet trasmesso su Fire TV e PC, audio e video, con app di ricezione nostre (schermo intero, registrazione). Strada scelta: H.264 dal codificatore del chip, suono senza compressione, UDP cifrato, latenza sotto i 40 ms. Prima a 1024×600; il disegno in scala (1536×900 trasmesso, la PPA che rimpicciolisce per lo schermo del tablet) viene dopo.
- **Verifica iniziale di T0**: il manuale del chip (revisione 1.3) ha il capitolo 37 sul codificatore H.264, coi registri; il driver si può scrivere senza la libreria di Espressif. Secondo le note di `esp_h264`, sul P4 non si forza un quadro chiave: la ripresa dopo le perdite va cercata nei registri. Il manuale non è ancora scaricato: serve il permesso.
- **T0, manuale letto** ([verifica-h264.md](verifica-h264.md)): codificatore Baseline 4.1, al più 1080p a 30 quadri (62,7 milioni di pixel al secondo); lo schermo a 1024×608 e 60 quadri ne usa il 60%. La PPA scrive lo YUV 4:2:0 del chip partendo da RGB565: nessun pixel passa dalla CPU. Intestazioni, bitrate per quadro e scelta dei quadri I sono del software, cioè nostri. Da provare sulla scheda: intestazione NAL e byte anti-emulazione, formato d'ingresso, quadro I a comando.
- **`rusty-cast`**, nuovo: intestazione RTP (RFC 3550), H.264 a pezzi FU-A (RFC 6184), suono L16 (RFC 3551), sigillo ChaCha20-Poly1305 su ogni pacchetto (l'intestazione resta leggibile ma entra nel sigillo), anello degli ultimi 128 pacchetti per rimandarli, richieste dei persi col NACK di RTCP (RFC 4585), ricevitore che riordina e smette di aspettare dopo `patience`, ricomposizione delle unità NAL. Chi trasmette non usa memoria dinamica e si compila per la scheda.
- **Prove** (11): 240 quadri su una rete finta col 3% perso, l'1% raddoppiato e l'ordine scambiato, passando il giro del contatore a 16 bit. Con le richieste arriva tutto identico e in ordine (84 chiesti, 57 recuperati, 0 persi). Senza richieste, 50 pacchetti persi e 587 unità su 632, ma nessuna rovinata. Pacchetti toccati o con un'altra chiave: rifiutati.
- **Resta**: abbinamento col codice di 4 cifre (serve uno scambio di chiavi che resista a chi si mette in mezzo: SPAKE2 o CPace, da scegliere), il NACK sigillato, la rete sulla scheda, e la misura del costo del sigillo sul P4.

## 2026-12-18: lancio pubblico e piano dei driver
- **Repository pubblico** su GitHub, release `v0.1.0`; README in inglese e in italiano, licenza MIT oppure Apache-2.0, documentazione curata.
- **Piano dei driver** ([driver.md](driver.md)): staccare i driver del P4 in crate indipendenti.
- **Ricerca per la fase 1 (JPEG)**, 2026-12-18. Parole cercate: proposte aperte di esp-hal con «jpeg»; GitHub «esp32p4 jpeg»; crates.io «esp32p4 jpeg» ed «esp32-p4». Risultato: [proposta #7010](https://github.com/esp-rs/esp-hal/pull/7010) aperta, decodifica intera col chip, provata su scheda EV; nessun crate. Deciso: prima la fase 2; per il JPEG si offre la decodifica a fasce come aggiunta alla #7010 (commento inviato).
- **Ricerca per la fase 2 (`rusty-ppu`)**, 2026-12-18. Parole cercate: GitHub «esp32p4 ppu», «esp32-p4 sprite engine rust», «esp32 tile sprite engine rust no_std», «PIE SIMD esp32p4 rust graphics»; crates.io «ppu», «sprite engine no_std», «tile engine embedded». Risultato: emulatori di PPU di console, motori per un core, driver di schermi; niente di simile. Il nome `rusty-ppu` è libero.
- **Fase 2 chiusa**: prova sulla scheda passata (parallasse 4,95 ms, Mode 7 5,50-5,55 ms, 60 quadri al secondo) e [`rusty-ppu` 0.1.0](https://crates.io/crates/rusty-ppu) pubblicato su crates.io.
- **Ricerca per la fase 3 (camera)**, 2026-12-18. Parole cercate: proposte di esp-hal «csi», «isp», «camera», «ov02c10»; crates.io «ov02c10», «esp32p4 isp», «mipi csi», «isp»; GitHub «ov02c10». Risultato: la cattura CSI di esp-hal è divisa in più proposte (#6911 aperta), con l'ISP in bypass; nessuno ha l'ISP a colori o l'OV02C10 come crate. La nostra tabella del sensore viene da `esp_cam_sensor` di Espressif (Apache-2.0): va citata così. Un driver OV02C10 in Rust esiste solo sotto GPL ([driver.md](driver.md)).
- **Fase 3, i due crate della camera** (2026-12-18): `drivers/ov02c10` (Apache-2.0, per la tabella di Espressif) e `drivers/esp32p4-isp` (MIT o Apache-2.0). Il sistema li usa già; installato. Manca la prova in buona luce e la risposta dell'autore della #6739, prima di pubblicare.
- **Prova della camera in buona luce superata** (2026-12-18): 30 quadri al secondo con i due crate, colori buoni ([bench](bench/bench.md)).
- **Fase 3: pubblicati `ov02c10` 0.1.0 e `esp32p4-isp` 0.1.0** su crates.io (2026-12-18), tag `ov02c10-v0.1.0` e `esp32p4-isp-v0.1.0`.

## 2026-12-19: le impostazioni col gamepad (J4, senza Wi-Fi e Bluetooth)
- Le impostazioni hanno il loro `Focus`: ogni pagina dice dove stanno i suoi controlli (`controls`: menu, schermo, lingua,
  sistema, camera, memoria, ora; "Indietro" per ultimo). Frecce e levetta spostano la scintilla, A preme il controllo
  scelto con un tocco finto (giù e su al centro: fa esattamente ciò che fa il dito), B torna indietro. Sui cursori
  (luminosità, le quattro regolazioni della camera) destra e sinistra spostano il valore di un passo.
- Entrando in una pagina col gamepad si sceglie il primo controllo; tornando al menu, la voce da cui si era entrati. Un
  pulsante che sparisce (formattare, ricominciare) sposta la scelta su uno che c'è. Il dito fa sparire il segno.
- La home ricorda se l'ultimo comando è venuto dal gamepad: le impostazioni aperte con A o X arrivano già con la scelta.
  I passi del gamepad, a impostazioni aperte, vanno a loro (prima arrivava solo B).
- La scintilla gira due volte, non quattro: poi si ferma.
- Prove: `the_gamepad_alone_walks_every_settings_page` apre ogni pagina dal menu e torna, regola luminosità, spegnimento
  e lingua senza dito. La prova a caso delle fasce ora usa anche il gamepad (frecce e tasti tenuti): ogni quadro è uguale
  al ridisegno completo, scintilla compresa.
- Quella prova ha trovato un difetto vecchio della home: con il dito tenuto su un'app mentre il gamepad cambiava mondo, si
  apriva la cartella di un'app che nel mondo nuovo non c'è, e lo schermo restava vuoto. Ora la cartella si apre solo se
  l'app c'è ancora, e si chiude se un cambio di mondo la toglie.
- Il controllo scelto si schiarisce appena (1/15 verso il bianco, testo compreso), quando la pista nuova è accesa. Il
  controllo si ridisegna solo mentre la scelta cambia (280 ms); mentre la scintilla gira, solo la pista.
- La prova a caso (anche con 40 semi, 100.000 passi) ha trovato due casi in cui il segno lasciava pixel vecchi: il dito
  che lo toglie dopo che la zona era già stata segnata, e la zona uguale a quella di prima con il contenuto cambiato.
  Ora la zona si segna dopo ogni cambio (`sync_spark`, anche dopo i passi del gamepad) e `Spark` sa che la scelta è
  cambiata (`moved`).
- **Manca**: Wi-Fi e Bluetooth (liste e tastiera).

## 2026-12-19: il fuoco comune (J2)
- `rusty_ui::focus`: ogni schermata dà i rettangoli dei suoi controlli; `nearest` sceglie il più vicino nella direzione
  chiesta. Conta chi sta davanti (centro e bordo lontano oltre quelli di partenza); vince la distanza in avanti più il
  doppio di quella di fianco, e a parità il centro più allineato, così in una colonna si resta nella colonna.
  `Focus` tiene la scelta e la sua scintilla (`set`, `step`, `drop` quando si torna al dito, `follow` quando i controlli
  si spostano).
- `Steer` dà anche `Step::Across`: frecce destra e sinistra, e la levetta sinistra di lato, con la stessa ripetizione
  (400/130 ms). Prima le frecce di lato erano scartate. La home, che di lato non va, guarda solo su e giù
  (`holding_up_down`): una levetta spinta di lato lì non ridisegna niente (la prova `stick_movements_cost_nothing_here`
  se n'è accorta).
- Prove: da ogni controllo si arriva a ogni altro nel menu delle impostazioni, in una riga sotto un cursore largo e in una
  griglia sfalsata; i rettangoli vuoti non si scelgono.

## 2026-12-19: la scintilla, proposta (J1)
- `rusty_ui::spark::Spark`: il segno del controllo scelto col gamepad. Una pista verde di 2 pixel sotto il controllo, con
  le piazzole alle estremità; una scintilla con la coda la percorre (0,9 s, poi una pausa). Quando la scelta cambia, la
  scintilla corre su un filo (lungo la pista vecchia, nel margine a sinistra, lungo la nuova: 170 ms) e la pista nuova si
  accende da sinistra (110 ms); il controllo scelto si schiarisce di 3 quindicesimi (`Spark::lift`).
- Efficienza: si ridisegnano solo la pista e il filo (`Spark::area`, poche righe); dopo due giri la scintilla si
  ferma e non si ridisegna più niente finché la scelta non cambia.
- Prove: ciò che si disegna resta nella zona dichiarata, in ogni istante di un passaggio; dopo i giri si ferma; si
  accende solo il controllo scelto. Foto: `sim/tests/spark.rs` → `target/sim/scintilla.png`, mandata a Tiziano.

## 2026-12-19: le parole in un file per lingua (L2)
- Le 129 voci dell'interfaccia non sono più coppie italiano-inglese: `Text` è solo l'elenco, e le parole stanno in
  `crates/rusty-ui/src/strings/`, un file per lingua. Italiano e inglese hanno ogni voce, e il compilatore controlla che
  non ne manchi una. Tedesco, francese, spagnolo, cinese e russo arrivano voce per voce (L5); finché una manca, si legge
  in inglese (`Text::get`), e `Text::translated` dice se c'è già.
- Prove: una lingua di `Lang::READY` non può avere voci mancanti; per le altre la prova stampa quante ne hanno (oggi 0
  su 129). La prova di prima, che ogni parola si disegna, ora passa per ogni lingua.
- Le stesse parole di prima in italiano e inglese: nessuna schermata cambia.

## 2026-12-19: le lettere d'Europa e il cirillico nell'interfaccia (L3)
- `tools/fontgen` disegna anche Latin Extended-A (U+0100-017F), il cirillico U+0400-045F (russo, ucraino, serbo,
  bulgaro) e le virgolette „ ‚ ‹ ›: 432 glifi per misura invece di 204. Manca solo ŉ, fuori uso, che Inter non ha: al
  suo posto il segno di sostituzione. Gli indirizzi dei glifi passano a 32 bit (il titolo è 130 KB).
- Prove: ogni lettera di tedesco, francese, spagnolo, polacco, ceco, ungherese, turco, russo, ucraino e serbo ha la sua
  immagine nelle tre misure; foto `target/sim/lettere.png` (`sim/tests/letters.rs`).
- Peso: caratteri dell'interfaccia da 101 a 242 KB; il sistema da 30,3 a 31,1 MB. Le app della scrivania ne portano una
  copia: File e Posta +152 KB, W0rd +73 KB. **Da fare**: il sistema presta i caratteri dell'interfaccia alle app, una
  copia sola, come già quelli di `rusty-type` (`Start::fonts`).

## 2026-12-19: sette lingue nel modello (L1)
- `rusty_ui::strings::Lang` ha sette voci con un numero fisso: 0 italiano, 1 inglese, 2 tedesco, 3 francese, 4 spagnolo,
  5 cinese, 6 russo. I numeri salvati prima (0 e 1) restano validi; uno sconosciuto vale italiano.
- `Lang::words()`: la lingua in cui ci sono le parole. Finché una lingua non è tradotta (L5) si legge in inglese.
  `Lang::comma()`: la virgola dei decimali, giusta già per tutte e sette. Nelle impostazioni si scelgono solo le lingue
  di `Lang::READY` (oggi italiano e inglese): nessuno sceglie il tedesco per poi leggere l'inglese.
- Contratto delle app alla **versione 10**: `Start::lang` non cambia significato (0 italiano, 1 ogni altra), e il campo
  nuovo `Start::language`, in fondo alla struttura (offset 116, 120 byte in tutto), ha la lingua vera. Un'app fatta prima
  mostra l'inglese a chi ha scelto il tedesco. L'SDK dà `App::language`; `App::english` vuol dire "non italiano".
- Sistema, scrivania delle app, Posta, File, W0rd, Xc3l, Pr3z passano dal numero della lingua. Il foglio di calcolo
  tiene i separatori delle sue formule (italiane o inglesi) finché non ne conosce altre.
- Prove: tutto il workspace, il simulatore, le librerie delle app; sulla scheda il sistema parte con la lingua salvata.

## 2026-12-19: il lampo dell'apertura, veloce; Home Assistant nel piano
- **Il lampo**: al tocco su un'icona parte un fulmine verso il centro, uno scoppio con l'onda, poi un nucleo che pulsa
  finché l'app non mostra il suo primo quadro. Il disegno è `rusty_ui::bolt`, puro e provato sul PC; il compito
  `fw/system/src/lampo.rs` lo dipinge sul quadro della home a schermo, a fasce di 20 righe, dietro al pannello che legge.
  Tiziano: «le aperture ora sono PERFETTE».
- Misurato quadro per quadro sulla scheda, un livello alla volta (numeri in [bench](bench/bench.md)):
  - **Fermate di 0,4-1,7 s**, anche con Rustis: fra due quadri l'indirizzo del DMA del pannello resta vicino all'inizio del
    primo buffer, e il lampo aspettava una riga 600 che non arrivava. Ora conta i giri del pannello (`Scan`): un giro nuovo
    solo passando dalla metà di sotto a quella di sopra. Un quadro per giro, e una fascia solo se il pannello non la
    raggiunge mentre si disegna.
  - **Disegno lento** (11,5 ms il nucleo, 67 ms il quadro più caro): la luce si accumula in un buffer di un byte per pixel
    nella RAM interna (20 KB), e la PSRAM si tocca una volta per pixel; si rimette pulito solo dove la luce non c'è più;
    ogni figura scrive una riga intera di buffer per volta, senza controlli per pixel; le linee visitano solo i pixel
    dell'alone (la capsula tagliata riga per riga, provata contro il calcolo pixel per pixel su 1000 tratti); gli archi
    sono 4 corde invece di 12; l'onda arriva a 220 pixel invece di 300. Ora il nucleo costa 6,9 ms, il quadro più caro 36.
  - Il risultato è identico pixel per pixel a prima del buffer di luce: la rampa cresce in ogni canale, quindi sommare la
    luce più forte è lo stesso che tenere la somma più chiara.
- Nuova prova `--features lampo-test`: un dito finto mette nel fuoco Rusty-Cat, Rustis e Rusty-troopers
  (`HomeScreen::aim`) e li apre e chiude; nel log restano i quadri del lampo.
- `tools/stacks.py` riconosce il compito del lampo; pila del lampo da 8 a 4 KB (ne usa 1,7). Rusty-troopers: pila da 24 a
  32 KB, perché ne usava 21,9 e il sistema avvisava.
- **Home Assistant** nel piano (sotto-piano H in [piano-lingue-notizie-youtube.md](piano-lingue-notizie-youtube.md)): il
  server di casa di Tiziano risponde in rete locale; WebSocket, accesso col login di Home Assistant, mDNS, stati e comandi.
- Resta: Rusty-Cat si apre in 3,1 s col lampo, perché il lampo divide il core col caricamento del gatto. Per scendere
  ancora: la posa in PSRAM e le figure con le istruzioni vettoriali del chip (PIE), come la PPU.

## 2026-12-19: piano per controller, lingue, Notizie e YouTube
- [piano-lingue-notizie-youtube.md](piano-lingue-notizie-youtube.md): il controller in tutte le app, sette lingue (italiano,
  inglese, tedesco, francese, spagnolo, cinese, russo), un lettore RSS e un'app YouTube. Per YouTube due vie da scegliere: l'API
  ufficiale, che non dà il video, o le pagine del sito, contro le sue condizioni d'uso.

## 2026-12-19: via la Sandbox e l'officina
- Il mondo **Sandbox** non c'è più, e con lui Progetti (l'officina), Prova (le scene della PPU) e Pubblica: l'officina
  dipendeva da un PC acceso, e il tablet deve bastare a se stesso. Cancellati anche il build server sul PC
  (`tools/build-server`), il filo cifrato che usava solo lui (`rusty-link`), le loro prove nel simulatore e due icone.
  [ADR 0024](adr/0024-l-officina-delle-app.md) superata; il codice resta nella storia di git.
- La prova della home che chiedeva un programma ora usa Rustis. Le prove di `rusty-ui` passano tutte.
- Il generatore di icone (`tools/fontgen`) non si compilava già prima: due funzioni `picture`. Quella del mondo Foto
  ora si chiama `photo`; tolta anche `install`, che nessuno usava.

## 2026-12-19: Rusty-troopers non cade più all'avvio; pila misurata e conti veloci per tutte le app
- Rusty-troopers si chiudeva prima del primo quadro: "scrittura vietata" sotto la pila. Dati grezzi: il ciclo principale
  teneva 12,5 KB di pila (prima delle scritte Bangers 9,9) e il disegno della PPU 13,4: più dei 24 KB della scheda.
  Lo scrittore di caratteri (`rusty_fx::Writer`, 4,2 KB di tabelle) passava per la pila di chi lo crea: ora le tabelle
  stanno sul mucchio, e il ciclo di Troopers scende a 7,5 KB (20,9 su 24 col disegno). Scendono anche il gatto e Rustis,
  e ogni app che scrive.
- Per tutte le app: alla chiusura il sistema scrive nel registro quanta pila hanno usato i due fili (la pila parte azzerata,
  si cerca la prima parola scritta dal fondo), avvisa sopra l'85%, e se un'app cade sotto la pila dice che è finita la
  pila e quanta ne aveva.
- `rusty-math`: radice (`fsqrt.s` del chip), seno, coseno, floor, ceil, round, trunc, hypot in precisione singola, per
  tutte le librerie e le app (foto, pdf, prez, word, show, pen, demo, i tre giochi); prima erano `libm`, in software e il
  seno in doppia emulata. Uguali a `libm` all'ultimo bit dove sono interi, seno e coseno entro 2·10⁻⁶ (oltre 4096 rad
  pensa `libm`). I conti in doppia del foglio di calcolo restano a `libm`: il P4 ha solo la precisione singola.

## 2026-12-19: il corvo dei tetti
- Sui tetti il cane diventa un corvo (`toon::Critter`): cammina impettito verso il gatto gracchiando, schiacciato apre le
  ali, poi vola via sbattendole e si spiaccica contro il comignolo, e resta seduto con gli occhi a spirale. Stesse mosse
  e stessa scatola d'urto del cane (il corpo è della stessa misura). Si rifà sull'altro core insieme allo scenario,
  solo quando cambia chi insegue.
- Memoria: al cambio di mondo per un momento ci sono due scenari e due inseguitori, il picco va da 3046 a 5464 KB; la
  prova ora fa i due cambi e la scheda chiede 8704 KB (le altre app arrivano a 20 MB).

## 2026-12-19: Rusty-Cat a nove livelli, coi mondi a giro
- Nove livelli: vicolo, tetti, porto, poi di nuovo, più in fretta (scelto dalla persona: "mondi a giro"). Ogni livello è un
  poco più difficile del precedente (`game::level`): velocità da 5,2-6,8 a 6,4-8,2, ostacoli più fitti e più cattivi; con
  l'autista delle prove ognuno dura da 65 a 80 s.
- I disegni divisi: `art` ha gli attrezzi e ciò che è uguale ovunque (piani, sprite, tavolozza comune, pesci e topi), ogni mondo
  in `world/` il suo scenario (`Looks` → `Scene`). Il vicolo spostato è identico punto per punto: stessa impronta di tile,
  mappe e tavolozza prima e dopo.
- Il cambio di scenario lo fa l'altro core mentre è a schermo il cartello del livello; si continua quando è pronto.
  Tetti e porto per ora sono ancora il vicolo.

## 2026-12-19: il Bluetooth non cade più quando un'app lavora, e il tombino toglie una vita sola
- Aprendo Rusty-Cat il gamepad si staccava per un attimo (`collegamento chiuso, motivo 0x8`: scaduto). Il secondo filo delle
  app gira nel compito "aiuto", priorità 20, sul core della radio (10): 1,6 s di personaggi senza lasciarle il core. Ora il
  sistema lo fa girare a priorità 9 (`app::SECOND_PRIO`, controllata contro `PRIO_NET` quando si compila) e poi riprende la sua.
  Il nucleo ha `rusty_rt::set_priority`, con la regola in `rusty_kernel::sched::set_prio` provata sul PC.
- Rusty-Cat: caduti in un tombino si rimbalza da sotto la strada; al passo dopo il gatto era ancora sotto, e il gioco lo
  credeva di nuovo dentro un tombino anche dove non c'era: ricadeva, e la caduta azzerava pure l'invulnerabilità. Tre vite
  per un tombino. Ora si affonda solo scendendo, sopra un tombino; prova `dal_tombino_si_esce_con_una_vita_sola_in_meno`.
- La fine della partita dice anche il costo dei pezzi di un quadro: passi del gioco, scritte, scena, attesa dello schermo.

## 2026-12-19: Rusty-Cat si apre in 1,7 s invece di 5,9
- Sul tablet il gatto preparava i disegni in 5,9 s, senza segni sullo schermo. Misurato a pezzi: sfondi 3,2 s, personaggi 2,5 s.
- `rusty_fx::math`: radice quadrata con `fsqrt.s` del chip (`libm` la faceva in software anche sul RISC-V), parte intera
  senza `libm`, seno e coseno a polinomio con riduzione di Cody e Waite (scarto sotto 2·10⁻⁶ da `libm` fino a 5000 radianti).
  Li usano i tre giochi e `rusty-fx`. Il Rust stabile non mostra `target_feature = "f"`: l'unità in virgola si riconosce da `zicsr`.
- Rusty-Cat disegna i personaggi sull'altro core (`aside`) mentre questo fa sfondi e scritte: 1482 e 1630 ms in parallelo.
- I due core ora sono pari: per scendere ancora bisogna fare meno lavoro sul tablet (disegni preparati quando si compila).

## 2026-12-19: le scritte dei giochi a cartone animato
- I tre giochi scrivono con **Bangers** (SIL Open Font License, `crates/rusty-fx/assets/`), scelto fra quattro caratteri liberi
  provati nel gioco vero: Luckiest Guy, Titan One, Lilita One, Bangers. Tutti hanno le lettere accentate.
- `rusty_type::Type::custom` e `rusty_fx::Writer::with_face` / `Writer::cartoon`: un'app può scrivere con un carattere suo, che sta
  nel suo programma (circa 90 KB); le altre app continuano con Inter, dal sistema.
- Rusty-troopers scriveva con le lettere già pronte dell'interfaccia: ora ha le sue scritte in maschere come gli altri due giochi,
  con l'ombra sotto, rifatte solo quando un numero cambia. Le scritte piccole di Rusty-Cat e Rustis sono un poco più grandi.

## 2026-12-19: Rusty-Cat a tre livelli
- **Il problema**: alle velocità alte Rusty-Cat non si seguiva più. Nel simulatore il costo di un quadro non cresce con la velocità
  (circa 0,6 ms sul PC a ogni velocità, con sprite, personaggi e scintille misurati insieme): il difetto non è il disegno, ma la
  strada che salta avanti quando un quadro arriva tardi, sempre più lunga quanto più si corre (fino a 10 punti a passo, 15,5 le
  sagome davanti).
- **Tre livelli** (`apps/src/rusty-cat/src/game.rs`, `LEVELS`): velocità da 5,2 a 7,0, da 5,6 a 7,6, da 6,0 a 8,2. La massima arriva
  all'80 % del livello; prima del traguardo 900 punti di strada libera. La difficoltà sale con gruppi di ostacoli peggiori e più fitti
  (spazi al 100, 90, 80 %). Al traguardo 250 punti per il numero del livello, poi il cartello del livello dopo con vite e punti;
  dopo il terzo "Il gatto è a casa!" e il record. Con il giocatore automatico delle prove i livelli durano 80, 89 e 96 s.
- **Il quadro fra due passi**: il gioco va a passi fissi di 1/60 s, lo schermo no. Ora telecamera, piedi del gatto, cani e topi si
  disegnano dove sarebbero all'ora del quadro (`Stage::set_at`), quindi un quadro in ritardo non fa più saltare la strada.
- **Il registro** dice per ogni livello finito o partita persa: quadri, costo medio e massimo del disegno, ogni quanto si mostra un
  quadro e il più lento, passi recuperati. Da leggere sul tablet.
- Gli scenari dei livelli 2 e 3 sono ancora quelli del vicolo: i nuovi si disegnano dopo il sì all'idea.

## 2026-12-18: i giochi con nomi nostri anche dentro
- Le cartelle, i crate e gli id dei due giochi portavano ancora i nomi di giochi che esistono: ora sono `apps/src/rusty-cat`
  (`rusty.games.cat`) e `apps/src/troopers` (`rusty.games.troopers`), con `games.suite/rusty-cat.app` e `troopers.app` e le prove
  `sim/tests/rusty_cat.rs`, `rusty_cat_memoria.rs`, `troopers.rs`. I nomi sullo schermo non cambiano.
- Con l'id nuovo i record salvati prima non si leggono più: si riparte da zero, per scelta.

## 2026-12-17 (notte): memoria delle app, Foto e Video, tocchi, Rustis
- **PDF ed Excel cadevano per la memoria** ([ADR 0025](adr/0025-i-programmi-grandi-sulla-microsd.md)): i programmi dell'ufficio ora si
  copiano all'avvio in `rusty-thing/programmi` e la loro PSRAM va alle app, circa 8 MB in più. Si aprono dalla microSD controllando
  l'impronta SHA-256.
- **Foto e Video** ([ADR 0026](adr/0026-foto-e-video-sulla-microsd.md), `apps/src/foto`, `apps/foto.suite`): un universo con due mondi.
  Camera con anteprima del sistema, autoscatto, lampo e miniatura che vola alla galleria; galleria a quattro colonne con inerzia; vista con
  scorrimento fra le foto, zoom con due dita o due tocchi, cestino con conferma; lettore dei video con barra da trascinare. Chiamate nuove
  `CAMERA`, `SNAP` e `file::PATCH` (ABI 9). Provate nel simulatore (`sim/tests/foto.rs`, `sim/tests/foto_video.rs`) e sul tablet (foto da
  380 KB compresse in 23 ms).
- **Tocchi persi nella schermata iniziale**: il sistema ora mette in fila i tocchi (`fingers::Queue`), e le icone si prendono più da lontano
  (`REACH = 78`). Il registro scrive ogni tocco (`home: Down/Up`).
- **Memoria e pila dei giochi**: Rustis e Rusty-Cat cadevano per mancanza di memoria; quote nelle schede e prove che le misurano
  (`sim/tests/*_memoria.rs`). `tools/stacks.py` misura anche la pila delle app.
- **Rustis**: tasti in fondo ai pannelli, da tutte e due le parti sinistra, giù veloce, destra; sopra, i giri; sotto tutto la barra che fa cadere.
- **Il tasto Esci** è lo stesso in tutti i giochi (`rusty_fx::Exit`).
- `apps/src/carico` e `tools/sdload.py`: un sistema di una volta che scrive file sulla microSD dal PC.

## 2026-12-17 (sera): Rustis e Rusty-Cat
- **Rustis** (`apps/src/rustis`): blocchi che cadono, con regole del genere (sacchetto da sette, rotazione coi calci, pezzo da parte,
  cinque prossimi, fantasma) e disegni, nome e colori nostri. Tre tasti tondi per lato: a sinistra sposta, gira e giù veloce verso
  sinistra, a destra lo specchio; in più si trascina il pezzo col dito, si tocca per girare, si scorre giù per farlo cadere e su per
  metterlo da parte. Sfondo pre-calcolato, blocchi lucidi, scintille, scie e scritte con alone. Si ridisegnano solo le fasce che cambiano
  (`rusty_fx::Dirty`): in pausa lo schermo non costa niente.
- **Rusty-Cat** (`apps/src/rusty-cat`): un gatto rosso corre sotto la pioggia per i vicoli. Sette piani di parallasse sulla PPU (cielo,
  città lontana, palazzi, facciate, marciapiede, strada con scorrimento riga per riga sul percorso vettoriale, sagome davanti al gatto),
  coni di luce dei lampioni, pioggia, scintille. Sul titolo il gatto corre da solo.
- Nuovo `crates/rusty-fx`: fusioni RGB565, scritte come maschere con alone, scintille, fasce sporche nei tre framebuffer.
- Provati nel simulatore (`sim/tests/rustis.rs`, `sim/tests/rusty_cat.rs`, immagini in `target/sim`) e installati sul tablet.
  **Da provare a mano**: tasti e gesti col dito, costo per quadro (lo scrive il registro a fine partita), joystick.

## 2026-12-17 (pomeriggio): luce dei menu, Outlook
- **Toolchain**: Rust 1.100.1 col target del chip, esptool 5.7. Le cartelle `target*` copiate da un'altra macchina vanno cancellate: con
  date più nuove dei sorgenti cargo le crede aggiornate e compila pezzi vecchi (`no Zone in the root`).
- **Luce dei menu**: i menu restavano al 35% (dal PC) sempre, le app invece andavano alla luce scelta senza limiti. E se la rete salvata
  non si trova la fase resta `Joining` fra un tentativo e l'altro, e la luce restava al 12% per sempre. Ora (`Strain` in
  `fw/system/src/main.rs`, uguale in menu e app) dal PC si scende solo quando la radio lavora davvero: accensione e ricerca al 35%,
  ingresso e attesa dell'indirizzo al 12% (`View::straining`, acceso prima del comando). **Provato sul tablet**: dopo l'ingresso
  «luce: 100%, come chiesta», e nessuna caduta.
- **Outlook**: Microsoft rifiuta anche la password per le app di 16 lettere («basic authentication is disabled»). Resta solo l'ID
  dell'app di Entra: ora si scrive anche senza trattini, e se si mette una password il tablet dice subito perché non va. Da provare:
  l'accesso con un'app registrata su entra.microsoft.com ([posta.md](posta.md)).

## 2026-12-17: le app le chiede il tablet, le scrive Claude Code
- **Officina con Claude** ([ADR 0024](adr/0024-l-officina-delle-app.md)): Claude Code sul PC scrive l'app; l'officina la prova e gliela fa
  sistemare. Prima richiesta vera: un cronometro, venuto giusto al primo colpo. **Progetti** sul tablet parla con l'officina su un filo
  cifrato (`rusty-link`), installa e apre l'app, e se cade fa sistemare col registro del tablet (ABI 7, `App::tale`). Provato nel
  simulatore; **manca la prova sul tablet**.
- **Posta, trovata la causa** dal registro del tablet: `rete: Pointer` dopo 0 ms. Prima di collegarsi la posta spedisce zero byte per
  sapere se la rete c'è; per un pezzo vuoto Rust dà l'indirizzo finto 1, e il sistema lo rifiutava come fuori dalla memoria dell'app. Ora
  zero byte vanno bene dovunque (`fw/system/src/app.rs`, `holds`). Sul PC il controllo non c'è: per questo lì funzionava.
- Le app non stavano più nella PSRAM loro (mancavano 195 KB): via le tabelle per risalire la pila (`apps/leggero.ld`, −2 %), e Progetti
  senza i due corsivi (`Type::upright`, −257 KB).
- **Posta, seconda causa**: corretta la prima, cadeva a metà del collegamento ("scrittura vietata" sotto la pila). Il controllo di una firma
  RSA di Gmail scende da solo 44 KB, tutto il collegamento circa 70 (`tools/stacks.py` sul programma con i nomi): la pila della posta
  passa da 48 a 80 KB. **Provato sul tablet**: collegamento cifrato con Gmail in 233 ms, accesso riuscito, account salvato.
- **Rusty-troopers** (allora cartella e id restavano quelli vecchi, per non perdere il record): il tasto **Esci** (e B sul gamepad) in pausa,
  all'inizio e a fine partita. Le nuvole sono due layer della PPU che scorrono (quello in alto più piano), sopra il cielo; ogni esplosione
  scuote la scena, il cannone distrutto di più. Attenzione: nella PPU il primo layer della lista sta **davanti**. I punti presi salgono da
  dove si è colpito, «Ondata N» per due secondi all'inizio di ogni ondata, la schermata iniziale spiega anche il joystick, e ogni nuvola
  sta intera nella sua striscia. Provato nel simulatore.
- Rusty-troopers **non è finito**: manca il suono (non c'è ancora il driver audio), il joystick Bluetooth vero non è mai stato provato, e
  il costo per quadro sul tablet non è misurato.
- **Pagina Data e ora**: ora grande e data, da quando l'ha data internet, «Riprendi l'ora» (aspetta 10 s, poi dice che non ha risposto), e
  quattro fusi: Europa centrale, Regno Unito e Portogallo, Europa orientale, UTC. L'ora legale cambia da sola, nello stesso istante ovunque
  (`rusty_time::Zone`). Ora a mano no: un'ora sbagliata fa più danni (posta, certificati, file) di nessuna ora. Il fuso si salva con le
  impostazioni (le vecchie valgono Europa centrale) e vale per la home, le date dei file, il registro e le app: arriva nel `Start`
  (contratto delle app alla **versione 8**), e l'SDK lo dà con `rusty_sdk::zone()`; posta e fogli lo usano. Provata con i test e nelle
  immagini `target/sim/settings-clock*.png`, **non ancora sul tablet**.
- **I caratteri una volta sola**: le quattro facce di Inter (505 KB) stavano dentro ognuna delle 9 app che scrivono. Ora le mette in fila
  `fw/system/build.rs`, il sistema le tiene accanto ai programmi delle app, e ogni app le vede in sola lettura: una regione in più della
  PMP, e `Start::fonts` (contratto versione 8). Sul PC `rusty-type` le prende dai suoi file. Spazio dei programmi delle app: da circa
  70 KB a **2,3 MB liberi**. Voci della PMP: ogni app ha 2 segmenti, quindi al più 17 su 19; il numero vero lo scrive il registro a ogni
  app chiusa. **Non ancora provato sul tablet.**
- **Il gamepad guida la schermata iniziale** (A2): levetta sinistra o frecce su e giù per i mondi, levetta destra per le app, A apre l'app
  nel fuoco, X il mondo, Y la cartella, B torna indietro (cartella, pagine delle impostazioni). Tenuta, la levetta ripete come una
  tastiera: un passo, poi dopo 400 ms uno ogni 130. Un tasto ancora giù tornando da un'app non conta. `rusty-ui::steer`, provato con i
  test; **non ancora sul tablet**.
- **Luce bassa dal PC**: dal 2026-12-16, con la corrente da un PC, la luce resta al massimo al 35%, e al 12% mentre si entra in una rete,
  perché una porta USB debole non regge il picco della radio. Il registro ora scrive «luce: chiesta X%, data Y%» quando la luce è tenuta
  più bassa, e quando torna come chiesta.

## 2026-12-17: Rusty-troopers, e la posta che dice dove si ferma
- **Rusty-troopers** (`apps/src/troopers`): regole nostre a passi fissi, provate con partite intere giocate dal PC; disegni fatti
  all'avvio (sfondo in 926 tile diversi su 9600, niente immagini da caricare); dito e gamepad; pausa; il record resta. Fuori dalla partita
  lo schermo è fermo. Provato nel simulatore (`sim/tests/troopers.rs`) e compilato nel sistema.
- **Officina** (`tools/build-server`, [ADR 0024](adr/0024-l-officina-delle-app.md)): da un sorgente a una cartella `.app` pronta, con
  prova sul PC e immagini dello schermo. Provata con un'app buona e cinque sbagliate.
- **Posta**: «Il collegamento si è interrotto» ora dice a quale comando e perché. Dal PC lo stesso codice parla con Gmail fino alla porta
  d'ingresso; l'accesso vero si prova con `sim/examples/posta.rs`, dove la password la scrive chi la usa.

## 2026-12-16: il tablet si avvia da solo, dalla microSD
- **Il percorso è scritto nella flash e funziona**: la scheda parte da sola e legge il sistema dalla microSD in 0,87 s ([avvio-sd.md](avvio-sd.md)).
- **Le impostazioni si ricordano di nuovo**, cifrate sulla microSD ([ADR 0023](adr/0023-le-impostazioni-sulla-microsd-cifrate.md)).
  Provato: una rete finta salvata si ritrova dopo il riavvio.
- «Problema con l'ora» nella posta: era il Wi-Fi che mancava. Ora si aspetta l'ora fino a 15 s, e se manca la rete si dice quello.
- Entrando in rete la scheda si era spenta: dal PC la radio si ferma a 11 dBm e la luce al 12% mentre entra.

## 2026-12-16: il tablet riparte, dal PC
- **Il sistema gira senza flash**: lo manda il PC via USB in 27 secondi, e parte tutto, compresi radio, microSD, camera e tocco
  ([avvio-usb.md](avvio-usb.md), `tools/usbboot.py`).
- Mancavano quattro cose che fa il programma d'avvio di Espressif: clock, tensione, interruzioni, watchdog.
- **La porta USB del PC non dà abbastanza corrente** per luce all'80% e radio insieme: la scheda si spegne per un istante. Ora la luce sale
  dopo la radio, e dal PC si ferma al 35%.
- Trovato come avviare dalla microSD: spegnendo solo bit, il vecchio programma d'avvio diventa un salto a 0xF30000, zona sana. Prima solo
  calcolato, poi provato e scritto (voce sopra).

## 2026-12-16: le presentazioni, e la suite è completa
- **Rusty-Pr3z**: apre, scrive, salva e mostra a tutto schermo `.pptx`. Testi, forme, foto, colori, oggetti da spostare, allargare e
  girare, miniature, annulla ([ADR 0022](adr/0022-una-diapositiva-e-una-scena.md)).
- Sulla scheda 20 diapositive si aprono in 50 ms, una si dipinge in 15-35, una lettera arriva in 18-30.
- Con questa la suite Office c'è tutta: PDF, W0rd, Xc3l, Pr3z, più la posta. **Nessuna ancora usata a lungo a mano.**
- **Scheda ferma**: caricando il sistema normale la comunicazione si è interrotta. Da allora la flash dice «occupata» (stato `03 82`, con
  il bit di cancellazione sospesa) e l'identità `1f ffff` invece di `68 4018`. Non sentono né «riprendi» (7Ah) né il riavvio (66h 99h).
  È un guasto del chip, vedi sotto.

### La flash è guasta
- Staccando il cavo la flash torna a leggere e a scrivere, ma **ogni cancellazione la blocca**: 4 KB (`20h`) a 0xFE0000 e 64 KB (`D8h`) a
  0xFC0000, zone vuote. Stesso esito con espflash, con esptool e con comandi elementari, su due porte USB del PC.
- **Un bit ogni 128 byte (posizione 0x27, bit 5) legge sempre 1** nei primi 2 MB, e a 0x300027 non si riesce a scriverlo a 0. Da 8 MB in
  su legge giusto. È una colonna rotta dentro al chip: i 109 errori nel programma di avvio sono tutti lì.
- Il primo caricamento ha scritto fino a 0x1F8000 e cancellato fin verso 8 MB, poi il chip si è fermato.
- La tensione a 3,3 V non è stata misurata. VO1 del P4 non alimenta questa flash: spento, non cambia niente.
- Il bit «sospesa» visto all'inizio lo accendono i comandi di riavvio: era una conseguenza.
- Strade possibili: avvio dal PC via USB, chip nuovo (16 MB, 3,3 V, identità `68 4018`), scheda nuova. Scelte: avvio dal PC e dalla
  microSD (voci sopra). Prima di dare via una scheda così, coprire di zeri le impostazioni: cancellarle non si può.

## 2026-12-16: i fogli di calcolo
- **Rusty-Xc3l**: apre, scrive e salva `.xlsx`, e legge e scrive CSV. Formule in italiano, celle toccate nella formula, formati, colori,
  bordi, ordinamento, più fogli, riquadri bloccati ([ADR 0021](adr/0021-i-conti-si-rifanno-solo-dove-serve.md)).
- Sulla scheda, con 15.000 celle: 52 ms per rifare i 7500 conti che dipendono da una cella, 4 ms per uno schermo, 0,64 s per aprire,
  0,81 per salvare.
- **Trovato misurando**: con 20 MB chiesti l'app non si sarebbe aperta. Ora un'app grande si accontenta di ciò che c'è, se manca meno di un quarto.
- I modelli (`.dotx`, `.xltx`) si aprono come copia e diventano documenti veri.

## 2026-12-16: si scrivono documenti Word
- **Rusty-W0rd**: apre, scrive e salva `.docx` e testo semplice. Titoli, grassetto, colori, elenchi, tabelle, foto, cerca, annulla. Ciò
  che non conosce lo lascia com'era ([ADR 0020](adr/0020-i-documenti-si-riscrivono-il-meno-possibile.md)).
- Salvando, il file nuovo prende il posto del vecchio solo quando è al sicuro sulla microSD (`REPLACE`, versione 6 del contratto).
- Pezzi pronti per fogli e presentazioni: `rusty-zip` (zip e XML), `rusty-desk::shell` (ultimi aperti, nome, salvare, uscire), `slide`, `album`.
- Provato con 70 documenti veri di Office 2010, riaperti da Word; sulla scheda 3000 paragrafi si aprono in 0,17 s.

## 2026-12-16: le foto JPEG le scioglie il chip
- **Driver nostro per il decodificatore JPEG del P4**: 12 megapixel in 107 ms, in due fasce da circa 250 KB
  ([ADR 0019](adr/0019-le-foto-le-scioglie-il-chip.md)).
- Lo usano Sfoglia e Rusty-PDF, e ogni app con `rusty_sdk::jpeg`. Se il chip non sa leggere una foto, o è rovinata, ci pensa il programma come prima.
- **Trovato un quinto difetto di esp-hal**: l'interruzione del terzo canale 2D-DMA non veniva riconosciuta, e bloccava i core (`vendor/README.md`).
- Anche il rimpicciolimento delle immagini è stato riscritto: ora il limite è quanto il processore legge dalla PSRAM.

## 2026-12-16: il lettore PDF
- **Rusty-PDF**: apre i PDF della microSD, anche con parola d'ordine. Si scorre, si ingrandisce con due dita o due tocchi, e ogni
  documento si riapre dov'era.
- Chi capisce il formato è `hayro`, adattato a girare senza sistema operativo (`vendor/`); chi disegna è nostro, `rusty-pdf`, a strisce e in RGB565.
- **I programmi delle app non occupano più la PSRAM**: restano nella flash. Per le app 21,6 MB invece di 18,4
  ([ADR 0018](adr/0018-i-programmi-restano-nella-flash.md); superata in parte, con la flash guasta, dall'[ADR 0025](adr/0025-i-programmi-grandi-sulla-microsd.md)).
- Nuovi pezzi comuni: `rusty-desk` (lo scheletro delle app Office) e il secondo filo facile da usare (`rusty_sdk::aside`).
- Limiti: file fino a 6 MB, niente ricerca né collegamenti, grandi immagini non JPEG mostrate come un riquadro grigio, colori ICC approssimati.

## 2026-12-16: il client di posta
- **Rusty-M4il**: Gmail, Outlook e qualunque server IMAP. Elenco, lettura, allegati sulla microSD, risposte, cestino. Come collegare un
  account: [posta.md](posta.md).
- Sotto ci sono tre pezzi per tutte le app: rete cifrata TLS 1.3 ([ADR 0017](adr/0017-la-rete-delle-app.md)), una cassaforte per app, e
  `rusty-type`, che impagina testi con quattro tagli di Inter in quasi tutti gli alfabeti europei.
- Provato nel simulatore contro un server finto ma cifrato davvero (`sim/tests/mail.rs`), e misurato sulla scheda senza rete.
- Password e permessi stavano nella flash non cifrati, come quella del Wi-Fi; dal giorno dopo stanno cifrati sulla microSD (ADR 0023).

## 2026-12-16: installare le app, e aprire i file con la loro app
- **B3 fatto**: una cartella copiata in `App/` sulla microSD è un'app installata. Se manca qualcosa compare spenta e dice che cosa
  ([ADR 0016](adr/0016-installare-e-copiare.md)).
- **Sfoglia apre ogni file con la sua app**, se c'è: pulsante «Apri con…», o un secondo tocco sul nome. Uscendo si torna a Sfoglia, dov'era.
- **Trovato e corretto un difetto serio di esp-hal**: leggendo dalla microSD, 5-7 righe da 128 byte su 8 MB potevano restare a zero. Vedi
  ADR 0016 e `vendor/README.md`.
- Scelte le librerie per posta e PDF: rustls e le librerie pimalaya per la posta, hayro per il PDF.

## 2026-12-16: le app sono davvero chiuse? e la suite Office
- **Verificato sulla scheda**: nuova app di prova `jail`, un divieto per apertura. 60 risposte giuste su 60, sui due core: registri
  macchina, PMP, RAM e flash del kernel, PSRAM altrui, periferiche, eFuse.
- Valutata la suite Office: [suite-office.md](suite-office.md), tredici compiti. Si può fare; il pezzo duro è il PDF.
- Il JPEG del chip c'è, ma esp-hal sa solo comprimere: per leggere serve un driver nostro.

## 2026-12-16: Sfoglia, i file della microSD
- **Nuova app Sfoglia**, nella suite SD: cartelle, elenco, anteprima di foto e testi; tenendo premuto un file copia, sposta, rinomina,
  elimina ([ADR 0015](adr/0015-i-file-per-le-app.md)).
- Nuovo `rusty-image`: JPEG (anche progressivi), PNG e BMP, sciolti già piccoli. Confrontato sul PC con un'altra libreria, e con migliaia di file rovinati.
- Una foto da 12 megapixel si vede in 1,06 s: erano 2,32. Contano la decodifica riscritta e la microSD spostata sul core 1, che legge
  mentre l'altro core calcola.
- Le prove hanno trovato cinque difetti, tutti corretti:
  - spostare da un volume all'altro falliva, perché chi lasciava un volume perdeva il file in preparazione;
  - un elenco lanciato col dito non si fermava più sotto gli 80 punti al secondo (arrotondamento a zero): c'era anche nelle impostazioni;
  - chi chiamava troppo spesso lo scorrimento ne fermava il tempo, e l'app girava a vuoto;
  - i conti lunghi di un'app dormivano fino al quadro dopo, invece di riprendere subito;
  - il driver del pannello svegliava il task dello schermo a ogni quadro, per sempre: ora solo quando qualcuno aspetta.
- `sim/tests`: un dito guidato dal programma usa l'app vera su una microSD finta, e lascia le schermate in `target/sim`.

## 2026-12-16: le app
- **Il sistema apre app vere**, programmi a parte e non pagine sue. Nella schermata iniziale, Sandbox → Prova apre le scene della PPU;
  due dita agli angoli in alto la chiudono.
- Un'app vede solo la sua memoria e lo schermo, per decisione del chip. Se sbaglia, mente o si blocca muore da sola: provato con app
  scritte apposta ([ADR 0014](adr/0014-le-app-nel-livello-utente.md)).
- Nuovi: `rusty-mem` (memoria a regioni), `rusty-abi` (il contratto), `rusty-loader` (carica gli ELF), `rusty-compose` (la composizione a
  fasce, in comune), `rusty-sdk` (per scrivere app, sul PC e sulla scheda), `apps/src` (i programmi), `fw/system/src/app.rs` (chi le ospita).
- Un gioco in un'app costa da 0,4 a 1,3% in più che dentro al sistema.
- Due difetti trovati misurando. La seconda app fermava il core: un'eccezione si chiude solo con `mret`. E la PPU vuole 13 KB di pila, più
  di quanti ne aveva il secondo filo: il chip l'ha fermata al primo byte fuori.

## 2026-12-15: si rialza da solo, e "Formatta" nelle impostazioni
- **Windows apre i file scritti dalla scheda**, accenti compresi, senza proporre riparazioni.
- Un errore fatale salva il suo messaggio nella RAM a basso consumo (`fw/bsp/src/fate.rs`) e riavvia. Un task "guardia" trova chi gira da
  8 secondi senza mai fermarsi e ne dice il nome; se tace anche lui, dopo 12 secondi riavvia il watchdog del chip. Dopo 3 cadute di fila si
  parte senza radio, microSD e camera; dopo 5 ci si ferma al buio.
- Le impostazioni dicono "dopo un errore" accanto a da quanto è accesa.
- **Provato sulla scheda** con cinque guasti fatti apposta: errore, pila finita, ciclo senza uscita, lock mai lasciato sul core 1 e sul
  core 0. Riparte sempre e dice perché.
- Le prove hanno trovato due difetti. `software_reset` di esp-hal, chiamata dal core 1, ferma il core 1 e non riavvia niente: ora riavvia
  il watchdog, armato a 5 ms. E chi raccontava il blocco aspettava il lock di chi era bloccato: ora prima si arma il watchdog, poi si salva
  il messaggio senza lock, e il log viene per ultimo.
- "Formatta" nella pagina Memoria: chiede conferma, e i pulsanti della risposta non stanno mai sotto il dito che l'ha chiesta.
- Tutti gli `unsafe` segnalati dall'audit hanno la loro spiegazione.

## 2026-12-15: la microSD scrive, e le pile si calcolano
- **La microSD è in exFAT**, formattata dalla scheda dopo conferma, in un secondo. Scritti e riletti 64 MB senza una parola diversa, 198
  file piccoli, un file allungato 100 volte, uno spostato.
- Due guasti che il PC non poteva mostrare. **Dati in flash**: il DMA della microSD non ci arriva, ora `fw/sd` li fa passare dalla RAM.
  **Pila finita** nel task della microSD: la guardia ha fermato tutto prima che rovinasse altro, ma il sistema è rimasto su uno schermo blu (C8).
- Nuovo `tools/stacks.py`: calcola dal programma compilato quanto scende ogni task. Ha trovato anche la pila della camera al limite (portata a 6 KB).
- Lezione: la prima versione diceva "basta" e non bastava, perché non capiva le istruzioni delle cornici più grandi. Ora, se non capisce,
  si rifiuta di rispondere.
- Un volume aperto si portava dietro i suoi blocchi, copiati sulla pila a ogni passaggio: ora stanno su una `Desk` fissa. Pila da 22,7 a 13,5 KB.

## 2026-12-15: scrivere in exFAT, sul PC
- `rusty-fs` scrive: file, cartelle, aggiunte in fondo, cancellare, rinominare, e la **formattazione veloce**. Nessun `unsafe`. Diecimila
  operazioni a caso confrontate con un modello, un ispettore indipendente, `exfat-fs` come secondo lettore, e la corrente tolta dopo ogni
  blocco ([ADR 0013](adr/0013-microsd-che-cosa-si-legge.md)).
- Audit del codice: 173 righe `unsafe` su circa 25.000, quasi tutte sull'hardware; 9 senza il commento che le spiega (completate il
  giorno stesso). Debiti nuovi nel piano: il sistema non si rialzava da un errore (C8), e le prove sulla scheda si lanciano a mano (C9).

## 2026-12-15: la microSD, in sola lettura
- Nuovo `fw/sd`: legge la microSD a 18,3 MB/s, e non contiene nessuna funzione che scriva. Pagina **Memoria e SD** con i volumi, quanto
  sono pieni e Rimuovi. Prova lunga con schermo, camera, microSD e Wi-Fi insieme: 4,2 GB senza un errore, nessun riavvio, dalla sola USB del PC.
- **Difetto in esp-hal**, anche nel ramo `main`: oltre 16 KB ogni trasferimento falliva, perché il processore leggeva dalla cache una
  copia vecchia dei descrittori del DMA. Corretto in `vendor/esp-hal`; non ancora segnalato a monte. Toccava anche le letture lunghe della radio.
- La microSD affamava il Wi-Fi (da 3,3 a 0,4 Mbit/s): ora si va a turni, `fw/net/src/turns.rs`, regole nell'ADR 0013.
- Lezione: gli "avvisi persi" della radio con la SD attiva erano un falso allarme. Misurando: la linea è a riposo, i dati arrivano mentre
  la radio fa la fila (7-12 ms).
- **Wi-Fi dopo un riavvio brusco**: il primo ingresso passa pochissimi dati, anche col programma di prima. Ora all'avvio la scheda esce
  con ordine e rientra: di solito va meglio, ma un avvio su tre resta fermo, e i primi 5 secondi lo sono sempre. Causa non trovata (C7).
- Una microSD in NTFS si riconosce e non si legge: serve exFAT o FAT32.
- Idee segnate nel piano: lettore di schede USB (B5), webcam USB (F), debug e aggiornamenti senza cavo (D6).

## 2026-12-15: la camera dal vivo nelle impostazioni
- Pagina **Camera** con anteprima a 30 quadri al secondo e cursori per luce, contrasto, colore, calore, specchio. Driver scritti da zero
  (MIPI-CSI, ISP, riduzione e copia in hardware): la CPU non tocca un pixel. Accesa solo a pagina aperta, e l'immagine non esce dalla
  scheda ([ADR 0012](adr/0012-la-camera-senza-cpu.md)).
- Due guasti sotto carico, capiti e corretti: un difetto del chip nella PPA (DIG-734) e un errore nostro nella pulizia della cache fra i
  due core. Del secondo: 4500 passaggi senza errori, e prima ne capitava uno ogni 2300-3300.
- Colori, orientamento e specchio vanno giudicati a occhio sul pannello.
- Deciso che cosa si legge sulle microSD (ADR 0013): exFAT per primo, FAT32 e FAT16, niente NTFS.
- Lezione: una prova lunga deve parlare mentre gira e fermarsi al primo errore.
- Nuovo `crates/rusty-fs`: legge GPT, MBR, exFAT, FAT32 e FAT16, senza memoria dinamica e senza `unsafe`. 11 prove sul PC con schede
  scritte da altre librerie, 4500 schede rovinate a caso senza un panico, e l'inizio di una scheda vera da 8 GB formattata da Windows.
- Attenzione: `exfat-slim` 0.7.0 scrive male le code di file più lunghe di un cluster. Non va usato come riferimento.

## 2026-12-15: impostazioni, un'app per componente
- Audit e sottopiano in [impostazioni.md](impostazioni.md): 13 componenti, passi S1-S12, con la camera e la sua anteprima.
- Fatti e provati sulla scheda: Schermo, Lingua e Sistema come app a sé, **schermo che si spegne da solo** (2 minuti, si sceglie), riavvio ordinato.
- Via il circuito che si allargava a tutto schermo entrando in un'app. Il quadro peggiore passa da 13,3 a 9,4 ms.
- **Modo verticale: si può**, lo ruota la PPA in 7,3 ms ([ADR 0010](adr/0010-il-verticale-lo-ruota-la-ppa.md)). Serve ancora il disegno delle pagine.
- Lezione: l'orologio di `rt` non riparte da zero a ogni avvio, e lo schermo si spegneva appena acceso. E col dito finto il touch vero va
  ignorato: le due cose si mescolano.
- Toccando Impostazioni si vedono i 14 componenti (5 funzionano), da destra si va dritti nelle app.
- Regola per le app nell'[ADR 0011](adr/0011-l-app-in-primo-piano-ha-la-macchina.md): in primo piano hanno tutta la macchina. A schermo
  fermo il sistema usa meno dello 0,2% di un core; la zavorra era la memoria, e i 68 KB dell'apertura sono stati restituiti.

## 2026-12-15: schermata iniziale, due orbite nella megafab
- Ogni icona è una cartella, le suite raccolgono app ([ADR 0008](adr/0008-un-app-e-una-cartella.md), `crates/rusty-bundle`). La prima
  versione, a griglia, è stata scartata: quella di adesso, due orbite sotto i pollici, è nell'[ADR 0009](adr/0009-due-orbite-nella-megafab.md).
- **È sulla scheda**, misurata col dito finto: 9,2 ms a quadro in media e 13,3 al massimo, quindi sempre a 60 quadri/s. Da ferma non lavora.
- Lezione: tre spiegazioni date prima di misurare (divisioni, cache, trama) erano sbagliate o vere a metà. Misurando i pezzi uno a uno è
  uscito `memmove`, lento in silenzio. Ci guadagna anche l'apertura: da 7,4 a 4,1 ms.
- Funziona solo il mondo Impostazioni; gli altri cinque si vedono, e dicono che cosa manca.

## 2026-12-15: Bluetooth e piano di sviluppo
- **Un controller Xbox si collega e i tasti arrivano.** Si cerca, si tocca la riga, si abbina; resta salvato e si ricollega da solo.
  Scelte, limiti e le due stranezze del controller nell'[ADR 0007](adr/0007-bluetooth-le-scritto-in-casa.md).
- Mappa dei tasti riscontrata sui byte veri, tranne i clic delle due levette (non premuti nella registrazione).
- Lezione: la prima correzione era una supposizione, e non è servita. Prima i dati grezzi, un livello alla volta, poi il codice.
- **Aperto**: il dialogo col controller è lento, 60 ms di mediana (piano, C1). Non ancora misurato quanto il Bluetooth pesa sul Wi-Fi.
- Se il router accetta la scheda ma non le dà un indirizzo, ora esce e rientra da sola. **Non ancora visto scattare sulla scheda.**
- Nuovo [piano.md](piano.md): roadmap, tappe, sottopiani e moduli.

## 2026-12-15: punti aperti, radio e ritardi
- **Una rete nota non si arrende più.** Dopo uno spegnimento brusco il router rifiuta spesso i primi ingressi (motivi 15 e 205), e dopo
  tre la scheda chiedeva la password. Ora continua da sola, e dopo 7 rifiuti dice che la password potrebbe essere cambiata. Questo ultimo
  caso non è stato provato sulla scheda.
- **Avviso perso del chip radio**: il controller vede solo il momento in cui la linea D1 scende. Ora prima di dormire la si legge, come fa
  ESP-IDF. Nelle prove la linea era già bassa una decina di volte al minuto; un avviso perso davvero non si è ripetuto.
- **Ritardi con schermo, dito finto e rete insieme**: entro 1 us circa il 97-99,9% delle volte, mai oltre 8 (27 una volta, all'accensione
  della radio). Nuova sonda `--features latency-test`: dice anche chi teneva spente le interruzioni. Il log ora compone le righe a
  interruzioni accese.
- **Ricezione lenta: migliorata, causa non trovata.** Finestra AMPDU da 32 a 16: ingressi del tutto fermi 1 su 8 invece di 7 su 9 (poche
  prove: indica, non dimostra). In quegli ingressi la scheda spedisce ancora a 38 Mbit/s e il segnale è -40 dBm: si perde solo il verso
  router -> scheda. Scartati: risparmio energetico, uscita brusca, PC che spedisce mentre la scheda è spenta. Da provare: un altro router
  o il telefono come punto d'accesso.
- Consumi: non misurabili dalla scheda, serve un misuratore USB. Il grosso è quasi certamente la luce dello schermo.

## 2026-12-15: schermata di apertura
- All'accensione il polpo del logo morde il panino, il chip si accende e sale la scritta: 3,4 s, si salta con un tocco. Radio e rete
  partono intanto. `tools/splashgen.py` fa tutto partendo da `assets/logo-originale.webp` e scrive anche `assets/logo.png`, il logo da usare.
- Il logo è il disegno originale del progetto, e così deve restare: senza la R, e col tentacolo a sinistra che gira dietro l'altro.
- La prova automatica c'è per "il dito che salta non preme nulla nella pagina sotto".

## 2026-12-15: pagina delle impostazioni
- Il sistema ora parte da "Impostazioni": Wi-Fi (col nome della rete in uso), luminosità e lingua. La luce segue il dito, e tutto resta
  dopo lo spegnimento. Minimo 5%: sotto, lo schermo sarebbe nero e non si potrebbe più rialzare.
- Provato sulla scheda con un dito finto (`--features touch-test`), che alla fine rimette i valori di prima.

## 2026-12-15: velocità della rete
- **33,6 Mbit/s in uscita, fino a 35 in entrata**: alla pari coi numeri di Espressif. Cosa frenava: buffer e finestra AMPDU ai valori
  minimi, nessun controllo di congestione (ora Reno; Cubic usa numeri a 64 bit che qui non compilano), e un avviso del chip radio (bit 21)
  che resta sempre acceso: il task della rete lo prendeva per lavoro da fare e girava a vuoto.
- Se il chip chiede di rallentare i pacchetti ora aspettano invece di cadere. Nelle prove non l'ha mai chiesto: **ramo non provato sulla scheda**.
- Risparmio energetico minimo: con la radio sempre accesa la scheda diventava sorda per 5-14 s alla volta. Costa circa 60 ms di ritardo in più.
- **Resta aperto**: in certi ingressi il router parla alla scheda a circa 5 Mbit/s e non risale più. Non dipende da risparmio, pannello
  acceso, protocollo (b/g/n/ax) né dal Bluetooth, spento nel chip. Uscire e rientrare due volte di solito lo risolve. Ipotesi: il router
  ricorda la scheda spenta di colpo e ne abbassa la velocità.

## 2026-12-15: rientro in rete più veloce
- **Rete vera salvata e ritrovata**: la scheda rientra da sola a ogni riavvio.
- Motivo 8 spiegato: se la configurazione non entra subito in vigore il firmware del chip la mette da parte e, a collegamento riuscito, lo
  disfa (`slave_wifi_std.c`, ramo release/v2.x; la 2.3.2 esatta non è stata letta, ma la prova sulla scheda torna). Rimedio: mandarla due volte.
- L'indirizzo a volte arrivava dopo 10 s: era la ripetizione di smoltcp. Ora si ripete dopo 1 s.
- Provato e scartato: dire al chip canale e indirizzo del punto d'accesso. Cerca comunque su tutti i canali, 2,4 s.
- Dopo un riavvio brusco il router ci crede ancora collegati: 2-3 s in più, o un tentativo fallito (motivo 15) 2 volte su 8. Uscendo con
  ordine i 3 s spariscono.
- Visto un "avviso perso" del chip radio: la rete di sicurezza da 0,2 s serve.

## 2026-12-15: prima rete vera, impostazioni salvate
- **Primo ingresso in una rete vera**: indirizzo IP e ora da internet giusti. Il blocco di prima era il motivo 8, "me ne vado io": il chip
  lo manda al primo ingresso e poi non riprova, e noi lo ignoravamo. Ora vale come tentativo fallito e si riprova dopo mezzo secondo.
- Il chip radio fa una cosa alla volta: ricerca, ingresso e uscita non si sovrappongono più. La ricerca aspetta il suo turno.
- Impostazioni nella flash ([ADR 0006](adr/0006-impostazioni-nella-flash.md)): rete, luminosità, lingua. All'avvio si rientra nella rete
  salvata. Provato con una rete finta: ritrovata dopo il riavvio, poi dimenticata.

## 2026-12-15: ingresso in rete che non finisce
- Primo ingresso con una rete vera: la schermata resta su "connessione" e il task della rete dorme per sempre. Causa esatta **non
  dimostrata**: il firmware di allora non annotava gli eventi. Trovati e chiusi i modi in cui poteva succedere: evento rimasto in coda
  mentre il task si addormenta, avviso del chip (un fronte) perso, nessuna scadenza sulla risposta all'ingresso (ora 12 s), motivo 8 preso
  sempre per voluto.
- Il log ora dice ogni passo dell'ingresso, senza nomi di rete né password, e conta gli avvisi persi. Provato con una rete inesistente:
  tre tentativi, tre risposte, nessun avviso perso.

## 2026-12-15: interfaccia e sistema
- `fw/system`: il primo firmware che unisce schermo, touch e rete. Parte sulla scheda, cerca le reti e le mostra; si disegna solo ciò che
  cambia e a schermo fermo i core dormono. Il touch ora sveglia il sistema da solo (piedino INT), non si legge più a vuoto.
- `crates/rusty-ui`: caratteri Inter (licenza OFL), elenco, tastiera, campo password, italiano e inglese. Nel simulatore con `--ui`.
- Logo: polpo arancione col panino-chip. Senza la R (marchio di Rust); l'arancione è il colore d'accento.

## 2026-12-15: kernel, chiusi i due debiti
- Ritardi delle interruzioni: la causa era la flash. Ora il programma gira dalla PSRAM e il massimo scende da 7,4 a 0,14 us.
- Pile sorvegliate dal chip a ogni ciclo. Cache L2 raddoppiata e più larga: PSRAM quasi due volte più veloce.
- Compositore a fasce in un pezzo comune (`fw/gfx`), usato dalla demo e poi dall'interfaccia. Dettagli nell'[ADR 0004](adr/0004-kernel-su-due-core.md).

## 2026-12-15: Wi-Fi, il chip radio risponde
- Ordine dei lavori: prima il Wi-Fi, poi impostazioni, Bluetooth, audio. Priorità: efficienza e prestazioni.
- Il C6 ha già il firmware ESP-Hosted 2.3.2. Collegato via SDIO (`fw/net`), accende la radio e **trova le reti** (`fw/radio`). Scelte,
  alternative e trappole nell'[ADR 0005](adr/0005-wifi-attraverso-il-c6.md).
- Nei log non si scrivono nomi e indirizzi delle reti vicine, né password.
- Servizio di rete (`fw/net/src/service.rs`): un task che cerca, entra, prende l'indirizzo, chiede l'ora a internet e si riprende da solo
  se il chip si blocca. Provato sulla scheda: ricerche, e un ingresso in una rete inesistente che finisce in "non trovata" dopo tre tentativi.
- `crates/rusty-time`: calendario, ora legale europea, ora da internet (SNTP); provati sul PC.

## 2026-12-15: kernel su due core
- Kernel preemptive su entrambi i core (`crates/rusty-kernel/src/sched.rs`, `fw/rt`), provato da `fw/kernel`. Cambio di contesto 1,6 us.
  La demo grafica ci gira sopra a 60 quadri/s anche con la CPU satura. Scelte e limiti nell'[ADR 0004](adr/0004-kernel-su-due-core.md).
- Due trappole: il systimer perde gli allarmi già passati (ora si usa il timer locale dei core), e un task nuovo nasce con le interruzioni
  mascherate se in `mcause` manca il bit 31. Dettagli in [hardware.md](hardware.md).
- Difetto trovato e corretto alla fine: il panico da pila finita scriveva proprio sulla pila finita e sporcava gli altri task.
- Il log ora passa da un task. Un filtro `grep` senza `-a` si ferma al primo byte binario della seriale e fa sembrare bloccata la scheda.
- Latenza delle interruzioni: media buona, caso peggiore fuori obiettivo (fino a 13 us). Risolto il giorno stesso (voce "kernel, chiusi i due debiti").
- Scelta del progetto: **prima il sistema, i giochi dopo**. Prossimo il configuratore di sistema (Wi-Fi, Bluetooth, luminosità, lingua).

## 2026-12-15: accelerazione, PPU vettoriale
- PPU riscritta con le istruzioni vettoriali del P4 e i cicli hardware: 5,0 ms a quadro la parallasse, 5,4 il Mode 7 (da 85 e 91).
  Restano liberi circa 11 ms su 17 a quadro. Scelte e limiti nell'[ADR 0003](adr/0003-ppu-vettoriale.md).
- Le codifiche delle istruzioni cambiano dalla revisione 3.0 del chip: quasi tutto il codice PIE in rete è per le versioni prima.
- Touch provato col dito: funziona. Luminosità verificata leggendo il piedino.
- Sorveglianza hardware dello stack spenta (rallenta tutto): al suo posto `rusty_bsp::stack`.

## 2026-12-15: PPU sul pannello vero, 60 quadri/s
- Le scene del simulatore girano sulla scheda a 60 quadri/s (da 12 e 11). Cosa ha contato, in ordine: watchpoint dello stack di esp-hal
  spento, cicli interni riscritti, copia in PSRAM affidata al DMA, Zba/Zbb accese, niente conversioni a 64 bit.
- La PPU veloce è confrontata pixel per pixel con la versione semplice (`reference.rs`) su 400 scene casuali, e sulla scheda a ogni avvio.
- Nuovi `fw/bsp` (pannello a tre buffer, GT911, luminosità via RMT: esp-hal non ha LEDC per il P4), `fw/demo`, `crates/rusty-demo`.
- Priorità: il driver grafico deve essere il più efficiente possibile.

## 2026-12-15: prova audio
- Nuovo `fw/audio`: ES8311 a 16 kHz (registri dal driver di Espressif) e I2S nei due versi. Il codec riceve la nota (controllo interno
  riuscito) ma non si sente né all'orecchio né dal microfono: nessuna cassa collegata. Il microfono invece è vivo: 13 a stanza vuota, fino
  a 780 con una persona vicina. Dettagli e limiti in [hardware.md](hardware.md).

## 2026-12-15: audit dell'hardware
- Nuovo `fw/audit`: interroga via USB tutti i componenti. Presenti: touch GT911, **camera OV02C10**, codec ES8311, orologio, Ethernet
  IP101, ESP32-C6, 32 MB di PSRAM senza errori. Inventario, pin e fonti in [hardware.md](hardware.md).
- Non accertati allora: altoparlante e microfono, microSD, batteria.

## 2026-12-15: display acceso
- Nuovo `fw/display` (rusty-display, fase 1): PSRAM, reset del pannello, bus MIPI-DSI, comandi del JD9165, modo video,
  retroilluminazione. Usa il driver `esp_hal::mipi_dsi` di esp-hal 1.3.0: nessun registro scritto a mano da noi.
- Dati del pannello letti dal dump di fabbrica, non inventati (dettaglio in `fw/display/src/jd9165.rs`): tabella di 60 comandi a
  0x86e88, 2 linee a 750 Mbps, clock pixel 52 MHz, hsync 24 / hbp 136 / hfp 160, vsync 2 / vbp 21 / vfp 12, RGB565, LDO canale 3 a
  2,5 V, reset su GPIO0 attivo basso, retroilluminazione su GPIO23. Combacia voce per voce con il modello "JC1060P470-V2" di ESPHome: la
  scheda monta il pannello della seconda serie.
- Per leggere le costanti dal codice di fabbrica: `rustup component add llvm-tools`, poi llvm-objcopy + llvm-objdump sul segmento di
  codice (file 0x450020, 0x1d7860 byte). `bsp_display_new` è a 0x47ca32, `bsp_display_brightness_init` a 0x47c8e4.
- Schermo azzurro uniforme dopo qualche secondo: era il **log**, non il video. `esp_log::init_usb!` scrive con gli interrupt disabilitati
  e, se nessun programma sul PC legge la porta seriale, aspetta fino a 50 ms: più di due quadri da 17 ms. L'interrupt che riarma il DMA
  video non gira, il DMA si ferma per sempre e il ponte DSI manda il suo colore di riempimento (azzurro). Con la seriale aperta l'immagine
  c'era, a seriale chiusa spariva. Misurato: DMA fermo a 0x48000000, coda vuota 20.680 letture su 20.680.
- Correzione in `fw/display/src/main.rs`: attesa della seriale limitata a 2 ms. Verificato a seriale chiusa per 90, 60 e 75 s: il DMA
  continua. Regola per il kernel: **mai aspettare la seriale con gli interrupt disabilitati**.
- Errore distinto trovato per strada: il clock dichiarato era 52 MHz (valore di fabbrica) ma quello reale è 240/5 = 48 MHz, e l'host
  segnalava `dpi_buff_pld_under`. Ora 48 MHz, portico anteriore 96, riga di 1280 pixel = 2500 cicli DSI, 59,06 quadri/s.
- Attenzione: `underrun=0` nella riga `[video]` non prova nulla, esp-hal maschera di fatto quell'interrupt. Guardare se `sar` avanza.
- Verificato a occhio: barre visibili e quadrato arancione in movimento.
- PSRAM letta dalla seriale: **32 MB**.

## 2026-12-15: scheda vista, dump fatto, primo firmware
- Scheda vista dal PC sulla USB-C **esterna** (delle due affiancate, quella verso il bordo): è la USB-Serial/JTAG nativa del P4
  (`VID_303A&PID_1001`, driver usbser di Windows). Nessun ponte CH340/CP210x.
- Letto con esptool 5.7 (`chip-id`, `flash-id`): ESP32-P4 revisione **v3.2**, dual core + LP core 400 MHz, quarzo 40 MHz, flash **16 MB**
  (produttore 0x68, dispositivo 0x4018).
- Col firmware di fabbrica la porta compare e sparisce dopo ~2 s; il solo RESET non la fa ricomparire. Si aggancia al volo con uno script
  che lancia esptool appena la porta appare e lascia il chip nel bootloader (`--after no-reset`): da lì la porta resta. Causa non verificata.
- Dump di fabbrica fatto PRIMA di qualsiasi flash: `factory/factory.bin`, 16.777.216 byte, con la sua impronta SHA-256 accanto. Non è nel
  repository. Layout: bootloader a 0x2000, tabella partizioni a 0x10000: nvs 0x11000 (24 KB), phy_init 0x17000 (4 KB), factory (app)
  0x20000 (7 MB), storage 0x720000 (8 MB, sottotipo 0x82). Il firmware di fabbrica era una demo con quattro disegni.
- **Primo firmware nostro sulla scheda.** `fw/hello` flashato con espflash 4.7 (`espflash flash --chip esp32p4`, bootloader v3 di
  espflash, app da 69.568 byte). Sulla seriale: `INFO - tick N  spins/s 793650`, un tick al secondo. Fase 0 chiusa.
- `fw/hello` ora logga con `esp_log::init_usb!` (USB-Serial/JTAG) invece di `init_uart!`: UART0 (GPIO37) su questa scheda non arriva al
  PC, il cavo è sulla USB del P4. Col nostro firmware la porta resta visibile.
- esp-hal 1.3.0 supporta il P4 solo da revisione v3.0 in su (README di esp-hal): la v3.2 va bene.
- Per leggere la seriale senza resettare il chip: aprire la porta con DTR e RTS bassi.
- Guida passo passo: [day1.md](day1.md).

## 2026-12-14: simulatore, PPU e primi crate
- Toolchain: Rust stable 1.100.1, target riscv32imafc-unknown-none-elf, esptool 5.7, espflash 4.7. `fw/hello` compila per il P4 al primo
  colpo (esp-hal 1.3.0).
- Se la scheda non si vede dal PC: controllare che il cavo porti i dati (non solo la ricarica) e che sia sulla USB-C esterna.
- Script in `tools/` portati a esptool 5 (`python -m esptool`, comandi `chip-id`, `flash-id`, `read-flash`).
- PPU: layer affini per riga (Mode 7) con wrap o bordo trasparente, `AffineLine::floor` per il pavimento in prospettiva. 8 test.
- Nuovo `crates/rusty-hal`: tratti `Display` e `Touch`. Nuovo `crates/rusty-kernel`: executor async a priorità (0-31, round-robin a
  parità), canali tipizzati a capacità fissa, coda dei timer senza tick. 8 test. Tutti e tre i crate compilano anche per il P4.
- `rusty-sim`: finestra 1024x600 a 60 Hz (minifb, vedi [ADR 0002](adr/0002-finestra-del-simulatore-con-minifb.md)), mouse = touch, scene
  parallasse e Mode 7, `--bench` senza finestra. Immagine in [bench/frame-sim-mode7-2026-12-14.png](bench/frame-sim-mode7-2026-12-14.png).

## 2026-12-14: la scheda arriva
- Etichetta della scatola: SKU 10153004-V3, modello JC1060P470C_I_W_Y, revisione scheda **V3**. Schemi e pinout: prendere quelli della V3.
- Nasce il repository (`fw/hello`, `tools`, `docs`).
- Scritta la prima PPU (`crates/rusty-ppu`): layer di tile con scroll e wrap, flip, priorità per tile, sprite 8x8 e 16x16 con flip e
  priorità, limite 64 sprite/riga, palette RGB565. 4 test passano.
- Scritto `sim` (rusty-sim): scena demo (cielo stellato, muro, terreno, 200 navicelle) a 1024x600, 120 frame, PNG in uscita. Vedi
  [bench/frame-sim-2026-12-14.png](bench/frame-sim-2026-12-14.png).

## Come lavorare col repository
- Sul PC: `cargo test` e `cargo run --release -p rusty-sim` nella radice (`-- --bench` per i numeri senza finestra).
- Pile dei task: `python tools/stacks.py` dopo ogni `cargo build --release` di `fw/system`, prima di caricare. Esce con errore se una non basta.
- Scheda: `cd fw\hello; cargo run --release` (il firmware è fuori dal workspace del PC, ha il suo target). Per il sistema intero:
  [avvio-sd.md](avvio-sd.md) e [avvio-usb.md](avvio-usb.md).
