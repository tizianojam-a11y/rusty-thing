//! Rusty-W0rd: scrive documenti.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod lay;
mod page;
mod panel;
mod words;

use rusty_desk::{album, run, shell::Shell};
use rusty_sdk::App;

pub fn main(app: App) {
    album::start();
    let shell = Shell::<page::Page>::new(&app);
    run(app, shell);
}
