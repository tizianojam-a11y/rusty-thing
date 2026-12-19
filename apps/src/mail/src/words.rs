//! Le scritte dell'app, nelle due lingue, e le date.

use crate::courier::{Trouble, Why};
use alloc::{format, string::String};
use rusty_mail::{Error, imap::Use};
use rusty_sdk::files;
use rusty_time::DateTime;
use rusty_ui::strings::Lang;

rusty_desk::words! {
    Inbox: "In arrivo", "Inbox";
    Sent: "Spedite", "Sent";
    Drafts: "Bozze", "Drafts";
    Archive: "Archivio", "Archive";
    Junk: "Indesiderata", "Junk";
    Trash: "Cestino", "Trash";
    Entering: "Si entra nella casella…", "Opening your mailbox…";
    Reading: "Si legge…", "Reading…";
    Empty: "Nessuna lettera", "No mail";
    Again: "Riprova", "Try again";
    Write: "Scrivi", "Write";
    Reply: "Rispondi", "Reply";
    ReplyAll: "A tutti", "Reply all";
    Forward: "Inoltra", "Forward";
    Unread: "Da leggere", "Unread";
    Delete: "Elimina", "Delete";
    To: "A", "To";
    Subject: "Oggetto", "Subject";
    NoSubject: "(senza oggetto)", "(no subject)";
    NoText: "Questa lettera non ha testo.", "This message has no text.";
    NewLetter: "Nuova lettera", "New message";
    Send: "Spedisci", "Send";
    Sending: "Si spedisce…", "Sending…";
    Finish: "Fatto", "Done";
    Forward2: "Avanti", "Next";
    Discard: "Buttare questa lettera?", "Discard this message?";
    DiscardYes: "Buttala", "Discard";
    DiscardNo: "Continua", "Keep writing";
    Cancel: "Annulla", "Cancel";
    ToWhom: "Scrivi a chi va.", "Say who it is for.";
    Saved: "Salvato sulla microSD, in Posta", "Saved on the microSD, in Posta";
    OpenWith: "Apri con", "Open with";
    LinkGoes: "Porta qui. Un browser non c'è ancora.", "It leads here. There is no browser yet.";
    Wrote: "ha scritto", "wrote";
    Forwarded: "Lettera inoltrata", "Forwarded message";
    Accounts: "Le tue caselle", "Your mailboxes";
    Add: "Aggiungi", "Add";
    Forget: "Togliere questa casella dal tablet?", "Remove this mailbox from the tablet?";
    ForgetYes: "Toglila", "Remove";
    ForgetNote: "Le lettere restano sul server.", "Your mail stays on the server.";
    Whose: "Chi ti dà la posta?", "Who is your mail with?";
    Other: "Un altro", "Someone else";
    Address: "Il tuo indirizzo", "Your address";
    AddressHelp: "Quello con cui ti scrivono.", "The one people write to.";
    AppPassword: "Password per le app", "App password";
    GoogleHelp: "Non è quella di Google. Sono 16 lettere che crei dal PC su myaccount.google.com/apppasswords, con la verifica in due passaggi attiva. Puoi ritirarla quando vuoi.", "Not your Google password. It is 16 letters you create on a PC at myaccount.google.com/apppasswords, with 2-Step Verification on. You can revoke it at any time.";
    Password: "Password", "Password";
    PasswordHelp: "Se il tuo gestore offre una password per le app, usa quella. Resta nella memoria del tablet.", "If your provider offers app passwords, use one. It stays in the memory of the tablet.";
    Client: "ID dell'app", "Application ID";
    ClientHelp: "Microsoft non accetta più password, nemmeno quelle per le app. Serve un'app registrata da te su entra.microsoft.com: copia qui il suo «ID applicazione (client)», 32 cifre e lettere (i trattini si possono saltare). I passi sono in docs/posta.md.", "Microsoft no longer accepts passwords, not even app passwords. Register an app at entra.microsoft.com and copy its “Application (client) ID” here: 32 digits and letters (dashes are optional). The steps are in docs/posta.md.";
    Code: "Dai il permesso a Microsoft", "Give Microsoft your permission";
    CodeHelp: "Da un PC o dal telefono apri l'indirizzo qui sotto, scrivi questo codice ed entra col tuo account.", "On a PC or a phone open the address below, type this code and sign in with your account.";
    Waiting: "Il tablet se ne accorge da solo.", "The tablet will notice by itself.";
    Asking: "Si chiede a Microsoft…", "Asking Microsoft…";
    ReadServer: "Il server per ricevere", "Incoming mail server";
    SendServer: "Il server per spedire", "Outgoing mail server";
    ServerHelp: "Lo dice il tuo gestore, di solito nella pagina «configura un programma di posta».", "Your provider lists it, usually under “set up a mail program”.";
    BadAddress: "Questo indirizzo non può essere giusto.", "This address cannot be right.";
    BadClient: "Sembra un ID dell'app, ma non torna: sono esattamente 32 cifre e lettere da 0 a f.", "This looks like an Application ID, but it is not right: exactly 32 digits and letters from 0 to f.";
    NoAppPassword: "Questa sembra una password per le app: Microsoft non le accetta più («basic authentication is disabled»). Serve l'«ID applicazione (client)» da entra.microsoft.com.", "This looks like an app password: Microsoft no longer accepts them (“basic authentication is disabled”). You need the “Application (client) ID” from entra.microsoft.com.";
    Offline: "Il tablet non è collegato a internet.", "The tablet is not connected to the internet.";
    NoServer: "Il server non risponde.", "The server does not answer.";
    Unsafe: "Il server non dimostra di essere lui: non gli si dà la password.", "The server cannot prove who it is: it will not get your password.";
    NoClock: "Il tablet non sa ancora che ore sono. Riprova tra poco.", "The tablet does not know the time yet. Try again shortly.";
    Lost: "Il collegamento si è interrotto.", "The connection was lost.";
    Silent: "il server non risponde più", "the server stopped answering";
    Closed: "ha chiuso il server", "the server closed it";
    Dropped: "è caduta la rete", "the network dropped";
    Garbled: "i dati arrivano rovinati", "the data arrives damaged";
    Refused: "Non ti fa entrare", "It will not let you in";
    Said: "Il server ha detto di no", "The server said no";
    Strange: "Il server ha risposto qualcosa che non si capisce.", "The server answered something that makes no sense.";
    Big: "È troppo grande per portarlo qui.", "It is too large to bring here.";
    Late: "Il codice è scaduto.", "The code has expired.";
    NoCard: "Serve una microSD per salvarlo.", "You need a microSD to save it.";
    FullCard: "Sulla microSD non c'è posto.", "There is no room on the microSD.";
    BadCard: "Non si riesce a scrivere sulla microSD.", "The microSD cannot be written.";
    Full: "Non c'è più posto per altre caselle.", "There is no room for more mailboxes.";
}

