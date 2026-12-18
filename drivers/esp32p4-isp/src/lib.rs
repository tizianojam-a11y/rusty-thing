//! Driver for the **image signal processor (ISP)** of the ESP32-P4. It turns the RAW Bayer frames
//! of a MIPI-CSI camera sensor into colour, in hardware, as they arrive.
//!
//! The ISP sits between the MIPI-CSI host and the CSI bridge. This crate configures it and reads
//! its statistics. Capturing the frames (CSI host, D-PHY, bridge, DMA into memory) is a separate
//! driver; see the README.
//!
//! What it does, in hardware order:
//! 1. **black level** subtraction, with re-stretch so white stays white;
//! 2. **white balance** gains per channel;
//! 3. **demosaic** of the Bayer pattern;
//! 4. **colour correction matrix** (3×3, signed);
//! 5. **gamma curve**, 16 points;
//! 6. **contrast and saturation**;
//! 7. output as **RGB565**.
//!
//! It also measures each frame, for your auto-exposure and auto-white-balance:
//! - mean brightness in a 5×5 grid of windows (before gamma);
//! - count and colour sums of the near-grey pixels inside a box you choose.
//!
//! Tested on ESP32-P4 rev 3.2 with an OV02C10 sensor, RAW10 1288×728 at 30 fps.
//!
//! # Interrupt
//!
//! [`Isp::frame`] waits for the end-of-frame interrupt. Bind the `ISP` interrupt to a handler that
//! calls [`on_interrupt`]: with esp-hal, `#[handler] fn isp() { esp32p4_isp::on_interrupt() }`
//! and `esp_hal::interrupt::bind_handler(Interrupt::ISP, isp)`.

#![no_std]

use core::{future::poll_fn, task::Poll};
use embassy_sync::waitqueue::AtomicWaker;
use esp32p4::{HP_SYS_CLKRST, ISP};

/// Order of the colour filters, starting from the top-left pixel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Bayer {
    Bggr = 0,
    Gbrg = 1,
    Grbg = 2,
    Rggb = 3,
}

/// The ISP's setup, fixed while it runs.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Frame size in pixels, as the sensor sends it.
    pub width: u16,
    pub height: u16,
    pub bayer: Bayer,
}

/// A gamma curve: 16 points, each `(log2 of its width on the input axis, output value)`. The widths
/// must add up to 256, and the curve ends at the last value. Build it with [`Curve::new`], which
/// checks this at compile time in a `const`.
#[derive(Clone, Copy, Debug)]
pub struct Curve([(u8, u8); 16]);

impl Curve {
    /// # Panics
    /// If a width is above 2^7, or the widths do not add up to 256.
    pub const fn new(points: [(u8, u8); 16]) -> Self {
        let mut sum = 0u32;
        let mut i = 0;
        while i < 16 {
            assert!(points[i].0 <= 7, "a curve step is at most 2^7 wide");
            sum += 1 << points[i].0;
            i += 1;
        }
        assert!(sum == 256, "the curve's steps must cover 0..256 exactly");
        Self(points)
    }

    /// No change: 16 steps of 16.
    pub const LINEAR: Self = {
        let mut points = [(4, 0); 16];
        let mut i = 0;
        while i < 16 {
            points[i].1 = if i == 15 { 255 } else { (i as u8 + 1) * 16 };
            i += 1;
        }
        Self::new(points)
    };
}

/// Which pixels count as grey for the white-balance statistics. Ratios are in 1/256.
#[derive(Clone, Copy, Debug)]
pub struct GreyBox {
    /// Brightness range, 0..=1023 (R + G + B on the 8-bit scale, roughly).
    pub luminance: (u16, u16),
    /// Range of R/G, in 1/256.
    pub red: (u16, u16),
    /// Range of B/G, in 1/256.
    pub blue: (u16, u16),
}

/// The statistics of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Mean brightness of 5×5 windows covering the frame, row by row, before gamma.
    pub light: [u8; 25],
    /// Pixels inside the [`GreyBox`], and the sums of their R, G, B before any correction.
    pub grey: u32,
    pub sums: [u32; 3],
}

/// End-of-frame bit in the interrupt registers (measured on the board: it rises when the frame
/// is done, together with bits 19, 23, 26 and 27).
const FRAME_END: u32 = 1 << 14;
static WAITING: AtomicWaker = AtomicWaker::new();

