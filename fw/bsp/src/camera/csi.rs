//! Il ricevitore MIPI-CSI e il canale del VDMA che porta i quadri in PSRAM.
//!
//! Fonti, tutte di ESP-IDF (ramo master, letto il 2026-12-15):
//! - ordine dell'accensione e valori: `esp_hal_cam/mipi_csi_hal.c`, `esp_driver_cam/csi/src/esp_cam_ctlr_csi.c`;
//! - bit: `esp_hal_cam/esp32p4/include/hal/mipi_csi_{ll,host_ll,phy_ll,brg_ll}.h`;
//! - velocità delle linee: `esp_hal_cam/esp32p4/mipi_csi_periph.c`;
//! - VDMA: `esp_hal_dma/esp32p4/include/hal/dw_gdma_ll.h`, e il canale del display in esp-hal 1.3.0
//!   (`mipi_dsi/vdma.rs`), che ha già acceso e azzerato il controllore.

use super::{FRAME_BYTES, H, W};
use esp_hal::{
    peripherals::VDMA_CH1,
    time::{Duration, Instant},
};
use esp32p4::{DMA, HP_SYS_CLKRST, MIPI_CSI_BRIDGE, MIPI_CSI_HOST};

/// Dove il ponte si fa leggere dal VDMA (`MIPI_CSI_BRG_MEM_BASE`, `hw_ver3/soc/reg_base.h`).
const BRIDGE_FIFO: u32 = 0x5010_4000;
/// Canale del VDMA. Lo 0 è del display.
const CH: usize = 1;
/// Velocità della linea, dalla struttura di fabbrica (400 MHz): codice della fascia 400-449 Mbit/s.
const SPEED: u8 = 0x25;
/// Blocchi da 64 bit in un quadro.
const ITEMS: u32 = (FRAME_BYTES / 8) as u32;

/// Accesso solo a sorgente, contatore e interruzioni del proprio canale, più i blocchi CSI.
pub struct Csi {
    _ch: VDMA_CH1<'static>,
}

fn host() -> &'static esp32p4::mipi_csi_host::RegisterBlock {
    // SAFETY: l'indirizzo viene dal PAC ed è sempre mappato. Solo questo file usa il blocco.
    unsafe { &*MIPI_CSI_HOST::PTR }
}

fn bridge() -> &'static esp32p4::mipi_csi_bridge::RegisterBlock {
    // SAFETY: come `host`.
    unsafe { &*MIPI_CSI_BRIDGE::PTR }
}

fn dma() -> &'static esp32p4::dma::RegisterBlock {
    // SAFETY: come `host`. Degli altri canali non si tocca niente: i registri comuni usati qui hanno
    // un bit di permesso per canale, quindi scriverli non cambia quelli degli altri.
    unsafe { &*DMA::PTR }
}

/// Scrive un registro interno del ricevitore analogico, dalla sua porta di prova.
fn phy(at: u8, value: u8) {
    let h = host();
    for (data, address) in [(at, true), (value, false)] {
        h.phy_test_ctrl0().write(|w| w.phy_testclk().clear_bit().phy_testclr().clear_bit());
        // SAFETY: il campo è di 8 bit, qualunque valore è valido.
        h.phy_test_ctrl1().write(|w| unsafe { w.phy_testdin().bits(data).phy_testen().bit(address) });
        h.phy_test_ctrl0().write(|w| w.phy_testclk().set_bit().phy_testclr().clear_bit());
        h.phy_test_ctrl0().write(|w| w.phy_testclk().clear_bit().phy_testclr().clear_bit());
    }
}

