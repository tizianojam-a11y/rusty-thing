//! Touch capacitivo GT911 su I2C (SDA 7, SCL 8), reset GPIO22, INT GPIO21.
//!
//! Registri dal driver di Espressif `esp_lcd_touch_gt911.c`: 0x8140 identificativo, 0x814E stato
//! (bit 7 = dati pronti, bit 3:0 = numero di dita), 0x814F primo punto, 8 byte a punto
//! (id, x basso, x alto, y basso, y alto, dimensione, riservato).

use esp_hal::{
    Blocking,
    delay::Delay,
    gpio::{Flex, Level, Output, OutputConfig},
    i2c::master::{Config, Error, I2c},
    peripherals::{GPIO7, GPIO8, GPIO21, GPIO22, I2C0},
    time::Rate,
};
use rusty_hal::{MAX_TOUCHES, SCREEN_H, SCREEN_W, Touch, TouchPoint, TouchState};

/// Indirizzo scelto tenendo INT basso mentre si rilascia il reset.
const ADDR: u8 = 0x5D;
const REG_ID: [u8; 2] = [0x81, 0x40];
const REG_STATUS: [u8; 2] = [0x81, 0x4E];
const REG_POINTS: [u8; 2] = [0x81, 0x4F];

pub struct Gt911 {
    i2c: I2c<'static, Blocking>,
    _reset: Output<'static>,
    int: Flex<'static>,
    last: TouchState,
    /// Massimo grezzo visto su x e y: serve a capire la scala vera del sensore.
    pub raw_max: (u16, u16),
}

/// Porta una coordinata grezza dentro lo schermo.
fn clamp(raw: u16, size: usize) -> u16 {
    raw.min(size as u16 - 1)
}

impl Gt911 {
    pub fn new(
        i2c: I2C0<'static>,
        sda: GPIO7<'static>,
        scl: GPIO8<'static>,
        int: GPIO21<'static>,
        reset: GPIO22<'static>,
    ) -> Result<Self, Error> {
        let delay = Delay::new();
        let mut int = Flex::new(int);
        int.apply_output_config(&OutputConfig::default());
        int.set_low();
        int.set_output_enable(true);
        let mut reset = Output::new(reset, Level::Low, OutputConfig::default());
        delay.delay_millis(10);
        reset.set_high();
        delay.delay_millis(60);
        int.set_output_enable(false);
        int.set_input_enable(true);
        delay.delay_millis(60);

        let i2c = I2c::new(i2c, Config::default().with_frequency(Rate::from_khz(400)))
            .expect("configurazione I2C rifiutata")
            .with_sda(sda)
            .with_scl(scl);
        let mut s = Self { i2c, _reset: reset, int, last: TouchState::default(), raw_max: (0, 0) };
        let id = s.id()?;
        log::info!("touch: GT{}", core::str::from_utf8(&id[..3]).unwrap_or("?"));
        Ok(s)
    }

    /// Aspetta che il chip abbia dati nuovi: abbassa INT a ogni lettura pronta, 100 volte al secondo
    /// finché c'è un dito e una volta quando si alza l'ultimo.
    pub async fn ready(&mut self) {
        self.int.wait_for_falling_edge().await;
    }

    pub fn id(&mut self) -> Result<[u8; 4], Error> {
        let mut id = [0u8; 4];
        self.i2c.write_read(ADDR, &REG_ID, &mut id)?;
        Ok(id)
    }
}

impl Touch for Gt911 {
    type Error = Error;

    fn read(&mut self) -> Result<TouchState, Error> {
        let mut status = [0u8; 1];
        self.i2c.write_read(ADDR, &REG_STATUS, &mut status)?;
        if status[0] & 0x80 == 0 {
            // Nessuna novità dal chip: il dito, se c'era, è ancora dov'era.
            return Ok(self.last);
        }
        let count = (status[0] & 0x0F).min(MAX_TOUCHES as u8);
        let mut raw = [0u8; 8 * MAX_TOUCHES];
        if count > 0 {
            self.i2c.write_read(ADDR, &REG_POINTS, &mut raw[..8 * count as usize])?;
        }
        // Il chip prepara la lettura successiva solo dopo che lo stato è stato azzerato.
        self.i2c.write(ADDR, &[REG_STATUS[0], REG_STATUS[1], 0])?;

        let mut state = TouchState { count, ..Default::default() };
        for (p, r) in state.points.iter_mut().zip(raw.chunks_exact(8)).take(count as usize) {
            let (x, y) = (u16::from_le_bytes([r[1], r[2]]), u16::from_le_bytes([r[3], r[4]]));
            self.raw_max = (self.raw_max.0.max(x), self.raw_max.1.max(y));
            *p = TouchPoint { id: r[0], x: clamp(x, SCREEN_W), y: clamp(y, SCREEN_H) };
        }
        self.last = state;
        Ok(state)
    }
}
