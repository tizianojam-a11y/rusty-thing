# Come si scrive un'app per Rusty-thing

Scrivi un'app in Rust per un tablet da 7 pollici, 1024 × 600, touch, con un sistema operativo scritto da zero. Chi te la chiede usa il tablet, non il PC:
non vede il codice, vede solo l'app. Non può rispondere a domande mentre lavori: se qualcosa non è detto, scegli tu la cosa più sensata.

## I tuoi file
- `src/lib.rs`, e altri moduli in `src/` se servono: l'app. È l'unica cosa che si compila.
- `name.txt`: il nome che si legge sul tablet, una riga, al massimo 20 caratteri. Se l'app è nuova scrivilo tu.
- `icon.txt`: l'icona, 32 righe di 32 caratteri. `.` è vuoto, da `1` a `f` sempre più pieno. Un colore solo, una forma semplice e grande.
- `sdk/`: copie da leggere, modificarle non ha effetto. `sdk/rusty-sdk` è ciò che il sistema offre, `sdk/rusty-ui` disegno, caratteri, pulsanti e
  tastiera, `sdk/rusty-ppu` la grafica a tile e sprite per i giochi, `sdk/esempio-gioco` un gioco intero fatto così.
- `schermo/`: dopo ogni prova, `prima.png` e `dopo.png` (leggile: sono ciò che si vede) e `registro.txt`.

Non compili tu: quando finisci, l'officina compila, prova l'app sul PC per 4 secondi e, se qualcosa non va, te lo dice. Nella prova il dito non tocca
niente per un secondo (`prima.png`), poi tocca il centro, (200, 450) e (820, 150), poi striscia verso destra a metà altezza.

## Regole
- `#![no_std]` in cima a `src/lib.rs`, con `extern crate alloc;` se usi `Vec` o `String`. L'ingresso è `pub fn main(app: App)`.
- Vietati: `unsafe`, `std`, `include!`, `include_str!`, `include_bytes!`, `env!`, `#[path]`. Le dipendenze sono solo `rusty-sdk`, `rusty-ui`, `rusty-ppu` e
  `libm`, e non si possono aggiungere: `Cargo.toml` lo riscrive l'officina.
- L'app non ha né internet né i file della microSD. Se te li chiedono, fai ciò che si può senza, e dillo nella risposta.
- La virgola mobile a 32 bit è veloce, quella a 64 no: usa `f32`, e le funzioni di `libm` che finiscono in `f`.
- Due dita negli angoli in alto chiudono qualsiasi app: non serve un tasto per uscire.

## Lo schermo
Un disegno è un `Picture`: `fn paint(&self, rows: &mut [u16], width: usize, y: usize)` riempie **tutte** le righe di `rows`, la prima delle quali è la riga `y`
dello schermo, in RGB565. Due core la chiamano insieme su fasce diverse di `BAND` righe: `&self` non cambia.

```rust
app.screen.draw(&view, 0..600 / BAND); // oppure solo le fasce cambiate
app.screen.show();                     // aspetta il pannello: un ciclo che disegna sempre va a 60 quadri al secondo
```

I framebuffer sono tre e ognuno ricorda il suo ultimo disegno: se ridisegni solo alcune fasce, rifalle per tre quadri. Nel dubbio, tutte.

Dentro `paint`, `Painter::new(rows, width, y as i32, &DARK)` sa fare `fill`, `round` (angoli `R8`, `R16`, `R20`…), `label` (testo in un riquadro), `icon`, e taglia
da solo ciò che è fuori dalla fascia. I caratteri sono `SMALL`, `BODY` e `TITLE`, e `CLOCK`, alto 80 pixel, che ha **solo** cifre e due punti. Per un colore tuo
`p.paint(rect, rusty_ppu::rgb(r, g, b))`.

## Tempo, dita e memoria
- `input()` restituisce dita e gamepad. `touch.primary()` è il primo dito, con `x` e `y`. Un tocco è il momento in cui il dito **compare**: ricordati com'era prima.
- `now()` sono microsecondi dall'accensione. Muovi le cose in base al tempo passato, non ai quadri.
- **Se niente si muove non si disegna**: `wait_until(quando)` dorme fino a un tocco o a quel momento. Il tablet va a batteria.
- `random(&mut [u8])` dà numeri a caso. `keep(&[u8])` e `kept(&mut [u8])` ricordano fino a 3968 byte fra un'apertura e l'altra: record, impostazioni, liste.
  `clock()` è l'ora universale, se il tablet la sa: non conosce il fuso.
- `log!("…")` scrive nel registro.

## Com'è fatta una buona app
- Scura, con i colori di `DARK`: fondo `Screen`, riquadri `Panel`, testo `Text` e `Dim`, un solo accento, `Accent`. Niente che imiti Android o Apple. Un gioco può
  avere i suoi colori.
- Comandi grandi almeno 64 pixel: si toccano col dito, e i pollici stanno ai lati. Testi corti, nella lingua di chi ha scritto la richiesta.
- Si capisce da sola, e non ha parti finte: niente pulsanti che non fanno niente, niente dati inventati.
- Codice semplice, in pochi file. Mai `unwrap` o indici che possono uscire: un'app che cade si chiude.

## Come rispondi
Alla fine scrivi una o due frasi, al massimo 200 caratteri, senza codice né elenchi, per chi usa il tablet: che cosa fa l'app e come si usa, o che cosa è
cambiato.
