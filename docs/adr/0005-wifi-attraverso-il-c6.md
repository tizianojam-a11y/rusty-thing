# ADR 0005: il Wi-Fi attraverso il C6, col suo firmware di fabbrica

Data: 2026-12-15. Stato: accettata.

## Decisione
- Il chip radio ESP32-C6 tiene il firmware con cui è arrivato: **ESP-Hosted 2.3.2** di Espressif. Il P4 gli dà comandi su SDIO,
  4 linee a 40 MHz, e scambia con lui trame Ethernet intere. L'IP gira sul P4.
- `crates/rusty-hosted`: cornici e comandi, Rust puro, provato sul PC. `fw/net`: il filo e la sequenza dei comandi. `fw/radio`: le prove.
- Il driver del controller SDIO è quello di esp-hal 1.3.0 (`sdmmc`), con la libreria `sdio`.
- La rete è di un solo task, che dorme finché il chip non chiama sulla linea DAT1.

## Alternative scartate
- `esp-hosted` 0.1.14 (MIT, nato per STM32): stesso protocollo, ma senza SDIO e con 31.000 righe generate e un secondo sistema di log per
  la ventina di messaggi che ci servono. Usato come riscontro dei formati.
- `embassy-net-esp-hosted` 0.3.0: parla la variante precedente del protocollo, solo su SPI.
- Riscrivere il firmware del C6 in Rust con `esp-radio`: possibile in futuro. Del firmware attuale **non abbiamo una copia**: prima di
  sostituirlo bisogna trovare come salvarlo.

## Cose imparate sulla scheda
- Dopo il reset il C6 risponde su SDIO già in pochi ms, ma è il suo programma d'avvio: il firmware arriva dopo circa mezzo secondo e fa
  cadere il collegamento. `Link::open` riprova da capo finché non arriva l'annuncio (0,63 s in tutto; Espressif aspetta 1,5 s fissi).
- CMD0 non azzera un dispositivo SDIO già collegato: serve il bit RES del registro CCCR 0x06, altrimenti non risponde più.
- Le richieste vanno spedite col corpo anche quando è vuoto: il firmware ci accede senza controllare.

## Limiti
- Il C6 ha solo Wi-Fi a 2,4 GHz e Bluetooth Low Energy.
- La 2.3.2 è più vecchia dei sorgenti letti (2.13.1). Secondo la cronologia di Espressif le differenze sono aggiunte; i comandi usati
  finora rispondono tutti.
