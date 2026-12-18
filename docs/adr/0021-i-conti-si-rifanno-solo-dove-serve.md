# ADR 0021: i conti si rifanno solo dove serve, e il foglio resta di Excel

Data: 2026-12-16. Stato: accettata.

## Il problema

Il processore fa i conti con i decimali lunghi via programma, lentamente: un foglio grande non si può ricalcolare tutto a ogni cella scritta.
E un `.xlsx` contiene grafici, tabelle pivot e regole di colore che Rusty-Xc3l non sa disegnare, ma non deve perdere.

## Decisioni

- **`rusty-calc` è nostro**: formule italiane e inglesi, conti, date, formati, CSV e `.xlsx`. Non disegna niente e si prova sul PC.
- **Si rifanno solo le celle che dipendono da quella cambiata**, nell'ordine giusto. Chi gira in tondo dice `#CICLO!`.
- **Una funzione che non conosciamo tiene il valore che c'era nel file**, e la formula resta scritta com'era.
- **Le parti del file che non capiamo si ricopiano**, e se si aggiungono o tolgono righe si spostano anche i loro riferimenti.
- **Ogni gesto si annulla in un colpo**, anche se tocca molte cose (`Book::join`).
- **Si scrive toccando**: tastierino dei conti, celle toccate che entrano nella formula ognuna col suo colore, funzioni suggerite.
- **Si disegna solo ciò che si vede**, in due fili. Per questo chi disegna (`Pane`) è separato da chi possiede il documento (`Paper`).
- **Un modello (`.xltx`, `.dotx`) si apre come copia**: salvando si sceglie un nome e nasce un documento vero.
- **Chi chiede quasi tutta la memoria si accontenta di quella che c'è**, se non manca più di un quarto: dipende anche da quanto è grande
  il suo programma. Prima l'app non si sarebbe aperta.

## Prove

- I 7 modelli veri di Excel 2010, riscritti e riaperti da Excel: nessuna differenza nei valori. Un foglio costruito da Excel e le stesse
  modifiche fatte da lui e da noi danno lo stesso risultato.
- Migliaia di modifiche a caso: i conti rifatti a pezzi valgono quelli rifatti da capo, e ogni passo si disfa.
- L'app nel simulatore: `sim/tests/xcel.rs`. I tempi sulla scheda: `docs/bench/bench.md`.

## Conseguenze

- File fino a 5 MB. Grafici, pivot e regole di colore si conservano ma non si vedono. I vecchi `.xls` non si leggono.
- `OGGI()` ha bisogno dell'ora, che arriva da internet.
