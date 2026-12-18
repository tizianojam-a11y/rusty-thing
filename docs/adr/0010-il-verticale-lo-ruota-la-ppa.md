# ADR 0010: il modo verticale lo ruota la PPA

Data: 2026-12-15. Stato: accettata come strada; l'interfaccia verticale è ancora da disegnare.

## Il problema
Il pannello si legge sempre per righe orizzontali. Tenendo la scheda in verticale, ogni quadro va ruotato di 90 gradi prima di arrivarci.

## Misure
Sulla scheda, col pannello acceso, quadro intero (`fw/turn`, tutti i pixel ricontrollati: 0 fuori posto su 614.400):

| Come | Tempo |
| --- | --- |
| PPA, a fasce da 32 righe dalla RAM interna | **7,3 ms**, con la CPU libera |
| PPA, dalla PSRAM in un colpo solo | 10,4 ms |
| CPU, a fasce da 32 righe dalla RAM interna | 19,8 ms di un core |

Una fascia sola costa 0,23 ms: chi cambia un pulsante non ricompone tutto.

## Decisione
- Si compone come adesso, in fasce larghe 600, nella RAM interna; a portarle nel framebuffer, già ruotate, è la PPA al posto del DMA di oggi.
- Le fasce verticali sono di 32 righe: sul pannello sono 64 byte per riga, una riga di cache. Più basse costano quasi uguale.
- Vale nei due versi (90 e 270 gradi), e il capovolto è un caso in più della stessa funzione.
- Corregge in parte l'[ADR 0003](0003-ppu-vettoriale.md): là la PPA era esclusa per comporre i giochi, sulla base di misure altrui. Per ruotare conviene, misurato.

## Che cosa resta
- `run` della libreria aspetta girando a vuoto: serve la versione che lascia lavorare il core, come per il DMA.
- Ogni pagina ha misure fisse per 1024 x 600: serve un disegno suo per 600 x 1024, schermata iniziale compresa. Prima si approva un'immagine.
- La memoria interna per due core e due fasce da 38 KB l'una va trovata: altrimenti fasce da 16 righe.
