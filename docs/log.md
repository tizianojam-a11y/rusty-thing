# Log delle sessioni

## 2026-12-14 (sera)
- Scheda arrivata e collegata. Creato il repo in E:\PROGETTI\rusty-thing (fw/hello, tools, docs).
- Claude non vede la USB dalla VM e non può installare il target RISC-V (static.rust-lang.org bloccato):
  flash e dump restano in PowerShell (docs/day1.md). Per sbloccare: Impostazioni Claude > Capabilities > consentire static.rust-lang.org.
- Scritta la prima PPU (`crates/rusty-ppu`): layer di tile con scroll e wrap, flip, priorità per tile,
  sprite 8x8 e 16x16 con flip e priorità, limite 64 sprite/riga, palette RGB565. 4 test passano.
- Scritto `sim` (rusty-sim): scena demo (cielo stellato, muro, terreno, 200 navicelle) a 1024x600,
  120 frame, PNG in uscita. Vedi docs/bench/frame-sim-2026-12-14.png e bench.md.
- Prossimo: (utente) toolchain + info.ps1 + dump.ps1 + fw/hello sulla scheda.
  (Claude) finestra SDL nel simulatore, Mode 7 via trasformazione affine, primo scheletro del kernel.

## Come lavorare col repo
- Host (PC o container Claude): `cargo test` e `cargo run --release -p rusty-sim` nella radice.
- Scheda: `cd fw\hello; cargo run --release` (il firmware è fuori dal workspace host, ha il suo target).
