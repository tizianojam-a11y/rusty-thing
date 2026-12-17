# Log delle sessioni

## 2026-12-17: le app le chiede il tablet, le scrive Claude Code
- **Officina con Claude** (ADR 0024 accettata): Claude Code sul PC, con l'abbonamento, scrive l'app; l'officina la prova e gliela fa sistemare. Prima
  richiesta vera: un cronometro, venuto giusto al primo colpo. **Progetti** sul tablet parla con l'officina su un filo cifrato (`rusty-link`), installa
  e apre l'app, e se cade fa sistemare col registro del tablet (ABI 7, `App::tale`). Provato nel simulatore; **manca la prova sul tablet**.
- **Posta, trovata la causa** dal registro del tablet: `rete: Pointer` dopo 0 ms. Prima di collegarsi la posta spedisce zero byte per sapere se la
  rete c'è; per un pezzo vuoto Rust dà l'indirizzo finto 1, e il sistema lo rifiutava come fuori dalla memoria dell'app. Ora zero byte vanno bene
  dovunque (`fw/system/src/app.rs`, `holds`). Sul PC il controllo non c'è: per questo lì funzionava.
- Le app non stavano più nella PSRAM loro (mancavano 195 KB): via le tabelle per risalire la pila (`apps/leggero.ld`, −2 %), e Progetti senza i due
  corsivi (`Type::upright`, −257 KB). Da fare: i caratteri una volta sola nel sistema, invece che in sei app.
- **Posta, seconda causa**: corretta la prima, cadeva a metà del collegamento ("scrittura vietata" sotto la pila). Il controllo di una firma RSA
  di Gmail scende da solo 44 KB, tutto il collegamento circa 70 (`tools/stacks.py` sul programma con i nomi): la pila della posta passa da 48 a 80 KB.
  **Provato sul tablet**: collegamento cifrato con Gmail in 233 ms, accesso riuscito, account salvato.
- Paratrooper: il tasto **Esci** (e B sul gamepad) in pausa, all'inizio e a fine partita. Prima si poteva solo mettere in pausa.
- Paratrooper più vivo: le nuvole sono due layer della PPU che scorrono (quello in alto più piano), sopra il cielo; ogni esplosione scuote la
  scena, il cannone distrutto di più. Attenzione: nella PPU il primo layer della lista sta **davanti**. Provato nel simulatore, **non ancora sul
  tablet**: il costo per quadro si legge nel registro a fine partita.
- Paratrooper: i punti presi salgono da dove si è colpito, «Ondata N» per due secondi all'inizio di ogni ondata, la schermata iniziale spiega
  anche il joystick, e ogni nuvola sta intera nella sua striscia (prima quelle a cavallo si vedevano tagliate). Provato nel simulatore.
