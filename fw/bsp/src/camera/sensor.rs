//! The OV02C10 sensor on the board's shared I2C, through the published `ov02c10` crate.
//!
//! Every call takes the bus lock only for its own transfers, so the touch controller is never kept
//! waiting for a whole register table.

use crate::i2c::Bus;
use esp_hal::i2c::master::Error;
pub use ov02c10::{ANALOG_GAIN_MAX as ANALOG_MAX, EXPOSURE_MAX, EXPOSURE_MIN, EXPOSURE_SLOW, Ov02c10};

pub type Fault = ov02c10::Error<Error>;

/// Checks the chip id and resets it. Wait [`ov02c10::RESET_PAUSE_MS`] before [`load`].
pub async fn init(bus: &Bus, sensor: &mut Ov02c10) -> Result<(), Fault> {
    sensor.reset(&mut **bus.lock().await).await
}

/// Loads the 1288x728 RAW10 mode, one register per bus lock, as before the crate existed.
pub async fn load(bus: &Bus, sensor: &mut Ov02c10) -> Result<(), Fault> {
    for &(register, value) in ov02c10::MODE {
        ov02c10::write_register(&mut **bus.lock().await, register, value).await?;
    }
    *sensor = Ov02c10::new();
    Ok(())
}

pub async fn stream(bus: &Bus, sensor: &mut Ov02c10, on: bool) -> Result<(), Error> {
    sensor.stream(&mut **bus.lock().await, on).await
}

pub async fn set_exposure(bus: &Bus, sensor: &mut Ov02c10, lines: u16) -> Result<(), Error> {
    sensor.set_exposure(&mut **bus.lock().await, lines).await
}

pub async fn set_analog(bus: &Bus, sensor: &mut Ov02c10, gain: u8) -> Result<(), Error> {
    sensor.set_analog_gain(&mut **bus.lock().await, gain).await
}

pub async fn set_digital(bus: &Bus, sensor: &mut Ov02c10, gain: u16) -> Result<(), Error> {
    sensor.set_digital_gain(&mut **bus.lock().await, gain).await
}
