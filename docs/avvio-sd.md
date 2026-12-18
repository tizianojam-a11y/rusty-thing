# Il tablet si avvia dalla microSD

Sulla scheda di sviluppo la flash non cancella più ([hardware.md](hardware.md)): ciò che ci si scrive resta per sempre. Dentro c'è solo un programma d'avvio da 160 KB. Il sistema sta sulla microSD, in `rusty-thing/sistema.bin`, e si cambia quante volte si vuole.

## Cambiare il sistema
```
cd fw\system; cargo build --release --features usb-boot --target-dir target-usb
cd ..\boot; cargo build --release --features save --target-dir target-save
cd ..\..; python tools\sdimage.py install
```
Va via USB in 26 secondi (porta con `--port`), e la copia di prima resta come `sistema-prima.bin`. Senza cavo: `python tools\sdimage.py file sistema.bin`, e si copia il file nella cartella `rusty-thing` della microSD.

## Che cosa succede all'accensione
1. La ROM carica il vecchio programma d'avvio di Espressif, rovinato, da 0x2000. Dentro è scavato un percorso di 83 istruzioni.
2. Il percorso chiede alla ROM di copiare 160 KB da 0xF30000 a 0x4FF80000, e ci salta dentro.
3. Quello è `fw/boot`: accende la PSRAM, legge `sistema.bin` (12,7 MB in 0,87 s), ne controlla le somme e lo mette ai suoi indirizzi.
4. Il sistema parte, e gira dalla PSRAM come sempre. I programmi grandi delle app li copia a sua volta sulla microSD: [ADR 0025](adr/0025-i-programmi-grandi-sulla-microsd.md).

**Un lampo di luce al secondo** vuol dire che la microSD non c'è o il sistema non si legge. Il programma riprova da solo: prima `sistema.bin`, poi `sistema-prima.bin`.

## Il percorso scavato
- Su questa flash un bit si può solo spegnere, e ogni 128 byte ce n'è uno che resta acceso. Le istruzioni si ottengono spegnendo bit di quelle che c'erano: 226 byte cambiati in 43 punti.
- La ROM crede che la flash sia da 2 MB e rifiuta di leggere oltre: il percorso chiama prima `esp_rom_spiflash_config_param`.
- Prima di scrivere: emulato a parte, poi provato dalla RAM con la flash vera. Dopo: riletto con l'MD5 della ROM.
- Le immagini e gli strumenti usati (`carve3.py`, `emu.py` e gli altri) stanno in `factory/` sul PC, fuori da git.

## Mappa della flash
| da | a | che cosa |
| --- | --- | --- |
| 0x2000 | 0x8000 | programma di Espressif con il percorso |
| 0x8000 | ~0x800000 | resti dell'ultimo caricamento: non servono |
| 0xF30000 | 0xF52000 | `fw/boot` |
| 0xF58000 | 0xFC0000 | vuota e sana: 416 KB, si scrive una volta sola |

**Mai** `espflash` o un comando che cancella: blocca il chip finché non si stacca la corrente.

## Le impostazioni
In `rusty-thing/memoria.bin`, cifrate: [ADR 0023](adr/0023-le-impostazioni-sulla-microsd-cifrate.md). Le app leggono la cartella `rusty-thing` ma non la cambiano, e «Formatta» su questa scheda non c'è. Dal PC si può ancora fare tutto: cancellando la cartella il tablet non parte più.

## Non provato
Accensione con un alimentatore, e con la microSD assente.
