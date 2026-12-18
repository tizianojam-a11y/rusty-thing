# ADR 0017: la rete delle app, i numeri a caso e la cassaforte

Data: 2026-12-16. Stato: accettata. Contratto `rusty-abi` versione 4. La cassaforte è passata sulla microSD, cifrata, con l'[ADR 0023](0023-le-impostazioni-sulla-microsd-cifrate.md).

## Decisioni

- **Prese TCP, quattro, verso un nome e una porta** (`net = yes` nella scheda dell'app). Nessuna presa in ascolto, niente UDP: a
  un'app che legge la posta non servono, e ciò che non c'è non si può usare male.
- **Tra l'app e la rete ci sono due tubi di byte per presa** (`rusty-kernel::pipe`), senza lucchetti, uno per verso. L'app sta
  nel task dello schermo, TCP in quello della rete sull'altro core: la chiamata copia e torna, e la rete non conosce mai un
  indirizzo dell'app. Per questo chiuderla in ogni momento è sempre sicuro: il sistema saluta al posto suo.
- **TLS sta nell'app**, non nel sistema (`crates/rusty-tls`): `rustls` con le operazioni di RustCrypto, tutto Rust. Un errore
  lì dentro resta chiuso nella memoria dell'app. I certificati si controllano sempre fino alle radici di Mozilla, con l'ora
  presa dalla rete; non c'è modo di saltare il controllo.
- **Numeri davvero imprevedibili** (`rusty-bsp::dice`). Il generatore del chip è vero solo se lo alimenta un rumore fisico; sul
  P4 la radio non c'è, quindi finora era prevedibile, anche per le chiavi del Bluetooth. Ora il convertitore analogico si accende
  all'avvio il tempo di raccogliere 256 bit, poi li usa ChaCha20, mescolato con il generatore.
- **La cassaforte** (`rusty-settings::vault`): 3968 byte per app negli ultimi 64 KB della flash, che nessun programma
  raggiunge. Un settore per app; il nuovo si scrive e si rilegge prima di cancellare il vecchio. Ognuna vede solo il suo.

## Conseguenze

- La cassaforte **non è cifrata**, come la password del Wi-Fi: chi ha la scheda in mano e un cavo la può leggere. Cifrare la
  flash vuol dire bruciare eFuse, e sulla scheda di sviluppo non si fa. Per la posta si usano permessi che si possono ritirare
  da lontano (password per le app di Google, permesso di Microsoft), mai la password vera dell'account.
- `rustls-rustcrypto` è una versione preliminare, senza revisione esterna: si tiene fissa e si riguarda a ogni aggiornamento.
- Le prese costano 480 KB di PSRAM, sempre. Una velocità maggiore non è lì: il limite è la ricezione della radio.
