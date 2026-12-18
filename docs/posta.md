# La posta: che cosa fare una volta sola

Rusty-M4il legge le caselle di Google, di Microsoft e di chiunque parli IMAP. Lettere e password passano solo su
collegamenti cifrati, e il server deve dimostrare con un certificato di essere lui. Password e permessi stanno
sulla microSD, **cifrati** con una chiave legata a questo tablet ([ADR 0023](adr/0023-le-impostazioni-sulla-microsd-cifrate.md)): la scheda da sola,
in un altro apparecchio, non li rivela. Chi ha in mano tablet e scheda insieme, e sa come fare, può ancora leggerli: se perdi il tablet, ritira la
password per l'app dal tuo account.

## Gmail

1. Dal PC, su <https://myaccount.google.com/security>, attiva la **verifica in due passaggi** se non c'è già.
2. Apri <https://myaccount.google.com/apppasswords>, scrivi un nome (per esempio «Rusty») e crea la password: sono 16
   lettere, e si vedono una volta sola.
3. Sul tablet: **Ufficio → Rusty-M4il → Gmail**, l'indirizzo, poi le 16 lettere. Gli spazi non contano.

Per toglierle il permesso si cancella dalla stessa pagina. Gli account di scuola o di lavoro possono non avere questa
pagina: lo decide chi li gestisce.

## Outlook, Hotmail, Live

Microsoft non accetta più password dalle app, **nemmeno le «password per le app»** di 16 lettere: provato il 2026-12-17, il
server risponde «basic authentication is disabled». Se ne scrivi una, il tablet lo dice subito.

Serve un permesso, e il permesso si dà a un'app registrata. La registri tu, gratis, e non la vede nessun altro.

1. Su <https://outlook.live.com>, *Impostazioni → Posta → Inoltro e IMAP*: permetti ai dispositivi e alle app di usare
   **IMAP**.
2. Su <https://entra.microsoft.com>, *Registrazioni app → Nuova registrazione*. Un nome qualunque; tra i tipi di account
   scegli **solo account Microsoft personali**. Microsoft può chiedere prima di aprire un account Azure gratuito.
3. Nell'app appena fatta, *Autenticazione*: metti su **Sì** «Consenti flussi client pubblici» e salva. Non serve nessun
   segreto.
4. Nella pagina *Panoramica* c'è l'**ID applicazione (client)**: 32 cifre e lettere, a gruppi. I trattini si possono
   saltare.
5. Sul tablet: **Ufficio → Rusty-M4il → Outlook, Hotmail, Live**, l'indirizzo, poi quel numero. Compare un codice: da
   un PC o dal telefono apri l'indirizzo scritto sopra, scrivi il codice ed entra col tuo account. Il tablet se ne
   accorge da solo.

Il permesso si rinnova da sé finché si usa la posta almeno una volta ogni tre mesi. Si ritira da
<https://account.live.com/consent/Manage>.

## Gli altri

Indirizzo e password. I server si indovinano dal dominio (`imap.` e `smtp.`); se non rispondono si scrivono a mano. Quello
per spedire può avere la porta: `smtp.esempio.it:587`.

## Che cosa non fa ancora

- Allegare un file a una lettera che si scrive.
- Le immagini dentro le lettere. Quelle lontane non si scaricano apposta: dicono a chi scrive che hai aperto la lettera.
- Cercare, e le conversazioni raggruppate.
- Avvisare di posta nuova quando l'app è chiusa.
