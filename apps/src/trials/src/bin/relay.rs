//! Prepara nella cartella delle prove un'app da installare, e il file che apre. Aperta di nuovo passa la mano a quell'app, e
//! quando riparte controlla di avere ritrovato il suo stato e rimette tutto in ordine.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use rusty_sdk::{
    App,
    files::{self, Buffer, Error},
    log,
};
use trials::{FOLDER, clean};

rusty_sdk::app!(main);

const DOCUMENT: &str = "1/rusty-prova/saluto.prova";
const CARD: &[u8] = b"id = rusty.prova.ospite\nname = Ospite\nversion = 1\nmain = bin/app\ncard = yes\nopens = prova\n";

async fn put(path: &str, data: &[u8]) -> Result<(), Error> {
    let mut draft = files::create(path, data.len() as u64).await?;
    let mut room = Buffer::new(data.len());
    room[..data.len()].copy_from_slice(data);
    draft.write(room, data.len()).await?;
    draft.save(path, None).await
}

async fn prepare() -> Result<(), Error> {
    clean().await?;
    for folder in ["", "/App", "/App/ospite.app", "/App/ospite.app/bin"] {
        files::make_folder(&format!("{FOLDER}{folder}")).await?;
    }
    put(DOCUMENT, b"ciao").await?;
    put(&format!("{FOLDER}/App/ospite.app/app.toml"), CARD).await
}

fn main(app: App) {
    if !app.state.is_empty() {
        log!("relay: ritrovato lo stato {}, pulizia {:?}", app.state == b"dov'ero", files::wait(clean()));
        return;
    }
    if let Some(name) = files::opener(DOCUMENT) {
        log!("relay: lo apre {name}, ma il file inesistente {:?}", files::opener("1/rusty-prova/saluto.altro"));
        let e = files::hand(DOCUMENT, b"dov'ero");
        log!("relay: non passa la mano, {e:?}");
        rusty_sdk::exit(1);
    }
    log!("relay: preparazione {:?}", files::wait(prepare()));
}
