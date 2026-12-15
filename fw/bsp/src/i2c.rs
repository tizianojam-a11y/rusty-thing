//! L'I2C della scheda (SDA 7, SCL 8), che touch e camera si dividono.
//!
//! Chi trasmette dorme: 400 kHz sono lenti, e una lettura del touch dura mezzo millesimo.

use core::ops::{Deref, DerefMut};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, mutex::Mutex};
use esp_hal::{
    Async,
    i2c::master::{Config, I2c},
    peripherals::{GPIO7, GPIO8, I2C0},
    time::Rate,
};
use static_cell::StaticCell;

/// Si prende per una trasmissione alla volta: così nessuno fa aspettare il dito.
pub type Bus = Mutex<CriticalSectionRawMutex, Port>;

/// Si usa come l'`I2c` che contiene.
pub struct Port(I2c<'static, Async>);

// SAFETY: esp-hal non lo dichiara `Send` perché la sua interruzione resta sul core che l'ha creato. Qui
// non cambia core: lo creano e lo usano task dello stesso core (touch e camera), uno alla volta per via
// del `Mutex`. L'interruzione spegne i suoi avvisi e sveglia un task, e la sveglia vale da ogni core.
unsafe impl Send for Port {}

impl Deref for Port {
    type Target = I2c<'static, Async>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Port {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Le sue interruzioni saranno del core che chiama.
pub fn bus(i2c: I2C0<'static>, sda: GPIO7<'static>, scl: GPIO8<'static>) -> &'static Bus {
    static BUS: StaticCell<Bus> = StaticCell::new();
    let i2c = I2c::new(i2c, Config::default().with_frequency(Rate::from_khz(400))).expect("configurazione I2C rifiutata");
    BUS.init(Mutex::new(Port(i2c.with_sda(sda).with_scl(scl).into_async())))
}
