//! Le scritte dell'app, nelle due lingue.

use rusty_pdf::Trouble;
use rusty_sdk::files::Error;

rusty_desk::words! {
    Title: "Ultimi letti", "Recently read";
    Empty: "Apri un PDF da Sfoglia: poi lo ritrovi qui.", "Open a PDF from Browse: you will find it here.";
    Opening: "Si apre…", "Opening…";
    Page: "Pagina", "Page";
    Of: "di", "of";
    Password: "Questo PDF è chiuso con una password.", "This PDF is locked with a password.";
    WrongPassword: "Non è la password giusta.", "That is not the right password.";
    Broken: "Questo PDF è rovinato, o non è un PDF.", "This PDF is damaged, or is not a PDF.";
    Unknown: "Questo PDF è cifrato in un modo che non si legge.", "This PDF is encrypted in a way that cannot be read.";
    NoPages: "Questo PDF non ha pagine.", "This PDF has no pages.";
    Big: "Questo PDF è troppo grande per la memoria: al massimo 6 MB.", "This PDF is too big for the memory: at most 6 MB.";
    NoCard: "La microSD non c'è.", "There is no microSD.";
    NotFound: "Il file non c'è più.", "The file is no longer there.";
    BadCard: "La microSD non si legge.", "The microSD cannot be read.";
}

pub fn explain(t: Trouble) -> Word {
    match t {
        Trouble::Broken => Word::Broken,
        Trouble::Locked => Word::Password,
        Trouble::Unknown => Word::Unknown,
        Trouble::Empty => Word::NoPages,
    }
}

pub fn card(e: Error) -> Word {
    match e {
        Error::Full => Word::Big,
        Error::Gone => Word::NoCard,
        Error::NotFound => Word::NotFound,
        _ => Word::BadCard,
    }
}
