# ADR 0014: le app girano nel livello utente

Data: 2026-12-16. Stato: accettata ("Sì parti" dell'utente al kernel per le app). Rispetta l'ADR 0011: l'app in primo piano ha la macchina.

## Che cosa sa fare il chip, misurato
Sonda `fw/kernel --features user`, chip v3.2:
- Il livello utente c'è. Da lì funzionano virgola mobile, istruzioni vettoriali, cicli hardware e i contatori `time` e `cycle`.
- La **PMP** (32 voci, grana 128 byte) decide quale memoria vede. 2.000 letture: 4.061 cicli con tutto aperto, 4.070 con le regioni. **Non costa.**
- Il programma d'avvio portato da espflash 4.7 **blocca fino al riavvio** alcune voci della PMP, e lascia al livello utente i registri del chip.
  Li richiudono le **PMS**, i permessi per periferica del chip (ESP-IDF, `hw_ver3/soc/hp_peri_pms_reg.h`): messe a zero, 15 blocchi provati su
  15 rispondono "vietato". I registri delle interruzioni (CLIC, CLINT) li nega già il processore.
- `mscratchcsw` scambia la pila solo se si arriva dal livello utente: un'istruzione sola.

## Decisione
1. **Un'app è codice nativo nel livello utente**, caricato in PSRAM. Vede: il suo codice (non lo riscrive), i suoi dati (non li esegue), i
   framebuffer. Tutto il resto, RAM del kernel e periferiche, è vietato dall'hardware.
2. **Le voci della PMP si scrivono quando l'app parte e quando finisce**, non a ogni cambio di task: ce n'è una sola in primo piano, e il
   kernel non le sente.
3. **Il sistema fermo non paga niente.** Le tabelle delle interruzioni cambiano solo mentre un'app gira. Se l'interruzione arriva dal livello
   utente, si passa alla pila del kernel **prima** di salvare qualsiasi cosa: la pila di un'app può puntare ovunque, anche apposta.
4. **L'app è ospitata da un task del kernel** (`rt::user::run`), che torna quando l'app finisce, sbaglia o viene chiusa. Per la prima è il task
   dello schermo: finché c'è l'app, la schermata iniziale è ferma per costruzione.
5. **Poche chiamate di sistema, con un numero di versione.** Il numero di una chiamata non cambia mai significato. Ogni puntatore che arriva
   dall'app si controlla contro le sue regioni. Registri vettoriali e cicli hardware non sopravvivono a una chiamata.
6. **Il formato è ELF**, collegato per stare a qualunque indirizzo. I moduli di `lib/` sono ELF condivisi, e si parlano con `extern "C"`.
7. **Un'app bloccata si chiude dal kernel**: a ogni interruzione, prima di tornare nell'app, si guarda se qualcuno l'ha chiusa.

## Perché non altro
- **WebAssembly**: sicuro e portabile, ma o si interpreta (decine di volte più lento) o serve un compilatore a bordo. Contro la regola 5 dell'ADR 0011.
- **App dentro il firmware**: nessun isolamento, e ogni app nuova richiede di ricaricare tutto.
- **Indirizzi fissi con la MMU**: risparmierebbero i ritocchi al caricamento, ma legano un'app a una posizione, e i moduli a una distanza.

## Che cosa l'isolamento non copre
- Un'app legge il codice del firmware dalla finestra della flash (voce 12, bloccata e di sola lettura). Lì non ci sono segreti: password e chiavi stanno
  nella partizione delle impostazioni, che non è mai mappata.
- Un'app può occupare i due core finché vuole: la rete aspetta. Touch e guardia passano sempre.

## Conseguenze
- `ESP_HAL_CONFIG_ENABLE_PMP = "false"`: esp-hal bloccherebbe quattro voci **aperte anche al livello utente**, e con questo programma d'avvio la
  protezione che promette non scatta (prima c'è la voce 5, che permette tutto).
