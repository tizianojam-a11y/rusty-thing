//! Il processore d'immagine: dai punti rossi, verdi e blu del sensore ai colori.
//!
//! Fonti: `esp_hal_cam/esp32p4/include/hal/isp_ll.h`, `esp_hal_cam/isp_hal.c` ed
//! `esp_driver_isp/src/isp_core.c` di ESP-IDF (ramo master, letto il 2026-12-15); la larghezza dei
//! campi e i codici dell'ordine dei colori dal PAC esp32p4 0.5.0.

use super::{H, W};
use rusty_camera::{CURVE, LIGHTS, Reading};
use core::{future::poll_fn, task::Poll};
use embassy_sync::waitqueue::AtomicWaker;
use esp_hal::{handler, interrupt, peripherals::Interrupt};
use esp32p4::{HP_SYS_CLKRST, ISP as Isp_};

/// Come sono disposti i colori sul sensore, partendo dall'angolo in alto a sinistra.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
#[allow(dead_code, reason = "gli altri tre servono a un sensore girato")]
pub enum Mosaic {
    Bggr = 0,
    Gbrg = 1,
    Grbg = 2,
    Rggb = 3,
}

pub struct Isp(());

/// Misurato sulla scheda: si alza a quadro finito, insieme ai bit 19, 23, 26 e 27.
const FRAME_END: u32 = 1 << 14;
static WAITING: AtomicWaker = AtomicWaker::new();

#[handler]
fn ended() {
    // SAFETY: spegne l'avviso; lo stato resta, e lo guarda chi aspettava.
    isp().int_ena().write(|w| unsafe { w.bits(0) });
    WAITING.wake();
}

fn isp() -> &'static esp32p4::isp::RegisterBlock {
    // SAFETY: indirizzo del PAC, sempre mappato. Solo questo file usa il blocco.
    unsafe { &*Isp_::PTR }
}

impl Isp {
    /// Accende il processore: entra RAW10 dal ricevitore, esce RGB565. Le sue interruzioni saranno del
    /// core che chiama.
    pub fn new(mosaic: Mosaic) -> Self {
        // SAFETY: indirizzo del PAC, e sezione critica per i registri condivisi degli orologi.
        let clocks = unsafe { &*HP_SYS_CLKRST::PTR };
        critical_section::with(|_| {
            clocks.peri_clk_ctrl25().modify(|_, w| w.isp_clk_en().set_bit());
            clocks.hp_rst_en0().modify(|_, w| w.rst_en_isp().set_bit());
            clocks.hp_rst_en0().modify(|_, w| w.rst_en_isp().clear_bit());
            // SAFETY: 2 è PLL a 160 MHz, diviso 2: gli 80 MHz che usa anche `esp_video`.
            clocks.peri_clk_ctrl25().modify(|_, w| unsafe { w.isp_clk_src_sel().bits(2) });
            clocks.peri_clk_ctrl26().modify(|_, w| unsafe { w.isp_clk_div_num().bits(1) });
        });
        let r = isp();
        r.clk_en().modify(|_, w| w.clk_en().set_bit());
        // SAFETY: azzerare controllo e avvisi è ciò che fa `isp_ll_init`; gli altri valori stanno nei
        // loro campi.
        unsafe {
            r.cntl().write_with_zero(|w| w);
            r.int_ena().write_with_zero(|w| w);
            r.int_clr().write(|w| w.bits(u32::MAX));
            r.frame_cfg().write(|w| {
                w.hadr_num().bits(W as u16 - 1);
                w.vadr_num().bits(H as u16 - 1);
                w.bayer_mode().bits(mosaic as u8);
                w.hsync_start_exist().clear_bit();
                w.hsync_end_exist().clear_bit()
            });
            r.cntl().write_with_zero(|w| {
                w.mipi_data_en().set_bit();
                // RAW10 dal ricevitore, RGB565 in uscita.
                w.isp_data_type().bits(1);
                w.isp_in_src().bits(0);
                w.isp_out_type().bits(4);
                w.demosaic_en().set_bit();
                w.rgb2yuv_en().set_bit();
                w.yuv2rgb_en().set_bit()
            });
        }
        interrupt::bind_handler(Interrupt::ISP, ended);
        Self(())
    }

