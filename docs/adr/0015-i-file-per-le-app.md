# ADR 0015: i file della microSD per le app, e le anteprime

Data: 2026-12-16. Stato: accettata ("Sì, parti" dell'utente al disegno di Sfoglia). Completa l'ADR 0013 (che cosa si legge) e il 0014 (le app).

## Decisione
1. **Il permesso sta nella scheda dell'app**: `card = yes`. Senza, ogni richiesta sui file risponde "negato".
2. **Una richiesta per volta**, e intanto l'app disegna. Due sole chiamate di sistema: una la comincia (`FILE`), l'altra ritira la risposta (`FILED`).
   Sopra, `rusty-sdk` offre funzioni `async`: l'app porta avanti i lavori un pezzo a ogni giro, senza fili in più.
3. **I dati vanno dritti nella memoria dell'app**, al massimo 256 KB per volta. Se l'app viene chiusa a metà, il sistema aspetta la fine di quella richiesta (al
   massimo circa 0,4 s) e solo poi ne riprende la memoria: il DMA non scrive mai in memoria di altri.
4. **Un file nuovo compare solo quando è intero.** Si prepara senza nome, e il nome arriva per ultimo. Il sistema non sovrascrive mai: se il nome è preso lo dice.
5. **Il task della microSD sta sul core 1**, sotto a tutti quelli che disegnano. Sul core 0 poteva lavorare solo mentre l'app dormiva, e leggere in anticipo non serviva a niente.
6. **Chi usa due volumi li alterna senza riaprirli.** Di quello lasciato si tiene da parte lo stato (`Paused`), compreso il file in preparazione.
7. **Le immagini si sciolgono già piccole** (`rusty-image`): i JPEG si riducono dentro il conto stesso, senza passare dalla foto intera. Una foto da 12 megapixel non
   chiede 24 MB, ma circa quanto l'anteprima; un JPEG progressivo tiene da parte al massimo 4 MB. Si leggono JPEG, PNG e BMP; i PNG interlacciati no.
8. **I nomi dei file sono dell'utente**: a schermo sì, nel log mai.

## Sfoglia
A sinistra le cartelle attraversate, a destra l'elenco, in mezzo ciò che si guarda. Tenendo premuto un file: copia, sposta, rinomina, elimina. Elimina chiede sempre
conferma. Copia e sposta trovano un altro nome se è preso ("mare (2).jpg"); una copia fermata a metà toglie ciò che aveva fatto.

## Limiti
- Una cancellazione fermata a metà non torna indietro: ciò che è già andato è andato.
- In FAT si legge e basta (ADR 0013).