impl Csi {
    /// Accende il ricevitore. Il display dev'essere già acceso: alimenta lui i 2,5 V della parte
    /// analogica (LDO 3, lo stesso per i due MIPI) e tiene vivo il VDMA.
    pub fn new(ch: VDMA_CH1<'static>) -> Self {
        // SAFETY: indirizzo del PAC, sempre mappato. La sezione critica tiene fuori chi modifica gli
        // stessi registri degli orologi.
        let clocks = unsafe { &*HP_SYS_CLKRST::PTR };
        critical_section::with(|_| {
            clocks.soc_clk_ctrl1().modify(|_, w| w.csi_host_sys_clk_en().set_bit().csi_brg_sys_clk_en().set_bit());
            clocks.hp_rst_en0().modify(|_, w| w.rst_en_csi_host().set_bit().rst_en_csi_brg().set_bit());
            clocks.hp_rst_en0().modify(|_, w| w.rst_en_csi_host().clear_bit().rst_en_csi_brg().clear_bit());
            // SAFETY: 0 è PLL_F20M, la sorgente normale.
            clocks.peri_clk_ctrl03().modify(|_, w| unsafe { w.mipi_csi_dphy_clk_src_sel().bits(0) });
            clocks.peri_clk_ctrl03().modify(|_, w| w.mipi_csi_dphy_cfg_clk_en().set_bit());
        });

        let h = host();
        h.phy_shutdownz().write(|w| w.phy_shutdownz().clear_bit());
        h.dphy_rstz().write(|w| w.dphy_rstz().clear_bit());
        h.csi2_resetn().write(|w| w.csi2_resetn().clear_bit());
        // SAFETY: azzera i due campi della porta di prova.
        h.phy_test_ctrl1().write(|w| unsafe { w.bits(0) });
        h.phy_test_ctrl0().write(|w| w.phy_testclk().clear_bit().phy_testclr().set_bit());
        h.phy_test_ctrl0().write(|w| w.phy_testclk().clear_bit().phy_testclr().clear_bit());
        phy(0x44, SPEED << 1);
        h.phy_shutdownz().write(|w| w.phy_shutdownz().set_bit());
        h.dphy_rstz().write(|w| w.dphy_rstz().set_bit());
        h.csi2_resetn().write(|w| w.csi2_resetn().set_bit());
        // SAFETY: 0 è una linea; il canale esteso spento è il valore 1 del bit `vcx`.
        h.n_lanes().write(|w| unsafe { w.n_lanes().bits(0) });
        h.vc_extension().write(|w| w.vcx().set_bit());
        h.scrambling().write(|w| w.scramble_enable().clear_bit());

        let b = bridge();
        // SAFETY: valori di ESP-IDF, ognuno nei limiti del suo campo.
        unsafe {
            b.frame_cfg().modify(|_, w| w.hadr_num().bits(W as u16).vadr_num().bits(H as u16));
            b.buf_flow_ctl().modify(|_, w| w.csi_buf_afull_thrd().bits(960));
            b.data_type_cfg().write(|w| w.data_type_min().bits(0x12).data_type_max().bits(0x2F));
            b.dma_req_cfg().modify(|_, w| w.dma_burst_len().bits(512));
        }
        b.host_cm_ctrl().modify(|_, w| w.csi_host_cm_en().set_bit().csi_host_cm_bypass().set_bit());

        let c = dma().ch(CH);
        // SAFETY: campi e valori di `dw_gdma_ll.h`.
        unsafe {
            // Un blocco alla volta, sia in lettura sia in scrittura.
            c.cfg0().write(|w| w.ch1_src_multblk_type().bits(0).ch1_dst_multblk_type().bits(0));
            c.cfg1().write(|w| {
                // 4: da periferica a memoria, e a dire quando finisce il quadro è la periferica.
                w.ch1_tt_fc().bits(4);
                w.ch1_hs_sel_src().clear_bit();
                w.ch1_hs_sel_dst().clear_bit();
                // 1: la richiesta del CSI.
                w.ch1_src_per().bits(1);
                w.ch1_ch_prior().bits(1);
                w.ch1_src_osr_lmt().bits(4);
                w.ch1_dst_osr_lmt().bits(4)
            });
        }
        Self { _ch: ch }
    }