/// Call this from the `ISP` interrupt handler.
pub fn on_interrupt() {
    // SAFETY: masks every ISP interrupt; the raw status stays for whoever waits.
    regs().int_ena().write(|w| unsafe { w.bits(0) });
    WAITING.wake();
}

fn regs() -> &'static esp32p4::isp::RegisterBlock {
    // SAFETY: the address comes from the PAC and is always mapped. Only `Isp` writes the block,
    // and there is only one `Isp`.
    unsafe { &*ISP::PTR }
}

/// The running ISP.
pub struct Isp {
    isp: ISP,
}

impl Isp {
    /// Powers the ISP and sets it up for **RAW10 from MIPI-CSI to RGB565**, with every stage off
    /// but demosaic. It is not enabled yet: call [`Isp::prepare`], [`Isp::set_colors`], then
    /// [`Isp::enable`]. The CSI host must be clocked first: the ISP's registers run on its clock.
    ///
    /// esp-hal has no ISP peripheral type yet, so this takes the PAC's: `unsafe { esp32p4::ISP::steal() }`
    /// once, if nothing else uses the ISP.
    pub fn new(isp: ISP, config: Config) -> Self {
        // SAFETY: PAC address; shared clock registers are only touched in a critical section.
        let clocks = unsafe { &*HP_SYS_CLKRST::PTR };
        critical_section::with(|_| {
            clocks
                .peri_clk_ctrl25()
                .modify(|_, w| w.isp_clk_en().set_bit());
            clocks.hp_rst_en0().modify(|_, w| w.rst_en_isp().set_bit());
            clocks
                .hp_rst_en0()
                .modify(|_, w| w.rst_en_isp().clear_bit());
            // SAFETY: source 2 is the 160 MHz PLL, divided by 2: the 80 MHz ESP-IDF's esp_video uses.
            clocks
                .peri_clk_ctrl25()
                .modify(|_, w| unsafe { w.isp_clk_src_sel().bits(2) });
            clocks
                .peri_clk_ctrl26()
                .modify(|_, w| unsafe { w.isp_clk_div_num().bits(1) });
        });
        let r = regs();
        r.clk_en().modify(|_, w| w.clk_en().set_bit());
        // SAFETY: clearing control and interrupts is what ESP-IDF's `isp_ll_init` does; the other
        // values fit their fields.
        unsafe {
            r.cntl().write_with_zero(|w| w);
            r.int_ena().write_with_zero(|w| w);
            r.int_clr().write(|w| w.bits(u32::MAX));
            r.frame_cfg().write(|w| {
                w.hadr_num().bits(config.width - 1);
                w.vadr_num().bits(config.height - 1);
                w.bayer_mode().bits(config.bayer as u8);
                w.hsync_start_exist().clear_bit();
                w.hsync_end_exist().clear_bit()
            });
            r.cntl().write_with_zero(|w| {
                w.mipi_data_en().set_bit();
                // RAW10 in, from MIPI-CSI; RGB565 out.
                w.isp_data_type().bits(1);
                w.isp_in_src().bits(0);
                w.isp_out_type().bits(4);
                w.demosaic_en().set_bit();
                w.rgb2yuv_en().set_bit();
                w.yuv2rgb_en().set_bit()
            });
        }
        // The statistics windows cover the whole frame.
        let (w, h) = (config.width as u32 / 5, config.height as u32 / 5);
        // SAFETY: window sizes fit their fields for any frame the ISP accepts.
        unsafe {
            r.ae_bx()
                .write(|b| b.ae_x_start().bits(0).ae_x_bsize().bits(w as u16));
            r.ae_by()
                .write(|b| b.ae_y_start().bits(0).ae_y_bsize().bits(h as u16));
            r.ae_winpixnum().write(|b| b.ae_subwin_pixnum().bits(w * h));
            r.ae_win_reciprocal()
                .write(|b| b.ae_subwin_recip().bits((1 << 20) / (w * h)));
            r.awb_hscale().write(|b| b.bits(config.width as u32 - 1));
            r.awb_vscale().write(|b| b.bits(config.height as u32 - 1));
        }
        Self { isp }
    }

