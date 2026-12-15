# ADR 0007: Bluetooth LE con un host nostro, in Rust

Data: 2026-12-15. Stato: accettata.

## Decisione
- Il chip radio C6 fa solo da controller: riceve comandi HCI attraverso ESP-Hosted, sullo stesso filo del Wi-Fi. Col firmware 2.3.2
  il Bluetooth è già acceso. Solo LE: niente dispositivi "classici", quindi niente casse Bluetooth.
- Tutto il resto è in `crates/rusty-hosted`, senza hardware: `hci` cerca i dispositivi e prepara il controller, `peer` si collega,
  si abbina, cifra e legge i tasti. Si prova sul PC contro un controller finto.
- Un dispositivo alla volta, e per ora solo gamepad con il formato dei controller Xbox.
- L'abbinamento si salva con le impostazioni (ADR 0006). Si cancellano anche le copie vecchie, perché contiene una chiave.

## Alternative scartate
- **trouble-host**: completo, ma vuole `embassy-time` e un proprio modo di cercare, e copre molto più di ciò che serve. Da rivedere se i
  tipi di dispositivo crescono molto.
- **NimBLE in C**: contro l'ADR 0001, quando esiste una strada in Rust.

## Limiti
- L'abbinamento è quello semplice ("legacy, just works"): chi ascolta proprio in quel momento può ricavare la chiave. Accettabile per un
  gamepad. **Prima delle tastiere serve quello a curva ellittica** (piano, tappa C, "Abbinamento sicuro").
- Mentre un dispositivo è collegato non se ne cercano altri.

## Trappole trovate sul controller Xbox, lette sul filo
- Scrive i tipi dei suoi dati per esteso (128 bit) ma con **zeri** al posto dei byte fissi dello standard.
- Finché non riceve l'identità di chi lo collega (messaggi SMP 8 e 9) risponde "ok" a tutto, continua a lampeggiare e **non manda i
  tasti**. Descritto da xpadneo, `docs/TROUBLESHOOTING.md`, "Controller Keeps Blinking After Pairing". Verificato: stesso controller,
  muto con l'abbinamento senza identità e vivo con quello nuovo, 14 secondi dopo.
- Per rivedere ogni pacchetto: `fw/system` con `--features bluetooth-trace`. Chiavi e indirizzi restano fuori.
