//! Rusty-Xc3l: i fogli di calcolo.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod axis;
pub mod grid;
mod pad;
mod page;
mod panel;
mod tint;
mod typed;
mod view;
mod words;

use rusty_desk::{run, shell::Shell};
use rusty_sdk::App;

pub fn main(app: App) {
    let shell = Shell::<page::Page>::new(&app);
    run(app, shell);
}
