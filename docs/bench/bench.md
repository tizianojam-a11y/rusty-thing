# Benchmark
| data | commit | cosa | valore | condizioni |
| --- | --- | --- | --- | --- |
| 2026-12-20 | dopo 42ced93 | programmi grandi compressi nell'immagine del sistema (deflate livello 9, `build.rs`), sciolti sulla microSD all'avvio | 10.082.368 → 5.666.035 byte (55–58%): **4,4 MB liberati** fra i programmi delle app; `sistema.bin` 12,7 → 10,8 MB, letto in 744–746 ms (era 870); impronte da 0 ms (calcolate sul PC); YouTube sciolto e scritto in 482–731 ms; 5535 KB di PSRAM in più per le app | `usb-boot,cast`, avvio dalla microSD |
| 2026-12-20 | dopo 42ced93 | app YouTube sulla scheda (`tube-test`: dito finto, ricerca "rust", primo video, griglia) | aperta in 250 ms (programma da 1459 KB letto dalla microSD in 133–175 ms, impronta 250 ms); ricerca 20–26 video in **0,80–0,91 s**; miniatura 256×144 (9–21 KB) in **0,28–0,65 s**, sciolta dal chip in 13–14 ms; dettagli e flussi in 0,88–1,06 s (6 flussi H.264); miniatura 512×288 (254 KB) in 0,99–1,53 s, sciolta in 92–93 ms; pila 47.956 byte su 81.920 | Wi-Fi di casa, al massimo 4 collegamenti cifrati insieme (prima 5: miniature ferme 6–10 s) |
| 2026-12-20 | dopo 42ced93 | `rusty-tube::watch` dal PC: `player` col cliente ANDROID e primi pezzi dei flussi | flussi senza firma da sciogliere; 360p H.264 Main (CABAC, quadri B, predizione pesata) e AAC-LC 128 kbit/s; 500 KB in 0,23–0,95 s, ~38 Mbit/s senza freno | PC i5-12400F, `examples/guarda.rs` |
| 2026-12-20 | dopo 9fcae84 | Registratore aperto dal robot | aperto in 21 ms, 2 quadri, chiuso in 0,2 ms; pila 4128 byte su 24576 | robot `lampo-test` |
| 2026-12-20 | dopo 08c91ba | robot del lampo, musiche di 32 battute, sintetizzatore in PSRAM (senza `ram`), microfono e nastro pronti, trasmissione accesa | suono 232–356 us a blocco da 5 ms (4,6–7,1% di un core; gatto 296, Rustis 301, Troopers 356), il più caro 714 us; **0 ritardi** su 18 partenze; Rusty-Cat 248 quadri in 8,9 s (come prima, con trasmissione); RAM interna per le app 53 KB | robot `lampo-test`, 200 s |
| 2026-12-20 | dopo a6632a0 | registratore (`rec-test`): 6 s di microfono su microSD, taglio normalizzato, riascolto | salvataggio 27–42 ms; passo dell'app al più 0,2 ms; taglio di 4 s normalizzato in 259–290 ms (due passate); riascolto 3999 ms in 4022 ms, ritardo d'ascolto ~24 ms; 0 blocchi persi | build `usb-boot,cast,rec-test` |
| 2026-12-20 | dopo ede49f5 | musiche di 32 battute (banche RSB2) | banche: Rusty-Cat 24214 byte, Rustis 10030, Troopers 9411; un giro 58 / 77 / 71 s (gatto), 55 s (Rustis), 64 s (Troopers); picco 21376–25886 su 32767, 0 campioni tagliati | PC, `ascolta` |
| 2026-12-20 | dopo 6a76d1e | microfono (ES8311 → I2S0 RX, anello DMA di 8 blocchi da 5 ms) | **200 blocchi al secondo, 0 persi** in 12 s; rumore di fondo 76–171 di media, picchi 300–900 (stanza quieta), 7676 a un colpo | build `usb-boot,cast,mic-test` |
| 2026-12-20 | dopo 6a76d1e | sintetizzatore e eco nella RAM interna (feature `ram`, poi tolta) | suono 287 / 305 / 352 us a blocco (gatto, Rustis, Troopers), ~4% in meno; RAM interna per le app da 58 a 50 KB, pile dei giochi in PSRAM | robot `lampo-test` |
| 2026-12-20 | dopo 6a76d1e | pila dell'aiutante (core 1) da 5 a 6 KB | libera da 148–200 byte a **1172** con le musiche dei giochi | robot `lampo-test` |
| 2026-12-20 | dopo 6a76d1e | ciclo delle voci senza divisione a campione | uscita identica bit per bit (tutti i WAV di `ascolta` uguali); il costo sulla scheda è da misurare | PC |
| 2026-12-20 | dopo 5805896 | banche dei suoni dei giochi caricate dal sistema (`SOUND/BANK`, formato RSB1) | Rusty-Cat 7951 byte (9 effetti, 6 brani) in 2,8 ms; Rustis 3222 byte (10, 2) in 1,8 ms; Troopers 2805 byte (5, 2) in 1,1 ms | ESP32-P4 v3.2, robot `lampo-test`, trasmissione accesa |
| 2026-12-20 | dopo 5805896 | suono coi brani dei giochi, eco a tempo e cassa | **300–366 us a blocco da 5 ms** (6–7% di un core), il più caro 787 us; 0 volte in ritardo; pila del task 1380 byte liberi | come sopra; prima, senza musica, 224 us |
| 2026-12-20 | dopo 5805896 | blocchi di suono nella trasmissione mentre i giochi suonano | 1000 blocchi in 5 s col gatto, 668 con Rustis, 929 con Troopers; 0 chiesti di nuovo; 79–172 us a blocco | come sopra |
| 2026-12-20 | dopo 5805896 | quadri dei giochi sul titolo, con la musica | Rusty-Cat 252 in 8,9 s (271 senza), Rustis 122 in 5,9 s (138 senza) | come sopra: la musica e il suo invio costano il 7–11% dei quadri del titolo |
| 2026-12-20 | dopo 5805896 | i brani dei giochi sul PC (`ascolta` con le banche) | picco 18–24 mila su 32767 coi tre strati, 22–30 mila con gli effetti sopra, **0 campioni tagliati**; 0,10–0,21% di un core del PC | PC i5-12400F, release, eco come sulla scheda |
| 2026-12-20 | dopo 28dfb49 | app aperte con la trasmissione accesa (`lampo-test`, dito finto) | 11 su 11; ufficio con le pile in PSRAM: Posta aperta in 396 ms, PDF 522, Word 219, Excel 253, Presentazioni 254; 18 voci della PMP su 19 | ESP32-P4 v3.2, build `usb-boot,cast`, RAM interna per le app 55 KB; prima della correzione 5 app d'ufficio su 5 rifiutate |
| 2026-12-20 | dopo 28dfb49 | `rusty-tube`: lingua riconosciuta nei risultati, sistema in italiano | 19/20 ("space documentary"), 17/20 ("documentario spazio", 16 in italiano), 20/20 ("rust programming") | PC, ricerche vere |
| 2026-12-19 | dopo 10a0189 | `rusty-tube`: ricerca YouTube dal PC (richiesta interna `search`, cliente WEB, solo video) | 20 video a pagina in 0,42–0,53 s; 19–20 su 20 con titolo, canale e visualizzazioni; pagina dopo col gettone | PC i5-12400F, release, TLS di `rusty-tls`; risposta 70 KB in gzip, 590–650 KB aperta |
| 2026-12-19 | dopo 10a0189 | `rusty-tube`: lettura di una pagina di ricerca (JSON senza copie, un passaggio) | 0,65–0,77 ms per 590–650 KB | PC i5-12400F, release, media di 100 letture |
| 2026-12-19 | dopo 10a0189 | `rusty-tube`: canale dal feed dei soli video lunghi (UULF) | 15 video in 0,50 s | come sopra |
| 2026-12-19 | dopo aed3dd0 | `rusty-web` sul web vero dal PC: feed di un canale YouTube (gzip, 19 KB aperti) | 73–122 ms dalla richiesta al corpo aperto | PC i5-12400F, Windows 11, TLS di `rusty-tls`, presa bloccante, debug; feed `channel_id`, `playlist_id` UULF, oEmbed e miniatura JPEG tutti 200; con l'ETag della miniatura la seconda volta 304 |
| 2026-12-19 | dopo aed3dd0 | `rusty-feed`: lettura di feed veri | YouTube 15 voci in 0,24 ms (release), ANSA 39 voci 0,61 ms, BBC 31 voci 0,70 ms, The Verge 10 voci (130 KB) 0,52 ms (debug) | PC i5-12400F; tutte le voci con data; immagini: YouTube 15/15, BBC 31/31, The Verge 10/10, ANSA 0 (il feed non le ha) |
| 2026-12-19 | dopo f12c76d | ES8311, prova ad anello (`cassa-test`): mix mono rimandato dal codec su ASDOUT (0x44) e confrontato | 15.360 campioni giusti su 15.360, in due giri | ESP32-P4 v3.2, I2S0 a 48 kHz, ricevitore su `I2S_SIG_LOOPBACK`, 64 blocchi da 5 ms registrati in PSRAM |
| 2026-12-19 | dopo f12c76d | ES8311, ritardo dal calcolo del blocco al codec | **12,7 ms** (12.708–12.729 us su 4 giri) | come sopra, anello di 4 blocchi con 2 davanti al DMA |
| 2026-12-19 | dopo f12c76d | ES8311, registri riletti dopo l'avvio | 6 su 6 giusti | formato, mute, volume, rampa, ritorno |
| 2026-12-19 | dopo f12c76d | suono col mix mono verso la cassa | 224 us a blocco da 5 ms (44 per mille di un core), il più caro 298 us; pila del task 1968 su 3072 | build normale (`usb-boot,cast`), 40 s dopo l'avvio |
| 2026-12-14 | scheletro PPU | rusty-sim, 1024x600, 3 layer + 200 sprite 16x16 | ~5,8 ms/frame (170 fps) | host x86_64, 1 core, codice scalare, release |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena parallasse: 3 layer + 200 sprite 16x16, 1024x600 | ~5,1 ms/frame (196 fps), minimo 4,2 ms | PC i5-12400F, Windows 11, 1 core, codice scalare, release, media di 3 giri da 120 frame |
| 2026-12-14 | dopo 178d94f | rusty-sim --bench, scena mode7: cielo + pavimento affine 380 righe + 9 sprite, 1024x600 | ~4,7 ms/frame (211 fps), minimo 3,4 ms | come sopra |
| 2026-12-15 | dopo 59d670b | fw/hello sulla scheda: giri al secondo del ciclo `while t0.elapsed().as_millis() < 1000` | 793.650 spins/s, identico su 6 tick consecutivi | ESP32-P4 v3.2, esp-hal 1.3.0 con Config::default(), release, 1 core, log su USB-Serial/JTAG. Misura il costo di `Instant::now()`, non la velocità della CPU |
| 2026-12-15 | dopo bfdfefc | fw/display sulla scheda: quadri contati sul vsync del ponte DSI in finestre di 1 s (arrotonda per eccesso) | 60 quadri/s (59,06 calcolati), stabile, anche dopo 75 s a seriale chiusa | ESP32-P4 v3.2, pannello JD9165 1024x600 RGB565, 2 linee a 750 Mbps, clock pixel 48 MHz, riga 1280 x 635, un framebuffer in PSRAM, per quadro: quadrato 48x48 ridisegnato e scarico della cache di tutto il framebuffer |
| 2026-12-15 | dopo bfdfefc | fw/audit sulla scheda: PSRAM scritta e riletta per intero (32 MB) dalla CPU | scrittura 43 MB/s, lettura 29 MB/s, 0 errori, identico su 3 giri | ESP32-P4 v3.2, esp-hal 1.3.0 con Config::default(), release, 1 core, parole da 32 bit una alla volta attraverso la cache, calcolo del valore atteso compreso: è un minimo, non la banda della PSRAM |
| 2026-12-15 | dopo 1b72111 | schermo vero, scena parallasse (3 layer + 200 sprite) | **60 quadri/s**, PPU 14,6 ms a quadro (partenza: 12 quadri/s, 85,4 ms) | ESP32-P4 v3.2 a 400 MHz, esp-hal 1.3.0, fw/demo, release, pannello acceso a 60 Hz, 2 core, fasce di 8 righe, copia via AXI-GDMA |
| 2026-12-15 | dopo 1b72111 | schermo vero, scena Mode 7 (cielo + pavimento 378 righe + 9 sprite) | **60 quadri/s**, PPU 14,8-15,6 ms a quadro (partenza: 11 quadri/s, 90,9 ms) | come sopra |
| 2026-12-15 | dopo 1b72111 | effetto della sorveglianza dello stack di esp-hal (`STACK_GUARD_MONITORING`) | 8 letture + ciclo: 26 cicli accesa, 10 spenta; PPU parallasse 74,9 -> 47,8 ms | ESP32-P4 v3.2 a 400 MHz, esp-hal 1.3.0, fw/demo, release, pannello acceso a 60 Hz. Usa un watchpoint hardware sui dati: rallenta ogni load e store. Spenta in fw/demo |
| 2026-12-15 | dopo 1b72111 | effetto di Zba/Zbb/Zbs nel compilatore | PPU su 1 core: parallasse 30,3 -> 28,0 ms, Mode 7 35,6 -> 32,3 ms | ESP32-P4 v3.2 a 400 MHz, esp-hal 1.3.0, fw/demo, release, pannello acceso a 60 Hz |
| 2026-12-15 | dopo 1b72111 | copia SRAM -> PSRAM fatta dalla CPU | 87 MB/s (14 ms a quadro): per questo la fa il DMA | come sopra, memcpy attraverso la cache |
| 2026-12-15 | dopo 1b72111 | pixel sbagliati nel framebuffer con 2 core + DMA | 0 su 614.400, in entrambe le scene | confronto con la composizione riga per riga della CPU, a ogni avvio di fw/demo |
| 2026-12-15 | dopo 1b72111 | PWM della retroilluminazione letto sul piedino GPIO23 | duty 4,9 / 20,0 / 49,9 / 80,0 / 100% per 5 / 20 / 50 / 80 / 100%, 20 kHz | fw/demo `--features probe`, 50 ms di campioni per livello |
| 2026-12-15 | dopo 1b72111 | rusty-sim --bench dopo la riscrittura della PPU | 0,72 ms parallasse, 0,71 ms Mode 7 (prima ~4,1 e ~2,8) | PC i5-12400F, 1 core, media di 120 frame |
| 2026-12-15 | dopo 23631e7 | PPU vettoriale (PIE), scena parallasse (3 layer + 200 sprite) | **5,0 ms a quadro** (14,6 con codice normale, 85,4 alla partenza); 9,3 ms su 1 core | ESP32-P4 v3.2 a 400 MHz, fw/demo, release, 2 core, AXI-GDMA, pannello acceso a 60 Hz |
| 2026-12-15 | dopo 23631e7 | PPU vettoriale, scena Mode 7 (cielo + pavimento 378 righe + 9 sprite) | **5,4-5,6 ms a quadro** (14,8-15,6 con codice normale, 90,9 alla partenza); 10,2 ms su 1 core | come sopra |
| 2026-12-15 | dopo 23631e7 | PPU vettoriale, carico massimo: 8 layer a tutto schermo + 200 sprite | 10,8 ms a quadro: ancora 60 quadri/s | come sopra, media di 10 quadri |
| 2026-12-15 | dopo 23631e7 | pavimento Mode 7, cicli per pixel | 6,2, uguale da fermo all'orizzonte (prima da 12 a 94) | 1 core, dati in RAM interna, sfondo compreso |
| 2026-12-15 | dopo 23631e7 | stabilità della demo | 86 letture su 86 a 60 quadri/s, 0 underrun del DSI, quadro più lento 5,7 ms | 90 s di registrazione, scene alternate |
| 2026-12-15 | dopo 23631e7 | scene casuali identiche alla PPU di riferimento | 1000 su 1000 | eseguite sulla scheda, codice vettoriale |
| 2026-12-15 | dopo 23631e7 | pila mai usata | core 0: 85 KB, core 1: 10 KB su 24 | dopo 90 s di demo con `probe` |
| 2026-12-15 | dopo a79ea4f | kernel: cambio di contesto (yield, stesso core) | **1,60-1,62 us** (641-649 cicli; obiettivo < 2; era 2,6-2,7 col systimer) | ESP32-P4 v3.2 a 400 MHz, fw/kernel, release, 20.000 giri, log compreso tra i task |
| 2026-12-15 | dopo a79ea4f | kernel: sveglia di un task sull'altro core | 1,84 us | metà di andata e ritorno, 10.000 giri |
| 2026-12-15 | dopo a79ea4f | kernel: ritardo di un task a tempo su un core occupato | media 1,8 us, massimo 2,3 us | 2000 sveglie |
| 2026-12-15 | dopo a79ea4f | latenza di un'interruzione, gestore registrato con esp-hal | media 1,27 us, **massimo da 4,8 a 13,2 us** (obiettivo < 1: non raggiunto) | 1000 richieste, più esecuzioni |
| 2026-12-15 | dopo a79ea4f | latenza di un'interruzione, aggancio diretto al vettore | media 0,12 us, massimo da 3,2 a 7,4 us | come sopra |
| 2026-12-15 | dopo a79ea4f | registri intatti sotto preemption | 775.000 controlli in 10 s, 0 errori; circa 1 milione di cambi nell'intera prova | 6 task + 2 disturbatori sui due core: interi, FPU, PIE, QACC, XACC, SAR, cicli hardware annidati |
| 2026-12-15 | dopo a79ea4f | costo di lettura del tempo | `mtime` 11 cicli, systimer di esp-hal 202 | ciclo vuoto compreso (circa 4 cicli) |
| 2026-12-15 | dopo a79ea4f | demo grafica sul kernel, con due task che occupano tutta la CPU libera | **60 quadri/s in 90 letture su 90** (esclusa la prima, all'avvio); PPU 4,9-5,0 ms parallasse, 5,4-5,6 Mode 7 | 95 s, fw/demo `--features probe` |
| 2026-12-15 | dopo a79ea4f | regolarità del quadro (tempo tra due consegne) | 16.933-16.934 us in 88 letture su 90, 16.926-16.941 nelle altre 2 (obiettivo: scarto < 500 us) | come sopra |
| 2026-12-15 | dopo a79ea4f | CPU lasciata libera dalla grafica | 67% del core 0, 71% del core 1 | come sopra, misurata dal kernel task per task; il touch usa il 2,3% |
| 2026-12-15 | dopo 2a770b1 | chip radio: dal reset al firmware pronto | 627 ms | fw/radio, SDIO 4 bit a 40 MHz, 2 avvii |
| 2026-12-15 | dopo 2a770b1 | chip radio: accensione della radio Wi-Fi | 290 ms | come sopra |
| 2026-12-15 | dopo 2a770b1 | ricerca delle reti Wi-Fi | 2,43 s, 4-5 reti | 6 ricerche, valori predefiniti di ESP-IDF (tutti i canali) |
| 2026-12-15 | dopo bc811cc | latenza massima di un'interruzione, aggancio diretto: flash 40 MHz / flash 80 MHz / programma in PSRAM / e cache 256 KB con righe da 128 | 3260 / 1660 / 475 / 142 ns | fw/kernel, 1000 interruzioni, sistema altrimenti fermo; media 110-115 ns in tutti i casi |
| 2026-12-15 | dopo bc811cc | latenza di un'interruzione attraverso esp-hal, configurazione finale | media 1260 ns, massimo 2102 ns | come sopra; prima il massimo arrivava a 13 us |
| 2026-12-15 | dopo bc811cc | cambio di contesto con la guardia hardware della pila | 619 cicli = 1,55 us | come sopra; senza guardia 612 cicli |
| 2026-12-15 | dopo bc811cc | copia SRAM -> PSRAM dalla CPU: L2 128 KB righe 64 / 256 KB righe 64 / 256 KB righe 128 | 94 / 97 / 168 MB/s | fw/demo con `probe` |
| 2026-12-15 | dopo bc811cc | lettura e scrittura PSRAM dalla CPU: L2 128 KB righe 64 / 256 KB righe 128 | 97 e 85 / 144 e 128 MB/s | come sopra, parole da 32 bit |
| 2026-12-15 | dopo bc811cc | quadro della demo disegnato direttamente in PSRAM, parallasse: L2 128 KB righe 64 / 256 KB righe 64 / 256 KB righe 128 | 18454 / 16414 / 12446 us | come sopra; a fasce su due core resta 4,9 ms, perché lavora in RAM interna |
| 2026-12-15 | dopo bc811cc | carico massimo PPU: 8 layer pieni + 200 sprite | 10,7 ms a quadro | fw/demo con `probe`, due core |
| 2026-12-15 | dopo bc811cc | interfaccia: schermata Wi-Fi ricomposta per intero (75 fasce) | 4,1 ms | fw/system, due core, fasce in RAM interna e copia DMA |
| 2026-12-15 | dopo bc811cc | interfaccia ferma: lavoro del core 0 in 10 s | circa 5,5 ms, cioè lo 0,06% | come sopra, righe di log comprese; nessun quadro ricomposto |
| 2026-12-15 | dopo 366e5ab | salvare le impostazioni | circa 1 ms; 80 ms quando si dimentica una rete | 80 salvataggi, fw/system `memory-test`; nel secondo caso si cancellano anche le copie vecchie |
| 2026-12-15 | dopo 366e5ab | ritardo massimo di un task puntuale mentre si salva, core 0 / core 1 | 3 / 2 us | come sopra; a riposo, con schermo e radio accesi, 11 / 18 us |
| 2026-12-15 | 366e5ab | ingresso in una rete vera: dal comando al collegamento / poi all'indirizzo | 2,8 / 0,4 s | un solo ingresso, secondo tentativo; tempi letti dal PC sulla seriale |
| 2026-12-15 | 328d16c | dal riavvio all'indirizzo IP, rete salvata | 12,5 e 13,1 s | 2 riavvii bruschi; il primo tentativo fallisce sempre col motivo 8 |
| 2026-12-15 | dopo cf49002 | come sopra, configurazione mandata due volte e richiesta DHCP ogni secondo | 4,4 - 8,5 s in 6 riavvii su 8; oltre 14 s in 2 | il minimo: 1,3 s avvio del chip, 2,6 s ricerca sui canali, 0,4 s il resto. I due casi lenti: motivi 15 e 205 |
| 2026-12-15 | dopo 23b6d97 | Wi-Fi, scheda -> PC, TCP | **33,6 Mbit/s** (prima fra 0,5 e 8; Espressif dichiara 32 per P4 + C6) | fw/system `speed-test`, tools/netspeed.py, 2 prove da 6 s, PC via cavo, segnale -41 dBm |
| 2026-12-15 | dopo 23b6d97 | Wi-Fi, scheda -> PC, UDP a 5 / 20 / 40 Mbit/s | 0 pacchetti persi a ogni passo | come sopra, 600 / 1500 / 2500 pacchetti da 1400 byte |
| 2026-12-15 | dopo 23b6d97 | Wi-Fi, PC -> scheda, ingresso riuscito bene | **da 24 a 35 Mbit/s**, 0 persi (Espressif: 30 in TCP) | UDP con risposta ogni 40 pacchetti, 18 prove da 1,5 s in 3 ingressi |
| 2026-12-15 | dopo 23b6d97 | Wi-Fi, PC -> scheda, ingresso riuscito male | da 3 a 5 Mbit/s per tutta la connessione, 0 persi; in TCP da 3 a 11 | capita in quasi tutti i primi ingressi dopo un riavvio brusco; causa nel router o nel chip, vedi log |
| 2026-12-15 | dopo 23b6d97 | ping dal PC, radio sempre accesa / risparmio minimo | 3 ms ma a blocchi di 5-14 s senza risposta (30-46% persi) / media 65, massimo 126 ms, 43 su 45 | 45 ping al secondo; si usa il secondo |
| 2026-12-15 | dopo 23b6d97 | task "rete" a piena velocità in uscita | 13% di un core (prima fino al 72%, girando a vuoto) | come la prima riga |
| 2026-12-15 | dopo 636743b | impostazioni: ricomporre la pagina intera / solo la riga del cursore | 4,2 / 0,8 ms | fw/system `touch-test`, dito finto a 100 letture al secondo, due core |
| 2026-12-15 | dopo 636743b | impostazioni: dal dito al quadro consegnato, trascinando la luminosità | massimo 10,7 ms, compresa l'apertura del Wi-Fi e il cambio di lingua | come sopra, 231 quadri in 20 s |
| 2026-12-15 | dopo 636743b | impostazioni: scritture nella flash per una trascinata intera | 1 (circa 190 valori attraversati) | come sopra, si salva mezzo secondo dopo l'ultimo cambio |
| 2026-12-15 | dopo 9c39bf0 | apertura: fotogrammi mostrati / composizione media e massima | 84 su 84 / 5,5 e 7,4 ms (a disposizione 33) | fw/system, un avvio, due core, radio e rete in avvio intanto |
| 2026-12-15 | dopo 9c39bf0 | apertura: spazio occupato | 289 KB nel programma, 68 KB per la griglia | 84 fotogrammi da 340x200 quadretti, solo le differenze |
| 2026-12-15 | dopo 945ec86 | ritardo del timer del kernel con schermo, dito finto e rete insieme | entro 1 us: 99,0-99,9% (core 0) e 96,9-99,1% (core 1); massimo 5,4 e 7,7 us, più un caso da 26,8 all'accensione della radio | fw/system `latency-test,touch-test,speed-test`, 60 s, circa 20.000 sveglie ogni 10 s per core |
| 2026-12-15 | dopo 945ec86 | come sopra, col log di prima (`esp_log`) | massimo 5,4 e 8,4 us, più un caso da 32,4 | differenza piccola: il log era una delle cause, non la principale |
| 2026-12-15 | dopo 945ec86 | Wi-Fi, PC -> scheda, finestra AMPDU 32 / 16 | ingressi fermi (0 Mbit/s in entrambe le prove) 7 su 9 / 1 su 8; a metà 0 / 2; buoni, 28-35 Mbit/s: 2 / 5 | UDP offerto a 35 Mbit/s per 2 s, due prove a ingresso, riavvio del solo chip radio; in parte alternati, in parte a caso |
| 2026-12-15 | dopo 945ec86 | Wi-Fi, scheda -> PC, UDP a 40 Mbit/s, mentre l'altro verso è fermo | 37,8 Mbit/s, 1,8% persi | segnale -39 dBm, canale 11, 802.11n a 20 MHz |
| 2026-12-15 | d26591f | Bluetooth, dall'apertura della pagina al primo dispositivo / a una decina | 0,5 / 5 s | fw/system, una stanza, letti sulla seriale |
| 2026-12-15 | d26591f | ritardo del timer del kernel mentre si cercano dispositivi Bluetooth | sempre entro 8 us | `latency-test`; il task della rete usa 1,6 ms in più ogni 10 s |
| 2026-12-15 | prima di 7461796 | controller Xbox: domanda e risposta mentre lo si prepara | **mediana 60 ms, da 30 a 179** | 23 scambi in 2 abbinamenti, Wi-Fi collegato, ritmo chiesto 7,5-15 ms, `bluetooth-trace`. Da migliorare |
| 2026-12-15 | prima di 7461796 | controller Xbox: dal collegamento ai tasti, abbinamento compreso | circa 1 s | un abbinamento, orologio del PC sulla seriale |
| 2026-12-15 | dopo e28a274 | schermata iniziale, quadro intero mentre si girano le orbite | **media 9,2 ms**, massimo 9,9 nei primi 76 quadri | fw/system `touch-test`, due core, due finestre da 10 s, 520 quadri; una pagina vuota costa 4,1 |
| 2026-12-15 | dopo e28a274 | ingresso in un'app (cerchio che copre lo schermo), quadro peggiore | 13,3 ms, prima 19,5 | come sopra; il limite è 16,9 |
| 2026-12-15 | dopo e28a274 | schermata iniziale, dal dito al quadro consegnato | 23,2 ms al massimo | come sopra |
| 2026-12-15 | dopo e28a274 | trama del chip a tutto schermo, un core: con `copy_within` / con `copy_from_slice` | 18,4 / 6,2 ms | prova apposita, fasce in RAM interna |
| 2026-12-15 | dopo e28a274 | schermata di apertura, quadro peggiore: prima e dopo la stessa correzione | 7,4 / 4,1 ms | fw/system |
| 2026-12-15 | dopo 55f43b0 | schermata iniziale e ingresso nelle app, quadro peggiore, tolto il cerchio a tutto schermo | 9,4 ms, prima 13,3 | fw/system `touch-test`, due core, 386 quadri in 10 s |
| 2026-12-15 | dopo 55f43b0 | schermo spento da solo: quadri ricomposti / dal tocco alla luce, a pagina ferma | 0 in 10 s / 12 us | come sopra; il tocco che riaccende non preme il pulsante che ha sotto |
| 2026-12-15 | dopo 55f43b0 | quadro verticale intero ruotato: PPA da RAM interna / PPA da PSRAM / CPU | **7,3** / 10,4 / 19,8 ms | fw/turn, pannello acceso, fasce da 32 righe, media di 20; la CPU è una fascia moltiplicata per 32, un core |
| 2026-12-15 | dopo 55f43b0 | una fascia verticale da 32 righe ruotata dalla PPA | 0,23 ms | come sopra, da RAM interna; da PSRAM 0,38 |
| 2026-12-15 | dopo 3587c59 | sistema fermo, Wi-Fi collegato: tempo usato in 10 s | core 0: 10,6 ms (0,11%); core 1: 16,5 ms (0,17%) | fw/system, conti del kernel, due finestre senza quadri |
| 2026-12-15 | dopo 3587c59 | apertura con la griglia in PSRAM invece che in RAM interna: quadro peggiore | 4,1 ms, come prima; 62 KB di RAM interna in più | fw/system, due avvii |
| 2026-12-15 | dopo ea32b55 | camera, anteprima dal vivo a pagina ferma / con un cursore in movimento | 30,1 quadri al secondo, **0 persi** / 30,1, 0 persi su 3200 | fw/system `camera-test`, due core, luce scarsa |
| 2026-12-15 | dopo ea32b55 | camera, tempo di CPU del suo task con l'anteprima accesa | 0,9 ms al secondo, meno dello 0,1% di un core | come sopra, conti del kernel |
| 2026-12-15 | dopo ea32b55 | camera, un quadro: riduzione a metà (PPA) / copia sullo schermo (2D-DMA) | 13,4 / 2,8 ms; sotto carico fino a 18 / 6,3 | la CPU dorme durante tutte e due |
| 2026-12-15 | dopo ea32b55 | camera: accensione la prima volta / riaperta; prima immagine giusta | 34,4 ms / 0,13 ms; 470 ms | la prima volta si scrive la tabella del sensore, 226 registri |
| 2026-12-15 | dopo ea32b55 | camera al buio: luce media a 30 quadri al secondo / lasciandola scendere a 17 | 18-29 / 37-44 su 255 | stessa stanza, guadagno analogico al massimo in tutti e due |
| 2026-12-15 | dopo ea32b55 | riduzioni PPA mai finite, senza e con il rimedio DIG-734 | 14 su 160 / **0 su 160**, e 0 nelle 3200 successive | turni alterni da 10 quadri, schermo in movimento |
| 2026-12-15 | dopo 7e2b47a | microSD, lettura dei primi 16 MB a pezzi da 4 / 16 / 64 / 128 KB / 1 MB, da sola | 7,9 / 9,8 / 15,2 / 16,7 / **18,3 MB/s** | fw/system `sd-test`, 4 linee a 40 MHz (il filo ne porta 19,5), scheda da 7600 MB, dati sempre identici, 0 errori |
| 2026-12-15 | dopo 7e2b47a | microSD, riconoscimento: all'avvio / di nuovo | 57 / 7,4 ms | come sopra |
| 2026-12-15 | dopo 7e2b47a | microSD e Wi-Fi insieme: scheda->PC con la SD ferma / a tutta velocità | 8,9-10,8 / 6,5-10,1 Mbit/s; PC->scheda 3,1-4,2 in tutti e due i casi | `speed-test,sd-test`, ingressi alterni; la SD intanto legge a 14,8-16,4 MB/s. Prima dei turni il Wi-Fi scendeva da 3,3 a 0,4 |
| 2026-12-15 | dopo 7e2b47a | prova lunga: schermo, camera, microSD e Wi-Fi insieme per 7 minuti e mezzo | 0 errori su 4,2 GB letti, 0 quadri persi su oltre 7000, 0 riavvii | `sd-test,camera-test`, letture da 1 MB a 12,5-13,2 MB/s; Wi-Fi collegato ma quasi fermo; camera a 16,6 quadri al secondo perché la stanza era buia |
| 2026-12-15 | dopo 7e2b47a | microSD, una lettura fallita: senza rimedio / riconoscendola da capo | non riparte più / riparte in 13 ms, dati identici | 6 errori provocati chiedendo blocchi oltre la fine; l'errore stesso tiene il controller 420 ms |
| 2026-12-15 | dopo 7e2b47a | primo ingresso in rete dopo un riavvio brusco, scheda->PC nei primi 20 s: senza / con l'uscita ordinata | fermo o sotto 3,5 Mbit/s, con un solo 6,7 / da 2,5 a 18,7, ma un avvio su tre fermo | `speed-test`, 3 avvii ciascuno: indica, non dimostra. Nei primi 5 s è fermo sempre |
| 2026-12-15 | dopo 3da09a9 | microSD 7600 MB, formattazione veloce in exFAT | 0,68-1,01 s | `sd-format-test`, 4 volte, col Wi-Fi che entra in rete |
| 2026-12-15 | dopo 3da09a9 | microSD, scrittura di 64 MB a pezzi da 1 MB | 7,2-7,8 MB/s, un MB in 290-600 ms al massimo | file exFAT in un pezzo solo; non si sa ancora quanto dipenda dalla scheda |
| 2026-12-15 | dopo 3da09a9 | microSD, rilettura dello stesso file | 16,3 MB/s, nessuna parola diversa | attraverso `rusty-fs` |
| 2026-12-15 | dopo 3da09a9 | microSD, file piccoli e aggiunte in fondo | 27 ms per file nuovo, 26 ms per riga aggiunta | 200 file e 100 righe; ogni modifica va subito sulla scheda |
| 2026-12-15 | dopo 3da09a9 | pila del task della microSD: calcolata / misurata | 13520 / 12196 byte | `tools/stacks.py` contro "pila libera"; prima di `Desk` 22720 calcolati |
| 2026-12-15 | dopo 23da19b | da un errore al sistema che riparte: primo metodo / metodo finale | circa 12 s / 0,5 s | `fall-test`, errore sul core 1; il log del PC segna l'ora |
| 2026-12-15 | dopo 23da19b | ciclo senza uscita, e lock mai lasciato: dal guasto al riavvio | 10,5 s tutti e due | `hang-test`, `lock-test`: 8 s di pazienza più il giro della guardia |
| 2026-12-15 | dopo 23da19b | blocco che ferma anche la guardia: dal guasto al riavvio | 12,5 s | `mute-test`, watchdog del chip a 12 s |
| 2026-12-15 | dopo 23da19b | quanto costa la guardia | 8 us al secondo su un core | task `guardia`, 144 s di firmware normale |
| 2026-12-16 | dopo 6a2a730 | chiamata di sistema, andata e ritorno con tutti i controlli | 173 cicli, 0,43 us | `fw/kernel`, due core, interruzioni accese |
| 2026-12-16 | dopo 6a2a730 | entrare in un'app e uscirne, senza caricarla | 8.350 cicli, 21 us | `fw/kernel`: permessi, tabella delle interruzioni e cache dei due core |
| 2026-12-16 | dopo 6a2a730 | chiudere un'app che gira a vuoto o dorme per sempre | 4 us | `fw/kernel`, dall'altro core |
| 2026-12-16 | dopo 6a2a730 | aprire un'app dalla schermata iniziale, 2 MB di memoria / 8 MB | 11,5 / 42 ms | `fw/system`, quasi tutto per azzerare la memoria |
| 2026-12-16 | dopo 6a2a730 | apri, disegna, chiudi, cento volte | 100 su 100, memoria libera identica | `app-test`, app `quick` |
| 2026-12-16 | dopo 6a2a730 | scena parallasse dentro un'app / dentro al sistema | 4.961 / 4.940 us a quadro, **0,4% in più** | due core, 600 quadri; `fw/demo` per il confronto |
| 2026-12-16 | dopo 6a2a730 | scena Mode 7 dentro un'app / dentro al sistema | 5.480 / 5.410 us a quadro, **1,3% in più** | come sopra; nel sistema intanto girano anche radio e touch |
| 2026-12-16 | dopo 0f593b4 | apertura di Sfoglia dalla schermata iniziale | 50 ms | `app-test`; 42 per azzerare 8 MB di memoria |
| 2026-12-16 | dopo 0f593b4 | anteprima di un JPEG da 4000 x 3072, 3,4 MB, dalla microSD | **1,06 s**, prima 2,32 | app `album`; 1,00 s di decodifica, 12 ms di attesa della scheda |
| 2026-12-16 | dopo 0f593b4 | anteprima: JPEG progressivo 1000 x 620 in 10 passate / PNG 480 x 360 | 168 / 110 ms, prima 642 / 253 | come sopra |
| 2026-12-16 | dopo 0f593b4 | attesa della microSD mentre si decodifica, col suo task sul core dell'app / sull'altro | 267 / 12 ms | 54 letture da 64 KB, stessa foto |
| 2026-12-16 | dopo 0f593b4 | Sfoglia, schermata intera | 4,6 ms | due core, 2000 righe in elenco e una foto |
| 2026-12-16 | dopo 0f593b4 | file da un'app: 8 MB scritti / riletti | 6.870-7.050 / 15.540-16.200 KB/s; subito dopo 8 scritture interrotte 5.020-5.050 / 15.300-15.700 | app `papers`, nessuna parola diversa |
| 2026-12-16 | dopo 0f593b4 | file da un'app: la richiesta più piccola (64 byte) | 23-28 us, prima 33-38 | task della microSD sul core 1 |
| 2026-12-16 | dopo 0f593b4 | file da un'app: 50 file piccoli creati / elencati / cancellati | 1,20 s / 9 ms / 0,90 s | come sopra |
| 2026-12-16 | dopo 0f593b4 | copiare un file da 3,4 MB / la cartella che lo contiene / eliminarla | 0,7 / 1,2 s / 20 ms | Sfoglia, stessi lavori dell'app |
| 2026-12-16 | dopo 0f593b4 | chiudere un'app mentre scrive sulla microSD, 8 volte in momenti diversi | 6-380 ms, niente rovinato | app `reader`, poi `papers` |
| 2026-12-16 | dopo 0f593b4 | Sfoglia aperta 17 s con un lancio dell'elenco: quadri disegnati | 108, prima 658 | corretta la frenata dell'elenco; da ferma 0 |
| 2026-12-16 | dopo 0f593b4 | task dello schermo a sistema fermo, in 10 s | 0,5 ms, prima 8,6 | tolti i risvegli a ogni quadro; due finestre di log, disegni esclusi, quindi indicativo |
| 2026-12-16 | dopo 6075015 | gesti vietati a un'app, uno per apertura: fermati dal chip | **58 su 58**, 29 per core; 2 leciti su 2 riusciti | `app-test`, app `jail`: 8 istruzioni del livello macchina, il resto PMP e PMS |
| 2026-12-16 | dopo 6075015 | rimettere in ordine dopo un'app fermata | 21-32 us | come sopra |
| 2026-12-16 | dopo eef5531 | cartella `App` della microSD, guardata | 10-15 ms | `app-test`: una app, due cartelle; compare a schermo in 26 ms |
| 2026-12-16 | dopo eef5531 | programma da 512 KB letto dalla microSD per aprirlo | 42 ms, 12 MB/s | `app-test`, app `guest` |
| 2026-12-16 | dopo eef5531 | parole sbagliate rileggendo 8 MB dalla microSD | **0**, prima 160-224 | `app-test`, `papers`: il buffer lo scrive il processore prima di ogni lettura |
| 2026-12-16 | dopo eef5531 | pila del task della microSD: calcolata / misurata | 14512 / 13748 byte su 16384 | gli elenchi delle app stanno in PSRAM; prima 18704 calcolati |
| 2026-12-16 | dopo c467233 | collegamento cifrato da un'app, dal nome alla fine del saluto: imap.gmail.com / outlook.office365.com | 292 / 161 ms; prima riga del server dopo altri 44 / 109 ms | app `wires`, TLS 1.3, ChaCha20-Poly1305 / AES-256-GCM in software, certificati controllati, Wi-Fi domestico |
| 2026-12-16 | dopo c467233 | scaricamento cifrato di 4 MB in un'app | 274 KB/s | app `wires`, ChaCha20-Poly1305; il limite è la radio in ricezione (380-510 KB/s senza cifratura) |
| 2026-12-16 | dopo c467233 | cassaforte di un'app: 3000 byte riletti / scritti e verificati | 10-12 / 25-30 ms | `rusty-settings::vault`, 16 settori |
| 2026-12-16 | dopo c467233 | 600 byte imprevedibili chiesti da un'app | 222-259 us | `rusty-bsp::dice` |
| 2026-12-16 | dopo ef42a8d | posta, capire 24 lettere d'elenco / una lettera HTML da 60 KB | 15 / 24 ms | app `letters`, server in memoria, senza rete |
| 2026-12-16 | dopo ef42a8d | posta, impaginare la lettera da 60 KB (320 paragrafi) / disegnarne una schermata | 44 / 4,9 ms | app `letters`, caratteri Inter disegnati dall'app, due core |
| 2026-12-16 | dopo ef42a8d | posta, aprire l'app (programma da 2,6 MB, 4 caratteri da 125 KB compresi); pila usata | 80 ms; 22 KB | app `letters`, quota di pila 48 KB |
| 2026-12-16 | dopo 3a4d15c | programma da 3,7 MB aperto dalla flash, con 14 MB da azzerare | 333 ms; PSRAM per le app 21,6 MB, prima 18,4 | `app-test`, `pages`; prima il programma era già in PSRAM |
| 2026-12-16 | dopo 3a4d15c | PDF, pagina di grafici larga 912 pixel: ogni striscia da 320 righe / tutta | 190-280 / 860-940 ms | `pages`, `plot.pdf`; capire il contenuto ne prende circa 90 a striscia |
| 2026-12-16 | dopo 3a4d15c | PDF, scansione già sciolta: una striscia larga 912 / 1024 ingrandita | 15 / 50 ms, prima 150 / 366 | le immagini dritte calcolano le colonne una volta sola |
| 2026-12-16 | dopo 3a4d15c | PDF, sciogliere il JPEG della scansione (489 KB) | 1,8 s | nella CPU: è il lavoro per il decodificatore del chip |
| 2026-12-16 | dopo 3a4d15c | PDF, pila usata | 20 KB su 64 | `pages` |
| 2026-12-16 | dopo 09aca93 | JPEG del chip, il solo chip: 640 x 400 a 4:4:4 / 4:2:2 / 4:2:0 / grigia | 4,5 / 3,1 / 2,3 / 1,6 ms | a fasce di 32 righe il risultato è identico, byte per byte, anche con 3 ms di attesa a fascia |
| 2026-12-16 | dopo 09aca93 | JPEG del chip, il solo chip: 4000 x 3000 | **107 ms** | app `photos`, due fasce da 250 KB |
| 2026-12-16 | dopo 09aca93 | foto 4000 x 3000 in 400 x 300 / 1024 x 768: chip / programma | 488 e 702 / 503 e 1657 ms | il resto è leggere 24 MB dalla PSRAM col processore |
| 2026-12-16 | dopo 09aca93 | foto 640 x 400 a misura piena / in 400 x 250: chip / programma | 10 e 42 / 125 e 119 ms | `photos` |
| 2026-12-16 | dopo 09aca93 | anteprima in Sfoglia di un JPEG da 4000 x 3072, 3,4 MB, dalla microSD | 0,79 s, prima 1,06 | `album` |
| 2026-12-16 | dopo 09aca93 | PDF, prima striscia di una scansione (489 KB), immagine compresa | 0,63 s, prima 1,8 | `pages` |
| 2026-12-16 | dopo 09aca93 | colori del chip contro i nostri, scarto medio su 255: numeri di ESP-IDF / JFIF | 10,7 / 2,3 | i numeri di ESP-IDF sono per i video, da 16 a 235 |
| 2026-12-16 | dopo 09aca93 | 400 JPEG rovinati a caso | nessun blocco; 184 con un'immagine, 216 rifiutati, il più lento 154 ms | `photos`, poi la foto buona viene uguale a prima |
| 2026-12-16 | dopo 66d384b | documento .docx di 3000 paragrafi: aprirlo / stimarne le altezze / uno schermo nuovo | 171 / 6,5 / 4-16 ms | app `words`, `rusty-word` |
| 2026-12-16 | dopo 66d384b | lo stesso: una lettera scritta, con impaginazione / un a capo | 0,66 (al più 1,1) / 2,7 ms | `words` |
| 2026-12-16 | dopo 66d384b | lo stesso: salvarlo, compresso | 109-164 ms | `words`; scritto sulla microSD a parte |
| 2026-12-16 | dopo 66d384b | lo stesso: scriverlo tutto con le modifiche di chi scrive | 0,13 s, prima oltre 60 s | il peso dei passi da annullare si teneva a mente ricontandoli tutti a ogni lettera |
| 2026-12-16 | dopo 66d384b | documenti, pila usata | 12 KB su 64 | `words`; il compressore ne voleva 64 in più |
| 2026-12-16 | dopo 16c6067 | foglio di 2500 righe, 15.000 celle, 7500 formule (132 KB): aprirlo / salvarlo | 643 / 812 ms | app `sheets`, `rusty-calc` |
| 2026-12-16 | dopo 16c6067 | lo stesso: cambiare la cella da cui dipendono tutte le 7500 formule | 52 ms | `sheets`; 7 us a formula, decimali lunghi via programma |
| 2026-12-16 | dopo 16c6067 | lo stesso: cambiare un numero qualunque / scrivere una formula | 25 / 66 ms | `sheets`; nei primi c'è la somma di 2500 celle |
| 2026-12-16 | dopo 16c6067 | lo stesso: riempire 2500 righe / ordinarle | 259 / 257 ms | `sheets` |
| 2026-12-16 | dopo 16c6067 | lo stesso: uno schermo nuovo / scorrere di 20 pixel | 4,4 (il primo 9,3) / 0,3 ms (al più 0,66) | `sheets`, impaginazione; il disegno è a parte |
| 2026-12-16 | dopo 16c6067 | lo stesso: adattare una colonna di 2500 testi | 122 ms | `sheets` |
| 2026-12-16 | dopo 16c6067 | fogli, pila usata: di solito / 60 funzioni una dentro l'altra | 12,5 / 20 KB su 64 | `sheets` |

Nota: fw/hello, fw/display, fw/audit e fw/audio usano `Config::default()`, che sul P4 vuol dire **100 MHz**, non 400.
| 2026-12-16 | dopo 460bcbd | presentazione di 20 diapositive, 64 KB: aprirla / salvarla | 50 / 137 ms | app `slides`, `rusty-show` |
| 2026-12-16 | dopo 460bcbd | diapositiva grande (824 x 463): titolo / testo / sei riquadri / foto | 14,9 / 24,1 / 15,0 / 26,0 ms | due fili; più 5-12 ms per la scena, e 45 la prima volta per sciogliere la foto |
| 2026-12-16 | dopo 460bcbd | la stessa a tutto schermo (1024 x 576) | 20,4 / 31,8 / 22,1 / 34,6 ms | come sopra; la prossima la prepara il secondo filo da solo in 37 ms |
| 2026-12-16 | dopo 460bcbd | una lettera in un titolo / in un testo / in un riquadro | 17,8 / 29,9 / 26,4 ms | media di 22 lettere, al più 31 |
| 2026-12-16 | dopo 460bcbd | un riquadro tirato per un angolo: rifare la scena | 9,8 ms | a ogni mossa del dito |
| 2026-12-16 | dopo 460bcbd | presentazioni, pila usata | 11,9 KB su 64 | `slides` |
| 2026-12-16 | dopo 460bcbd | immagine del sistema nella flash, con tutta la suite | 13,0 MB su 16,4 | 79%; il PDF da solo ne prende 3,9 |
| 2026-12-16 | dopo fcc5ad5 | avvio dal PC: 12,3 MB in PSRAM via USB, controllati | 25,5 s (493 KB/s) | `tools/usbboot.py`, CPU a 100 MHz |
| 2026-12-16 | dopo 016f00c | avvio dalla microSD: 12,7 MB letti e controllati | 871 ms (14,3 MB/s) | `fw/boot`, scheda a 40 MHz |
| 2026-12-16 | dopo 016f00c | lo stesso file scritto sulla microSD | 1,75 s | `tools/sdimage.py install`; via USB ci vogliono 26 s |
| 2026-12-16 | dopo 016f00c | impostazioni: ritrovarle all'avvio / salvarle | 28 / 18-496 ms | 90 KB cifrati; i tempi lunghi sono della scheda |
| 2026-12-17 | dopo cfd907f | officina: un giro dopo una modifica, dal sorgente alla cartella `.app` | 5,2 s, di cui 4 di prova | PC i5-12400F, app di esempio, 96 KB |
| 2026-12-17 | dopo 14ce302 | caratteri di `rusty-type` una volta sola nel sistema: programmi delle app | da 70 KB circa a 2,3 MB liberi su 11,5 | 505 KB di meno per ognuna delle 9 app che scrivono; il sistema ne tiene una copia |
| 2026-12-18 | 5a9d98e | `rusty-ppu` dopo traduzione e pulizia, app Prova nel sistema, parallasse (3 layer + 200 sprite) | **4,95 ms** di media (4951-4956 us in 15 giri da 600 quadri), peggiore 5064 us, un quadro ogni 16,9 ms | ESP32-P4 v3.2, sistema dalla microSD in RAM, Wi-Fi spento, luce bassa, due core, fasce nel compositore del sistema |
| 2026-12-18 | 5a9d98e | come sopra, scena Mode 7 | **5,50-5,55 ms** di media in 14 giri, peggiore 5741 us, un quadro ogni 16,9 ms | come sopra |
| 2026-12-18 | e269238 | Camera con i crate `ov02c10` e `esp32p4-isp`, anteprima in Foto | **un quadro ogni 33,3-33,6 ms** (30/s), 2 persi su 479, foto JPEG in 11,2 ms | ESP32-P4 v3.2, sistema dalla microSD in RAM, buona luce, esposizione 1.052 righe |
| 2026-12-19 | dopo a02c75e | Rusty-Cat, partita al livello 1 / 2 (giocata col gamepad) | disegno 10,1-10,4 ms di media, 14,2 al più; un quadro ogni 19,7-20,2 ms | 994 passi su 3983 recuperati: il quadro non sta nei 16,7 ms, da capire |
| 2026-12-19 | dopo a02c75e | Rusty-Cat, disegni all'avvio: sfondi / oggetti / personaggi | 3184 / 83 / 2461 ms, **5,9 s** in tutto | un core, `libm` in software |
| 2026-12-19 | questo | lo stesso con `fsqrt.s` del chip, seno a polinomio, personaggi sull'altro core | 1482 / 32 / 1630 ms, **1,68 s** in tutto | sul PC gli sfondi costano 29 ms: il tablet è 50 volte più lento, come i due processori |
| 2026-12-19 | lampo dell'apertura | quadri del lampo mentre un'app si apre (Rusty-Cat, Rustis, Rusty-troopers) | **60 quadri/s, nessuna fermata** (prima: fermo da 0,4 a 1,7 s quando a schermo c'era il primo dei tre buffer) | ESP32-P4 v3.2 a 400 MHz, `--features lampo-test`, 5 aperture col dito finto |
| 2026-12-19 | lampo dell'apertura | costo di un quadro del nucleo che pulsa (righe 226..375) | **6,9 ms** (luce 4,7, posa in PSRAM 2,2, cache 0,1); prima 11,5 ms | come sopra; sul PC 0,24 ms (prima 0,51) |
| 2026-12-19 | lampo dell'apertura | quadro più caro del lampo (scoppio e onda) | 36 ms di cui 29 di disegno; prima 67 ms | come sopra |
| 2026-12-19 | lampo dell'apertura | Rusty-Cat dal tocco al primo quadro, col lampo | 3,1 s (5,4 s con il lampo a 11,5 ms per quadro) | come sopra: il lampo prende tempo al caricamento del gatto, sullo stesso core |
| 2026-12-19 | lampo dell'apertura | copia della home pulita col DMA | 12,2 ms (righe 40..561); prima 13,9 ms (tutte le 600) | come sopra |
| 2026-12-19 | dopo 7df19e7 | codificatore H.264 nostro, quadro I dello schermo 1024×600 (RGB565 diretto, senza PPA), QP 26 | **8,0–8,7 ms** a quadro (8,73 ms medio su 151 quadri); 47–53 KB a quadro; quadro di prova a un colore: 1844 byte in 9,1 ms | ESP32-P4 v3.2, codificatore a 240 MHz dal PLL, DMA H.264 con burst da 128 byte, Baseline 4.1 CAVLC, deblocking acceso; flusso decodificato da ffmpeg senza errori |
| 2026-12-19 | dopo 7df19e7 | trasmissione dello schermo al PC in Wi-Fi, solo quadri I, 30 quadri/s | **30 quadri/s**, 12,6 Mbit/s; sigillo ChaCha20-Poly1305 7,6 ms a quadro da 52 KB (~7 MB/s); al PC un quadro si raccoglie in 17 ms (mediana), 60–68 ms al 95%; ogni 5 s 6000 pacchetti, 200–550 chiesti di nuovo, 0–150 persi, 2–19 unità rotte; a tratti scende a 6–22 quadri/s | scheda in Wi-Fi sulla rete principale (dietro il ripetitore il PC non la raggiunge: ARP irrisolto), PC via cavo, ricevitore `rusty-cast-pc` (attesa 3 ms, riprova 10 ms, rinuncia 40 ms), ffplay in bassa latenza |
| 2026-12-19 | dopo 7df19e7 | trasmissione, solo quadri I, pacchetti distribuiti (uno ogni 450 us) | **28–30 quadri/s** stabili, 12,7–13,6 Mbit/s; ogni 5 s 6500 pacchetti, 230–780 chiesti, 0–73 persi, 40–355 arrivati oltre i 40 ms; raccolta del quadro 18–21 ms (mediana), 74–78 ms al 95% | come sopra; ffplay con `setpts=0` (prima la coda cresceva di 5 quadri al secondo) |
| 2026-12-19 | quadri P | trasmissione con quadri P, schermo fermo sulla Home, 30 quadri/s | quadro P **11,3 ms**, 460–840 byte; **112–200 kbit/s** (prima 13 Mbit/s); sigillo 80 us a quadro; raccolta sul PC **6 ms** mediana, **14 ms** al 95%; 0 persi | chiave ogni 5 s e a richiesta; da rifare con lo schermo in movimento |
| 2026-12-19 | pile su misura | trasmissione con Rusty-Cat aperto (robot del lampo) | **30 quadri/s** fissi, 1,5–3,6 Mbit/s, quadro P 12–13,5 ms, raccolta sul PC 7–8,5 ms mediana, 18–44 ms al 95%, 0 fermate del codificatore | Rusty-Cat: 293–305 quadri in 8,9 s senza trasmissione, 244–248 con (−18%); RAM interna per le app 138 KB senza, 55 con |
| 2026-12-19 | suono nella trasmissione | suono di sistema sulla scheda (`rusty-audio`, task a 5 ms) | sintesi **82–98 us a blocco da 5 ms** con le voci attive (1,7–1,9% di un core); 150–280 us al risveglio dopo un silenzio (codice freddo in PSRAM); pila 1,4 KB |
| 2026-12-19 | suono nella trasmissione | suono L16 48 kHz stereo nella trasmissione, sempre acceso (prima prova) | 1000 blocchi ogni 5 s, 0–6 persi, quasi tutti recuperati; **sigillo e consegna 137–200 us a blocco** (ChaCha20 software, ~0,1 us a byte), giro della rete 280–590 us; rete dal 2,1 al 6,6% di un core; Rusty-Cat da 244–248 a **209–216 quadri** in 8,9 s |
| 2026-12-19 | suono nella trasmissione | come sopra, con DTX (niente pacchetti né sintesi nel silenzio, `marker` alla ripartenza) | effetti da 21 blocchi, 0 persi; rete torna al costo di base (2,8 s di core come senza suono); Rusty-Cat **236–248 quadri**; registrazione del suono coi tempi giusti (pause riempite dai tempi RTP) |
| 2026-12-19 | la cassa | uscita I2S 48 kHz verso l'ES8311, anello DMA nostro (4 blocchi da 5 ms), robot del lampo + trasmissione, 95 s | **0 ritardi** su 12 partenze (col flusso DMA di esp-hal: 2–5 fermi al minuto); 10–15 ms dal calcolo alla cassa; sintesi 150–190 us a blocco sul core 0; Rusty-Cat 247 quadri in 8,9 s |
| 2026-12-19 | AES del chip | sigillo AES-256-GCM dell'AES del P4 (DMA AXI), dati in PSRAM, 200 giri (`aes-test`) | 16 byte **32 us**, 960 byte **57 us**, 1372 byte **63 us** (~32 us fissi + 0,021 us a byte); ChaCha20-Poly1305 software 116 / 165 us; AES-GCM software sul P4 47 / 519 / 755 us; chip e software identici su 600 pacchetti, vettore noto giusto |
| 2026-12-19 | AES del chip | costo fisso dell'AES di esp-hal: driver ricreato a ogni operazione contro driver tenuto (`set_polled`) | 39 → **32 us**; PSRAM o RAM interna: uguale (59 contro 63 us a pacchetto pieno) |
| 2026-12-19 | AES del chip | trasmissione con sigillo del chip, robot del lampo + suono, 90 s | 0 sigilli rifiutati sul PC; chip 41 us a pacchetto da ~500 byte a riposo, 53–79 us coi giochi; suono **82–93 us a blocco** (prima 137–200); Rusty-Cat **254–306 quadri** in 8,9 s (prima 247), Rustis 250; RAM interna: +1,4 KB (stato del motore e gestore) |
| 2026-12-19 | anello della cassa | registri `OUT_DSCR_BF1` / `OUT_DSCR_BF0` / `OUT_DSCR` letti ogni 1,7 ms | sempre tre blocchi di fila (2,3,0 → 3,0,1): `OUT_DSCR` è il successivo, come dice il manuale |
