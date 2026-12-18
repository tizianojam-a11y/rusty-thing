# ADR 0020: i documenti si riscrivono il meno possibile

Data: 2026-12-16. Stato: accettata.

## Il problema

Un `.docx` contiene mille cose che Rusty-W0rd non conosce: note, campi, macro, intestazioni, revisioni. Leggerlo tutto e riscriverlo da
capo vuol dire perderle. E salvare sopra a un file, se la corrente va via a metà, vuol dire perdere il documento.

## Decisioni

- **Un paragrafo che nessuno ha cambiato si ricopia byte per byte.** Ciò che sta fra un paragrafo e l'altro non si tocca mai. Le altre
  parti dell'archivio si ricopiano ancora compresse. Salvare senza modifiche dà gli stessi byte di `document.xml`.
- **Di un aspetto fa fede l'XML**, non la nostra idea di esso: si legge ciò che serve a disegnare, e per cambiarlo si sostituisce una
  proprietà sola. Ciò che non si capisce diventa un segno (`Pin`) che si porta dietro il suo testo com'era.
- **Salvare sostituisce tutto insieme.** `REPLACE` (versione 6 del patto): il file nuovo si scrive intero accanto, e poi prende il posto
  del vecchio. Il vecchio c'è finché il nuovo non è al sicuro.
- **Ogni modifica è «questi paragrafi diventano questi altri»**: annullare è la stessa cosa al contrario, e chi impagina rifà solo quelli.
- **Si impagina solo ciò che si vede.** Degli altri blocchi si stima l'altezza; quando arrivano, ciò che si legge non si sposta.
- **La pagina è lo schermo**, non il foglio A4: il testo va a capo nella colonna. I colori pensati per la carta si schiariscono solo a
  vederli, nel file restano loro.
- **zip e XML sono nostri** (`rusty-zip`), e servono anche a fogli e presentazioni. Il compressore è miniz_oxide, con una tabella da 64 KB
  spostata dalla pila alla memoria libera: vedi `vendor/README.md`.
- Ciò che sta intorno a un documento (ultimi aperti, nuovo, nome, salvare, uscire) è uguale per tutte le app: `rusty-desk::shell`.

## Prove

- 70 documenti e modelli veri di Microsoft Office 2010: aperti, cambiati in ogni paragrafo, salvati. Nessun errore in più rispetto agli
  originali contro lo schema ISO, e Word 2010 li riapre tutti senza ripararli.
- Migliaia di modifiche a caso, salvate, riaperte e annullate fino al primo byte.

## Conseguenze

- Un documento può pesare fino a 6 MB; con molto testo meno, perché salvando ne esistono due. Oltre, lo si dice e non lo si apre.
- Non ci sono: impaginazione vera in fogli, note a piè di pagina da vedere, formule, revisioni da accettare, stampa.
- Gli appunti (Copia) valgono dentro a un documento, non fra app.
