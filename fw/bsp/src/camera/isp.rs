//! The image processor, through the `esp32p4-isp` crate: here only what is this board's (the
//! sensor's colour order, the tuned lights, the interrupt on the calling core).

use super::{H, W};
use esp_hal::{handler, interrupt, peripherals::Interrupt};
use esp32p4_isp::{Bayer, Config, Curve, GreyBox};
use rusty_camera::{CURVE, LIGHTS, Reading};

pub use esp32p4_isp::Bayer as Mosaic;

pub struct Isp(esp32p4_isp::Isp);

#[handler]
fn ended() {
    esp32p4_isp::on_interrupt();
}

const GAMMA: Curve = Curve::new(CURVE);

/// Only pixels that could be grey under one of the tuned lights count. Red falls and blue grows
/// from the warm light to the cold one; LIGHTS are per 1024 of green, the ISP wants 1/256.
const fn ratio(v: i32, by: i32) -> u16 {
    (v / 4 + by) as u16
}

const GREY: GreyBox = {
    let (hot, cold) = (LIGHTS[0].white, LIGHTS[LIGHTS.len() - 1].white);
    GreyBox { luminance: (60, 700), red: (ratio(cold.0, -20), ratio(hot.0, 20)), blue: (ratio(hot.1, -20), ratio(cold.1, 20)) }
};

impl Isp {
    /// RAW10 in from the receiver, RGB565 out. Its interrupts belong to the calling core.
    pub fn new(mosaic: Bayer) -> Self {
        // SAFETY: esp-hal has no ISP type; only the camera, one at a time, makes an `Isp`.
        let isp = unsafe { esp32p4::ISP::steal() };
        let isp = esp32p4_isp::Isp::new(isp, Config { width: W as u16, height: H as u16, bayer: mosaic });
        interrupt::bind_handler(Interrupt::ISP, ended);
        Self(isp)
    }

    pub fn off(self) {
        self.0.off();
    }

    pub async fn frame(&mut self) {
        self.0.frame().await
    }

    pub fn enable(&mut self, on: bool) {
        self.0.enable(on)
    }

    /// Black (on 255), final curve and statistics: what does not change between frames.
    pub fn prepare(&mut self, black: u8) {
        self.0.prepare(black, &GAMMA, &GREY)
    }

    pub fn set_colors(&mut self, gains: [u16; 3], matrix: &[[i16; 3]; 3]) {
        self.0.set_colors(gains, matrix)
    }

    pub fn set_strength(&mut self, contrast: u8, color: u8) {
        self.0.set_strength(contrast, color)
    }

    pub fn measure(&mut self) {
        self.0.measure()
    }

    pub fn reading(&self) -> Reading {
        let s = self.0.stats();
        Reading { light: s.light, white: s.grey, sums: s.sums }
    }
}