/// Che cosa dire di un guaio.
pub fn explain(t: &Trouble, lang: Lang) -> String {
    let word = match t {
        Trouble::Offline => Word::Offline,
        Trouble::Server => Word::NoServer,
        Trouble::Unsafe => Word::Unsafe,
        Trouble::NoClock => Word::NoClock,
        Trouble::Big => Word::Big,
        Trouble::Late => Word::Late,
        Trouble::Mail(Error::Lost) => Word::Lost,
        Trouble::Cut(cut) => {
            let why = match cut.why {
                Why::Silent => Word::Silent,
                Why::Closed => Word::Closed,
                Why::Dropped => Word::Dropped,
                Why::Garbled => Word::Garbled,
            };
            return format!("{} ({}, {})", Word::Lost.get(lang).trim_end_matches('.'), cut.at, why.get(lang));
        }
        Trouble::Mail(Error::Strange) => Word::Strange,
        Trouble::Mail(Error::Access(why)) => return because(Word::Refused, why, lang),
        Trouble::Mail(Error::Server(why)) => return because(Word::Said, why, lang),
        Trouble::Mail(Error::Address(a)) => return format!("{} ({a})", Word::BadAddress.get(lang)),
        Trouble::Card(files::Error::Gone | files::Error::NotFound) => Word::NoCard,
        Trouble::Card(files::Error::Full) => Word::FullCard,
        Trouble::Card(_) => Word::BadCard,
    };
    word.get(lang).into()
}

/// Le parole del server aiutano chi sa leggerle, ma non devono riempire lo schermo.
fn because(word: Word, why: &str, lang: Lang) -> String {
    if why.is_empty() {
        return format!("{}.", word.get(lang));
    }
    let short: String = why.chars().take(160).collect();
    format!("{}: {short}", word.get(lang))
}

pub fn folder(role: Use) -> Option<Word> {
    Some(match role {
        Use::Inbox => Word::Inbox,
        Use::Sent => Word::Sent,
        Use::Drafts => Word::Drafts,
        Use::Archive => Word::Archive,
        Use::Junk => Word::Junk,
        Use::Trash => Word::Trash,
        Use::Other => return None,
    })
}

const MONTHS: [[&str; 12]; 2] = [
    ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
];

fn month(d: &DateTime, lang: Lang) -> &'static str {
    MONTHS[(lang.words() == Lang::En) as usize][d.month as usize - 1]
}

/// Per un elenco: l'ora se è di oggi, il giorno se è di quest'anno. `at` in secondi, `now` in microsecondi.
pub fn brief(at: i64, now: Option<i64>, lang: Lang) -> String {
    if at <= 0 {
        return String::new();
    }
    let d = rusty_time::Zone::from_number(rusty_sdk::zone()).local(at.saturating_mul(1_000_000));
    let n = rusty_time::Zone::from_number(rusty_sdk::zone()).local(now.unwrap_or(0));
    let m = &month(&d, lang)[..3];
    match () {
        () if (d.year, d.month, d.day) == (n.year, n.month, n.day) => format!("{}:{:02}", d.hour, d.minute),
        () if d.year == n.year && lang.words() == Lang::En => format!("{m} {}", d.day),
        () if d.year == n.year => format!("{} {m}", d.day),
        () => format!("{}/{}/{}", d.day, d.month, d.year),
    }
}

pub fn full(at: i64, lang: Lang) -> String {
    if at <= 0 {
        return String::new();
    }
    let d = rusty_time::Zone::from_number(rusty_sdk::zone()).local(at.saturating_mul(1_000_000));
    let m = month(&d, lang);
    match lang.words() {
        Lang::It => format!("{} {m} {}, {}:{:02}", d.day, d.year, d.hour, d.minute),
        _ => format!("{m} {}, {}, {}:{:02}", d.day, d.year, d.hour, d.minute),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_short_when_they_can() {
        let at = 1_797_411_600; // 16 dicembre 2026, 10:00 in Italia
        let now = |days: i64| Some((at + days * 86_400) * 1_000_000);
        assert_eq!(brief(at, now(0), Lang::It), "10:00");
        assert_eq!(brief(at, now(1), Lang::It), "16 dic");
        assert_eq!(brief(at, now(1), Lang::En), "Dec 16");
        assert_eq!(brief(at, now(60), Lang::It), "16/12/2026");
        assert_eq!(brief(at, None, Lang::It), "16/12/2026");
        assert_eq!(full(at, Lang::It), "16 dicembre 2026, 10:00");
    }
}
