# ADR 0025: i programmi grandi sulla microSD

Data: 2026-12-17. Stato: **accettata e fatta**. Aggiorna l'[ADR 0018](0018-i-programmi-restano-nella-flash.md). Nata da PDF ed Excel che cadevano per mancanza di memoria (il PDF durante lo zoom): il registro diceva
`memory allocation of 957000 bytes failed` e `2518208 bytes failed`.

## Il problema
Con la flash rotta il sistema parte dal PC (`usb-boot`), e i programmi delle app arrivano con lui in PSRAM: 10 MB in tutto, sempre occupati. Aprendo
un'app se ne fa un'altra copia, quella che gira. I programmi grandi pesavano quindi due volte: il PDF da solo è 3,2 MB, la posta 2,2. Alle app restavano
9,5 MB: il PDF ne chiede 14 e ne aveva 6,3, Excel ne chiede 20 e ne aveva 8,5.

## La decisione
I cinque programmi dell'ufficio (`big_program!`) stanno nella sezione `.apps.card`, per prima, attaccata alla memoria delle app.
1. **All'avvio** il task della microSD calcola l'impronta SHA-256 di ognuno e lo copia in `rusty-thing/programmi/<nome>`, con accanto
   `<nome>.impronta`. Se c'è già, uguale, non riscrive niente: la copia lunga (8 MB, circa un secondo) c'è solo la prima volta di ogni versione.
2. **Se la copia è riuscita**, `main` dà alle app la PSRAM di quei programmi (`big_programs_to_apps`), e lo dice anche al DMA
   (`esp_hal::psram::grow_heap`), che altrimenti non sincronizzerebbe la cache per i buffer lì dentro.
3. **Aprendoli** si leggono dalla microSD come le app installate (`open_card`), e prima di caricarli se ne controlla l'impronta con quella fatta
   all'avvio: chi ha solo la microSD non può cambiare un programma del sistema.
4. **Senza microSD**, o se la copia non riesce in 4 secondi, resta tutto come prima: i programmi in PSRAM, la memoria di prima.

`rusty-thing/` è la cartella che le app possono solo leggere (`rusty-files`), quindi nessuna app tocca i programmi.

## Che cosa costa
Aprire il PDF legge 3,2 MB dalla microSD (circa 0,2 s) e ne calcola l'impronta. In cambio le app hanno circa 8 MB in più.
