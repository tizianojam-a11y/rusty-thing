# ADR 0016: installare è copiare, e ogni file ha la sua app

Data: 2026-12-16. Stato: accettata. Completa il passo B3 del piano.

## Installare
Nella radice della microSD c'è la cartella `App`. Ciò che contiene è installato:

```text
App/
  note.app/            un'app sola: compare nel mondo SD
    app.toml           la scheda
    icon.bin           64 × 64, due pixel per byte, 2048 byte
    bin/note           il programma
  ufficio.suite/       una suite: diventa un mondo
    suite.toml
    icon.bin
    fogli.app/
```

La scheda di un'app: `id`, `name`, `version`, `main`; a richiesta `name.en`, `stack` e `memory` (KB), `card = yes`, `opens`.

1. **Nessun registro delle app installate.** L'elenco è la cartella: si toglie un'app cancellandola, e una scheda spostata su un altro tablet porta
   con sé le sue app.
2. **Una copia venuta male si vede, spenta, e dice che cosa manca** (`Flaw`). Sparire in silenzio non aiuta chi ha appena copiato.
3. **Un `id` è di un'app sola.** Vincono quelle del sistema: un'app copiata non può prendere il posto di Sfoglia.
4. **Il programma si legge solo all'apertura**, 512 KB in 42 ms. Guardare la cartella costa 10 ms.
5. La schermata iniziale e il task della microSD si passano l'elenco con due metà di memoria: chi legge e chi scrive non toccano mai la stessa.

## Aprire un file
1. **L'app dichiara che cosa apre**: `opens = pdf epub`.
2. **Sfoglia non conosce nessuna app.** Chiede al sistema chi apre quel file (`OPENER`), e mostra «Apri con …». Se non c'è nessuno lo dice.
   Un'app installata domani apre i suoi file senza toccare Sfoglia.
3. **Le app non stanno aperte insieme** (ADR 0011). Chi passa la mano (`HAND`) finisce, e lascia al massimo 1 KB per ritrovarsi. Uscendo dalla seconda
   riparte la prima, dov'era. Due dita agli angoli portano sempre alla schermata iniziale.
4. La vuole il permesso `card = yes`: un'app che non può leggere la scheda non può nemmeno farsi aprire i file.

## Un difetto trovato strada facendo
Leggendo dalla microSD in un buffer appena scritto dal processore, qualche riga da 128 byte restava a zero: esp-hal buttava la cache solo dopo il
trasferimento, e nel frattempo una riga vecchia poteva uscire sopra i dati nuovi. Succedeva solo coi buffer allineati a 128; i nostri lo erano a 64, e di
solito passavano da un'altra strada. Corretto in `vendor/esp-hal`, e `papers` ora prova il caso peggiore a ogni blocco.

## Che cosa non c'è
- **Firme**: un'app copiata gira senza che nessuno ne garantisca l'origine. La chiude l'isolamento (ADR 0014), ma con `card = yes` legge e cambia
  tutta la microSD. Da rivedere quando le app andranno in rete.
