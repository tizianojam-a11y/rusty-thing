//! Ogni scritta dell'interfaccia, in tutte le lingue, in una tabella sola.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    It,
    En,
}

impl Lang {
    pub const ALL: [Self; 2] = [Self::It, Self::En];

    /// Il nome della lingua, nella lingua stessa: chi ha sbagliato scelta lo riconosce comunque.
    pub const fn name(self) -> &'static str {
        match self {
            Self::It => "Italiano",
            Self::En => "English",
        }
    }
}

macro_rules! strings {
    ($($key:ident: $it:literal, $en:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Text { $($key),* }

        impl Text {
            pub const ALL: &[Self] = &[$(Self::$key),*];

            pub const fn get(self, lang: Lang) -> &'static str {
                match (self, lang) {
                    $((Self::$key, Lang::It) => $it, (Self::$key, Lang::En) => $en,)*
                }
            }
        }
    };
}

strings! {
    Settings: "Impostazioni", "Settings";
    Brightness: "Luminosità", "Brightness";
    Language: "Lingua", "Language";
    Wifi: "Wi-Fi", "Wi-Fi";
    Screen: "Schermo", "Display";
    Clock: "Data e ora", "Date and time";
    ZoneCentral: "Europa centrale", "Central Europe";
    ZoneWestern: "Regno Unito e Portogallo", "UK and Portugal";
    ZoneEastern: "Europa orientale", "Eastern Europe";
    ZoneUtc: "Tempo universale", "Universal time";
    ZoneNote: "L'ora legale cambia da sola.", "Summer time changes by itself.";
    SummerTime: "ora legale", "summer time";
    TimeUnknown: "Ora non ancora nota", "Time not known yet";
    TimeNeedsWifi: "Serve il Wi-Fi: l'ora la dà internet", "Needs Wi-Fi: the internet gives the time";
    TimeAsking: "Si chiede l'ora a internet...", "Asking the internet for the time...";
    TimeNoAnswer: "Internet non ha risposto: riprova", "The internet did not answer: try again";
    TimeAgain: "Riprendi l'ora", "Get the time again";
    Sound: "Suono", "Sound";
    Camera: "Camera", "Camera";
    Power: "Energia", "Power";
    Controls: "Comandi", "Controls";
    Privacy: "Riservatezza", "Privacy";
    Wired: "Rete via cavo", "Wired network";
    Developer: "Sviluppo", "Developer";
    Storage: "Memoria e SD", "Storage and SD";
    CardLooking: "Si legge...", "Reading...";
    CardMissing: "Nessuna scheda", "No card";
    CardFaulty: "Non si riesce a leggere", "Cannot be read";
    CardOut: "Ora puoi toglierla", "You can take it out";
    CardRemove: "Rimuovi", "Remove";
    CardUse: "Usa di nuovo", "Use again";
    CardEmpty: "Nessun volume", "No volumes";
    CardNote: "I file si guardano con Sfoglia, nella suite SD.", "Look at the files with Browse, in the SD suite.";
    CardHome: "Il tablet si avvia da questa scheda: lasciala dentro.", "The tablet starts from this card: leave it in.";
    CardFormat: "Formatta", "Format";
    CardFormatting: "Si formatta...", "Formatting...";
    CardUnfinished: "Non formattata", "Not formatted";
    CardKeepIn: "Non toglierla adesso.", "Do not take it out now.";
    CardFormatAgain: "Qualcosa è andato storto: va formattata di nuovo.", "Something went wrong: it has to be formatted again.";
    CardErase: "Cancellare tutta la scheda?", "Erase the whole card?";
    CardEraseAll: "Tutto ciò che contiene va perso, e non si può annullare.", "Everything on it will be lost, and this cannot be undone.";
    EraseAll: "Cancella tutto", "Erase all";
    CardInsert: "Inseriscila: si riconosce da sola.", "Insert one: it is recognized by itself.";
    CardTryAgain: "Prova a toglierla e a rimetterla.", "Try taking it out and putting it back.";
    FreeOf: "liberi di", "free of";
    FormatUnreadable: "Formato che non si legge", "This format cannot be read";
    FormatUnknown: "Formato sconosciuto", "Unknown format";
    VolumeBroken: "Contenuto rovinato", "Damaged contents";
    CameraLight: "Luce", "Light";
    Contrast: "Contrasto", "Contrast";
    ColorAmount: "Colore", "Color";
    Warmth: "Calore", "Warmth";
    Mirror: "Specchio", "Mirror";
    Restore: "Ripristina", "Reset";
    Exposure: "Posa", "Exposure";
    Gain: "Guadagno", "Gain";
    LightSeen: "Luce", "Light";
    CameraStarting: "Si accende...", "Starting...";
    CameraMissing: "La camera non risponde", "The camera does not answer";
    CameraNote: "Accesa solo qui. L'immagine resta sulla scheda.", "On only here. The image stays on the board.";
    Ready: "Pronta", "Ready";
    Fell: "Si è chiusa per un errore", "It stopped after an error";
    FlawNoCard: "Manca app.toml", "app.toml is missing";
    FlawCard: "app.toml non si legge", "app.toml cannot be read";
    FlawNoProgram: "Manca il programma", "The program is missing";
    FlawTwin: "C'è già un'app con lo stesso id", "Another app has the same id";
    ToBuild: "Da costruire", "To be built";
    NeedsDriver: "Manca il driver", "Needs a driver";
    NeedsSpeaker: "Serve la cassa", "Needs a speaker";
    NeedsBattery: "Serve la batteria", "Needs a battery";
    System: "Sistema", "System";
    ScreenOff: "Si spegne dopo", "Turns off after";
    ScreenOffNote: "Prima di spegnersi si abbassa. Un tocco lo riaccende, senza premere niente.", "It dims before turning off. A touch wakes it without pressing anything.";
    Never: "Mai", "Never";
    Processor: "Processore", "Processor";
    Memory: "Memoria", "Memory";
    Address: "Indirizzo di rete", "Network address";
    UpTime: "Acceso da", "Running for";
    AfterError: "dopo un errore", "after an error";
    Restart: "Riavvia", "Restart";
    RestartSure: "Tocca ancora per riavviare", "Tap again to restart";
    Restarting: "Riavvio…", "Restarting…";
    Open: "Apri", "Open";
    Version: "Versione", "Version";
    Contents: "Contenuto della cartella", "Folder contents";
    Suite: "Suite", "Suite";
    InSystem: "Programma del sistema", "System program";
    NotYet: "Non si può ancora avviare", "Cannot be started yet";
    Networks: "Reti disponibili", "Available networks";
    NoNetworks: "Nessuna rete trovata", "No networks found";
    Scan: "Cerca reti", "Scan";
    Scanning: "Ricerca…", "Scanning…";
    NotConnected: "Non connesso", "Not connected";
    PickOne: "Scegli una rete", "Choose a network";
    Connecting: "Connessione…", "Connecting…";
    Connected: "Connesso", "Connected";
    Failed: "Non riuscita", "Failed";
    WrongPassword: "Password errata", "Wrong password";
    NotFound: "Rete non trovata", "Network not found";
    NoAnswer: "La rete non risponde", "Network not responding";
    OtherFailure: "Errore di connessione", "Connection error";
    Disconnect: "Disconnetti", "Disconnect";
    Forget: "Dimentica", "Forget";
    Cancel: "Annulla", "Cancel";
    PasswordFor: "Password di", "Password for";
    MinLength: "Almeno 8 caratteri", "At least 8 characters";
    Connect: "Connetti", "Connect";
    Rename: "Rinomina", "Rename";
    Next: "Avanti", "Next";
    NewLine: "A capo", "Return";
    Space: "spazio", "space";
    Bluetooth: "Bluetooth", "Bluetooth";
    Nearby: "Dispositivi vicini", "Nearby devices";
    Devices: "Dispositivi", "Devices";
    Nameless: "Senza nome", "Unnamed";
    PickGamepad: "Tocca un gamepad per usarlo", "Tap a gamepad to use it";
    TurnOn: "Accendi il tuo gamepad", "Turn on your gamepad";
    PadSilent: "Il gamepad non risponde", "Gamepad not responding";
    PairingFailed: "Abbinamento non riuscito", "Pairing failed";
    Retry: "Riprova", "Retry";
    RadioSilent: "Il Bluetooth non risponde", "Bluetooth not responding";
    Keyboard: "Tastiera", "Keyboard";
    Mouse: "Mouse", "Mouse";
    Gamepad: "Gamepad", "Gamepad";
    InputDevice: "Tastiera o mouse", "Keyboard or mouse";
    Audio: "Audio", "Audio";
    Watch: "Orologio", "Watch";
    Phone: "Telefono", "Phone";
    Computer: "Computer", "Computer";
}

/// Per lingua, dal lunedì.
pub const WEEKDAYS: [[&str; 7]; Lang::ALL.len()] = [
    ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"],
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
];

pub const MONTHS: [[&str; 12]; Lang::ALL.len()] = [
    ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::{BODY, REPLACEMENT};

    #[test]
    fn every_string_exists_and_can_be_drawn() {
        for lang in Lang::ALL {
            for t in Text::ALL {
                let s = t.get(lang);
                assert!(!s.is_empty());
                assert!(s.chars().all(|c| BODY.glyph(c).at != BODY.glyph(REPLACEMENT).at), "{s:?}");
            }
        }
    }
}
