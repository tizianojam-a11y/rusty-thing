# ADR 0006: le impostazioni in un registro circolare sulla flash

Data: 2026-12-15. Stato: superata dall'[ADR 0023](0023-le-impostazioni-sulla-microsd-cifrate.md) da quando la flash della scheda di sviluppo è guasta e il sistema parte dalla microSD. Resta valida per una scheda con la flash sana.

## Decisione
- Le impostazioni stanno nella partizione `nvs` (24 KB, sei settori) che espflash prevede già: un firmware nuovo non le tocca.
- Ogni salvataggio scrive una pagina da 256 byte con numero progressivo e CRC-32 dopo l'ultima (`crates/rusty-settings`). Vale la più
  recente integra. I settori si consumano tutti allo stesso modo: uno si cancella ogni 96 salvataggi.
- La rete si salva solo dopo avere ottenuto un indirizzo: una password sbagliata non arriva mai sulla flash.
- Dimenticare o cambiare rete cancella anche tutte le copie vecchie.
- Scrive un task a bassa priorità. Il programma gira dalla PSRAM (ADR 0004), quindi le interruzioni restano accese e l'altro core lavora.

## Alternative
- Formato NVS di ESP-IDF: compatibile, ma più grande e senza vantaggi: nessun altro programma legge queste impostazioni.
- `sequential-storage`: adatto a tante chiavi; qui c'è un solo blocco piccolo che si salva intero.

## Limiti
- **La password del Wi-Fi è in chiaro nella flash**: la può leggere chi ha in mano la scheda e un cavo USB. Per cifrarla servono gli
  eFuse, che sulla scheda di sviluppo non si bruciano.
- Se la corrente manca proprio fra il salvataggio e la cancellazione delle copie vecchie, queste restano fino al prossimo cambio di rete.
