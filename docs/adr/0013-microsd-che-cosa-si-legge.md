# ADR 0013: microSD, che cosa si legge e che cosa no

Data: 2026-12-15. Stato: deciso con l'utente ("exFAT... non è l'anello per dominarli?"). Il codice **non esiste ancora** (piano, B1-B2, S7).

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
3. Nelle impostazioni c'è **Rimuovi**: chiude tutto e dice quando si può sfilare.
4. Le prove usano immagini di schede create sul PC, e il loro contenuto si controlla con gli strumenti del PC. Sulla scheda vera
   dell'utente si comincia **in sola lettura**.

## Conseguenza
`rusty-fs` sta fra i crate portabili: gira e si prova sul PC, e vede la scheda solo come blocchi da 512 byte.