    /// Ferma tutto, orologio compreso.
    pub fn off(self) {
        let r = isp();
        r.cntl().modify(|_, w| w.isp_en().clear_bit());
        // SAFETY: nessun avviso acceso.
        r.int_ena().write(|w| unsafe { w.bits(0) });
        r.clk_en().modify(|_, w| w.clk_en().clear_bit());
        // SAFETY: come in `new`.
        let clocks = unsafe { &*HP_SYS_CLKRST::PTR };
        critical_section::with(|_| clocks.peri_clk_ctrl25().modify(|_, w| w.isp_clk_en().clear_bit()));
    }

    /// Aspetta la fine del prossimo quadro. Gli ultimi punti arrivano in memoria 36 us dopo.
    pub async fn frame(&mut self) {
        let r = isp();
        // SAFETY: azzera il solo avviso di fine quadro.
        r.int_clr().write(|w| unsafe { w.bits(FRAME_END) });
        poll_fn(|cx| {
            WAITING.register(cx.waker());
            if r.int_raw().read().bits() & FRAME_END != 0 {
                return Poll::Ready(());
            }
            // SAFETY: il solo avviso di fine quadro.
            r.int_ena().write(|w| unsafe { w.bits(FRAME_END) });
            Poll::Pending
        })
        .await
    }

    pub fn enable(&mut self, on: bool) {
        isp().cntl().modify(|_, w| w.isp_en().bit(on));
    }