    /// Stops the ISP and its clock, and gives the peripheral back.
    pub fn off(self) -> ISP {
        let r = regs();
        r.cntl().modify(|_, w| w.isp_en().clear_bit());
        // SAFETY: no interrupt enabled.
        r.int_ena().write(|w| unsafe { w.bits(0) });
        r.clk_en().modify(|_, w| w.clk_en().clear_bit());
        // SAFETY: as in `new`.
        let clocks = unsafe { &*HP_SYS_CLKRST::PTR };
        critical_section::with(|_| {
            clocks
                .peri_clk_ctrl25()
                .modify(|_, w| w.isp_clk_en().clear_bit())
        });
        self.isp
    }

    pub fn enable(&mut self, on: bool) {
        regs().cntl().modify(|_, w| w.isp_en().bit(on));
    }

    /// Waits for the end of the next frame. Its last pixels reach memory about 36 µs later.
    pub async fn frame(&mut self) {
        let r = regs();
        // SAFETY: clears only the end-of-frame bit.
        r.int_clr().write(|w| unsafe { w.bits(FRAME_END) });
        poll_fn(|cx| {
            WAITING.register(cx.waker());
            if r.int_raw().read().bits() & FRAME_END != 0 {
                return Poll::Ready(());
            }
            // SAFETY: only the end-of-frame interrupt.
            r.int_ena().write(|w| unsafe { w.bits(FRAME_END) });
            Poll::Pending
        })
        .await
    }

    /// What usually stays fixed: black level (0..=255, subtracted first), gamma curve, and the
    /// grey box for white-balance statistics. Turns on every stage and both statistics.
    pub fn prepare(&mut self, black: u8, curve: &Curve, grey: &GreyBox) {
        let r = regs();
        // SAFETY: every value fits its field; these are configuration registers the ISP latches.
        unsafe {
            // Updates are latched together, at the start of the frame after they are requested.
            r.shadow_reg_ctrl()
                .modify(|_, w| w.shadow_update_sel().bits(2));
            r.blc_value()
                .write(|w| w.bits(u32::from_le_bytes([black; 4])));
            // After subtracting black, stretch again: white stays 255.
            r.blc_ctrl0().write(|w| w.bits(0xF));
            r.shadow_reg_ctrl().modify(|_, w| w.blc_update().set_bit());

            // As `isp_ll_gamma_set_correction_curve`: 3-bit widths and 8-bit values, highest first.
            let (mut x, mut y) = ([0u32; 2], [0u32; 4]);
            for (i, &(step, value)) in curve.0.iter().enumerate() {
                x[i / 8] |= (step as u32) << (21 - 3 * (i % 8));
                y[i / 4] |= (value as u32) << (24 - 8 * (i % 4));
            }
            r.gamma_rx1().write(|w| w.bits(x[0]));
            r.gamma_rx2().write(|w| w.bits(x[1]));
            r.gamma_gx1().write(|w| w.bits(x[0]));
            r.gamma_gx2().write(|w| w.bits(x[1]));
            r.gamma_bx1().write(|w| w.bits(x[0]));
            r.gamma_bx2().write(|w| w.bits(x[1]));
            r.gamma_ry1().write(|w| w.bits(y[0]));
            r.gamma_ry2().write(|w| w.bits(y[1]));
            r.gamma_ry3().write(|w| w.bits(y[2]));
            r.gamma_ry4().write(|w| w.bits(y[3]));
            r.gamma_gy1().write(|w| w.bits(y[0]));
            r.gamma_gy2().write(|w| w.bits(y[1]));
            r.gamma_gy3().write(|w| w.bits(y[2]));
            r.gamma_gy4().write(|w| w.bits(y[3]));
            r.gamma_by1().write(|w| w.bits(y[0]));
            r.gamma_by2().write(|w| w.bits(y[1]));
            r.gamma_by3().write(|w| w.bits(y[2]));
            r.gamma_by4().write(|w| w.bits(y[3]));
            r.gamma_ctrl().modify(|_, w| w.gamma_update().set_bit());

            r.awb_mode()
                .write(|w| w.awb_mode().bits(1).awb_sample().clear_bit());
            let pair = |(lo, hi): (u16, u16)| lo as u32 | (hi as u32) << 16;
            r.awb_th_lum().write(|w| w.bits(pair(grey.luminance)));
            r.awb_th_rg().write(|w| w.bits(pair(grey.red)));
            r.awb_th_bg().write(|w| w.bits(pair(grey.blue)));
        }
        r.cntl().modify(|_, w| {
            w.blc_en().set_bit();
            w.wbg_en().set_bit();
            w.ccm_en().set_bit();
            w.gamma_en().set_bit();
            w.color_en().set_bit();
            w.ae_en().set_bit();
            w.awb_en().set_bit()
        });
    }

