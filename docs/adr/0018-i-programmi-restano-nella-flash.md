# 0018 — I programmi delle app restano nella flash

2026-12-16. Completa ADR 0004.

## Il problema

Il firmware si copia in PSRAM all'avvio e gira da lì (ADR 0004). Ma nella copia finivano anche i programmi delle app, che sono dati e non
girano da lì: ogni app nuova toglieva memoria a tutte le altre, anche da chiusa. Con posta e PDF erano già 7 MB su 32.

## Decisioni

- **I programmi stanno in una sezione a parte, `.apps`** (`fw/system/apps.x`), in coda al codice d'avvio di esp-hal, che è l'unico pezzo
  lasciato in flash. Il programma d'avvio accetta due soli segmenti mappati: uno in più non si può, uno più lungo sì.
- **All'avvio quelle pagine si rimettono ai loro indirizzi** (`fw/bsp/src/shelf.rs`), una volta sola, prima di accendere il secondo core.
  esp-hal le toglie, svuotando le cache, per non leggere dati vecchi dopo una scrittura: queste pagine non si scrivono mai.
- **Il caricatore legge il programma da lì**, senza una copia intera in mezzo: `rusty-loader` copia i segmenti al loro posto finale.
- **Chi legge un programma e chi scrive la flash fanno a turno** (`programs::Turn`): mentre si cancella un settore la flash non risponde.
  Il turno dura il tempo di un'apertura o di un salvataggio.
- Un'app sulla microSD lascia la memoria del suo file appena caricata, non più alla chiusura.

## Conseguenze

- Per le app ci sono 21,6 MB, qualunque sia il numero delle app nel firmware.
- Il limite ora è la flash: 16 MB in tutto, di cui 7 di programmi. Il firmware di prova non ci stava più, e lascia fuori posta e PDF: le sue
  prove contengono già gli stessi motori. Quando servirà: caratteri in comune fra le app (`lib/`), o programmi compressi.
