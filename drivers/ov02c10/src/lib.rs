//! Driver for the OmniVision **OV02C10**, a 2 MP image sensor with a MIPI-CSI output, controlled over
//! I2C (SCCB with 16-bit register addresses).
//!
//! The driver only talks to the sensor's registers. Receiving the image over MIPI-CSI is the job of
//! your microcontroller's camera interface. On the ESP32-P4 that is the CSI bridge plus the ISP.
//!
//! - `no_std`, no allocation, no dependencies besides [`embedded-hal-async`](embedded_hal_async).
//! - The driver does not own the bus: every call borrows it, so the sensor can share the I2C bus
//!   with other devices (a touch controller, for example) behind a mutex.
//! - One mode: **1288x728 RAW10 at 30 fps, one MIPI data lane, 24 MHz input clock**. The register
//!   table comes from Espressif's `esp_cam_sensor` (Apache-2.0).
//!
//! # Starting the sensor
//!
//! ```no_run
//! # async fn start<I: embedded_hal_async::i2c::I2c, D: embedded_hal_async::delay::DelayNs>(i2c: &mut I, delay: &mut D)
//! #     -> Result<(), ov02c10::Error<I::Error>> {
//! use ov02c10::Ov02c10;
//!
//! let mut sensor = Ov02c10::new();
//! sensor.start(i2c, delay).await?; // check the chip id, reset, load the mode
//! sensor.stream(i2c, true).await?; // frames start flowing on MIPI-CSI
//! sensor.set_exposure(i2c, 600).await?; // lines, takes effect from the next frame
//! sensor.set_analog_gain(i2c, 2 * ov02c10::ANALOG_GAIN_1X).await?;
//! # Ok(()) }
//! ```

#![no_std]

mod table;

use embedded_hal_async::{delay::DelayNs, i2c::I2c};

/// 7-bit I2C address.
pub const ADDRESS: u8 = 0x36;
/// What the chip id registers (0x300A, 0x300B) read.
pub const CHIP_ID: [u8; 2] = [0x56, 0x02];

/// Width of the frame in pixels.
pub const WIDTH: u16 = 1288;
/// Height of the frame in pixels.
pub const HEIGHT: u16 = 728;
/// Lines in a frame including blanking (VTS), as set by the mode table: 1164 lines at 30 fps.
pub const FRAME_LINES: u16 = 0x048C;
/// The exposure must leave this many lines of the frame free.
pub const EXPOSURE_MARGIN: u16 = 8;
/// Shortest exposure, in lines.
pub const EXPOSURE_MIN: u16 = 4;
/// Longest exposure that keeps 30 fps.
pub const EXPOSURE_MAX: u16 = FRAME_LINES - EXPOSURE_MARGIN;
/// Longest exposure this driver allows: the frame grows up to twice its length, so 15 fps.
pub const EXPOSURE_SLOW: u16 = 2 * FRAME_LINES - EXPOSURE_MARGIN;
/// Analog gain is in sixteenths: this is 1x.
pub const ANALOG_GAIN_1X: u8 = 0x10;
/// Highest analog gain, 15.5x.
pub const ANALOG_GAIN_MAX: u8 = 0xF8;
/// Digital gain is in 1/1024: this is 1x.
pub const DIGITAL_GAIN_1X: u16 = 0x400;
/// Highest digital gain, almost 16x.
pub const DIGITAL_GAIN_MAX: u16 = 0x3FFF;

const REG_SOFTWARE_RESET: u16 = 0x0103;
const REG_STREAM: u16 = 0x0100;
const REG_CHIP_ID: u16 = 0x300A;
const REG_FRAME_LINES: u16 = 0x380E;
const REG_EXPOSURE: u16 = 0x3501;
const REG_ANALOG_GAIN: u16 = 0x3508;
const REG_DIGITAL_GAIN: u16 = 0x350A;

/// The mode table that [`Ov02c10::load`] writes, as (register, value) pairs. Useful on a shared
/// bus, to write it one register per bus lock with [`write_register`], then start again from
/// [`Ov02c10::new`].
pub const MODE: &[(u16, u8)] = &table::INIT;

/// Pause after the software reset before the sensor accepts the mode table. Espressif's driver
/// waits 5 ms; 10 ms leaves a margin.
pub const RESET_PAUSE_MS: u32 = 10;

/// What can go wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error<E> {
    /// The I2C transfer failed.
    I2c(E),
    /// Another chip answered at the sensor's address: these are its id registers.
    WrongChip([u8; 2]),
}

impl<E> From<E> for Error<E> {
    fn from(e: E) -> Self {
        Self::I2c(e)
    }
}

/// The sensor. It keeps the current exposure, so that the frame length can be changed in the
/// right order; it does not keep the I2C bus.
#[derive(Debug, Clone)]
pub struct Ov02c10 {
    exposure: u16,
}

impl Default for Ov02c10 {
    fn default() -> Self {
        Self::new()
    }
}

impl Ov02c10 {
    /// A sensor in the state the mode table leaves it in.
    pub const fn new() -> Self {
        // The table writes 0x046C to the exposure registers.
        Self { exposure: 0x046C }
    }

    /// The exposure last set, in lines.
    pub const fn exposure(&self) -> u16 {
        self.exposure
    }