    /// White-balance gains (R, G, B) and colour matrix (rows: output R, G, B), all in 1/256: 256
    /// is 1. Gains stop at 4095, matrix entries at ±4095. Takes effect from the next frame.
    pub fn set_colors(&mut self, gains: [u16; 3], matrix: &[[i16; 3]; 3]) {
        let r = regs();
        let m = |y: usize, x: usize| coefficient(matrix[y][x]);
        // SAFETY: gains stop at 12 bits and coefficients at 13, like their fields.
        unsafe {
            r.wbg_coef_r().write(|w| w.wbg_r().bits(gains[0].min(4095)));
            r.wbg_coef_g().write(|w| w.wbg_g().bits(gains[1].min(4095)));
            r.wbg_coef_b().write(|w| w.wbg_b().bits(gains[2].min(4095)));
            r.ccm_coef0()
                .write(|w| w.ccm_rr().bits(m(0, 0)).ccm_rg().bits(m(0, 1)));
            r.ccm_coef1()
                .write(|w| w.ccm_rb().bits(m(0, 2)).ccm_gr().bits(m(1, 0)));
            r.ccm_coef3()
                .write(|w| w.ccm_gg().bits(m(1, 1)).ccm_gb().bits(m(1, 2)));
            r.ccm_coef4()
                .write(|w| w.ccm_br().bits(m(2, 0)).ccm_bg().bits(m(2, 1)));
            r.ccm_coef5().write(|w| w.ccm_bb().bits(m(2, 2)));
        }
        r.shadow_reg_ctrl()
            .modify(|_, w| w.wbg_update().set_bit().ccm_update().set_bit());
    }

    /// Contrast and saturation: 128 leaves them as they are.
    pub fn set_strength(&mut self, contrast: u8, saturation: u8) {
        let r = regs();
        // SAFETY: every 8-bit value is valid; hue and brightness stay at zero.
        r.color_ctrl().write(|w| unsafe {
            w.color_contrast()
                .bits(contrast)
                .color_saturation()
                .bits(saturation)
        });
        r.shadow_reg_ctrl()
            .modify(|_, w| w.color_update().set_bit());
    }

    /// Asks for the statistics of the next frame.
    pub fn measure(&mut self) {
        let r = regs();
        r.ae_ctrl().modify(|_, w| w.ae_update().set_bit());
        // The grey count restarts from zero by turning it off and on.
        r.cntl().modify(|_, w| w.awb_en().clear_bit());
        r.cntl().modify(|_, w| w.awb_en().set_bit());
    }

    /// The statistics of the last frame asked for with [`Isp::measure`].
    pub fn stats(&self) -> Stats {
        let r = regs();
        let means = [
            r.ae_block_mean_0().read().bits(),
            r.ae_block_mean_1().read().bits(),
            r.ae_block_mean_2().read().bits(),
            r.ae_block_mean_3().read().bits(),
            r.ae_block_mean_4().read().bits(),
            r.ae_block_mean_5().read().bits(),
            r.ae_block_mean_6().read().bits(),
        ];
        Stats {
            light: core::array::from_fn(|i| means[i / 4].to_be_bytes()[i % 4]),
            grey: r.awb0_white_cnt().read().bits(),
            sums: [
                r.awb0_acc_r().read().bits(),
                r.awb0_acc_g().read().bits(),
                r.awb0_acc_b().read().bits(),
            ],
        }
    }
}

/// A matrix entry as the hardware wants it: 8 fraction bits, 4 integer bits, sign apart.
const fn coefficient(v: i16) -> u16 {
    let magnitude = v.unsigned_abs();
    let magnitude = if magnitude > 0xFFF { 0xFFF } else { magnitude };
    magnitude | ((v < 0) as u16) << 12
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coefficients_are_sign_and_magnitude() {
        assert_eq!(coefficient(256), 0x100);
        assert_eq!(coefficient(-256), 0x1100);
        assert_eq!(coefficient(i16::MIN), 0x1FFF);
        assert_eq!(coefficient(0), 0);
    }

    #[test]
    fn linear_curve_covers_the_range() {
        assert_eq!(Curve::LINEAR.0[15], (4, 255));
        assert_eq!(Curve::LINEAR.0[0], (4, 16));
    }

    #[test]
    #[should_panic]
    fn short_curve_is_refused() {
        Curve::new([(3, 0); 16]);
    }
}
