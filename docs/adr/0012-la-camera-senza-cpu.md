# ADR 0012: la camera, senza che la CPU tocchi un pixel

Data: 2026-12-15. Stato: accettata, in uso nella pagina Camera delle Impostazioni. **Modificata dall'[ADR 0026](0026-foto-e-video-sulla-microsd.md)**: l'app Foto può chiedere al sistema di comprimere un quadro in JPEG e salvarlo, quindi l'immagine può lasciare il tablet quando chi lo usa scatta.

## Il percorso
```text
sensore --RAW10--> MIPI-CSI --> ISP (colori) --RGB565--> VDMA --> PSRAM (1288 x 728)
PSRAM --> PPA (metà) --> anteprima 644 x 364 --> 2D-DMA --> schermo
```
esp-hal 1.3.0 non ha né il ricevitore né il processore d'immagine, e in Rust per questo chip non c'era altro: i driver sono in
`fw/bsp/src/camera`. Le fonti dei registri (manuale, dump di fabbrica, driver di Linux, ESP-IDF) sono in testa a ogni file.

La CPU decide e basta: ogni quattro quadri legge i conti di luce e bianco, e sceglie le regolazioni (`crates/rusty-camera`, numeri interi,
provato sul PC). Fra un avviso e l'altro dorme.

## Riservatezza
- La camera è accesa **solo mentre la sua pagina è aperta**; uscendo si spengono sensore, ricevitore e processore.
- L'immagine non esce dalla scheda: niente rete, niente file, niente registri (fino all'ADR 0026: ora escono solo le foto e i video scattati apposta, in JPEG). Il tipo `Image` non ha nemmeno un modo per far leggere i
  punti alla CPU. Nei registri finiscono solo medie e tempi.

## Regolazione
- I dati di fabbrica (bianco e colori di 11 luci) sono solo un punto di partenza: con quelli le immagini non convincevano. A giudicare
  è chi guarda, con i cursori sull'anteprima dal vivo.
- Con poca luce, in ordine: 30 ms di esposizione, guadagno fino a 8x, **quadri più lunghi fino a 15 al secondo**, il resto del guadagno
  analogico, e per ultimo quello digitale, che moltiplica anche il rumore. L'esposizione è un multiplo di 10 ms, contro lo sfarfallio delle lampade.
- Oltre 4x la correzione dei colori si ammorbidisce, perché moltiplica il rumore.

## Due guasti trovati, e la loro causa
1. **La PPA non finiva più**, un quadro su dieci con lo schermo in movimento, e fermarla a forza bloccava il bus, radio compresa. È un difetto del
   chip (DIG-734 in ESP-IDF): se l'ultimo pezzo dell'immagine sta tutto nella coda del 2D-DMA, il DMA non lo conta. In quel caso si
   spegne la raccolta dei pezzi (`SRM_MACRO_BK_RO_BYPASS`). Il nostro confronto comprende la coda piena esatta, che a ESP-IDF sfugge.
   Fonti: [esp-idf#19023](https://github.com/espressif/esp-idf/issues/19023), [esp-idf#19462](https://github.com/espressif/esp-idf/issues/19462).
2. **Un descrittore letto rovinato, una volta ogni 3000 quadri.** Errore nostro: il circuito che pulisce le cache è uno per i due core, e lo
   usavamo senza il lucchetto di esp-hal. Ora la CPU scrive i descrittori dalla porta senza cache (0x8FF0_0000)
   e il DMA li legge da quella normale (0x4FF0_0000; l'altra la rifiuta). Le pulizie rimaste passano da esp-hal.

**Regola che ne viene**: nessuna chiamata diretta alle funzioni della ROM sulla cache dopo l'avvio.
