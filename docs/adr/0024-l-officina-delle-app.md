# ADR 0024: l'officina, le app le scrive Claude e le prova il PC

**Superata il 2026-12-19: l'officina è tolta dal sistema e dal repository.** Dipendeva da un PC acceso, e il tablet deve
bastare a se stesso. Il codice resta nella storia di git, prima del commit che la toglie.

Data: 2026-12-17. Stato: **accettata e fatta**, con Claude Code e il suo abbonamento, senza chiavi API. Provata nel simulatore
con l'officina vera e un finto Claude; una richiesta vera a Claude Code ha dato un cronometro che si compila e si prova. **Manca la prova sul tablet.**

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

## Il collegamento, fatto
1. **Claude si raggiunge con Claude Code sul PC**, dove c'è già: nessuna chiave sul tablet, e l'uso conta nell'abbonamento di chi lo usa. Può scrivere
   solo nella cartella `src/` dell'app: non lancia comandi, compila l'officina.
2. **Chiama sempre il tablet**, mai il contrario: le app hanno solo prese in uscita (ADR 0017), e nessuno dalla rete può cambiargli i programmi.
3. **Tablet e PC si abbinano una volta** con un codice mostrato dal PC. Da lì in poi tutto è cifrato con una chiave che sta nella cassaforte
   dell'app. Un PC non abbinato non riceve niente.
4. **L'app arriva come una copiata a mano**: nella cartella `App` della microSD. Si toglie cancellandola.

## Che cosa si vede, fatto
Nel mondo Sandbox, **Progetti**: le app fatte, e una riga, «Che cosa costruiamo?». Mentre si lavora, una parola sola: scrive, compila, prova. Poi lo schermo
dell'app nuova, e **Apri**. Uscendo dall'app si torna lì: «Che cosa cambio?».

## Com'è fatto
- **Claude** (`tools/build-server/src/claude.rs`): `claude -p --restricted --tools Read,Edit,Write,Glob,Grep --strict-mcp-config`, nella cartella del
  progetto, con la guida `src/guida.md` aggiunta al prompt di sistema. Si tolgono dall'ambiente `ANTHROPIC_*` e `CLAUDE*`: niente chiavi API, si usa
  l'accesso fatto una volta con `claude` sul PC. La richiesta passa dallo standard input, mai dalla riga di comando. Al massimo 20 minuti.
- **Un lavoro** (`job.rs`): Claude scrive, l'officina prova; se non va Claude riceve il resoconto e rimedia, fino a 4 volte; quando va, un solo sguardo alle
  due immagini dello schermo. Il discorso si riprende con `--resume`, così «cambia» ricorda com'era. Claude legge copie dell'SDK in `sdk/`.
- **Il filo** (`crates/rusty-link`): Noise `NNpsk0_25519_ChaChaPoly_SHA256`; la chiave in comune viene dal codice di 16 lettere (72 bit, PBKDF2 4096
  giri) che il PC mostra. Chiavi nuove a ogni collegamento. Messaggi a pezzi da 16 KB, al massimo 8 MB. Chi sbaglia codice aspetta un secondo.
- **L'officina in ascolto** (`officina ascolta`, porta 7824): un lavoro per volta, fino a 8 tablet; a chi si collega dice subito a che punto è.
- **Progetti** (`apps/src/projects`): indirizzo e codice si scrivono una volta e restano affidati al sistema (`keep`). Installa in `1/App/<id>.app`.
- **Provare un'app installata** (ABI 7): un'app del sistema passa la mano alla cartella di un'app installata; comunque finisca si torna indietro, e
  `App::tale` dice com'è finita (`well`, `closed`, `fell`, `absent`) con le ultime righe del suo registro (1 KB). Progetti le manda a Claude con «Fai
  sistemare». Solo le app del sistema possono farlo.

## Le regole dell'abbonamento
Per uso personale va bene: ognuno usa il proprio Claude Code, col proprio accesso, sul proprio PC (il sito di Claude Code, «Legal and compliance»). Chi
volesse dare l'officina ad altri deve lasciare che ognuno entri col suo account nel Claude Code non modificato: l'officina non legge, non tiene e non
passa mai le credenziali di nessuno. Se diventasse un prodotto, va chiesto ad Anthropic se lanciare il Claude Code dell'utente rientra nelle regole.

## Che cosa manca
- La prova sul tablet: la porta 7824 sul PC la deve permettere il firewall di Windows 👤.
- Un'app dell'officina oggi non ha né rete né microSD: le si daranno quando servirà, chiedendo a chi la usa.