    /// Checks the chip id, resets the sensor, waits, and loads the 1288x728 RAW10 mode. The
    /// sensor is left with streaming off: call [`Ov02c10::stream`] next.
    pub async fn start<I: I2c, D: DelayNs>(
        &mut self,
        i2c: &mut I,
        delay: &mut D,
    ) -> Result<(), Error<I::Error>> {
        self.reset(i2c).await?;
        delay.delay_ms(RESET_PAUSE_MS).await;
        self.load(i2c).await
    }

    /// Checks the chip id and sends the software reset. Wait [`RESET_PAUSE_MS`] before
    /// [`Ov02c10::load`]. Split from [`Ov02c10::start`] for callers that cannot lend a delay.
    pub async fn reset<I: I2c>(&mut self, i2c: &mut I) -> Result<(), Error<I::Error>> {
        let id = self.chip_id(i2c).await?;
        if id != CHIP_ID {
            return Err(Error::WrongChip(id));
        }
        write(i2c, REG_SOFTWARE_RESET, [1]).await?;
        Ok(())
    }

    /// Reads the two chip id registers.
    pub async fn chip_id<I: I2c>(&mut self, i2c: &mut I) -> Result<[u8; 2], I::Error> {
        let mut id = [0; 2];
        i2c.write_read(ADDRESS, &REG_CHIP_ID.to_be_bytes(), &mut id)
            .await?;
        Ok(id)
    }

    /// Loads the mode table: 226 register writes.
    pub async fn load<I: I2c>(&mut self, i2c: &mut I) -> Result<(), Error<I::Error>> {
        for (register, value) in table::INIT {
            write(i2c, register, [value]).await?;
        }
        *self = Self::new();
        Ok(())
    }

    /// Starts or stops the frames on MIPI-CSI.
    pub async fn stream<I: I2c>(&mut self, i2c: &mut I, on: bool) -> Result<(), I::Error> {
        write(i2c, REG_STREAM, [on as u8]).await
    }

    /// Sets the exposure in lines, clamped to [`EXPOSURE_MIN`]..=[`EXPOSURE_SLOW`]. It takes
    /// effect from the next frame. Beyond [`EXPOSURE_MAX`] the frame gets longer, and the frame
    /// rate drops towards 15 fps.
    ///
    /// The exposure must always fit in the frame, so the frame is lengthened before a longer
    /// exposure and shortened after a shorter one.
    pub async fn set_exposure<I: I2c>(&mut self, i2c: &mut I, lines: u16) -> Result<(), I::Error> {
        let lines = lines.clamp(EXPOSURE_MIN, EXPOSURE_SLOW);
        let frame = |exposure: u16| FRAME_LINES.max(exposure + EXPOSURE_MARGIN);
        let (long, was) = (frame(lines), frame(self.exposure));
        if long > was {
            write(i2c, REG_FRAME_LINES, long.to_be_bytes()).await?;
        }
        write(i2c, REG_EXPOSURE, lines.to_be_bytes()).await?;
        if long < was {
            write(i2c, REG_FRAME_LINES, long.to_be_bytes()).await?;
        }
        self.exposure = lines;
        Ok(())
    }

    /// Sets the analog gain in sixteenths ([`ANALOG_GAIN_1X`] is 1x), clamped to
    /// [`ANALOG_GAIN_1X`]..=[`ANALOG_GAIN_MAX`].
    pub async fn set_analog_gain<I: I2c>(&mut self, i2c: &mut I, gain: u8) -> Result<(), I::Error> {
        let value = (gain.clamp(ANALOG_GAIN_1X, ANALOG_GAIN_MAX) as u16) << 4;
        write(i2c, REG_ANALOG_GAIN, value.to_be_bytes()).await
    }

    /// Sets the digital gain in 1/1024 ([`DIGITAL_GAIN_1X`] is 1x), clamped to
    /// [`DIGITAL_GAIN_1X`]..=[`DIGITAL_GAIN_MAX`]. The value spans registers 0x350A to 0x350C,
    /// shifted left by 6 bits.
    pub async fn set_digital_gain<I: I2c>(
        &mut self,
        i2c: &mut I,
        gain: u16,
    ) -> Result<(), I::Error> {
        let [_, a, b, c] =
            ((gain.clamp(DIGITAL_GAIN_1X, DIGITAL_GAIN_MAX) as u32) << 6).to_be_bytes();
        write(i2c, REG_DIGITAL_GAIN, [a, b, c]).await
    }
}

/// Writes one 8-bit register.
pub async fn write_register<I: I2c>(i2c: &mut I, register: u16, value: u8) -> Result<(), I::Error> {
    write(i2c, register, [value]).await
}

/// Writes `N` bytes starting at a 16-bit register address, in one transfer.
async fn write<I: I2c, const N: usize>(
    i2c: &mut I,
    register: u16,
    data: [u8; N],
) -> Result<(), I::Error> {
    let mut out = [0; 6];
    out[..2].copy_from_slice(&register.to_be_bytes());
    out[2..2 + N].copy_from_slice(&data);
    i2c.write(ADDRESS, &out[..2 + N]).await
}

#[cfg(test)]
mod tests;