    /// Nero, curva finale e misure: ciò che non cambia da un quadro all'altro.
    ///
    /// `black` è quanto vale il buio su 255, e si toglie per primo.
    pub fn prepare(&mut self, black: u8) {
        let r = isp();
        // SAFETY: ogni valore sta nel suo campo (i commenti dicono quali); sono tutti registri di
        // configurazione, che il processore legge da solo.
        unsafe {
            // Ogni aggiornamento entra tutto insieme, all'inizio del quadro dopo averlo chiesto.
            r.shadow_reg_ctrl().modify(|_, w| w.shadow_update_sel().bits(2));
            r.blc_value().write(|w| w.bits(u32::from_le_bytes([black; 4])));
            // Tolto il nero, si riallarga: il bianco resta 255.
            r.blc_ctrl0().write(|w| w.bits(0xF));
            r.shadow_reg_ctrl().modify(|_, w| w.blc_update().set_bit());

            // `isp_ll_gamma_set_correction_curve`: distanze a 3 bit, valori a 8, dal più alto in giù.
            let (mut x, mut y) = ([0u32; 2], [0u32; 4]);
            for (i, &(step, value)) in CURVE.iter().enumerate() {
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

            // Luce: 5 × 5 riquadri su tutta l'immagine, prima della curva (`isp_hal_ae_window_config`).
            let (w, h) = (W as u32 / 5, H as u32 / 5);
            r.ae_bx().write(|b| b.ae_x_start().bits(0).ae_x_bsize().bits(w as u16));
            r.ae_by().write(|b| b.ae_y_start().bits(0).ae_y_bsize().bits(h as u16));
            r.ae_winpixnum().write(|b| b.ae_subwin_pixnum().bits(w * h));
            r.ae_win_reciprocal().write(|b| b.ae_subwin_recip().bits((1 << 20) / (w * h)));

            // Bianco: conta solo i punti che, sotto una delle luci tarate, potrebbero essere grigi.
            r.awb_mode().write(|w| w.awb_mode().bits(1).awb_sample().clear_bit());
            r.awb_hscale().write(|w| w.bits(W as u32 - 1));
            r.awb_vscale().write(|w| w.bits(H as u32 - 1));
            r.awb_th_lum().write(|w| w.bits(60 | 700 << 16));
            let (hot, cold) = (LIGHTS[0].white, LIGHTS[LIGHTS.len() - 1].white);
            // Il rosso cala e il blu cresce dalla luce calda alla fredda. Da millesimi a 256esimi.
            r.awb_th_rg().write(|w| w.bits((cold.0 / 4 - 20) as u32 | ((hot.0 / 4 + 20) as u32) << 16));
            r.awb_th_bg().write(|w| w.bits((hot.1 / 4 - 20) as u32 | ((cold.1 / 4 + 20) as u32) << 16));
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

    /// Guadagni e correzione dei colori, in duecentocinquantaseiesimi. Dal prossimo quadro.
    pub fn set_colors(&mut self, gains: [u16; 3], matrix: &[[i16; 3]; 3]) {
        let r = isp();
        let m = |y: usize, x: usize| coefficient(matrix[y][x]);
        // SAFETY: i guadagni si fermano a 12 bit e i coefficienti a 13, come i loro campi.
        unsafe {
            r.wbg_coef_r().write(|w| w.wbg_r().bits(gains[0].min(4095)));
            r.wbg_coef_g().write(|w| w.wbg_g().bits(gains[1].min(4095)));
            r.wbg_coef_b().write(|w| w.wbg_b().bits(gains[2].min(4095)));
            r.ccm_coef0().write(|w| w.ccm_rr().bits(m(0, 0)).ccm_rg().bits(m(0, 1)));
            r.ccm_coef1().write(|w| w.ccm_rb().bits(m(0, 2)).ccm_gr().bits(m(1, 0)));
            r.ccm_coef3().write(|w| w.ccm_gg().bits(m(1, 1)).ccm_gb().bits(m(1, 2)));
            r.ccm_coef4().write(|w| w.ccm_br().bits(m(2, 0)).ccm_bg().bits(m(2, 1)));
            r.ccm_coef5().write(|w| w.ccm_bb().bits(m(2, 2)));
        }
        r.shadow_reg_ctrl().modify(|_, w| w.wbg_update().set_bit().ccm_update().set_bit());
    }

    /// Contrasto e colore: 128 è com'era.
    pub fn set_strength(&mut self, contrast: u8, color: u8) {
        let r = isp();
        // SAFETY: tutti gli 8 bit sono validi; tinta e luminosità restano a zero.
        r.color_ctrl().write(|w| unsafe { w.color_contrast().bits(contrast).color_saturation().bits(color) });
        r.shadow_reg_ctrl().modify(|_, w| w.color_update().set_bit());
    }

    /// Chiede le misure del prossimo quadro.
    pub fn measure(&mut self) {
        let r = isp();
        r.ae_ctrl().modify(|_, w| w.ae_update().set_bit());
        // Il conto dei grigi riparte da zero spegnendolo e riaccendendolo.
        r.cntl().modify(|_, w| w.awb_en().clear_bit());
        r.cntl().modify(|_, w| w.awb_en().set_bit());
    }

    /// Le misure dell'ultimo quadro chiesto con [`Self::measure`].
    pub fn reading(&self) -> Reading {
        let r = isp();
        let means = [
            r.ae_block_mean_0().read().bits(),
            r.ae_block_mean_1().read().bits(),
            r.ae_block_mean_2().read().bits(),
            r.ae_block_mean_3().read().bits(),
            r.ae_block_mean_4().read().bits(),
            r.ae_block_mean_5().read().bits(),
            r.ae_block_mean_6().read().bits(),
        ];
        Reading {
            light: core::array::from_fn(|i| means[i / 4].to_be_bytes()[i % 4]),
            white: r.awb0_white_cnt().read().bits(),
            sums: [r.awb0_acc_r().read().bits(), r.awb0_acc_g().read().bits(), r.awb0_acc_b().read().bits()],
        }
    }
}

/// Un coefficiente come lo vuole l'hardware: 8 bit di frazione, 4 di intero e il segno a parte.
fn coefficient(v: i16) -> u16 {
    v.unsigned_abs().min(0xFFF) | ((v < 0) as u16) << 12
}