- Paratrooper **non è finito**: manca il suono (non c'è ancora il driver audio), il joystick Bluetooth vero non è mai stato provato, il costo per
  quadro sul tablet non è misurato, e il nome è quello del gioco del 1982: ne serve uno nostro.
- Il gioco si chiama **Rusty-troopers** (scelta dell'utente); cartella e id restano `paratrooper`, così il record non si perde.
- **Pagina Data e ora** (idea approvata dall'utente): ora grande e data, da quando l'ha data internet, «Riprendi l'ora» (aspetta 10 s, poi
  dice che non ha risposto), e quattro fusi: Europa centrale, Regno Unito e Portogallo, Europa orientale, UTC. L'ora legale cambia da sola,
  nello stesso istante ovunque (`rusty_time::Zone`). Ora a mano no: un'ora sbagliata fa più danni (posta, certificati, file) di nessuna ora.
  Il fuso si salva con le impostazioni (le vecchie valgono Europa centrale) e vale per la home, le date dei file, il registro e le app:
  arriva nel `Start` (contratto delle app alla **versione 8**), e l'SDK lo dà con `rusty_sdk::zone()`; posta e fogli lo usano.
  Provata con i test e nelle foto `target/sim/settings-clock*.png`, **non ancora sul tablet**.
- **I caratteri una volta sola**: le quattro facce di Inter (505 KB) stavano dentro ognuna delle 9 app che scrivono. Ora le mette in fila
  `fw/system/build.rs`, il sistema le tiene accanto ai programmi delle app, e ogni app le vede in sola lettura: una regione in più della
  PMP, e `Start::fonts` (contratto versione 8, la stessa del fuso: non era ancora uscita). Sul PC `rusty-type` le prende dai suoi file.
  Spazio dei programmi delle app: da circa 70 KB a **2,3 MB liberi**. Voci della PMP: ogni app ha 2 segmenti, quindi al più 17 su 19;
  il numero vero lo scrive il registro a ogni app chiusa. **Non ancora provato sul tablet.**
- **Il gamepad guida la schermata iniziale** (A2): levetta sinistra o frecce su e giù per i mondi, levetta destra per le app, A apre l'app nel
  fuoco, X il mondo, Y la cartella, B torna indietro (cartella, pagine delle impostazioni). Tenuta, la levetta ripete come una tastiera: un
  passo, poi dopo 400 ms uno ogni 130. Un tasto ancora giù tornando da un'app non conta (chi esce da Rusty-troopers con B non fa danni).
  `rusty-ui::steer`, provato con i test; **non ancora sul tablet**. Dentro le pagine delle impostazioni manca ancora: serve un segno di
  dove si è, da far approvare.
- L'utente vede la luce bassissima, e al 100% non cambia. Probabile causa: dal 16/12 (016f00c), con la corrente da un PC la luce resta al
  massimo al 35%, e al 12% mentre si entra in una rete, perché una porta USB debole non regge il picco della radio. Il registro però non lo
  diceva: ora scrive «luce: chiesta X%, data Y%» quando la luce è tenuta più bassa, e quando torna come chiesta. Da verificare col tablet.
- Prossimo, col tablet: joystick vero (gioco e schermata iniziale), misura, driver audio, la pagina Data e ora, i caratteri condivisi.

## 2026-12-17: Paratrooper, e la posta che dice dove si ferma
- **Paratrooper** (`apps/src/paratrooper`): regole nostre a passi fissi, provate con partite intere giocate dal PC; disegni fatti all'avvio
  (sfondo in 926 tile diversi su 9600, niente immagini da caricare); dito e gamepad; pausa; il record resta. Fuori dalla partita lo schermo è
  fermo. Provato nel simulatore (`sim/tests/paratrooper.rs`) e compilato nel sistema. **Manca la prova sulla scheda**, che dirà anche quanto costa un quadro.
- **Officina** (`tools/build-server`, ADR 0024): da un sorgente a una cartella `.app` pronta, con prova sul PC e immagini dello schermo. Provata con
  un'app buona e cinque sbagliate. Il collegamento con Claude e col tablet è solo proposto: **aspetta un sì**.
- **Posta**: «Il collegamento si è interrotto» ora dice a quale comando e perché. Dal PC lo stesso codice parla con Gmail fino alla porta d'ingresso;
  l'accesso vero si prova con `sim/examples/posta.rs`, dove la password la scrive chi la usa. La causa sul tablet non è ancora trovata.

## 2026-12-16 (il tablet si avvia da solo, dalla microSD)
- **Il percorso è scritto nella flash e funziona**: la scheda parte da sola e legge il sistema dalla microSD in 0,87 s. `docs/avvio-sd.md`.
- **Le impostazioni si ricordano di nuovo**, cifrate sulla microSD: `docs/adr/0023`. Provato: una rete finta salvata si ritrova dopo il riavvio.
- «Problema con l'ora» nella posta: era il Wi-Fi che mancava. Ora si aspetta l'ora fino a 15 s, e se manca la rete si dice quello.
- Entrando in rete la scheda si era spenta: dal PC la radio si ferma a 11 dBm e la luce al 12% mentre entra. **Ingresso vero non ancora riprovato.**
- Prossimo: (utente) Wi-Fi e posta, staccare e riattaccare il cavo, provare un alimentatore. Poi la prova a mano delle app.

## 2026-12-16 (il tablet riparte, dal PC)
- **Il sistema gira senza flash**: lo manda il PC via USB in 27 secondi, e parte tutto, compresi radio, microSD, camera e tocco. `docs/avvio-usb.md`, `tools/usbboot.py`.
- Mancavano quattro cose che fa il programma d'avvio di Espressif: clock, tensione, interruzioni, watchdog.
- **La porta USB del PC non dà abbastanza corrente** per luce all'80% e radio insieme: la scheda si spegne per un istante. Ora la luce sale dopo la radio, e dal PC si ferma al 35%.
- Trovato come avviare dalla microSD: spegnendo solo bit, il vecchio programma d'avvio diventa un salto a 0xF30000, zona sana (51 istruzioni, 135 byte). Solo calcolato, **non ancora provato**.
- Prossimo: il programma che legge il sistema dalla microSD, e la prova del salto in RAM prima di scrivere la flash.

## 2026-12-16 (le presentazioni, e la suite è completa)
- **Rusty-Pr3z**: apre, scrive, salva e mostra a tutto schermo `.pptx`. Testi, forme, foto, colori, oggetti da spostare, allargare e girare, miniature, annulla. `docs/adr/0022`.
- Sulla scheda 20 diapositive si aprono in 50 ms, una si dipinge in 15-35, una lettera arriva in 18-30.
- Con questa la suite Office c'è tutta: PDF, W0rd, Xc3l, Pr3z, più la posta. **Nessuna ancora usata a mano.**
- **Scheda ferma**: caricando il sistema normale la comunicazione si è interrotta. Da allora la flash dice «occupata» (stato `03 82`, con il bit di cancellazione sospesa) e l'identità `1f ffff` invece di `68 4018`. Non sentono né «riprendi» (7Ah) né il riavvio (66h 99h). È un guasto del chip, vedi sotto.

### La flash è guasta
- Staccando il cavo la flash torna a leggere e a scrivere, ma **ogni cancellazione la blocca**: 4 KB (`20h`) a 0xFE0000 e 64 KB (`D8h`) a 0xFC0000, zone vuote. Stesso esito con espflash, con esptool e con comandi elementari, su due porte USB del PC.
- **Un bit ogni 128 byte (posizione 0x27, bit 5) legge sempre 1** nei primi 2 MB, e a 0x300027 non si riesce a scriverlo a 0. Da 8 MB in su legge giusto. È una colonna rotta dentro al chip: i 109 errori nel programma di avvio sono tutti lì.
- Il primo caricamento ha scritto fino a 0x1F8000 e cancellato fin verso 8 MB, poi il chip si è fermato.
- La tensione a 3,3 V non è stata misurata. VO1 del P4 non alimenta questa flash: spento, non cambia niente.
- Il bit «sospesa» visto all'inizio lo accendono i comandi di riavvio: era una conseguenza.
- Prossimo: scegliere fra avvio dal PC via USB, chip nuovo (16 MB, 3,3 V, identità `68 4018`) e scheda nuova. Prima di dare via la scheda, coprire di zeri le impostazioni: cancellarle non si può.

## 2026-12-16 (i fogli di calcolo)
- **Rusty-Xc3l**: apre, scrive e salva `.xlsx`, e legge e scrive CSV. Formule in italiano, celle toccate nella formula, formati, colori, bordi, ordinamento, più fogli, riquadri bloccati. `docs/adr/0021`.
- Sulla scheda, con 15.000 celle: 52 ms per rifare i 7500 conti che dipendono da una cella, 4 ms per uno schermo, 0,64 s per aprire, 0,81 per salvare.
- **Trovato misurando**: con 20 MB chiesti l'app non si sarebbe aperta. Ora un'app grande si accontenta di ciò che c'è, se manca meno di un quarto.
- I modelli (`.dotx`, `.xltx`) si aprono come copia e diventano documenti veri. **Mai usato a mano.**
- Prossimo: Rusty-Pr3z.

## 2026-12-16 (si scrivono documenti Word)
- **Rusty-W0rd**: apre, scrive e salva `.docx` e testo semplice. Titoli, grassetto, colori, elenchi, tabelle, foto, cerca, annulla. Ciò che non conosce lo lascia com'era. `docs/adr/0020`.
- Salvando il file nuovo prende il posto del vecchio solo quando è al sicuro sulla microSD (`REPLACE`, versione 6 del patto).
- Pezzi pronti per fogli e presentazioni: `rusty-zip` (zip e XML), `rusty-desk::shell` (ultimi aperti, nome, salvare, uscire), `slide`, `album`.
- Provato con 70 documenti veri di Office 2010, riaperti da Word; sulla scheda 3000 paragrafi si aprono in 0,17 s. **Mai usato a mano.**
- Prossimo: Rusty-Xc3l.

## 2026-12-16 (le foto JPEG le scioglie il chip)
- **Driver nostro per il decodificatore JPEG del P4**: 12 megapixel in 107 ms, a fasce, con pochi KB di memoria. `docs/adr/0019`.
- Lo usano Sfoglia e Rusty-PDF, e ogni app con `rusty_sdk::jpeg`. Se il chip non sa leggere una foto, o è rovinata, ci pensa il programma come prima.
- **Trovato un quinto difetto di esp-hal**: l'interruzione del terzo canale 2D-DMA non veniva riconosciuta, e bloccava i core. `vendor/README.md`.
- Anche il rimpicciolimento delle immagini è stato riscritto: ora il limite è quanto il processore legge dalla PSRAM.
- Prossimo: Rusty-W0rd.

## 2026-12-16 (il lettore PDF)
- **Rusty-PDF**: apre i PDF della microSD, anche con parola d'ordine. Si scorre, si ingrandisce con due dita o due tocchi, e ogni documento si riapre dov'era.
- Chi capisce il formato è `hayro`, adattato a girare senza sistema operativo (`vendor/`); chi disegna è nostro, `rusty-pdf`, a strisce e in RGB565.
- **I programmi delle app non occupano più la PSRAM**: restano nella flash. Per le app 21,6 MB invece di 18,4. `docs/adr/0018`.
- Nuovi pezzi comuni: `rusty-desk` (lo scheletro delle app Office) e il secondo filo facile da usare (`rusty_sdk::aside`).
- Limiti: file fino a 6 MB, niente ricerca né collegamenti, grandi immagini non JPEG mostrate come un riquadro grigio, colori ICC approssimati.
- Prossimo: decodifica JPEG del chip (una scansione passa 1,8 s nella CPU), poi Rusty-W0rd.

## 2026-12-16 (il client di posta)
- **Rusty-M4il**: Gmail, Outlook/Hotmail e qualunque server IMAP. Elenco, lettura, allegati sulla microSD, risposte, cestino. Passi per l'utente: `docs/posta.md`.
- Sotto ci sono tre pezzi per tutte le app: rete cifrata TLS 1.3 (ADR 0017), una cassaforte per app, e `rusty-type`, che impagina testi con quattro tagli di Inter in quasi tutti gli alfabeti europei.
- Provato nel simulatore contro un server finto ma cifrato davvero (`sim/tests/mail.rs`), e misurato sulla scheda senza rete. **Mai entrato in una casella vera**: serve l'utente, le password le scrive lui.
- Password e permessi stanno nella flash non cifrati, come quella del Wi-Fi.
- Prossimo: Rusty-PDF.

## 2026-12-16 (installare le app, e aprire i file con la loro app)
- **B3 fatto**: una cartella copiata in `App/` sulla microSD è un'app installata. Se manca qualcosa compare spenta e dice che cosa. `docs/adr/0016`.
- **Sfoglia apre ogni file con la sua app**, se c'è: pulsante «Apri con…», o un secondo tocco sul nome. Uscendo si torna a Sfoglia, dov'era.
- **Trovato e corretto un difetto serio di esp-hal**: leggendo dalla microSD, 5-7 righe da 128 byte su 8 MB potevano restare a zero. Vedi ADR 0016 e `vendor/README.md`.
- Cercati sorgenti per posta e PDF: rustls e le librerie pimalaya per la posta, hayro per il PDF. Da compilare e misurare.
- Prossimo: connessione sicura e client di posta; poi Rusty-PDF.

## 2026-12-16 (le app sono davvero chiuse? e la suite Office)
- **Verificato sulla scheda**: nuova app di prova `jail`, un divieto per apertura. 60 risposte giuste su 60, sui due core: registri macchina, PMP, RAM e flash del kernel, PSRAM altrui, periferiche, eFuse.
- Valutata la suite Office proposta dall'utente: `docs/suite-office.md`, tredici compiti. Si può fare; il pezzo duro è il PDF.
- Il JPEG del chip c'è, ma esp-hal sa solo comprimere: per leggere serve un driver nostro.
- Prossimo: la scelta dell'utente fra suite Office e B3.

## 2026-12-16 (Sfoglia, i file della microSD)
- **Nuova app Sfoglia**, nella suite SD: cartelle, elenco, anteprima di foto e testi; tenendo premuto un file copia, sposta, rinomina, elimina. `docs/adr/0015`.
- Nuovo `rusty-image`: JPEG (anche progressivi), PNG e BMP, sciolti già piccoli. Confrontato sul PC con un'altra libreria, e con migliaia di file rovinati.
- Una foto da 12 megapixel si vede in 1,06 s: erano 2,32. Contano la decodifica riscritta e la microSD spostata sul core 1, che legge mentre l'altro core calcola.
- Le prove hanno trovato cinque difetti, tutti corretti:
  - spostare da un volume all'altro falliva, perché chi lasciava un volume perdeva il file in preparazione;
  - un elenco lanciato col dito non si fermava più sotto gli 80 punti al secondo (arrotondamento a zero): c'era anche nelle impostazioni;
  - chi chiamava troppo spesso lo scorrimento ne fermava il tempo, e l'app girava a vuoto;
  - i conti lunghi di un'app dormivano fino al quadro dopo, invece di riprendere subito;
  - il driver del pannello svegliava il task dello schermo a ogni quadro, per sempre: ora solo quando qualcuno aspetta.
- `sim/tests`: un dito guidato dal programma usa l'app vera su una microSD finta, e lascia le schermate in `target/sim`.
- Prossimo: installare un'app copiandone la cartella (B3). Da proporre: pulsante "nuova cartella", foto a tutto schermo.

## 2026-12-16 (le app)
- **Il sistema apre app vere**, programmi a parte e non pagine sue. Nella schermata iniziale, Sandbox → Prova apre le scene della PPU; due dita agli angoli in alto la chiudono.
- Un'app vede solo la sua memoria e lo schermo, per decisione del chip. Se sbaglia, mente o si blocca muore da sola: provato con app scritte apposta. `docs/adr/0014`.
- Nuovi: `rusty-mem` (memoria a regioni), `rusty-abi` (il patto), `rusty-loader` (carica gli ELF), `rusty-compose` (la composizione a fasce, in comune),
  `rusty-sdk` (per scrivere app, sul PC e sulla scheda), `apps/src` (i programmi), `fw/system/src/app.rs` (chi le ospita).
- Un gioco in un'app costa da 0,4 a 1,3% in più che dentro al sistema.
- Due difetti trovati misurando. La seconda app fermava il core: un'eccezione si chiude solo con `mret`. E la PPU vuole 13 KB di pila, più di quanti ne aveva il secondo filo:
  il chip l'ha fermata al primo byte fuori.
- Prossimo: l'app File (Sfoglia). Servono le chiamate per i file, e prima il disegno da approvare.

## 2026-12-15 (si rialza da solo, e "Formatta" nelle impostazioni)
- 👤 **Windows apre i file scritti dalla scheda**, accenti compresi, senza proporre riparazioni.
- Un errore fatale salva il suo messaggio nella RAM a basso consumo (`fw/bsp/src/fate.rs`) e riavvia. Un task "guardia" trova chi gira da 8 secondi senza mai fermarsi e
  ne dice il nome; se tace anche lui, dopo 12 secondi riavvia il watchdog del chip. Dopo 3 cadute di fila si parte senza radio, microSD e camera; dopo 5 ci si ferma al buio.
- Le impostazioni dicono "dopo un errore" accanto a da quanto è accesa.
- **Provato sulla scheda** con cinque guasti fatti apposta: errore, pila finita, ciclo senza uscita, lock mai lasciato sul core 1 e sul core 0. Riparte sempre e dice perché.
- Le prove hanno trovato due difetti. `software_reset` di esp-hal, chiamata dal core 1, ferma il core 1 e non riavvia niente: ora riavvia il watchdog, armato a 5 ms.
  E chi raccontava il blocco aspettava il lock di chi era bloccato: ora prima si arma il watchdog, poi si salva il messaggio senza lock, e il log viene per ultimo.
- "Formatta" nella pagina Memoria: chiede conferma, e i pulsanti della risposta non stanno mai sotto il dito che l'ha chiesta. Provata solo sul PC: sulla scheda cancella tutto.
- Tutti gli `unsafe` segnalati dall'audit hanno la loro spiegazione.

## 2026-12-15 (la microSD scrive, e le pile si calcolano)
- **La microSD dell'utente è in exFAT**, formattata dalla scheda con la sua conferma, in un secondo. Scritti e riletti 64 MB senza una parola diversa, 198 file
  piccoli, un file allungato 100 volte, uno spostato. Ci sono rimasti sopra: 👤 da aprire su Windows.
- Due guasti che il PC non poteva mostrare. **Dati in flash**: il DMA della microSD non ci arriva, ora `fw/sd` li fa passare dalla RAM. **Pila finita** nel
  task della microSD: la guardia ha fermato tutto prima che rovinasse altro, ma il sistema è rimasto su uno schermo blu (C8).
- Nuovo `tools/stacks.py`: calcola dal programma compilato quanto scende ogni task. Ha trovato anche la pila della camera al limite (portata a 6 KB).
- Lezione: la prima versione diceva "basta" e non bastava, perché non capiva le istruzioni delle cornici più grandi. Ora, se non capisce, si rifiuta di rispondere.
- Un volume aperto si portava dietro i suoi blocchi, copiati sulla pila a ogni passaggio: ora stanno su una `Desk` fissa. Pila da 22,7 a 13,5 KB.
- Prossimo: C8, poi "Formatta" nella pagina della memoria e la scrittura in FAT.

## 2026-12-15 (scrivere in exFAT, sul PC)
- `rusty-fs` scrive: file, cartelle, aggiunte in fondo, cancellare, rinominare, e la **formattazione veloce**. Nessun `unsafe`. Diecimila operazioni a caso
  confrontate con un modello, un ispettore indipendente, `exfat-fs` come secondo lettore, e la corrente tolta dopo ogni blocco. `docs/adr/0013`.
- `fw/sd` sa scrivere, ma **sulla scheda vera non è ancora stato provato**: la prova `sd-format-test` la cancella, e aspetta la conferma dell'utente.
- Audit chiesto dall'utente: 173 righe `unsafe` su circa 25.000, quasi tutte sull'hardware; 9 senza il commento che le spiega, da completare. Debiti nuovi nel piano: il sistema non si rialza da un errore
  (C8), e le prove sulla scheda si lanciano a mano (C9).
- Prossimo: formattare la microSD e provarla, rileggerla su Windows, poi C8.

## 2026-12-15 (la microSD, in sola lettura)
- Nuovo `fw/sd`: legge la microSD a 18,3 MB/s, e non contiene nessuna funzione che scriva. Pagina **Memoria e SD** con i volumi, quanto sono
  pieni e Rimuovi. Prova lunga con schermo, camera, microSD e Wi-Fi insieme: 4,2 GB senza un errore, nessun riavvio, dalla sola USB del PC.
- **Difetto in esp-hal**, anche nel ramo `main`: oltre 16 KB ogni trasferimento falliva, perché il processore leggeva dalla cache una copia vecchia dei
  descrittori del DMA. Corretto in `vendor/esp-hal`; nessuna segnalazione pubblicata, decide l'utente. Toccava anche le letture lunghe della radio.
- La microSD affamava il Wi-Fi (da 3,3 a 0,4 Mbit/s): ora si va a turni, `fw/net/src/turns.rs`, regole in `docs/adr/0013`.
- Lezione: gli "avvisi persi" della radio con la SD attiva erano un falso allarme. La prima spiegazione, data senza misurare, era sbagliata e
  il contatore era stato messo a tacere in blocco. Misurando: la linea è a riposo, i dati arrivano mentre la radio fa la fila (7-12 ms).
- **Wi-Fi dopo un riavvio brusco**: il primo ingresso passa pochissimi dati, anche col programma di prima. Ora all'avvio la scheda esce con ordine e
  rientra: di solito va meglio, ma un avvio su tre resta fermo, e i primi 5 secondi lo sono sempre. Causa non trovata (C7).
- 👤 La microSD dell'utente è **NTFS**: si riconosce e non si legge. Serve una scheda in exFAT o FAT32. Inserire e togliere la scheda a pagina aperta
  non è ancora stato provato con le mani.
- Idee dell'utente segnate nel piano: lettore di schede USB (B5), webcam USB (F), debug e aggiornamenti senza cavo (D6).
- Prossimo: la scrittura in `rusty-fs`, sul PC con schede finte e riletta da altre librerie; sulla scheda vera solo con l'ok dell'utente.

## 2026-12-15 (la camera dal vivo nelle impostazioni)
- Pagina **Camera** con anteprima a 30 quadri al secondo e cursori per luce, contrasto, colore, calore, specchio. Driver scritti da zero
  (MIPI-CSI, ISP, riduzione e copia in hardware): la CPU non tocca un pixel. Accesa solo a pagina aperta, e l'immagine non esce dalla scheda. `docs/adr/0012`.
- Due guasti sotto carico, capiti e corretti: un difetto del chip nella PPA (DIG-734) e un errore nostro nella pulizia della cache fra i due core.
  Del secondo manca la prova lunga: 4500 passaggi senza errori, e prima ne capitava uno ogni 2300-3300. Si completa con le prove della microSD.
- 👤 Colori, orientamento e specchio li deve giudicare l'utente: le immagini vere non si guardano dal PC.
- Deciso che cosa si legge sulle microSD, `docs/adr/0013`: exFAT per primo, FAT32 e FAT16, niente NTFS.
- Lezione: una prova lunga deve parlare mentre gira e fermarsi al primo errore. Nove minuti buttati, e se n'è accorto prima l'utente.
- Nuovo `crates/rusty-fs`: legge GPT, MBR, exFAT, FAT32 e FAT16, senza memoria dinamica e senza `unsafe`. 11 prove sul PC con schede scritte da
  altre librerie, 4500 schede rovinate a caso senza un panico, e l'inizio di una scheda vera da 8 GB formattata da Windows.
- Attenzione: `exfat-slim` 0.7.0 scrive male le code di file più lunghe di un cluster. Non va usato come riferimento.
- Prossimo: driver microSD sullo slot 0 (esp-hal ha già il controller a due slot della radio), in sola lettura, insieme al Wi-Fi. Poi la scrittura.

## 2026-12-15 (impostazioni: un'app per componente)
- Audit e sottopiano in `docs/impostazioni.md`: 13 componenti, passi S1-S12, con la camera e la sua anteprima chieste dall'utente.
- Fatti e provati sulla scheda: Schermo, Lingua e Sistema come app a sé, **schermo che si spegne da solo** (2 minuti, si sceglie), riavvio ordinato.
- Via il circuito che si allargava a tutto schermo entrando in un'app (l'utente: "cringe"). Il quadro peggiore passa da 13,3 a 9,4 ms.
- **Modo verticale: si può**, lo ruota la PPA in 7,3 ms (`docs/adr/0010`). Serve ancora il disegno delle pagine.
- La microSD dell'utente risponde: 7600 MB, finora solo interrogata. Non ci si scrive senza il suo permesso.
- Lezione: l'orologio di `rt` non riparte da zero a ogni avvio, e lo schermo si spegneva appena acceso. E col dito finto il touch vero va ignorato:
  l'utente la stava usando, e le due cose si mescolavano.
- Dopo averlo provato, l'utente ha rivoluto il menu interno: toccando Impostazioni si vedono i 14 componenti (5 funzionano), da destra si va dritti.
- Regola per le app in `docs/adr/0011`: in primo piano hanno tutta la macchina. A schermo fermo il sistema usa meno dello 0,2% di un core; la zavorra
  era la memoria, e i 68 KB dell'apertura sono stati restituiti.
- Prossimo: mondo SD, B1 (leggere la scheda mentre il Wi-Fi lavora: il controller è lo stesso).

## 2026-12-15 (schermata iniziale: due orbite nella megafab)
- L'utente sceglie app e launcher per primi. Ogni icona è una cartella, le suite raccolgono app (`docs/adr/0008`, `crates/rusty-bundle`). La
  prima versione, a griglia, è stata bocciata: quella di adesso, due orbite sotto i pollici, è in `docs/adr/0009`.
- **È sulla scheda**, misurata col dito finto: 9,2 ms a quadro in media e 13,3 al massimo, quindi sempre a 60 quadri/s. Da ferma non lavora.
- Lezione: tre spiegazioni date prima di misurare (divisioni, cache, trama) erano sbagliate o vere a metà. Misurando i pezzi uno a uno è uscito
  `memmove`, lento in silenzio. Ci guadagna anche l'apertura: da 7,4 a 4,1 ms.
- Funziona solo il mondo Impostazioni; gli altri cinque si vedono, e dicono che cosa manca. L'utente deve ancora provarla con le mani.
- Prossimo: guidarla col controller (A2), poi memoria e caricatore (A3-A6), da cui dipendono Sandbox e i primi giochi.

## 2026-12-15 (Bluetooth e piano di sviluppo)
- **Il controller Xbox dell'utente si collega e i tasti arrivano** (provato dall'utente). Si cerca, si tocca la riga, si abbina; resta salvato e
  si ricollega da solo. Scelte, limiti e le due stranezze del controller in `docs/adr/0007`.