    /// Spegne tutto: orologi fermi, parte analogica senza corrente.
    pub fn off(mut self) -> VDMA_CH1<'static> {
        self.enable(false);
        self.halt();
        let h = host();
        h.csi2_resetn().write(|w| w.csi2_resetn().clear_bit());
        h.dphy_rstz().write(|w| w.dphy_rstz().clear_bit());
        h.phy_shutdownz().write(|w| w.phy_shutdownz().clear_bit());
        // SAFETY: come in `new`.
        let clocks = unsafe { &*HP_SYS_CLKRST::PTR };
        critical_section::with(|_| {
            clocks.peri_clk_ctrl03().modify(|_, w| w.mipi_csi_dphy_cfg_clk_en().clear_bit());
            clocks.soc_clk_ctrl1().modify(|_, w| w.csi_host_sys_clk_en().clear_bit().csi_brg_sys_clk_en().clear_bit());
        });
        self._ch
    }

    /// Prepara il canale per un quadro che finirà in `to`.
    ///
    /// # Safety
    /// `to` è PSRAM valida per [`FRAME_BYTES`] byte, allineata alla riga di cache, e nessuno la
    /// legge o la scrive finché [`Self::done`] non dice di sì. Dopo, la cache va invalidata.
    pub unsafe fn arm(&mut self, to: *mut u8) {
        // Toccare i registri di un canale acceso ferma la CPU con un errore di accesso.
        self.halt();
        let c = dma().ch(CH);
        // SAFETY: il canale è fermo: ci ha pensato `halt`. La
        // destinazione è garantita da chi chiama; nessuna interruzione: il segnale è condiviso col
        // display, che sveglierebbe per i quadri degli altri.
        unsafe {
            c.intsignal_enable0().write_with_zero(|w| w);
            c.intstatus_enable0().write_with_zero(|w| w.bits(0xFFFF_FFFF));
            c.intclear0().write(|w| w.bits(u32::MAX));
            c.sar0().write(|w| w.bits(BRIDGE_FIFO));
            c.sar1().write(|w| w.bits(0));
            c.dar0().write(|w| w.bits(to as u32));
            c.dar1().write(|w| w.bits(0));
            c.block_ts0().write(|w| w.bits(ITEMS - 1));
            // Sorgente: porta 0 (CSI), indirizzo fermo. Destinazione: porta 1 (memoria), che avanza.
            // Parole da 64 bit, raffiche da 512.
            c.ctl0().write(|w| w.bits(1 << 2 | 1 << 4 | 3 << 8 | 3 << 11 | 8 << 14 | 8 << 18));
            // Raffiche AXI da 16, e avviso a fine blocco.
            c.ctl1().write(|w| w.bits(1 << 6 | 16 << 7 | 1 << 15 | 16 << 16 | 1 << 26));
            dma().chen0().write(|w| w.bits(0x101 << CH));
        }
    }

    /// Ferma il canale, anche a metà di un quadro: la memoria torna di chi l'aveva data.
    fn halt(&mut self) {
        let running = || dma().chen0().read().bits() & 1 << CH != 0;
        // SAFETY: ogni scrittura porta il bit di permesso del solo canale `CH`.
        unsafe {
            if running() {
                dma().chen0().write(|w| w.bits(0x100 << CH));
                // Senza dati in arrivo la raffica non si chiude da sola: dopo un po' si abbandona.
                let patience = Instant::now();
                while running() && patience.elapsed() < Duration::from_micros(100) {}
            }
            if running() {
                dma().chen1().write(|w| w.bits(0x101 << CH));
                while dma().chen1().read().bits() & 1 << CH != 0 {}
            }
        }
    }

    /// È arrivato tutto: a dire quando finisce è il sensore, e accendendolo a metà ne manca un pezzo.
    pub fn whole(&self) -> bool {
        // Come `block_ts0`, il contatore si ferma a uno in meno (misurato: 234415 a ogni quadro).
        self.moved() >= ITEMS - 1
    }

    /// Il quadro chiesto con [`Self::arm`] è finito. Se è intero lo dice [`Self::whole`].
    pub fn done(&self) -> bool {
        self.status() & 1 != 0
    }

    /// Stato del canale: bit 0 blocco finito, bit da 5 in su errori (`dw_gdma_ll.h`).
    fn status(&self) -> u32 {
        dma().ch(CH).intstatus0().read().bits()
    }

    /// Parole da 64 bit arrivate finora.
    fn moved(&self) -> u32 {
        dma().ch(CH).status0().read().bits() & 0x3F_FFFF
    }

    /// Apre o chiude il rubinetto. Si apre per ultimo, col canale già pronto.
    pub fn enable(&mut self, on: bool) {
        bridge().csi_en().modify(|_, w| w.csi_brig_en().bit(on));
    }
}
