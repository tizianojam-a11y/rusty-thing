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
- **Obiettivo "latenza sotto 1 us" raggiunto in media, non nel caso peggiore**: i massimi vanno da 3 a 13 us. La causa non è accertata.
- La pila finita si scopre al primo cambio di contesto, cioè dopo: fino a circa 550 byte sotto la pila possono essere già stati sporcati.
  Il panico col nome del task esce comunque, da una pila di emergenza. La protezione vera è la PMP, ancora da fare.
- Non si salvano i registri PIE `UA_STATE`, `CFG` e `FFT_BIT_WIDTH`: vanno aggiunti prima di usarli (audio, FFT).
- Mancano: tracciatore di eventi, PMP, chiamate di sistema, allocatore a regioni.
