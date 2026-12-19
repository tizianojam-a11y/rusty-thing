# Verifica T0: il codificatore H.264 del P4

Scritta il 2026-12-19, per il [piano T](piano-trasmissione.md). Fonte: *ESP32-P4 Chip Revision v1.3 Technical Reference Manual*,
pre-release v0.4, capitolo 37 "H264 Encoder" (pagine 1732-1957), più i capitoli 35 (PPA) e 34 (ISP) per i formati dei pixel.
Il manuale non sta nel repository: si scarica dal sito di Espressif.

## Che cosa fa il chip (dal manuale)

| Che cosa | Dato | Dove |
| --- | --- | --- |
| Profilo | Baseline, livello 4.1, CAVLC, quadri I e P, niente B | §37.3 |
| Capacità | YUV 4:2:0 a 8 bit, al più 1920 × 1088 a 30 quadri: **62,7 milioni di pixel al secondo** | §37.3 |
| Stima del moto | pezzi da 4×4 a 16×16, precisione a ¼ di pixel, ricerca orizzontale da -29,75 a +16,75, verticale ±13,75 | §37.3 |
| Altro | filtro di deblocco, macroblocchi saltati (P-skip), macroblocchi intra nei quadri P | §37.3 |
| QP | da 10 a 51; controllo del bitrate **per macroblocco** in hardware | §37.5.1.4 |
| Zone d'interesse | 8 rettangoli, ciascuno con QP fisso o spostato; anche il resto ha il suo spostamento | §37.5.1.5 |
| Moto in uscita | i vettori di moto non nulli di ogni macroblocco, in memoria interna | §37.5.1.3 |
| Due flussi | il "dual stream" codifica a turno due sequenze, con le due configurazioni (A e B); insieme non oltre 1080p a 30 | §37.7.2 |
| Ingresso e uscita | DMA suo: 5 canali in uscita e 6 in ingresso. Il flusso codificato va in PSRAM sul canale RX 4, a descrittori collegati | §37.4, §37.5.2 |

**Che cosa lascia al software**, cioè a noi:
- l'intestazione di ogni fetta (slice), scritta nei registri `H264_SLICE_*`;
- il controllo del bitrate per quadro: il manuale dà solo i registri d'ingresso (QP del quadro, `RATE_CTRL_U`, MAD previsto) e quelli d'uscita (bit, MAD, somma dei QP del quadro) e dice che l'algoritmo è del software;
- la scelta fra quadro I e P. In "frame mode" il DMA si riconfigura a ogni quadro (`H264_FRAME_MODE` = 1, §37.9.1), e un GOP nuovo comincia con un quadro I (§37.7.1, passo 8);
- le soglie che azzerano i residui piccoli (§37.5.1.2) e lo spostamento che favorisce i macroblocchi intra nei quadri P (`H264_A_INTRA_COST_CMP_OFFSET`).

## I pixel: tutta la strada in hardware

- La PPA legge RGB565 e scrive **YUV 4:2:0**, anche ridimensionando (SRM, §35, tabella 35.5-1).
- Il formato YUV 4:2:0 del chip è "impacchettato": righe dispari `U Y Y`, righe pari `V Y Y`. È lo stesso della PPA (tabella 35.5-1) e dell'ISP (tabella 34.5-2).
- Lo schermo da 1024 × 600 diventa 64 × 38 macroblocchi, quindi 1024 × 608: le ultime 8 righe sono riempimento (§37.7.1, passo 2c).

## Le risposte

**Regge lo schermo del tablet a 60 quadri?** Sì. 1024 × 608 × 60 fa 37,4 milioni di pixel al secondo, cioè il **60%** della capacità.
Stima: un quadro codificato in circa 10 ms; misura in T1.

**E il disegno in scala, dopo?**
- 1536 × 912 a 60 quadri fa 84 milioni di pixel al secondo: **non entra**. A 30 quadri entra.
- 1280 × 752 (1,25 volte) a 60 quadri fa 57,8 milioni, il 92%: entra, ma al limite.

**Un codificatore nostro?** Il calcolo pesante lo fa il chip: stima del moto, trasformate, codifica CAVLC. Fare tutto in software, a 60
quadri su un RISC-V a 400 MHz, non è realistico. Tutto il resto, però, è nostro e si può fare meglio di una libreria generica, perché noi
sappiamo che cosa c'è sullo schermo:
1. **Intestazioni nostre**: SPS, PPS e intestazioni delle fette, con la latenza minima: niente riordino dei quadri, un solo quadro di riferimento.
2. **Controllo del bitrate nostro**, per quadro, sopra quello del chip per macroblocco. Obiettivo: testo nitido, picchi bassi.
3. **Le zone cambiate le conosciamo già**: le fasce sporche dell'interfaccia. Uno schermo fermo non si codifica neppure; una zona che cambia
   può avere più qualità con le zone d'interesse (per esempio il testo che si sta scrivendo).
4. **Pacchetti che partono mentre il chip codifica**: il flusso esce a descrittori sul canale RX 4. A ogni descrittore pieno, un pezzo
   FU-A parte subito, senza aspettare la fine del quadro.
5. **Quadri I solo quando servono**: dopo una perdita che non si recupera, o quando entra un ricevitore. Il "rinfresco graduale" si
   ottiene col costo intra e con le zone d'interesse.

## Da verificare sulla scheda (T1)

Il manuale non dice queste cose, o non abbastanza:
- se il chip scrive l'intestazione NAL, il codice d'inizio e i byte anti-emulazione (`00 00 03`), o se li dobbiamo aggiungere noi;
- se l'ingresso è proprio il formato impacchettato `U Y Y / V Y Y` della PPA;
- se in frame mode un quadro I si ottiene davvero a comando. Le note della libreria `esp_h264` dicono che sul P4 non si può forzare.

Come si verifica: un quadro codificato si salva sulla microSD, si guarda sul PC con `ffprobe` e si decodifica con `ffmpeg`.

Da misurare:
- il tempo per quadro;
- la banda della PSRAM, perché schermo, disegno, PPA e codificatore la usano insieme;
- il Wi-Fi con la microSD al lavoro (oggi scende a 6,5-10 Mbit/s).
