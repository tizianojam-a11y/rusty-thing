# ADR 0013: microSD, che cosa si legge e che cosa no

Data: 2026-12-15. Stato: accettata. La **lettura** è fatta (`rusty-fs`, `fw/sd`). Anche la scrittura e la formattazione in exFAT, provate sul PC e sulla scheda; in FAT la scrittura no. Il permesso delle app ai file è nell'[ADR 0015](0015-i-file-per-le-app.md).

## Decisione

| Formato | Lettura | Scrittura | Perché |
| --- | --- | --- | --- |
| **exFAT** | sì, dal primo giro | sì, dal primo giro | è quello delle schede da 64 GB in su, di Windows e di Mac; file oltre i 4 GB |
| **FAT32, FAT16** | sì | sì | schede piccole e vecchie, console, fotocamere |
| **NTFS** | più avanti, forse | **mai** | è dei dischi Windows, sulle schede non si trova quasi mai; scriverlo male fa perdere file |
| ext4, APFS, HFS+ | no | no | si riconoscono e si dice "formato non leggibile", senza proporre di formattare |

La **tabella delle partizioni** è un'altra cosa rispetto al formato: si leggono GPT, MBR e le schede che non ne hanno.

## Regole
1. Una scheda sconosciuta non si tocca. Si formatta solo dopo una conferma esplicita, che dice che cosa si perde. Noi formattiamo in exFAT.
2. exFAT non ha un diario: se si toglie la corrente a metà, la scheda può restare in disordine. Si scrive nell'ordine che fa meno danni:
   prima i dati, poi la mappa dei blocchi, per ultima la voce nella cartella. Un file a metà allora non compare, e quelli di prima restano.
3. Spostare una cartella dentro sé stessa si rifiuta: sparirebbe con tutto ciò che contiene. Altrove si può, e cambia solo il suo posto.
4. Nelle impostazioni c'è **Rimuovi**: chiude tutto e dice quando si può sfilare.
5. Le prove usano immagini di schede create sul PC, e il loro contenuto si controlla con gli strumenti del PC. Su una scheda vera
   si comincia **in sola lettura**.

## Come si scrive in exFAT
- Ogni modifica va subito sulla scheda, e diventa vera con **una sola scrittura di un blocco**. `tests/write.rs` toglie la corrente dopo
  ogni blocco, più di 10.000 volte: c'è tutto com'era prima o tutto com'è dopo, e ciò che c'era non si rovina nemmeno continuando a usarla.
- Un file si prepara (`draft`, `push`) e compare solo quando si salva (`save`). Abbandonarlo non lascia niente.
- Ciò che può restare dopo una corrente mancata: un po' di spazio occupato da nessuno, o lo stesso file sotto due nomi mentre lo si sposta. Il segno "si
  sta scrivendo" resta acceso, e il PC propone di controllare la scheda. Lo spegne `sync`.
- Il DMA della microSD non arriva ai dati in flash: `fw/sd` li fa passare da 4 KB di RAM. Chi scrive molto tenga i dati in RAM o PSRAM.
- Non si fa: spostare una cartella dentro un'altra, scrivere su schede aperte dalla copia dell'avvio, toccare file protetti.
- La formattazione è veloce: scrive solo le tabelle. Prima toglie l'avvio vecchio e per ultimo scrive quello nuovo: a metà la scheda risulta da formattare.

## Conseguenza
`rusty-fs` sta fra i crate portabili: gira e si prova sul PC, e vede la scheda solo come blocchi da 512 byte.

## Come convivono microSD e radio
Il controller SDIO è uno, con due prese: la microSD e il chip del Wi-Fi. Chi legge un file lungo lo riprende appena lo lascia, e la
radio non passava più. Regole, in `fw/net/src/turns.rs` e `fw/sd`:
- la microSD legge a pezzi da 64 KB (4 ms), da 256 KB se la radio tace da almeno un decimo di secondo;
- fra un pezzo e l'altro passa prima la radio, al massimo per il doppio del tempo appena usato: alla microSD resta almeno un terzo.

## Limiti
- Le schede vecchissime (SD 1.x, fino a 2 GB) non si riconoscono: la libreria `sdio` pretende un comando che non hanno.
- Non si conosce un piedino che dica se la scheda è inserita: a pagina aperta lo si chiede una volta al secondo, altrimenti mai.
- Una lettura fallita fa riconoscere la scheda da capo e si ripete una volta, solo se è la stessa scheda (costruttore e numero di serie).
