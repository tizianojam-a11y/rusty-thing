//! Scrive, rilegge, sposta e cancella sulla microSD vera. Usa solo la cartella `rusty-prova`, e alla fine la toglie.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use rusty_sdk::{
    App,
    files::{self, Buffer, Error},
    log, now,
};
use trials::{FOLDER, clean, fill, write};

rusty_sdk::app!(main);

fn main(_: App) {
    if let Err(e) = files::wait(work()) {
        log!("papers: {e:?}");
        rusty_sdk::exit(1);
    }
}

async fn work() -> Result<(), Error> {
    const BIG: usize = 8;
    let t = now();
    let card = files::card().await?;
    log!("papers: scheda da {} MB, {} volumi, in {} us", card.size >> 20, card.volumes, now() - t);
    let t = now();
    let free = files::free(1).await?;
    log!("papers: liberi {} MB, contati in {} us", free >> 20, now() - t);
    clean().await?;
    files::make_folder(FOLDER).await?;

    let big = format!("{FOLDER}/grande.bin");
    let t = now();
    write(&big, BIG << 20).await?;
    let wrote = now() - t;
    let file = files::open(&big).await?;
    let (mut room, mut spent, mut wrong) = (Buffer::new(Buffer::MOST), 0, 0);
    for at in (0..BIG << 20).step_by(Buffer::MOST) {
        // Appena scritto dal processore: se la cache non si svuota prima, rovina ciò che arriva.
        room.fill(0xA5);
        let t = now();
        let (back, n) = file.read(at as u64, room).await?;
        spent += now() - t;
        room = back;
        let mut x = at as u32 | 1;
        wrong += room[..n].chunks_exact(4).filter(|w| **w != fill(&mut x)).count() + (n != Buffer::MOST) as usize;
    }
    let speed = |us: u64| (BIG as u64) * 1_024_000_000 / us.max(1);
    log!("papers: {BIG} MB scritti a {} KB/s, riletti a {} KB/s, sbagliate {wrong}", speed(wrote), speed(spent));

    // Quanto costa una richiesta da niente: la più piccola lettura, già in memoria.
    let mut small = Buffer::new(64);
    let t = now();
    for _ in 0..100 {
        small = file.read(0, small).await?.0;
    }
    log!("papers: una lettura da 64 byte {} us", (now() - t) / 100);
    drop(file);

    let t = now();
    for n in 0..50 {
        write(&format!("{FOLDER}/{n}.txt"), 100).await?;
    }
    let made = now() - t;
    let t = now();
    let list = files::list(FOLDER).await?;
    log!("papers: 50 file piccoli in {} ms, {} voci elencate in {} us", made / 1000, list.len(), now() - t);
    files::make_folder(&format!("{FOLDER}/a")).await?;
    files::make_folder(&format!("{FOLDER}/b")).await?;
    files::rename(&format!("{FOLDER}/b"), &format!("{FOLDER}/a/b")).await?;
    files::rename(&big, &format!("{FOLDER}/a/b/è qui.bin")).await?;
    let deep = files::rename(&format!("{FOLDER}/a"), &format!("{FOLDER}/a/b/a")).await;
    let moved = files::open(&format!("{FOLDER}/a/b/è qui.bin")).await?.size;
    let t = now();
    clean().await?;
    log!("papers: cancellati in {} ms", (now() - t) / 1000);
    let after = files::free(1).await?;
    if wrong > 0 || list.len() != 51 || deep != Err(Error::Refused) || moved != (BIG as u64) << 20 || after < free {
        log!("papers: non torna: {wrong} {} {deep:?} {moved} {free} {after}", list.len());
        return Err(Error::Broken);
    }
    Ok(())
}
