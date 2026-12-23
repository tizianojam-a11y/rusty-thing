# Inventario dell'hardware

Scheda Guition JC1060P470C_I_W_Y, revisione V3 (etichetta della scatola: SKU 10153004-V3). Schemi e pinout: quelli della V3. Audit del 2026-12-15 via USB con `fw/audit`
(`cd fw\audit; cargo run --release`): ogni componente viene interrogato sul suo bus. Si può rifare quando si vuole.

## Presenti: hanno risposto
| componente | prova | collegamento |
| --- | --- | --- |
| ESP32-P4 v3.2 | esptool | flash 16 MB; 36 °C durante l'audit |
| PSRAM 32 MB | scritta e riletta tutta, 0 errori per 3 giri | interna al chip |
| Display JD9165 1024x600 | acceso con `fw/display`, verificato a occhio | MIPI-DSI 2 linee, reset GPIO0, luce GPIO23 |
| Touch GT911 | id "911", firmware 0x1060, risoluzione dichiarata **1085x600** | I2C 0x5D (risponde anche a 0x14), reset GPIO22, INT GPIO21 |
| **Camera OV02C10** (2 MP) | id 0x5602 nei registri 300A/300B; **immagini a 30 quadri/s** il 2026-12-15 | I2C 0x36, MIPI-CSI a 1 linea, 1288x728 RAW10; 1164 righe da 28,50 us |
| Codec audio ES8311 | id 83 11; DAC **mono** (prende il canale sinistro, User Guide 11.1); il ritorno digitale (0x44) torna giusto su DIN, 15.360 campioni su 15.360 (`cassa-test`) | I2C 0x18; I2S MCLK 13, BCLK 12, WS 10, DOUT 9, DIN 48 |
| Microfono | livello fermo a 13 a stanza vuota, salti fino a 780 con una persona vicina (`fw/audio`); qualità non valutata | ingresso analogico del codec ES8311 |
| Orologio, probabile RX8130 | i secondi avanzano (49 -> 51 in 2,1 s); il modello non ha un id | I2C 0x32 |
| Ethernet IP101 | id 0243:0c54, indirizzo 1, cavo scollegato | MDC 31, MDIO 52, reset 51, RMII 28/29/30/34/35/49/50 |
| ESP32-C6 (Wi-Fi/BT) | firmware ESP-Hosted 2.3.2; collegato in SDIO a 4 bit e 40 MHz, trova le reti Wi-Fi | CLK 18, CMD 19, D0-D3 14-17, reset GPIO54 (alto = acceso) |
| microSD (slot 0) | lettura a 18,3 MB/s, scrittura e formattazione in exFAT ([ADR 0013](adr/0013-microsd-che-cosa-si-legge.md)); provata con una scheda SDHC da 8 GB | CLK 43, CMD 44, D0-D3 39-42, alimentata da LDO4 |

Bus I2C comune: SDA GPIO7, SCL GPIO8. Indirizzi visti: 0x14, 0x18, 0x32, 0x36, 0x5D.

## Guasti
Riguardano l'esemplare di sviluppo, non il modello.

