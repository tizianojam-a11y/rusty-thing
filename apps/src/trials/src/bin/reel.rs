//! La proiezione: passa all'app Video, o a Foto, un file alla volta tra quelli di `rusty-prova/Film`, come fa Sfoglia quando
//! si tocca "Apri". Quando l'app finisce, `reel` riparte col suo stato e passa il prossimo. I file ce li mette lui, compilato
//! con `REEL=cartella` (`build.rs`); con `REEL=-` li toglie. Lo apre il firmware con `film-test`.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::{format, string::String};
use rusty_sdk::{
    App,
    files::{self, Buffer, Error},
    log, now,
};
use trials::FOLDER;

rusty_sdk::app!(main);

include!(concat!(env!("OUT_DIR"), "/reel.rs"));

async fn put(path: &str, data: &[u8]) -> Result<(), Error> {
    let mut draft = files::create(path, data.len() as u64).await?;
    for piece in data.chunks(Buffer::MOST) {
        let mut room = Buffer::new(piece.len());
        room[..piece.len()].copy_from_slice(piece);
        draft.write(room, piece.len()).await?;
    }
    draft.save(path, None).await
}

async fn fill(folder: &str) -> Result<(), Error> {
    let _ = files::make_folder(FOLDER).await;
    let _ = files::make_folder(folder).await;
    for (name, data) in FILES {
        let (path, from) = (format!("{folder}/{name}"), now());
        let _ = files::remove(&path).await;
        put(&path, data).await?;
        log!("reel: {name}, {} KB in {} ms", data.len() / 1024, (now() - from) / 1000);
    }
    Ok(())
}

fn main(app: App) {
    let folder = format!("{FOLDER}/Film");
    if !FILES.is_empty() {
        return log!("reel: messi, {:?}", files::wait(fill(&folder)));
    }
    let mut all: alloc::vec::Vec<String> = files::wait(files::list(&folder)).unwrap_or_default().into_iter().map(|e| e.name).collect();
    all.sort();
    if CLEAN {
        for name in &all {
            let _ = files::wait(files::remove(&format!("{folder}/{name}")));
        }
        return log!("reel: tolti {} file, {:?}", all.len(), files::wait(files::remove(&folder)));
    }
    let turn = app.state.first().copied().unwrap_or(0);
    let Some(name) = all.get(turn as usize / 2) else { return log!("reel: finito, {} file", all.len()) };
    log!("reel: passa {name}");
    log!("reel: non passa la mano, {:?}", files::hand(&format!("{folder}/{name}"), &[turn + 1]));
}
