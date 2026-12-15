# ADR 0004: il kernel preemptive sui due core del P4

Data: 2026-12-15. Stato: accettata.

## Decisione
- Le regole dello scheduler (chi gira, quando, scadenze, turni) stanno in `crates/rusty-kernel/src/sched.rs`: Rust puro, provato sul PC
  contro un modello ingenuo. La parte che tocca la CPU sta in `fw/rt`: cambio di contesto, timer, avvio dei due core.
- Priorità fisse 0-31, a parità turni da 2 ms, una coda per core, nessuna migrazione automatica. Gli executor async girano dentro un task.
- Il cambio parte dall'interruzione software che esp-hal riserva agli RTOS, a priorità minima: non interrompe mai un gestore.
- Il tempo viene dal **timer locale dei core** (CLINT: `mtime` e `mtimecmp`), non dal systimer di esp-hal.
- FPU, vettoriale (PIE) e cicli hardware si salvano solo se il task li ha usati: la CPU lo segnala da sola.
- Il log passa da un anello di memoria e lo spedisce un task poco urgente. Prima ogni riga poteva tenere fermo un core fino a 2 ms.

## Perché il timer locale
- Leggerlo costa 11 cicli contro 202.
- Il systimer, riprogrammato col comparatore acceso su un istante già passato, perde l'allarme (20.000 volte su 20.000): il kernel si
  bloccava davvero. `mtimecmp` confronta con "maggiore o uguale", quindi una scadenza passata scatta subito.

## Conseguenze
- Solo chip dalla revisione 3.0, con la CPU a 400 MHz (`mtime` va alla stessa frequenza). `start` e `timer::init` controllano.
- `fw/rt` scrive la voce 7 nelle tabelle dei vettori di esp-hal 1.3.0 (`_mtvt_table`, `_mtvt_table2`): a ogni aggiornamento di esp-hal
  vanno rilanciate le prove di `fw/kernel`.
- I gestori registrati con esp-hal hanno circa 1,3 us di latenza. Chi ha bisogno di meno (audio) usi l'aggancio diretto: 0,12 us.
- Ogni task costa la sua pila, di cui circa 1,2 KB per interruzioni e cambio di contesto.

## Limiti noti
- I gestori che passano da esp-hal hanno 1,26 us di latenza media e 2,1 di massimo: il tempo è del suo smistatore. Con l'aggancio
  diretto 0,11 e 0,14 us. Non ancora misurata mentre il display e la radio usano il DMA.
- La pila d'avvio del core 1, su cui gira solo il suo riposo, non è sorvegliata.
- Non si salvano i registri PIE `UA_STATE`, `CFG` e `FFT_BIT_WIDTH`: vanno aggiunti prima di usarli (audio, FFT).
- Mancano: tracciatore di eventi, chiamate di sistema, isolamento tra programmi (vedi sotto), allocatore a regioni.

## Aggiornamento, stesso giorno: i due debiti chiusi

**I ritardi fino a 13 us venivano dalla flash.** Il codice girava da lì, a 40 MHz: ogni riga di cache mancata fermava il core circa 3 us.
Prova: raddoppiando la frequenza della flash il massimo si dimezza (3,26 -> 1,66 us). Rimedi, in ordine di effetto:
- il programma si copia in PSRAM all'avvio e gira da lì (`ESP_HAL_CONFIG_CODE_IN_PSRAM`, già in esp-hal). In più, scrivere la flash non
  fermerà il sistema: servirà alle impostazioni;
- la cache L2 passa da 128 a 256 KB, con memoria che era già riservata e nessuno usava, e le sue righe da 64 a 128 byte
  (`fw/bsp/src/cache.rs`): copia verso la PSRAM da 94 a 168 MB/s, disegno diretto da 18,5 a 12,4 ms;
- la flash va a 80 MHz. Un buffer di DMA in PSRAM deve ora essere allineato a 128 byte.

**La pila finita si scopre subito.** `fw/rt/src/guard.rs`: un comparatore del chip (ASSIST_DEBUG) confronta il puntatore di pila col
fondo a ogni ciclo. Il panico dice il task e l'istruzione, e nella prova nessun byte oltre il fondo era stato toccato. Costa circa 8
cicli a cambio di contesto e nulla al resto. Si accorge anche di chi scavalca il fondo con un salto solo.
- I punti di controllo sui dati rallentano ogni accesso alla memoria di 1-3 cicli (misurato): scartati.
- La PMP, che qui era indicata come la soluzione, nel livello macchina vale solo bloccata fino al riavvio: non può seguire i task. Servirà
  per i programmi in livello utente.
