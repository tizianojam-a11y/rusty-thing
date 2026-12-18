# ADR 0019: le foto JPEG le scioglie il chip, a fasce

Data: 2026-12-16. Stato: accettata.

## Il problema

Una foto da 12 megapixel sciolta pesa 24 MB. ESP-IDF usa il decodificatore del P4 solo per l'immagine intera, e quella memoria non c'è.
esp-hal sa solo comprimere.

## Decisioni

- **Due fasce, non l'immagine.** Il 2D-DMA riceve un descrittore alla volta: riempita la fascia si ferma, il JPEG aspetta senza perdere
  niente, e riparte con la prossima. Il 2D-DMA non restituisce i descrittori: che una fascia è finita lo dice l'avviso `in_done`.
- **Le intestazioni le legge l'app**, non il sistema: `rusty_image::plan` prepara misure e tabelle, e il sistema riceve numeri. Controlla
  che le misure stiano nella memoria dell'app; una tabella sbagliata dà colori sbagliati, mai un indirizzo.
- **Due chiamate nuove**, `JPEG` e `BAND` (versione 5 del patto). Chi smette, o viene chiuso, ferma il chip prima che la memoria torni libera.
- **Il chip prima, il programma poi.** JPEG progressivi, colori Adobe, campionamenti strani e file rovinati passano al lettore di sempre.
- **I colori sono quelli delle foto** (JFIF, 256 livelli), non quelli dei video che usa ESP-IDF.
- Solo il canale 0 del 2D-DMA rimette in ordine i quadretti: la camera passa al canale 2.

## Conseguenze

- Il decodificatore è acceso solo mentre lavora.
- Ora il tempo se ne va a leggere la PSRAM col processore (144 MB/s). Se servirà di più: copiare le fasce in RAM interna col DMA, o farle
  rimpicciolire alla PPA.
- Il limite di una foto intera in memoria è 6 MB di file: oltre, Sfoglia usa il programma, che legge a pezzi.
