# ADR 0022: una diapositiva è una scena, e la si dipinge a strisce

Data: 2026-12-16. Stato: accettata.

## Il problema

Un `.pptx` sparge l'aspetto di una diapositiva su quattro posti: lei, la sua impaginazione, il modello e i colori del tema. Dentro ci sono
forme, foto, tabelle, grafici e diagrammi. Va disegnata in fretta mentre la si tocca, e il file deve restare quello di PowerPoint.

## Decisioni

- **`rusty-show` è nostro**: legge il file, mette insieme i quattro posti e ne fa una scena, cioè un elenco di segni da dipingere. Non sa
  niente di schermi, e si prova sul PC.
- **Il pennello è uno solo**, `rusty-pen`: era dentro al lettore PDF, ora lo usano in due.
- **Si cambia solo il pezzo toccato.** Il resto del file si ricopia com'è. Una diapositiva duplicata ha i suoi grafici e diagrammi: se li
  divide con l'originale, PowerPoint rifiuta il file.
- **La diapositiva si dipinge su una tela in memoria**, a strisce di 16 righe che i due fili si spartiscono. Dopo una modifica si rifanno
  solo le strisce dov'era l'oggetto e dov'è.
- **Ciò che segue il dito sta sopra alla tela**: spostare un oggetto non ridipinge gli altri.
- **Il secondo filo, quando è libero**, scioglie le foto e prepara le miniature e la prossima diapositiva da mostrare.
- **Le presentazioni nuove hanno un modello nostro**, con sei tipi di diapositiva.

## Prove

- 9 modelli veri di PowerPoint 2010 confrontati a occhio con le immagini fatte da lui. 11 file modificati da noi in ogni modo, riaperti
  da PowerPoint: il confronto ha trovato il difetto delle parti condivise.
- L'app nel simulatore, dal primo tocco al file salvato: `sim/tests/prez.rs`. I tempi sulla scheda: `docs/bench/bench.md`.

## Conseguenze

- File fino a 6 MB. I testi sono tutti in Inter, con le larghezze adattate a quelle del carattere vero.
- Non si vedono riflessi, bordi sfumati, 3D, effetti artistici sulle foto, contorni e ombre del testo. Nel file restano.
- Niente transizioni né animazioni. I vecchi `.ppt` non si leggono.
