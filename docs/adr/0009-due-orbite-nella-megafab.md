# ADR 0009: la schermata iniziale sono due orbite dentro una megafab

Data: 2026-12-15. Stato: accettata (idee e correzioni dell'utente, viste sul PC; sulla scheda la deve ancora provare).

## Decisione
- La scheda si tiene con due mani ai lati. **Le dita arrivano ai bordi, il centro è degli occhi**: a sinistra girano i mondi (le suite), a destra
  le app del mondo scelto, al centro ora, nome e stato, e niente da toccare.
- Le icone sono chip, tutti della stessa misura. Di lato sono spenti, e si accendono arrivando nel fuoco.
- Attorno ai due chip nel fuoco il nero è strappato, in tondo, e sotto si vede il circuito in verde. **Il bordo non si muove mai**: si anima
  solo ciò che c'è dentro, e solo dal lato che il pollice gira. Cambiando mondo, a destra il chip si accende e passa un impulso.
- Dietro c'è il corridoio di una megafab, scuro, coi carrelli dei wafer sui binari: avanzano con l'orbita del loro lato.
- Toccare un mondo scelto apre il suo menu, se la sua scheda ne indica uno (`main` in `suite.toml`), altrimenti l'app nel fuoco.
- **A schermo fermo non si muove niente**, e non si ricompone nessun quadro.

## Alternative scartate (dall'utente)
- Griglia di icone con cartelle, da telefono: già vista.
- Orbite disegnate coi loro cerchi e puntini, "effetto galassia"; icone rotonde, o che crescono nel fuoco.
- Uno strappo unico in basso.
- Il circuito che si allarga a tutto schermo entrando in un'app: "cringe". Si entra subito, senza effetti.

## Che cosa si è imparato
- `copy_within` (`memmove`) sul P4 è circa otto volte più lenta di `copy_from_slice`. Nel codice di disegno non si usa.
- Gli sfondi stanno compressi a tratti o senza bordi vuoti: 370 KB letti a ogni quadro non stavano nella cache da 256, ora sono 135.

## Da provare
- Se i pollici arrivano bene: la posizione del fuoco è una stima. Si misura con le mani dell'utente.
- "Indietro" nelle pagine interne è ancora in alto a sinistra, lontano dal pollice.
