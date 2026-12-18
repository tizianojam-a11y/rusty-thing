# ADR 0011: l'app in primo piano ha la macchina

Data: 2026-12-15. Stato: accettata. Scritta prima del caricatore delle app (piano, A3-A6), che la rispetta dall'[ADR 0014](0014-le-app-nel-livello-utente.md) in poi.
Il principio: quando parte un'app, ha per sé le risorse della macchina.

## Punto di partenza, misurato
Sistema sulla scheda, Wi-Fi collegato, schermo fermo, finestre da 10 s senza quadri:

| | Core 0 | Core 1 |
| --- | --- | --- |
| Schermo, touch, log | 10,6 ms (0,11%) | - |
| Rete | - | 16,5 ms (0,17%) |
| **Libero** | **99,9%** | **99,8%** |

L'interfaccia non ha un ritmo suo: se nessuno la tocca non gira. Il peso non è il tempo, è la memoria che tiene occupata.

## Regole
1. **Una sola app in primo piano, e niente sotto.** Quando parte, la schermata iniziale non si disegna più: nessun compositore, nessuna
   finestra, nessuna barra. L'app scrive nel framebuffer del pannello, senza copie in mezzo.
2. **I due core sono suoi.** Le sue priorità stanno sopra rete, salvataggi e log; sotto al kernel e al touch, che costa 0,25 ms al secondo.
3. **Paga solo ciò che chiede.** La scheda dell'app dichiara che cosa usa (rete, controller, suono). Se non chiede la rete, la radio si ferma.
4. **RAM interna: la parte più grande va all'app.** Ciò che serve solo alla GUI, o solo all'avvio, non ci sta per sempre.
5. **Nessun interprete e nessuna copia di sistema dentro l'app**: è codice nativo, e chiama il sistema solo per ciò che non può fare da sé.
   L'isolamento lo fa l'hardware (PMP): non rallenta gli accessi alla memoria.
6. **Si torna sempre indietro.** Il gesto d'uscita lo vede il kernel, non l'app: funziona anche se l'app è bloccata. Finché non si tocca, costa zero.
7. Uscendo, la memoria dell'app torna tutta insieme, e la GUI ricompare da dov'era.

## Come si verifica
- Lo stesso gioco, da solo e dentro il sistema: stessi quadri al secondo, scarto massimo 1%.
- Con un'app che gira, la GUI compone 0 quadri e i task del sistema stanno sotto l'1% per core, rete esclusa.

## Già fatto
- L'animazione di apertura occupava 68 KB di RAM interna per sempre. Ora sta nella PSRAM e finita l'apertura non serve più; costa uguale (4,1 ms).

## Debiti
- 242 KB di RAM interna sono tutti della pila principale, che ne usa pochi: diventano la regione delle app (A3).
- La rete ne tiene 58 anche quando è spenta. Da vedere se può restituirli.
