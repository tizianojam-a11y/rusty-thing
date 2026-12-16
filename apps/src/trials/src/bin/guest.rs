//! L'app installata sulla microSD dalla prova: apre il documento che le passano, e finisce.
#![no_std]
#![no_main]
extern crate alloc;

use rusty_sdk::{
    App,
    files::{self, Buffer, Error},
    log,
};

rusty_sdk::app!(main);

fn main(app: App) {
    let read = async {
        let file = files::open(app.document.ok_or(Error::NotFound)?).await?;
        let (room, n) = file.read(0, Buffer::new(64)).await?;
        Ok::<_, Error>(&room[..n] == b"ciao" && app.state.is_empty())
    };
    let read = files::wait(read);
    log!("guest: dalla microSD, documento {read:?}");
    if read != Ok(true) {
        rusty_sdk::exit(1);
    }
}
