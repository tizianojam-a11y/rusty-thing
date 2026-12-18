//! Host tests with a fake I2C bus that records every transfer.

extern crate std;

use super::*;
use core::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};
use embedded_hal_async::i2c::{ErrorKind, ErrorType, Operation};
use std::{vec, vec::Vec};

/// Runs a future that never waits: the fake bus is always ready.
fn run<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(out) => out,
        Poll::Pending => panic!("the fake bus never waits"),
    }
}

#[derive(Default)]
struct Bus {
    /// Bytes written, one entry per transfer.
    writes: Vec<Vec<u8>>,
    id: [u8; 2],
}

impl ErrorType for Bus {
    type Error = ErrorKind;
}

impl embedded_hal_async::i2c::I2c for Bus {
    async fn transaction(
        &mut self,
        address: u8,
        operations: &mut [Operation<'_>],
    ) -> Result<(), ErrorKind> {
        assert_eq!(address, ADDRESS);
        for op in operations {
            match op {
                Operation::Write(bytes) => self.writes.push(bytes.to_vec()),
                Operation::Read(into) => into.copy_from_slice(&self.id[..into.len()]),
            }
        }
        Ok(())
    }
}

struct NoDelay(u32);

impl DelayNs for NoDelay {
    async fn delay_ns(&mut self, ns: u32) {
        self.0 += ns;
    }
}

fn bus() -> Bus {
    Bus {
        id: CHIP_ID,
        ..Default::default()
    }
}

#[test]
fn start_checks_resets_waits_and_loads() {
    let (mut i2c, mut delay, mut s) = (bus(), NoDelay(0), Ov02c10::new());
    run(s.start(&mut i2c, &mut delay)).unwrap();
    // id read (register address), reset, then the whole table
    assert_eq!(i2c.writes[0], vec![0x30, 0x0A]);
    assert_eq!(i2c.writes[1], vec![0x01, 0x03, 0x01]);
    assert_eq!(i2c.writes.len(), 2 + 226);
    assert_eq!(i2c.writes[2 + 4], vec![0x03, 0x05, 0x77]);
    assert!(delay.0 >= RESET_PAUSE_MS * 1_000_000);
    assert_eq!(s.exposure(), 0x046C);
}

#[test]
fn another_chip_is_refused() {
    let mut i2c = Bus {
        id: [0x56, 0x40],
        ..Default::default()
    };
    let err = run(Ov02c10::new().reset(&mut i2c)).unwrap_err();
    assert_eq!(err, Error::WrongChip([0x56, 0x40]));
    assert_eq!(i2c.writes.len(), 1, "nothing written after the id");
}

#[test]
fn the_table_ends_with_streaming_off() {
    assert_eq!(table::INIT.first(), Some(&(REG_STREAM, 0)));
    assert_eq!(table::INIT.last(), Some(&(REG_STREAM, 0)));
    // The table's own frame length is FRAME_LINES.
    let at = |r| table::INIT.iter().find(|(a, _)| *a == r).unwrap().1 as u16;
    assert_eq!(at(0x380E) << 8 | at(0x380F), FRAME_LINES);
}

#[test]
fn longer_exposure_grows_the_frame_first() {
    let (mut i2c, mut s) = (bus(), Ov02c10::new());
    run(s.set_exposure(&mut i2c, 2000)).unwrap();
    assert_eq!(
        i2c.writes,
        vec![vec![0x38, 0x0E, 0x07, 0xD8], vec![0x35, 0x01, 0x07, 0xD0]]
    );
    // and shrinks it after a shorter one
    i2c.writes.clear();
    run(s.set_exposure(&mut i2c, 100)).unwrap();
    assert_eq!(
        i2c.writes,
        vec![vec![0x35, 0x01, 0x00, 0x64], vec![0x38, 0x0E, 0x04, 0x8C]]
    );
    // within the normal frame, only the exposure
    i2c.writes.clear();
    run(s.set_exposure(&mut i2c, 500)).unwrap();
    assert_eq!(i2c.writes, vec![vec![0x35, 0x01, 0x01, 0xF4]]);
}

#[test]
fn exposure_and_gains_are_clamped() {
    let (mut i2c, mut s) = (bus(), Ov02c10::new());
    run(s.set_exposure(&mut i2c, u16::MAX)).unwrap();
    assert_eq!(s.exposure(), EXPOSURE_SLOW);
    run(s.set_exposure(&mut i2c, 0)).unwrap();
    assert_eq!(s.exposure(), EXPOSURE_MIN);
    i2c.writes.clear();
    run(s.set_analog_gain(&mut i2c, 0)).unwrap();
    run(s.set_analog_gain(&mut i2c, 0xFF)).unwrap();
    assert_eq!(
        i2c.writes,
        vec![vec![0x35, 0x08, 0x01, 0x00], vec![0x35, 0x08, 0x0F, 0x80]]
    );
    i2c.writes.clear();
    run(s.set_digital_gain(&mut i2c, DIGITAL_GAIN_1X)).unwrap();
    assert_eq!(i2c.writes, vec![vec![0x35, 0x0A, 0x01, 0x00, 0x00]]);
}
