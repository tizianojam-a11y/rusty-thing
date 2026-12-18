# ADR 0023: le impostazioni sulla microSD, cifrate

Data: 2026-12-16. Stato: accettata. Sostituisce l'[ADR 0006](0006-impostazioni-nella-flash.md) quando il sistema parte dalla microSD, e sposta lì anche la cassaforte dell'[ADR 0017](0017-la-rete-delle-app.md).

## Il problema

La flash non cancella più, quindi non può tenere niente che cambi. Senza un altro posto, a ogni spegnimento si perdevano Wi-Fi, gamepad e
password della posta. La microSD però si sfila e si legge su qualunque PC.

## Decisioni

- **Un file solo, `rusty-thing/memoria.bin`**, con due copie di registro e cassaforte insieme (90 KB l'una). Si scrive sempre su quella che
  non serve più: se manca la corrente a metà vale l'altra. Un numero progressivo dice qual è la più recente.
- **XChaCha20-Poly1305**, lo stesso cifrario di TLS, con un numero casuale nuovo a ogni salvataggio. Un byte cambiato e la copia non si apre.
- **La chiave viene dal chip**: i 128 bit casuali che Espressif mette negli eFuse (`OPTIONAL_UNIQUE_ID`) e il MAC. Non si brucia niente. Se
  quei bit fossero tutti zero non si salva.
- **Si scrive sui blocchi del file, senza passare dal volume**: si salva anche mentre un'app ha i suoi file aperti. Per questo il file nasce
  tutto in fila, e prima di ogni scrittura si ricontrolla che lì ci siano le nostre due sigle.
- **Le app non cambiano la cartella `rusty-thing`**, e la scheda da cui si parte non si formatta.

## Conseguenze

- La microSD da sola non rivela niente. Chi ha anche il tablet può ricavare la chiave, come prima con la flash.
- Su un altro tablet le impostazioni non si aprono: si riparte da quelle iniziali.
- Ritrovarle all'avvio costa 28 ms. Salvarle 20-500 ms, dipende da che cosa sta facendo la scheda, e nessuno aspetta.
- Se all'avvio la microSD non le dà, per quella volta non si salva niente: meglio che perdere quelle buone.
