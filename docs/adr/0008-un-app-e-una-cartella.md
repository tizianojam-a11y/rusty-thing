# ADR 0008: un'app è una cartella, una suite è una cartella di app

Data: 2026-12-15. Stato: accettata (idea dell'utente).

## Decisione
- Un'app è una cartella `nome.app`: la scheda `app.toml`, l'icona, uno o più programmi in `bin/`, i suoi moduli in `lib/`, i suoi
  dati in `res/`. Copiarla la installa, cancellarla la toglie: niente resta in giro.
- Più app si raggruppano in `nome.suite`, che può avere una `lib/` **in comune**. Un'app cerca un modulo prima nella sua `lib`, poi in
  quella della suite. Le app di suite diverse non vedono i moduli l'una dell'altra.
- Un livello solo: una suite contiene app, non altre suite. Ogni cosa resta a due tocchi.
- Le suite sono i **mondi** dell'orbita sinistra, le loro app l'orbita destra: ADR 0009. Un tocco avvia il programma indicato da `main`, la
  pressione lunga (mezzo secondo) mostra che cosa c'è nella cartella.
- Una suite non ancora pronta lo dice nella sua scheda, con `needs`: si vede e si esplora, e c'è scritto che cosa manca.
- Anche le pagine del sistema sono cartelle (`apps/`), dentro il firmware: al posto del file hanno `main = system:nome`.
- Il formato lo legge `crates/rusty-bundle`, sul PC e sulla scheda. Non sa da dove viene la cartella: flash, microSD o rete.

## Perché
- Un progetto può crescere oltre un programma solo: più eseguibili, moduli separati, dati sostituibili senza ricompilare.
- Nessun conflitto di versioni tra app: ognuna porta le sue dipendenze, e solo chi sta nella stessa suite le divide.

## Alternative scartate
- **Un file ELF per app**: più semplice da caricare, ma ogni progetto diventa un blocco unico.
- **Moduli condivisi da tutto il sistema**: risparmiano memoria, ma aggiornarne uno può rompere le app degli altri.
- **Cartelle annidate senza limite**: comode col mouse, scomode col dito.

## Da costruire
- Il caricatore deve collegare i moduli di `lib/` al programma: passo A6 del piano. Fino ad allora un'app con un programma suo si vede e si
  esplora, ma "Apri" è spento e c'è scritto perché.
- Firma della cartella intera: tappa G.
