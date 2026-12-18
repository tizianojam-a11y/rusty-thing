# ADR 0002: la finestra del simulatore usa minifb, non SDL

Data: 2026-12-14. Stato: accettata.

Decisione: `rusty-sim` apre la finestra con il crate `minifb` (Rust puro su Windows, nessuna libreria nativa da installare).
La specifica iniziale parlava di SDL: su Windows vuol dire scaricare e far trovare al linker le librerie di sviluppo di SDL2,
un passo manuale in più per avere solo un framebuffer, il mouse e la tastiera. Il resto del sistema non vede la differenza:
la finestra sta dietro i tratti `Display` e `Touch` di `rusty-hal` (`sim/src/panel.rs`).
Da rivedere quando servono audio (previsto `cpal`), gamepad o più finestre: se a quel punto SDL copre tutto con una dipendenza sola, si cambia solo `panel.rs`.