- Mappa dei tasti riscontrata sui byte veri, tranne i clic delle due levette (non premuti nella registrazione).
- Lezione: la prima correzione era una supposizione, e non è servita. Prima i dati grezzi, un livello alla volta, poi il codice.
- **Aperto**: il dialogo col controller è lento, 60 ms di mediana. Da misurare una causa alla volta: tappa C del piano, "Ritmo del Bluetooth". Non ancora misurato
  nemmeno quanto il Bluetooth pesa sul Wi-Fi.
- Se il router accetta la scheda ma non le dà un indirizzo, ora esce e rientra da sola. **Non ancora visto scattare sulla scheda.**
- Nuovo `docs/piano.md`: roadmap, tappe, sottopiani e moduli. Da qui in poi si sceglie da lì il passo seguente.

## 2026-12-15 (punti aperti: radio e ritardi)
- **Una rete nota non si arrende più.** Dopo uno spegnimento brusco il router rifiuta spesso i primi ingressi (motivi 15 e 205), e dopo tre la
  scheda chiedeva la password: visto dall'utente. Ora continua da sola, e dopo 7 rifiuti dice che la password potrebbe essere cambiata.
  Il dubbio dopo 7 rifiuti non è stato provato sulla scheda.
- **Avviso perso del chip radio**: il controller vede solo il momento in cui la linea D1 scende. Ora prima di dormire la si legge, come fa
  ESP-IDF. Nelle prove la linea era già bassa una decina di volte al minuto; un avviso perso davvero non si è ripetuto, né prima né dopo.
