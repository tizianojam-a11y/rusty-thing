# Sottopiano: il mondo Impostazioni

Aggiornato: 2026-12-17. È la parte C6 del [piano](piano.md), aperta in passi suoi: a ogni componente la sua app.

## Forma

Due strade:
- **da sinistra**, toccando il mondo Impostazioni, si apre il **menu**: tutti i componenti, accesi quelli che funzionano, spenti quelli da
  costruire, con scritto che cosa manca;
- **da destra** ogni componente che funziona è un'app, e si entra dritti nella sua pagina.

"Indietro" torna da dove si è venuti: al menu o alla schermata iniziale.

Regole per tutte le pagine:
- una regolazione vale subito e resta dopo lo spegnimento (`rusty-settings`), senza pulsante "Salva";
- ciò che può far perdere qualcosa chiede una seconda conferma;
- nessuna voce finta: ciò che manca si vede spento e non si preme.

## Audit: che cosa c'è e che cosa manca

Hardware interrogato il 2026-12-15 con `fw/audit`, con la microSD inserita. "Oggi" è ciò che si può regolare dal sistema (aggiornato al 2026-12-17).

| Componente | Hardware | Oggi | Che cosa serve |
| --- | --- | --- | --- |
| **Schermo** | JD9165, luce su GPIO23 | luminosità | spegnimento automatico, verso (orizzontale, verticale), tema chiaro o scuro |
| **Wi-Fi** | ESP32-C6 | cerca, entra, esce, dimentica; una rete salvata | accendi e spegni, più reti salvate, dettagli (indirizzo, segnale, canale), indirizzo fisso |
| **Bluetooth** | ESP32-C6 | cerca, un controller | accendi e spegni, più dispositivi, elenco di quelli abbinati |
| **Lingua** | - | italiano, inglese | ordine della tastiera a schermo, formato di data e numeri |
| **Data e ora** | orologio RX8130 (probabile), da impostare | ✅ da internet, da quando, Riprendi l'ora, quattro fusi con l'ora legale da sola | 12 o 24 ore, orologio della scheda |
| **Memoria** | flash 16 MB (guasta sulla scheda di sviluppo), PSRAM 32 MB, microSD | ✅ volumi, quanto sono pieni, Rimuovi, Formatta (non per la scheda da cui si parte) | controlla |
| **Energia** | piedino della batteria GPIO53, da tarare | niente | riavvia, spegni, risparmio da fermo, livello della batteria |
| **Suono** | codec ES8311, microfono | niente | volume, suono dei tocchi, microfono. Serve la cassa |
| **Comandi** | touch GT911, controller | niente | sensibilità, zone dei pollici, tasti del controller, mouse e tastiera |
| **Camera** | OV02C10, 2 MP, 1288x728 fino a 30 quadri/s | ✅ anteprima dal vivo, luce, contrasto, colore, calore, specchio | **anteprima dal vivo** mentre si regola: esposizione, guadagno, bianco, contrasto, specchio, rotazione; formato e quadri al secondo |
| **Riservatezza** | camera, microfono | ✅ impostazioni e password cifrate sulla microSD ([ADR 0023](adr/0023-le-impostazioni-sulla-microsd-cifrate.md)); permessi nella scheda dell'app (`card`, `net`, `camera`) | blocco con PIN, interruttori di camera e microfono, permessi delle app regolabili |
| **Rete col cavo** | IP101, risponde; cavo scollegato | niente | indirizzo automatico o fisso, precedenza sul Wi-Fi |
| **Sistema** | - | niente | informazioni, riavvio, aggiornamento, ritorno alle impostazioni di partenza |
| **Sviluppo** | USB | niente | statistiche a schermo, livello del log, build server |

## Passi

Segni come nel [piano](piano.md): ✅ fatto · 🔶 in parte · ⬜ da fare · 👤 serve una prova a mano o un pezzo di hardware.

