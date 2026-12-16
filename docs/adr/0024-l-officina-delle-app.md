# 0024 — L'officina: le app le scrive Claude, le prova il PC

2026-12-17. Stato: **la parte sul PC è accettata e fatta** (`tools/build-server`); il collegamento con Claude e col tablet è **proposto**, aspetta il
sì dell'utente.

## L'idea
Sul tablet si scrive che cosa si vuole. Claude, sul PC, scrive l'app. Il PC la compila, la prova e la manda indietro. Se cade o non va bene si dice che cosa
cambiare, e Claude riceve insieme registro, errori e immagine dello schermo.

Sul tablet non si compila niente: il compilatore pesa gigabyte.

## L'officina, fatta
`officina nuova <nome>` e `officina prova <nome>`. Un giro, dopo il primo, dura circa 5 secondi, di cui 4 sono la prova:
1. **Controlla il sorgente.** Chi scrive l'app sceglie solo `src/`: dipendenze, permessi e opzioni li mette l'officina. Niente `unsafe`, niente `build.rs`,
   niente file del PC letti mentre si compila.
2. **La prova sul PC**, 4 secondi con un dito finto: registro, quadri, schermo prima e dopo. Chi cade, non si compila o non risponde più lo dice.
3. **La compila per il tablet** e ne fa una cartella `.app` (ADR 0016).

Il controllo del sorgente ferma gli sbagli, non un malintenzionato: nella prova l'app gira sul PC come un programma qualunque. Sul tablet invece il
recinto è vero (ADR 0014), e un'app dell'officina non ha né rete né microSD.

## Il collegamento, proposto
1. **Claude si raggiunge con Claude Code sul PC**, dove c'è già: nessuna chiave sul tablet, e l'uso conta nell'abbonamento di chi lo usa. Può scrivere
   solo nella cartella `src/` dell'app: non lancia comandi, compila l'officina.
2. **Chiama sempre il tablet**, mai il contrario: le app hanno solo prese in uscita (ADR 0017), e nessuno dalla rete può cambiargli i programmi.
3. **Tablet e PC si abbinano una volta** con un codice mostrato dal PC. Da lì in poi tutto è cifrato con una chiave che sta nella cassaforte
   dell'app. Un PC non abbinato non riceve niente.
4. **L'app arriva come una copiata a mano**: nella cartella `App` della microSD. Si toglie cancellandola.

## Che cosa si vede, proposto
Nel mondo Sandbox, **Progetti**: le app fatte, e una riga, «Che cosa costruiamo?». Mentre si lavora, una parola sola: scrive, compila, prova. Poi lo schermo
dell'app nuova, e **Apri**. Uscendo dall'app si torna lì: «Che cosa cambio?».

## Che cosa manca
- Il filo fra tablet e PC, e il suo abbinamento; la porta sul PC la deve permettere il firewall di Windows 👤.
- Che il sistema renda a Progetti il registro e la caduta di un'app aperta sul tablet: oggi li scrive solo sul cavo.
- Una guida dell'SDK breve, per Claude.