- **Ritardi con schermo, dito finto e rete insieme**: entro 1 us circa il 97-99,9% delle volte, mai oltre 8 (27 una volta, all'accensione della radio).
  Nuova sonda `--features latency-test`: dice anche chi teneva spente le interruzioni. Il log ora compone le righe a interruzioni accese.
- **Ricezione lenta: migliorata, causa non trovata.** Finestra AMPDU da 32 a 16: ingressi del tutto fermi 1 su 8 invece di 7 su 9 (poche prove: indica, non dimostra). In quegli
  ingressi la scheda spedisce ancora a 38 Mbit/s e il segnale è -40 dBm: si perde solo il verso router -> scheda. Scartati: risparmio
  energetico, uscita brusca, PC che spedisce mentre la scheda è spenta. Da provare: un altro router o il telefono come punto d'accesso.
- Consumi: non misurabili dalla scheda, serve un misuratore USB. Il grosso è quasi certamente la luce dello schermo, che non si spegne mai da sola.

## 2026-12-15 (schermata di apertura)
- All'accensione il polpo del logo morde il panino, il chip si accende e sale la scritta: 3,4 s, si salta con un tocco. Radio e rete partono
  intanto. `tools/splashgen.py` fa tutto partendo da `assets/logo-originale.webp` e scrive anche `assets/logo.png`, il logo da usare.
- Il disegno è quello originale dell'utente, e così deve restare: via la R, e il tentacolo a sinistra gira dietro l'altro invece di finire a
  punta (validato dall'utente). Ogni altro ritocco va fatto vedere prima.
- Da provare con un dito vero: saltare l'apertura. La prova automatica c'è solo per "il dito che salta non preme nulla nella pagina sotto".

## 2026-12-15 (pagina delle impostazioni)
- Il sistema ora parte da "Impostazioni": Wi-Fi (col nome della rete in uso), luminosità e lingua. La luce segue il dito, e tutto resta dopo lo
  spegnimento. Minimo 5%: sotto, lo schermo sarebbe nero e non si potrebbe più rialzare.
- Provato sulla scheda con un dito finto (`--features touch-test`), che alla fine rimette i valori di prima. **Da provare con dita vere**: come si
  vede la luce ai livelli bassi e se il cursore è comodo.
- Prossimo: "Spegni/Riavvia" che lascia la rete con ordine, ora e fuso, Bluetooth LE. Aperti: ingressi lenti in ricezione, avviso perso del chip
  radio, ritardo delle interruzioni con schermo e radio sotto carico, consumi mai misurati.

## 2026-12-15 (velocità della rete)
- **33,6 Mbit/s in uscita, fino a 35 in entrata**: alla pari coi numeri di Espressif. Cosa frenava: buffer e finestra AMPDU ai valori minimi,
  nessun controllo di congestione (ora Reno; Cubic usa numeri a 64 bit che qui non compilano), e un avviso del chip radio (bit 21) che resta
  sempre acceso: il task della rete lo prendeva per lavoro da fare e girava a vuoto.
- Se il chip chiede di rallentare i pacchetti ora aspettano invece di cadere. Nelle prove non l'ha mai chiesto: **ramo non provato sulla scheda**.
- Risparmio energetico minimo: con la radio sempre accesa la scheda diventava sorda per 5-14 s alla volta. Costa circa 60 ms di ritardo in più.
- **Resta aperto**: in certi ingressi il router parla alla scheda a circa 5 Mbit/s e non risale più. Non dipende da risparmio, pannello acceso,
  protocollo (b/g/n/ax) né dal Bluetooth, spento nel chip. Uscire e rientrare due volte di solito lo risolve. Ipotesi da provare: il router
  ricorda la scheda spenta di colpo e ne abbassa la velocità; provare con un altro router o col telefono come punto d'accesso.

## 2026-12-15 (rientro in rete più veloce)
- **Rete vera salvata e ritrovata**: la scheda rientra da sola a ogni riavvio.
- Motivo 8 spiegato: se la configurazione non entra subito in vigore il firmware del chip la mette da parte e, a collegamento riuscito, lo disfa
  (`slave_wifi_std.c`, ramo release/v2.x; la 2.3.2 esatta non l'ho letta, ma la prova sulla scheda torna). Rimedio: mandarla due volte.
- L'indirizzo a volte arrivava dopo 10 s: era la ripetizione di smoltcp. Ora si ripete dopo 1 s.
- Provato e scartato: dire al chip canale e indirizzo del punto d'accesso. Cerca comunque su tutti i canali, 2,4 s.
- Dopo un riavvio brusco il router ci crede ancora collegati: 2-3 s in più, o un tentativo fallito (motivo 15) 2 volte su 8. Uscendo con ordine i
  3 s spariscono: quando ci sarà "Spegni" o "Riavvia", prima lasciare la rete.
- Visto un "avviso perso" del chip radio: la rete di sicurezza da 0,2 s serve. Resta da trovare dove si perde.

## 2026-12-15 (prima rete vera, impostazioni salvate)
- **L'utente è entrato nella sua rete**: indirizzo IP e ora da internet giusti. Il blocco di prima era il motivo 8, "me ne vado io": il chip lo
  manda al primo ingresso e poi non riprova, e noi lo ignoravamo. Ora vale come tentativo fallito e si riprova dopo mezzo secondo.
- Il chip radio fa una cosa alla volta: ricerca, ingresso e uscita non si sovrappongono più. La ricerca aspetta il suo turno.
- Impostazioni nella flash (ADR 0006): rete, luminosità, lingua. All'avvio si rientra nella rete salvata. Provato con una rete finta:
  ritrovata dopo il riavvio, poi dimenticata. **Da provare con la rete vera**; perché il chip mandi il motivo 8 resta da capire.
- Prossimo: schermata delle impostazioni (luminosità e lingua si salvano ma non si possono ancora cambiare a schermo); velocità della rete.

## 2026-12-15 (ingresso in rete che non finisce)
- Primo ingresso con una rete vera: la schermata resta su "connessione" e il task della rete dorme per sempre. Causa esatta **non dimostrata**:
  il firmware di allora non annotava gli eventi. Trovati e chiusi i modi in cui poteva succedere: evento rimasto in coda mentre il task
  si addormenta, avviso del chip (un fronte) perso, nessuna scadenza sulla risposta all'ingresso (ora 12 s), motivo 8 preso sempre per voluto.
- Il log ora dice ogni passo dell'ingresso, senza nomi di rete né password, e conta gli avvisi persi. Provato con una rete inesistente:
  tre tentativi, tre risposte, nessun avviso perso. **Da riprovare con la rete dell'utente.**

## 2026-12-15 (interfaccia e sistema)
- `fw/system`: il primo firmware che unisce schermo, touch e rete. Parte sulla scheda, cerca le reti e le mostra; si disegna solo ciò che
  cambia e a schermo fermo i core dormono. Il touch ora sveglia il sistema da solo (piedino INT), non si legge più a vuoto.
- `crates/rusty-ui`: caratteri Inter (licenza OFL), elenco, tastiera, campo password, italiano e inglese. Nel simulatore con `--ui`.
- **Da provare con l'utente**: dita vere su elenco e tastiera, ingresso nella sua rete, indirizzo IP, ora da internet, velocità.
- Prossimo: impostazioni che restano dopo lo spegnimento (rete, luminosità, lingua). "Dimentica" per ora disconnette e basta.
- Logo scelto dall'utente: polpo arancione col panino-chip. Va tolta la R (marchio di Rust); l'arancione è il colore d'accento.

## 2026-12-15 (kernel: chiusi i due debiti)
- Ritardi delle interruzioni: la causa era la flash. Ora il programma gira dalla PSRAM e il massimo scende da 7,4 a 0,14 us.
- Pile sorvegliate dal chip a ogni ciclo. Cache L2 raddoppiata e più larga: PSRAM quasi due volte più veloce.
- Compositore a fasce in un pezzo comune (`fw/gfx`), usato dalla demo e poi dall'interfaccia. Dettagli in `docs/adr/0004`.

## 2026-12-15 (Wi-Fi: il chip radio risponde)
- Agenda decisa con l'utente: prima il Wi-Fi, poi impostazioni, Bluetooth, audio. Priorità ribadita: efficienza e prestazioni.
- Il C6 ha già il firmware ESP-Hosted 2.3.2. Collegato via SDIO (`fw/net`), accende la radio e **trova le reti** (`fw/radio`).
  Scelte, alternative e trappole in `docs/adr/0005-wifi-attraverso-il-c6.md`.
- Nei log non si scrivono nomi e indirizzi delle reti vicine, né password.
- Servizio di rete (`fw/net/src/service.rs`): un task che cerca, entra, prende l'indirizzo, chiede l'ora a internet e si riprende da solo
  se il chip si blocca. Provato sulla scheda: ricerche, e un ingresso in una rete inesistente che finisce in "non trovata" dopo tre
  tentativi. **Non ancora provati**: ingresso vero, indirizzo IP, ora, riavvio dopo un guasto (serve la password dell'utente).
- `crates/rusty-time`: calendario, ora legale europea, ora da internet (SNTP); provati sul PC.

## 2026-12-15 (kernel su due core)
- Kernel preemptive su entrambi i core (`crates/rusty-kernel/src/sched.rs`, `fw/rt`), provato da `fw/kernel`. Cambio di contesto 1,6 us.
  La demo grafica ci gira sopra a 60 quadri/s anche con la CPU satura. Scelte e limiti in `docs/adr/0004-kernel-su-due-core.md`.
- Due trappole: il systimer perde gli allarmi già passati (ora si usa il timer locale dei core), e un task nuovo nasce con le interruzioni
  mascherate se in `mcause` manca il bit 31. Dettagli in `docs/hardware.md`.
- Difetto trovato e corretto alla fine: il panico da pila finita scriveva proprio sulla pila finita e sporcava gli altri task.
- Il log ora passa da un task. Un filtro `grep` senza `-a` si ferma al primo byte binario della seriale e fa sembrare bloccata la scheda.
- Latenza delle interruzioni: media buona, caso peggiore fuori obiettivo (fino a 13 us). Da capire prima dell'audio.
- Deciso dall'utente: **niente giochi adesso**. Prossimo il configuratore di sistema (Wi-Fi, Bluetooth, luminosità, contrasto, lingua...).
  L'agenda delle priorità va concordata insieme.

## 2026-12-15 (accelerazione: PPU vettoriale)
- PPU riscritta con le istruzioni vettoriali del P4 e i cicli hardware: 5,0 ms a quadro la parallasse, 5,4 il Mode 7 (da 85 e 91).
  Restano liberi circa 11 ms su 17 a quadro. Scelte e limiti in `docs/adr/0003-ppu-vettoriale.md`, numeri in bench.md.
- Le codifiche delle istruzioni cambiano dalla revisione 3.0 del chip: quasi tutto il codice PIE in rete è per le versioni prima.
- Touch confermato dall'utente ("funziona perfetto"). Luminosità verificata solo leggendo il piedino.
- Sorveglianza hardware dello stack spenta (rallenta tutto): al suo posto `rusty_bsp::stack`, che ha senso guardare a ogni modifica.
- Prossimo: kernel su due core (tempo di cambio task), poi Paratrooper RT. Con l'utente: cassa, microSD.

## 2026-12-15 (PPU sul pannello vero: 60 quadri/s)
- Le scene del simulatore girano sulla scheda a 60 quadri/s (da 12 e 11). Cosa ha contato, in ordine: watchpoint dello stack di esp-hal
  spento, cicli interni riscritti, copia in PSRAM affidata al DMA, Zba/Zbb accese, niente conversioni a 64 bit. Numeri in bench.md.
- La PPU veloce è confrontata pixel per pixel con la versione semplice (`reference.rs`) su 400 scene casuali, e sulla scheda a ogni avvio.
- Nuovi `fw/bsp` (pannello a tre buffer, GT911, luminosità via RMT: esp-hal non ha LEDC per il P4), `fw/demo`, `crates/rusty-demo`.
- Priorità data dall'utente: il driver grafico deve essere il più efficiente possibile. Prossimo: istruzioni vettoriali PIE, poi PPA e 2D-DMA.
- Da fare con l'utente: guardare la demo e toccare lo schermo (scala del touch), cassa, microSD.

## 2026-12-15 (mattina, stessa sessione: prova audio)
- Nuovo `fw/audio`: ES8311 a 16 kHz (registri dal driver di Espressif) e I2S nei due versi. Il codec riceve la nota (controllo interno
  riuscito) ma né il microfono né l'utente la sentono: nessuna cassa collegata. Il microfono invece è vivo: 13 a stanza vuota, fino a 780
  con l'utente vicino. Dettagli e limiti in `docs/hardware.md`.
- Prossimo: (utente) piccola cassa per il connettore a 2 poli. (Claude) PPU sul display vero, touch GT911, PWM della retroilluminazione.

## 2026-12-15 (mattina, stessa sessione: audit dell'hardware)
- Nuovo `fw/audit`: interroga via USB tutti i componenti. Presenti: touch GT911, **camera OV02C10**, codec ES8311, orologio,
  Ethernet IP101, ESP32-C6, 32 MB di PSRAM senza errori. Inventario, pin e fonti in `docs/hardware.md`.
- Non accertati: altoparlante e microfono (serve una prova audio), microSD (nessuna scheda risponde), batteria.
- Prossimo: prova audio con l'orecchio dell'utente, touch GT911, PPU sul display vero, PWM della retroilluminazione.

## 2026-12-15 (mattina, stessa sessione: display acceso)
- Nuovo `fw/display` (rusty-display, fase 1): PSRAM, reset del pannello, bus MIPI-DSI, comandi del JD9165, modo video,
  retroilluminazione. Usa il driver `esp_hal::mipi_dsi` di esp-hal 1.3.0: nessun registro scritto a mano da noi.
- Dati del pannello letti dal dump di fabbrica, non inventati (dettaglio in `fw/display/src/jd9165.rs`):
  tabella di 60 comandi a 0x86e88, 2 linee a 750 Mbps, clock pixel 52 MHz, hsync 24 / hbp 136 / hfp 160,
  vsync 2 / vbp 21 / vfp 12, RGB565, LDO canale 3 a 2,5 V, reset su GPIO0 attivo basso, retroilluminazione su GPIO23.
  Combacia voce per voce con il modello "JC1060P470-V2" di ESPHome: la nostra scheda monta il pannello della seconda serie.
- Per leggere le costanti dal codice di fabbrica: `rustup component add llvm-tools`, poi llvm-objcopy + llvm-objdump sul
  segmento di codice (file 0x450020, 0x1d7860 byte). `bsp_display_new` è a 0x47ca32, `bsp_display_brightness_init` a 0x47c8e4.
- Schermo azzurro uniforme dopo qualche secondo: era il **log**, non il video. `esp_log::init_usb!` scrive con gli interrupt
  disabilitati e, se nessun programma sul PC legge COM3, aspetta fino a 50 ms: più di due quadri da 17 ms. L'interrupt che
  riarma il DMA video non gira, il DMA si ferma per sempre e il ponte DSI manda il suo colore di riempimento (azzurro).
  Con la seriale aperta l'immagine c'era, a seriale chiusa spariva. Misurato: DMA fermo a 0x48000000, coda vuota 20.680 letture su 20.680.
- Correzione in `fw/display/src/main.rs`: attesa della seriale limitata a 2 ms. Verificato a seriale chiusa per 90, 60 e 75 s:
  il DMA continua. Regola per il kernel: **mai aspettare la seriale con gli interrupt disabilitati**.
- Errore distinto trovato per strada: avevo dichiarato 52 MHz (valore di fabbrica) ma il clock reale è 240/5 = 48 MHz, e l'host
  segnalava `dpi_buff_pld_under`. Ora 48 MHz, portico anteriore 96, riga di 1280 pixel = 2500 cicli DSI, 59,06 quadri/s.
- Attenzione: `underrun=0` nella riga `[video]` non prova nulla, esp-hal maschera di fatto quell'interrupt. Guardare se `sar` avanza.
- Confermato a occhio dall'utente: barre visibili e quadrato arancione in movimento.
- Non fatto: lettura dell'ID del pannello (la lettura di esp-hal non ha timeout), PWM della retroilluminazione (ora è fissa al 100%), touch GT911.
- PSRAM letta dalla seriale: **32 MB**.
- Prossimo: (Claude) PPU sul display vero al posto dell'immagine di prova, touch GT911, PWM della retroilluminazione.

## 2026-12-15 (notte, stessa sessione: scheda vista e dump fatto)
- Scheda vista dal PC sulla USB-C **esterna** (delle due affiancate, quella verso il bordo): è la USB-Serial/JTAG nativa del P4
  (`VID_303A&PID_1001`, COM3, driver usbser di Windows). Nessun ponte CH340/CP210x, al contrario di quanto ipotizzava day1.md.
- Letto con esptool 5.7 (`chip-id`, `flash-id`): ESP32-P4 revisione **v3.2**, dual core + LP core 400 MHz, quarzo 40 MHz,
  flash **16 MB** (produttore 0x68, dispositivo 0x4018), MAC 1c:64:65:00:5e:37. PSRAM non ancora letta.
- Osservato: col firmware di fabbrica la porta compare e sparisce dopo ~2 s (04:58:46 -> 04:58:48 nei log PnP di Windows); il solo
  RESET non l'ha fatta ricomparire. Agganciata al volo con uno script che lancia esptool appena la porta appare e lascia il chip
  nel bootloader (`--after no-reset`): da lì la porta resta. La causa non è verificata.
- Dump di fabbrica fatto PRIMA di qualsiasi flash: `factory/factory.bin`, 16.777.216 byte, SHA-256
  9d4cc8769a52124f73928c879032d7e25e42d6c2f255ae7baf2f467db5adf67e (in `factory/factory.sha256`). Non è nel repo: copiarlo su un secondo disco.
- Layout letto dal dump: bootloader a 0x2000, tabella partizioni a 0x10000: nvs 0x11000 (24 KB), phy_init 0x17000 (4 KB),
  factory (app) 0x20000 (7 MB), storage 0x720000 (8 MB, sottotipo 0x82).
- Il firmware di fabbrica era una demo con quattro disegni (detto dall'utente): niente foto, si ripristina dal dump se serve.
- **Primo firmware nostro sulla scheda.** `fw/hello` flashato con espflash 4.7 (`espflash flash --chip esp32p4 --port COM3`,
  bootloader v3 di espflash, app da 69.568 byte). Sulla seriale: `INFO - tick N  spins/s 793650`, un tick al secondo. Fase 0 chiusa.
- `fw/hello` ora logga con `esp_log::init_usb!` (USB-Serial/JTAG) invece di `init_uart!`: UART0 (GPIO37) su questa scheda non
  arriva al PC, il cavo è sulla USB del P4. Col nostro firmware la porta COM3 resta visibile.
- esp-hal 1.3.0 supporta il P4 solo da revisione v3.0 in su (README di esp-hal): la nostra v3.2 va bene.
- Per leggere la seriale senza resettare il chip: aprire la porta con DTR e RTS bassi.
- Prossimo: (utente) copia di factory.bin su un secondo disco. (Claude) PSRAM e display dal firmware (pinout della V3),
  xtask + CI, scheduler preemptive e allocatore, Paratrooper RT sul simulatore.

## 2026-12-14 (sera, seconda sessione: Claude sul PC)
- Claude ora lavora direttamente sul PC di sviluppo (non più nella VM): compila, testa e apre la finestra del simulatore da solo.
- Toolchain installata sul PC: Rust stable 1.100.1 (rustup via winget), target riscv32imafc-unknown-none-elf, esptool 5.7, espflash 4.7.
  `fw/hello` compila per il P4 al primo colpo (esp-hal 1.3.0): per flashare manca solo la scheda.
- Scheda NON vista dal PC: nessuna COM oltre a COM1 e a quella Bluetooth, nessun ponte seriale tra i dispositivi USB.
  Da controllare: cavo dati (non solo ricarica) e porta USB-C full-speed. Dump e flash restano da fare.
- Script in `tools/` portati a esptool 5 (`python -m esptool`, comandi `chip-id`, `flash-id`, `read-flash`): qui `esptool` non è nel PATH.
- PPU: layer affini per riga (Mode 7) con wrap o bordo trasparente, `AffineLine::floor` per il pavimento in prospettiva. 8 test.
- Nuovo `crates/rusty-hal`: tratti `Display` e `Touch`. Nuovo `crates/rusty-kernel`: executor async a priorità (0-31, round-robin
  a parità), canali tipizzati a capacità fissa, coda dei timer senza tick. 8 test. Tutti e tre i crate compilano anche per il P4.
- `rusty-sim`: finestra 1024x600 a 60 Hz (minifb, vedi ADR 0002), mouse = touch, scene parallasse e Mode 7, `--bench` senza finestra.
  Numeri in docs/bench/bench.md, frame in docs/bench/frame-sim-mode7-2026-12-14.png.
- Prossimo: (utente) ricollegare la scheda, poi info.ps1, dump.ps1, foto del firmware di fabbrica, flash di fw/hello.
  (Claude) xtask + CI, scheduler preemptive e allocatore del kernel, fw/hello che usa rusty-kernel, Paratrooper RT sul simulatore.

## 2026-12-14 (sera)
- Etichetta scatola: SKU 10153004-V3 (2648), modello JC1060P470C_I_W_Y, revisione scheda **V3**. Schemi e pinout: prendere quelli della V3.
- Scheda arrivata e collegata. Creato il repo in E:\PROGETTI\rusty-thing (fw/hello, tools, docs).
- Claude non vede la USB dalla VM e non può installare il target RISC-V (static.rust-lang.org bloccato):
  flash e dump restano in PowerShell (docs/day1.md). Per sbloccare: Impostazioni Claude > Capabilities > consentire static.rust-lang.org.
- Scritta la prima PPU (`crates/rusty-ppu`): layer di tile con scroll e wrap, flip, priorità per tile,
  sprite 8x8 e 16x16 con flip e priorità, limite 64 sprite/riga, palette RGB565. 4 test passano.
- Scritto `sim` (rusty-sim): scena demo (cielo stellato, muro, terreno, 200 navicelle) a 1024x600,
  120 frame, PNG in uscita. Vedi docs/bench/frame-sim-2026-12-14.png e bench.md.
- Prossimo: (utente) toolchain + info.ps1 + dump.ps1 + fw/hello sulla scheda.
  (Claude) finestra SDL nel simulatore, Mode 7 via trasformazione affine, primo scheletro del kernel.

## Come lavorare col repo
- Host: `cargo test` e `cargo run --release -p rusty-sim` nella radice (`-- --bench` per i numeri senza finestra).
- Pile dei task: `python tools/stacks.py` dopo ogni `cargo build --release` di `fw/system`, prima di caricare. Esce con errore se una non basta.
- Scheda: `cd fw\hello; cargo run --release` (il firmware è fuori dal workspace host, ha il suo target).
