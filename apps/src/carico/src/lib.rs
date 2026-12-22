//! Mette nella radice della microSD i file scelti sul PC, che stanno dentro al programma, e toglie le cartelle delle prove.
//!
//! Non c'è ancora un modo per passare file dal PC alla microSD (`docs/piano.md`, B5): `tools/sdload.py` li copia qui,
//! compila un sistema che apre questa app una volta all'avvio, e lo installa. Poi si reinstalla il sistema normale.
#![no_std]
extern crate alloc;

mod files;

use alloc::{format, string::String, vec::Vec};
use rusty_sdk::{
    App, Picture,
    files::{self as card, Buffer, Error},
    log,
};

/// Le cartelle che hanno lasciato le prove sulla scheda.
const OLD: &[&str] = &["1/rusty-prova", "1/tanti"];
/// I file che hanno lasciato nella radice le prove della microSD (`fw/system/src/storage.rs`).
const OLD_FILES: &[&str] = &["1/grande.bin", "1/diario è lungo.txt", "1/spostato.txt"];
/// Cartelle che forse sono dell'utente: se ne dice solo che cosa c'è dentro.
const LOOK: &[&str] = &["1/Documenti", "1/Posta"];

struct Flat(u16);
impl Picture for Flat {
    fn paint(&self, rows: &mut [u16], _: usize, _: usize) {
        rows.fill(self.0);
    }
}

async fn show_root(when: &str) {
    match card::list("1").await {
        Ok(all) => {
            let names: Vec<String> = all.iter().map(|e| if e.folder { format!("{}/", e.name) } else { format!("{} ({} KB)", e.name, e.size / 1024) }).collect();
            log!("carico: radice {when}: {}", names.join(", "));
        }
        Err(e) => log!("carico: radice {when}, {e:?}"),
    }
}

/// Toglie una cartella con tutto ciò che c'è dentro.
async fn erase(path: &str) -> Result<usize, Error> {
    let mut gone = 0;
    // Prima si scende, poi si cancella dal fondo: una cartella si toglie solo vuota.
    let mut todo = alloc::vec![String::from(path)];
    let mut folders = Vec::new();
    while let Some(dir) = todo.pop() {
        for e in card::list(&dir).await? {
            let inner = format!("{dir}/{}", e.name);
            if e.folder {
                todo.push(inner);
            } else {
                card::remove(&inner).await?;
                gone += 1;
            }
        }
        folders.push(dir);
    }
    for dir in folders.iter().rev() {
        card::remove(dir).await?;
    }
    Ok(gone)
}

async fn put(path: &str, data: &[u8]) -> Result<(), Error> {
    let mut draft = card::create(path, data.len() as u64).await?;
    let mut room = Buffer::new(Buffer::MOST);
    for piece in data.chunks(Buffer::MOST) {
        room[..piece.len()].copy_from_slice(piece);
        room = draft.write(room, piece.len()).await?;
    }
    draft.replace(path).await
}

/// Quanto costa scrivere sulla microSD, a pezzi come quelli della camera. Solo con `BANCO` nell'ambiente alla compilazione:
/// allora l'app fa solo questo, in `1/rusty-prova`, e poi la toglie. Un file da 8 MB per modo.
async fn bench() -> Result<(), Error> {
    const FOLDER: &str = "1/rusty-prova";
    const TOTAL: usize = 8 << 20;
    // Prima che parta il banco il Wi-Fi ha tempo di collegarsi: si misura con la radio accesa, come quando si registra.
    rusty_sdk::wait_until(rusty_sdk::now() + 40_000_000);
    log!("banco: comincio, a Wi-Fi collegato");
    let _ = erase(FOLDER).await;
    card::make_folder(FOLDER).await?;
    // (nome, pezzo del quadro, pezzo del suono dopo ogni quadro, 0 se niente)
    let ways: [(&str, usize, usize); 6] = [
        ("quadri da 200 KB a misura di blocco", 200 << 10, 0),
        ("256 KB", 256 << 10, 0),
        ("64 KB", 64 << 10, 0),
        ("256 KB, di nuovo", 256 << 10, 0),
        ("quadri da 200 KB e 2 byte", (200 << 10) + 2, 0),
        ("quadri da 200 KB e 2 byte, e suono da 8 KB e 8 byte", (200 << 10) + 2, (8 << 10) + 8),
    ];
    let mut frame = Buffer::new(Buffer::MOST);
    let mut sound = Buffer::new(16 << 10);
    let mut x = 1u32;
    frame.chunks_exact_mut(4).for_each(|w| w.copy_from_slice(&{ (x ^= x << 13, x ^= x >> 17, x ^= x << 5); x }.to_le_bytes()));
    for (i, (name, piece, extra)) in ways.into_iter().enumerate() {
        let path = format!("{FOLDER}/{i}.bin");
        let mut draft = card::create("1", 0).await?;
        let (t, mut done, mut writes, mut worst) = (rusty_sdk::now(), 0, 0u32, 0);
        while done < TOTAL {
            let a = rusty_sdk::now();
            frame = draft.write(frame, piece).await?;
            if extra > 0 {
                sound = draft.write(sound, extra).await?;
                writes += 1;
            }
            worst = worst.max(rusty_sdk::now() - a);
            (done, writes) = (done + piece + extra, writes + 1);
        }
        let us = rusty_sdk::now() - t;
        draft.save(&path, None).await?;
        log!("banco: {name}: {} KB in {} ms, {} KB/s; {writes} scritture, un quadro al più in {} ms", done >> 10, us / 1000, done as u64 * 1_000_000 / us.max(1) / 1024, worst / 1000);
    }
    let n = erase(FOLDER).await?;
    log!("banco: finito, tolti {n} file");
    Ok(())
}

pub fn main(mut app: App) {
    let h = app.screen.size().1;
    app.screen.draw(&Flat(0x18E3), 0..h / rusty_sdk::BAND);
    app.screen.show();
    if option_env!("BANCO").is_some() {
        if let Err(e) = card::wait(bench()) {
            log!("banco: {e:?}");
        }
        return;
    }
    card::wait(async {
        show_root("prima").await;
        for old in OLD {
            match erase(old).await {
                Ok(n) => log!("carico: tolta {old}, {n} file"),
                Err(Error::NotFound) => log!("carico: {old} non c'era"),
                Err(e) => log!("carico: {old}, {e:?}"),
            }
        }
        for old in OLD_FILES {
            match card::remove(old).await {
                Ok(()) => log!("carico: tolto {old}"),
                Err(e) => log!("carico: {old}, {e:?}"),
            }
        }
        for folder in LOOK {
            match card::list(folder).await {
                Ok(all) => {
                    let names: Vec<String> = all.iter().map(|e| format!("{}{} ({} KB)", e.name, if e.folder { "/" } else { "" }, e.size / 1024)).collect();
                    log!("carico: {folder}: {}", names.join(", "));
                }
                Err(e) => log!("carico: {folder}, {e:?}"),
            }
        }
        let t = rusty_sdk::now();
        let mut bytes = 0;
        for (name, data) in files::FILES {
            match put(&format!("1/{name}"), data).await {
                Ok(()) => {
                    bytes += data.len();
                    log!("carico: {name}, {} KB", data.len() / 1024);
                }
                Err(e) => log!("carico: {name}, {e:?}"),
            }
        }
        log!("carico: {} file, {} KB in {} ms", files::FILES.len(), bytes / 1024, (rusty_sdk::now() - t) / 1000);
        show_root("dopo").await;
        log!("carico: finito");
    });
}
