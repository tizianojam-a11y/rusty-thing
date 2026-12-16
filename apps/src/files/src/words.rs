//! Le scritte dell'app, nelle due lingue.

use rusty_sdk::files::Error;
use rusty_ui::strings::Lang;

macro_rules! words {
    ($($key:ident: $it:literal, $en:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Word { $($key),* }

        impl Word {
            #[cfg(test)]
            pub const ALL: &[Self] = &[$(Self::$key),*];

            pub const fn get(self, lang: Lang) -> &'static str {
                match (self, lang) {
                    $((Self::$key, Lang::It) => $it, (Self::$key, Lang::En) => $en,)*
                }
            }
        }
    };
}

words! {
    Card: "microSD", "microSD";
    Volume: "Volume", "Volume";
    Looking: "Si legge…", "Reading…";
    Missing: "Nessuna scheda", "No card";
    Insert: "Inseriscila: si riconosce da sola.", "Insert one: it is recognized by itself.";
    Empty: "Cartella vuota", "Empty folder";
    One: "elemento", "item";
    Many: "elementi", "items";
    HiddenOne: "nascosto", "hidden";
    Hidden: "nascosti", "hidden";
    Free: "liberi", "free";
    Hint: "Tieni premuto un file per copiarlo, spostarlo, rinominarlo o eliminarlo.", "Press and hold a file to copy, move, rename or delete it.";
    Folder: "Cartella", "Folder";
    OpenWith: "Apri con", "Open with";
    NoApp: "Nessuna app lo apre, per ora.", "No app opens it yet.";
    Copy: "Copia", "Copy";
    Move: "Sposta", "Move";
    Rename: "Rinomina", "Rename";
    Erase: "Elimina", "Delete";
    Cancel: "Annulla", "Cancel";
    Stop: "Ferma", "Stop";
    PutHere: "Metti qui", "Put here";
    ToCopy: "Da copiare", "To copy";
    ToMove: "Da spostare", "To move";
    Where: "Apri la cartella di destinazione.", "Open the destination folder.";
    EraseFile: "Eliminare questo file?", "Delete this file?";
    EraseFolder: "Eliminare questa cartella?", "Delete this folder?";
    Forever: "Non si può annullare.", "This cannot be undone.";
    ForeverAll: "Va perso anche tutto ciò che contiene. Non si può annullare.", "Everything inside it will be lost too. This cannot be undone.";
    Copying: "Si copia…", "Copying…";
    Moving: "Si sposta…", "Moving…";
    Erasing: "Si elimina…", "Deleting…";
    NewName: "Nuovo nome", "New name";
    Failed: "Non è riuscito", "It did not work";
    NotFound: "Non c'è più.", "It is no longer there.";
    Exists: "C'è già qualcosa con questo nome.", "Something already has this name.";
    Full: "Non c'è abbastanza spazio.", "There is not enough space.";
    ReadOnly: "Questo volume si può solo leggere.", "This volume can only be read.";
    Name: "Questo nome non va bene.", "This name cannot be used.";
    Refused: "È protetto.", "It is protected.";
    Broken: "Il contenuto della scheda è rovinato.", "The contents of the card are damaged.";
    Format: "È in un formato che non si legge.", "Its format cannot be read.";
    Device: "La scheda non risponde.", "The card does not answer.";
}

/// Che cosa dire di un errore.
pub fn explain(e: Error) -> Word {
    match e {
        Error::NotFound => Word::NotFound,
        Error::Exists => Word::Exists,
        Error::Full => Word::Full,
        Error::ReadOnly => Word::ReadOnly,
        Error::Name => Word::Name,
        Error::Refused => Word::Refused,
        Error::Broken => Word::Broken,
        Error::Format => Word::Format,
        _ => Word::Device,
    }
}