- **Flash da 16 MB, 2026-12-16**: legge e scrive, non cancella più, e nei primi MB un bit ogni 128 byte resta a 1. Prove nel [diario](log.md). Il sistema parte dalla microSD: [avvio-sd.md](avvio-sd.md).
- **Corrente, 2026-12-16**: da una porta USB del PC la scheda si spegne per un istante con luce all'80% e radio accesa. Dal PC la luce scende al 35% solo mentre la radio lavora, e la radio sta a 11 dBm ([avvio-usb.md](avvio-usb.md)). Con un alimentatore non provato.
- **Corrente dalle due porte, 2026-12-23** (visto dallo sviluppatore): da una porta debole, che dà meno di 5 V pieni, la scheda si accende solo dalla USB-C ad alta velocità, non da quella del log. Già nella prima prova delle cuffie, dalla USB-C del portatile attraverso la dock non partiva, da una USB-A del PC sì. Lo schema non spiega la differenza: le due porte portano il VBUS sulla stessa linea, senza diodi ([sotto](#le-due-usb-c)). Resta da capire se pesano il cavo, il connettore o la porta, scambiando i cavi o misurando la tensione. Il modo che funziona: alimentatore sulla porta ad alta velocità, PC sulla porta del log. Con le cuffie quella porta è occupata, quindi la corrente deve arrivare dalla porta del log: un hub USB con il suo alimentatore tra il PC e il tablet, oppure un caricatore al posto del PC (ma senza registro).

## Non accertati
| componente | cosa sappiamo | come si verifica |
| --- | --- | --- |
| Altoparlante | **nessuna cassa rilevata**: `fw/audio` suona 800 e 1000 Hz, all'orecchio, vicino alla scheda, non si sente niente e il microfono nemmeno, con GPIO11 sia alto sia basso. La nota arriva al codec (copia interna del DAC). Non provati: stadio analogico d'uscita e amplificatore. Dal 19/12 il sistema suona davvero verso il codec (48 kHz, `fw/system/src/sound.rs`): con una cassa collegata si sentono gli effetti | collegare una piccola cassa al connettore a 2 poli e rifare la prova |
| Batteria | GPIO53 legge ~2690 su 4095, non calibrato: non dice se una batteria è collegata | misurare con e senza batteria |
| RS485 | il firmware di fabbrica usa UART1, TX 26, RX 27 | serve un altro dispositivo RS485 |

## Le due USB-C
Dallo schema della JC1060P470C_I_W_Y V1.0 ([copia pubblica](https://github.com/wegi1/ESP32P4-JC1060P470C-I_W_Y/tree/main/5-Schematic)) e dalle pagine della I_W ([qui](https://github.com/sukesh-ak/JC1060P470C_I_W-GUITION-ESP32-P4_ESP32-C6/tree/main/5-Schematic)), letti il 2026-12-23. Sul disco, fuori dalla repo, in `target-schemi/`.

- **Esterna, verso il bordo: "Full Speed USB"** (USB2), sui pin USB1P1 del P4. È la USB-Serial/JTAG del log e dell'avvio dal PC.
- **L'altra: "High speed USB"** (USB3), sui pin dedicati ESP_USB_P/N: la USB 2.0 OTG ad alta velocità, quella che fa da host per le cuffie (`fw/system/src/cuffie.rs`).
- **VBUS di tutte e due sulla stessa linea USB5V_IN**, senza diodi né interruttori, che entra nel caricatore IP5306. Quindi la corrente data a una porta arriva anche all'altra, e le cuffie si accendono. A batteria no: l'IP5306 alza la tensione solo verso VOUT-BAT, non verso USB5V_IN.
- **CC1 e CC2 con 5,1 kΩ verso massa** su tutte e due: la scheda si presenta sempre come dispositivo (Rd), mai come host (Rp). Le cuffie prendono i 5 V che ci sono; una che aspettasse Rp prima di accendersi resterebbe spenta.
- Protezioni ESD sulle linee dei dati (D4-D7).

## Da sapere
- GPIO35 è sia il tasto BOOT sia un pin dei dati Ethernet (TXD1): con l'Ethernet attiva il tasto non si legge.
- L'ora dell'orologio non è valida (bit VLF a 1, ore "26"): va impostata, e per tenerla a scheda spenta serve la batteria a bottone.
- Il touch dichiara 1085 punti in orizzontale, il display ne ha 1024: il driver dovrà riscalare o verificare ai bordi.
- eFuse letti, non scritti: secure boot e cifratura della flash spenti, JTAG libero, chiavi non assegnate.

## Da dove vengono i pin
Letti nel codice di `factory/factory.bin` (indirizzi dell'app): I2C `bsp_i2c_init` 0x4802c276; I2S `bsp_audio_init`
0x4802c2dc; amplificatore `bsp_audio_codec_speaker_init` 0x4802c652; Ethernet 0x480690ea; RS485 0x48036cb4;
microSD 0x4802c4a8 (slot 0 del P4: CLK 43, CMD 44, D0-D3 39-42, alimentata da LDO4).
Dal forum di Home Assistant (thread 959144): touch 21/22, C6 14-19 e 54, batteria 53. Touch e C6 (CLK, CMD, reset) sono
confermati dalle risposte, D0-D3 del C6 dal collegamento a 4 bit; la batteria no.

## CPU: cosa abbiamo scoperto usandola

- La CPU dichiara l'estensione **B** (`misa` = 0x40903127) ed esegue Zba, Zbb e Zcb: provate una per una. Le istruzioni T-Head
  (xtheadba, xtheadbb, xtheadmemidx) danno "illegal instruction". Vale per il chip v3.2 di questa scheda.
- `Config::default()` di esp-hal lascia la CPU a 100 MHz: serve `CpuClock::max()` per i 400.
- **Timer locale (CLINT)**: `mtime` va a 400 MHz, è lo stesso per i due core e si legge in 11 cicli; la sua interruzione è la linea 7 del
  CLIC. Continua a contare dopo un reset.
- **Systimer**: se si riprogramma un comparatore acceso (`work_en`) su un istante già passato, l'allarme si perde. Spegnerlo e
  riaccenderlo attorno alla scrittura, come fa ESP-IDF, risolve (0 persi su 20.000).
- **`mret` e `mcause`**: il livello d'interruzione si abbassa solo se in `mcause` è acceso il bit 31. Serve nella prima cornice di un task.
- La CPU segnala se FPU (`mstatus.FS`), PIE (CSR 0x7F2) e cicli hardware (CSR 0x7F1) sono stati usati: vanno a 3 alla prima scrittura.
- Letture e scritture in RAM interna costano 1 ciclo; usare subito il dato letto ne costa un altro.

## Driver pronti (`fw/bsp`)

- Luminosità: PWM 20 kHz su GPIO23 generato dall'RMT. Verificata leggendo il piedino, non ancora a occhio.
- Touch: il GT911 risponde e si legge senza errori. Provato col dito: funziona. La scala 1085 -> 1024 ai bordi non è stata misurata.
- Istruzioni vettoriali PIE: si accendono per core (CSR 0x7F2), i cicli hardware con 0x7F1. Servono le codifiche xespv 2.2.