| Passo | Che cosa | Moduli | Chiuso quando |
| --- | --- | --- | --- |
| ✅ S1 | **Ogni componente un'app**: Wi-Fi, Bluetooth, Schermo, Lingua, Sistema. "Generali" sparisce | `apps/settings.suite` `rusty-ui` | si entra e si esce da ognuna col dito |
| ✅ S2 | **Schermo che si spegne da solo**: prima si abbassa, poi si spegne; un tocco lo riaccende senza premere niente | `rusty-ui::idle` `rusty-settings` `fw/system` | provato sulla scheda; da spento non ricompone nessun quadro |
| ✅ S3 | **Sistema**: informazioni e riavvio ordinato, che lascia la rete prima | `rusty-ui` `fw/system` | dopo il riavvio la scheda rientra in rete da sola |
| 🔶 S4 | **Modo verticale**: la rotazione è misurata e conviene farla fare all'hardware (ADR 0010). Manca il disegno delle pagine, da approvare con un'immagine | `rusty-ui` `fw/gfx` | tutte le pagine si usano in verticale, sotto i 16,9 ms a quadro |
| 🔶 S5 | **Data e ora**: ✅ fuso (Europa centrale, Regno Unito e Portogallo, Europa orientale, UTC) e Riprendi l'ora; da fare 12 o 24 ore, e l'ora tenuta dall'orologio della scheda quando manca la rete | `rusty-time` `fw/bsp` | senza rete, dopo un riavvio, l'ora è giusta. 👤 per tenerla a scheda staccata serve la pila a bottone |
| ⬜ S6 | **Wi-Fi e Bluetooth completi**: accendi e spegni, più reti, più dispositivi | `fw/net` `rusty-settings` | si passa da una rete all'altra senza riscrivere la password |
| 🔶 S7 | **Memoria**: i volumi, quanto sono pieni, Rimuovi e Formatta. Sulla scheda. La microSD scritta dalla scheda si apre su Windows (2026-12-15). 👤 Manca toglierla e rimetterla a pagina aperta | `fw/sd` `rusty-fs` `rusty-ui` | spazio libero giusto, confrontato col PC; si espelle senza danni |
| ⬜ S8 | **Energia**: che cosa si può fermare a schermo spento, batteria | `fw/rt` `fw/bsp` | consumo misurato prima e dopo. 👤 misuratore USB, batteria |
| ⬜ S9 | **Comandi**: controller, zone dei pollici, poi mouse e tastiera | `rusty-input` | tutto si usa senza toccare lo schermo |
| 🔶 S10 | **Riservatezza**: ✅ password cifrate, con una chiave legata al chip e senza bruciare eFuse (ADR 0023). Da fare: PIN, interruttori di camera e microfono | `rusty-settings` `fw/bsp` | una microSD letta da fuori non mostra la password |
| ⬜ S11 | **Suono, cavo, aggiornamenti, sviluppo**: ognuno col suo driver | tappe D, E, G | - |
| 🔶 S12 | Fatta e provata sulla scheda, 👤 colori da giudicare a occhio ([ADR 0012](adr/0012-la-camera-senza-cpu.md)). **Camera**: i cursori sopra l'anteprima dal vivo. Sotto serve il driver, un gradino alla volta: il sensore si accende (I2C) → le immagini arrivano (MIPI-CSI) → diventano a colori (ISP) → si rimpiccioliscono in hardware (PPA, già nella libreria) | `rusty-camera` `fw/bsp` `rusty-ui` | si muove un cursore e l'anteprima cambia, almeno 25 quadri al secondo; la camera è spenta quando la pagina è chiusa, e quando è accesa si vede |

Ordine: S1-S3 e S12 fatti; S5, S7 e S10 in parte; S4 quando il disegno verticale è approvato.

## Da sapere
- **Il nero non fa risparmiare**: è un LCD, la luce dietro è la stessa. Contano la luminosità e lo spegnimento, quindi S2.
- L'impostazione predefinita di S2 è 2 minuti.
