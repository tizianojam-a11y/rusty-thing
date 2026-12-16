//! Legge e scrive senza fermarsi mai, finché qualcuno non la chiude: la richiesta in corso non deve fare danni.
#![no_std]
#![no_main]
extern crate alloc;

use rusty_sdk::{App, files, log};
use trials::{FOLDER, write};

rusty_sdk::app!(main);

fn main(_: App) {
    let _ = files::wait(files::make_folder(FOLDER));
    loop {
        if let Err(e) = files::wait(write(&alloc::format!("{FOLDER}/resto.bin"), 16 << 20)) {
            log!("reader: {e:?}");
        }
    }
}
