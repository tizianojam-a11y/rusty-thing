# Log delle sessioni

## 2026-12-14 (sera, seconda sessione: Claude sul PC)
- Claude ora lavora direttamente sul PC di sviluppo (non più nella VM): compila, testa e apre la finestra del simulatore da solo.
- Toolchain installata sul PC: Rust stable 1.100.1 (rustup via winget), target riscv32imafc-unknown-none-elf, esptool 5.7, espflash 4.7.
  `fw/hello` compila per il P4 al primo colpo (esp-hal 1.3.0): per flashare manca solo la scheda.
- Scheda NON vista dal PC: nessuna COM oltre a COM1 e a quella Bluetooth, nessun ponte seriale tra i dispositivi USB.
  Da controllare: cavo dati (non solo ricarica) e porta USB-C full-speed. Dump e flash restano da fare.
- Script in `tools/` portati a esptool 5 (`python -m esptool`, comandi `chip-id`, `flash-id`, `read-flash`): qui `esptool` non è nel PATH.
- PPU: layer affini per riga (Mode 7) con wrap o bordo trasparente, `AffineLine::floor` per il pavimento in prospettiva. 8 test.
- Nuovo `crates/rusty-hal`: tratti `Display` e `Touch`. Nuovo `crates/rusty-kernel`: executor async a priorità (0-31, round-robin
  a parità), canali tipizzati a capacità fissa, coda dei timer senza tick. 8 test. Tutti e tre i crate compilano anche per il P4.
- `rusty-sim`: finestra 1024x600 a 60 Hz (minifb, vedi ADR 0002), mouse = touch, scene parallasse e Mode 7, `--bench` senza finestra.
  Numeri in docs/bench/bench.md, frame in docs/bench/frame-sim-mode7-2026-12-14.png.
- Prossimo: (utente) ricollegare la scheda, poi info.ps1, dump.ps1, foto del firmware di fabbrica, flash di fw/hello.
  (Claude) xtask + CI, scheduler preemptive e allocatore del kernel, fw/hello che usa rusty-kernel, Paratrooper RT sul simulatore.

## 2026-12-14 (sera)
- Etichetta scatola: SKU 10153004-V3 (2648), modello JC1060P470C_I_W_Y, revisione scheda **V3**. Schemi e pinout: prendere quelli della V3.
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
- Host: `cargo test` e `cargo run --release -p rusty-sim` nella radice (`-- --bench` per i numeri senza finestra).
- Scheda: `cd fw\hello; cargo run --release` (il firmware è fuori dal workspace host, ha il suo target).
