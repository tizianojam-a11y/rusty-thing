//! Luminosità dello schermo: PWM a 20 kHz su GPIO23.
//!
//! La frequenza è quella del firmware di fabbrica (`bsp_display_brightness_init`, 0x4802c8e4).
//! esp-hal 1.3.0 non ha il driver LEDC per il P4: il segnale lo fa l'RMT, con un solo impulso
//! ripetuto all'infinito dall'hardware, senza occupare la CPU.

use esp_hal::{
    Blocking,
    gpio::Level,
    peripherals::{GPIO23, RMT, RMT_CH0},
    rmt::{LoopMode, PulseCode, Rmt, RmtConfig, TxChannel, TxConfig},
    time::Rate,
};
use static_cell::StaticCell;

const TICK: Rate = Rate::from_mhz(20);
/// Tick in un periodo: 20 MHz / 20 kHz.
const PERIOD: u16 = 1000;

pub struct Backlight {
    channel: TxChannel<'static, Blocking>,
    percent: u8,
}

impl Backlight {
    /// Parte spenta: si accende quando il pannello mostra già un'immagine valida.
    pub fn new(rmt: RMT<'static>, channel: RMT_CH0<'static>, pin: GPIO23<'static>) -> Self {
        static DRIVER: StaticCell<Rmt<'static, Blocking>> = StaticCell::new();
        let rmt = DRIVER.init(Rmt::new(rmt, RmtConfig::default()).expect("RMT"));
        let channel = rmt
            .tx_channel(channel, TxConfig::default().with_tick_rate(TICK))
            .expect("canale RMT")
            .with_pin(pin);
        Self { channel, percent: 0 }
    }

    /// Luminosità in percentuale, da 0 a 100.
    pub fn set(&mut self, percent: u8) {
        let percent = percent.min(100);
        if percent == self.percent {
            return;
        }
        self.percent = percent;
        let on = PERIOD / 100 * percent as u16;
        let code = match percent {
            // Una durata zero chiuderebbe la sequenza: agli estremi si ripete lo stesso livello.
            0 => PulseCode::new(Level::Low, PERIOD / 2, Level::Low, PERIOD / 2),
            100 => PulseCode::new(Level::High, PERIOD / 2, Level::High, PERIOD / 2),
            _ => PulseCode::new(Level::High, on, Level::Low, PERIOD - on),
        };
        match self.channel.transmit_loop(&[code], LoopMode::Infinite) {
            // Distruggere il `TxLoop` fermerebbe il segnale: deve restare acceso fino al
            // prossimo `set`, che riscrive l'impulso.
            Ok(running) => core::mem::forget(running),
            Err(e) => log::warn!("luminosità: {e:?}"),
        }
    }

    pub fn percent(&self) -> u8 {
        self.percent
    }
}
