# Avviare il tablet dal PC, senza flash

Sulla scheda di sviluppo la flash non cancella più ([hardware.md](hardware.md), e il [diario](log.md) del 2026-12-16, "La flash è guasta"). Il sistema può stare tutto in RAM: lo manda il PC.

```
cd fw\system; cargo build --release --features usb-boot --target-dir target-usb
python tools\usbboot.py
```

Serve `pip install esptool`; la porta si sceglie con `--port`. Ci vogliono 27 secondi. Spegnendo torna il sistema che sta sulla microSD ([avvio-sd.md](avvio-sd.md)): questo serve per provare. Le impostazioni sono le stesse.

## Come funziona
1. `usbboot.py` aggancia la ROM e le fa mettere nella RAM interna la parte del sistema che sta lì (99 KB), poi la fa partire da `_usb_boot_entry`.
2. `vendor/esp-hal/src/psram/usb_boot.rs` accende tensione, clock e PSRAM, riceve via USB gli altri 12,3 MB (codice e app) e ne controlla la somma, a pezzi di 1 MB.
3. Da lì il sistema è quello di sempre, e gira dalla PSRAM come al solito. Le app stanno in fondo alla PSRAM, da 0x49480000: a un'app ne restano 10 MB invece di 22.

## Che cosa dava per scontato esp-hal
Di norma prima di lui gira il programma d'avvio di Espressif. Ogni voce qui sotto è costata un blocco, e viene da ESP-IDF (ramo `master`):

| senza | che cosa succede |
| --- | --- |
| CPU a 100 MHz (CPLL) prima della PSRAM | a 40 MHz la PSRAM perde le scritture: non finisce la prima riga di cache che torna giù |
| tensione del core tarata e convertitore DC/DC (`rtc_clk_init`) | la CPU si ferma salendo a 400 MHz, e con lei la porta USB: serve staccare la corrente |
| interruzioni accese | lo schermo aspetta per sempre il segnale di fine quadro |
| protezione d'avvio dei due watchdog spenta | non accertato che morda: la si spegne come fa ESP-IDF |

## Corrente
Su una porta USB del PC, con la luce all'80%, **la scheda si spegne per un istante quando parte la radio**: a 0,97 s dall'avvio, e a 2,36 s durante la ricerca delle reti. Con la luce al 5% o al 35% no.
Non è un riavvio del programma: i registri LP tornano a zero, come quando manca la corrente.

- In `fw/system` la luce resta bassa per 1,5 s, e poi sale in un secondo. Vale per ogni avvio.
- Dal PC scende al 35% solo mentre la radio si accende o cerca le reti, e al 12% mentre entra in una rete (non fra un
  tentativo e l'altro). Il resto del tempo è quella scelta: al 100% col Wi-Fi collegato non è caduta (2026-12-17).
- Con un alimentatore da 5 V e 2 A non è stato ancora provato.

**Attenzione al log**: dopo una caduta la ROM prova la flash rotta, che si pianta e fa scattare un watchdog. Il `rst:0x7` che si legge è di quel secondo riavvio, non del primo.
