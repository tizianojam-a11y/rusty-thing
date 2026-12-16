#![no_std]
use rusty_sdk::Picture;

/// Un colore solo.
pub struct Flat(pub u16);
impl Picture for Flat {
    fn paint(&self, rows: &mut [u16], _: usize, _: usize) {
        rows.fill(self.0);
    }
}
