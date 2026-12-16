//! Rusty-Pr3z: le presentazioni.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod easel;
mod grab;
mod page;
mod panel;
mod show;
mod view;
mod words;

use rusty_desk::{run, shell::Shell};
use rusty_sdk::App;

pub fn main(app: App) {
    easel::start();
    let shell = Shell::<page::Page>::new(&app);
    run(app, shell);
}
