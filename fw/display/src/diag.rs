//! Diagnosi del percorso video: framebuffer -> VDMA -> ponte DSI -> host DSI -> pannello.
//!
//! Legge registri di stato tramite il PAC `esp32p4` (gli stessi blocchi che usa esp-hal) e sa
//! accendere il generatore di barre dell'host DSI, che non passa né dal framebuffer né dal DMA:
//! se le barre si vedono, bus e pannello sono a posto e il guasto è prima.
//!
//! Nomi di registri e campi: PAC esp32p4 0.5.0 (`mipi_dsi_host`, `mipi_dsi_bridge`, `dma`).
//! Il PAC non descrive i campi (sono tutti "NA"); il significato viene dai nomi, che sono quelli
//! del controller DesignWare usato dal P4.

use esp32p4::{DMA, MIPI_DSI_BRIDGE, MIPI_DSI_HOST};
use esp_hal::time::Instant;

/// Stampa una riga con lo stato di host DSI, ponte e canale VDMA 0.
///
/// `int_st0` e `int_st1` si azzerano alla lettura: ogni riga mostra gli errori comparsi
/// dall'ultima chiamata. esp-hal non usa questi due registri, quindi leggerli non lo disturba.
pub fn log_status(tag: &str) {
    // SAFETY: i tre puntatori sono gli indirizzi fissi delle periferiche nel PAC. Qui si fanno
    // solo letture di registri di stato, che non cambiano il funzionamento del driver di esp-hal.
    let (host, bridge, dma) =
        unsafe { (&*MIPI_DSI_HOST::PTR, &*MIPI_DSI_BRIDGE::PTR, &*DMA::PTR) };

    let st0 = host.int_st0().read().bits();
    let st1 = host.int_st1().read().bits();
    let phy = host.phy_status().read().bits();
    let vmode = host.vid_mode_cfg().read().bits();
    let mode = host.mode_cfg().read().bits();
    let brg_raw = bridge.int_raw().read();
    let depth = bridge.fifo_flow_status().read().raw_buf_depth().bits();
    let ch = dma.ch(0);
    let sar_a = ch.sar0().read().bits();
    let sar_b = ch.sar0().read().bits();
    let chen = dma.chen0().read().bits();
    let ch_int = ch.intstatus0().read().bits();
    let llp = ch.llp0().read().bits();

    log::info!(
        "[{tag}] host st0={st0:#x} st1={st1:#x} phy={phy:#x} vid_mode={vmode:#x} mode={mode:#x} | \
         ponte underrun={} fifo={depth} | vdma chen={chen:#x} sar={sar_a:#x}/{sar_b:#x} \
         int={ch_int:#x} llp={llp:#x}",
        brg_raw.underrun().bit_is_set() as u8,
    );
    if brg_raw.underrun().bit_is_set() {
        bridge.int_clr().write(|w| w.underrun().clear_bit_by_one());
    }
}

/// Da chiamare a mano quando lo schermo non mostra l'immagine.
///
/// Accende o spegne le barre verticali generate dall'host DSI (`vid_mode_cfg.vpg_en`).
///
/// Mentre le barre sono accese l'uscita DPI del ponte è ferma (`dpi_misc_config.dpi_en = 0`),
/// come fa ESP-IDF in `esp_lcd_dpi_panel_set_pattern`. Solo per diagnosi: alla ripresa
/// l'immagine dal framebuffer può ripartire fuori fase.
#[allow(dead_code)]
pub fn set_host_pattern(on: bool) {
    // SAFETY: indirizzi fissi delle periferiche nel PAC. Si scrivono due soli campi, a video
    // avviato, e nessun altro codice li tocca nel frattempo: il programma ha un solo flusso.
    let (host, bridge) = unsafe { (&*MIPI_DSI_HOST::PTR, &*MIPI_DSI_BRIDGE::PTR) };
    if on {
        bridge.dpi_misc_config().modify(|_, w| w.dpi_en().clear_bit());
        bridge
            .dpi_config_update()
            .write(|w| w.dpi_config_update().set_bit());
    }
    host.vid_mode_cfg().modify(|_, w| w.vpg_en().bit(on));
    if !on {
        bridge.dpi_misc_config().modify(|_, w| w.dpi_en().set_bit());
        bridge
            .dpi_config_update()
            .write(|w| w.dpi_config_update().set_bit());
    }
}

/// Cambia il colore che il ponte manda quando la sua coda è vuota (`dpi_rsv_dpi_data`, di fabbrica
/// 0x3FFF, azzurro anche in RGB565; con uscita RGB565 contano i 16 bit bassi) e toglie la maschera all'interrupt di svuotamento, che esp-hal imposta a 1024
/// righe: più di quante ne ha il quadro, quindi non scatterebbe mai.
#[allow(dead_code)]
pub fn unmask_underrun(filler: u32) {
    // SAFETY: indirizzo fisso della periferica nel PAC; programma a flusso unico.
    let bridge = unsafe { &*MIPI_DSI_BRIDGE::PTR };
    // SAFETY: il campo è largo 30 bit e `filler` viene tagliato a 24 (un pixel RGB888).
    bridge
        .dpi_rsv_dpi_data()
        .modify(|_, w| unsafe { w.dpi_rsv_data().bits(filler & 0xFF_FFFF) });
    // SAFETY: 0 è un valore valido del campo: nessuna riga esclusa dal controllo.
    bridge
        .dpi_misc_config()
        .modify(|_, w| unsafe { w.fifo_underrun_discard_vcnt().bits(0) });
    bridge
        .dpi_config_update()
        .write(|w| w.dpi_config_update().set_bit());
    bridge.int_clr().write(|w| w.underrun().clear_bit_by_one());
}

/// Misura due quadri a partire da un vsync: avanzamento del DMA, riempimento della coda e
/// svuotamenti. Va chiamata subito dopo `wait_for_vsync`.
#[allow(dead_code)]
pub fn probe_frame(tag: &str, fb_addr: u32) {
    const STEP_US: u64 = 1000;
    const N: usize = 34;
    // SAFETY: indirizzi fissi delle periferiche nel PAC; letture di stato e azzeramento del solo
    // flag di svuotamento, che esp-hal non usa.
    let (bridge, dma) = unsafe { (&*MIPI_DSI_BRIDGE::PTR, &*DMA::PTR) };
    let mut samples = [(0u32, 0u16); N];
    let (mut min, mut max) = (u16::MAX, 0u16);
    let mut empty_reads = 0u32;
    let mut reads = 0u32;
    let mut underruns = 0u32;
    let mut first_underrun_us = 0u64;
    let t0 = Instant::now();
    for (i, s) in samples.iter_mut().enumerate() {
        let until = (i as u64 + 1) * STEP_US;
        while t0.elapsed().as_micros() < until {
            let d = bridge.fifo_flow_status().read().raw_buf_depth().bits();
            min = min.min(d);
            max = max.max(d);
            reads += 1;
            empty_reads += (d == 0) as u32;
            if bridge.int_raw().read().underrun().bit_is_set() {
                if underruns == 0 {
                    first_underrun_us = t0.elapsed().as_micros();
                }
                underruns += 1;
                bridge.int_clr().write(|w| w.underrun().clear_bit_by_one());
            }
        }
        *s = (
            dma.ch(0).sar0().read().bits().wrapping_sub(fb_addr),
            bridge.fifo_flow_status().read().raw_buf_depth().bits(),
        );
    }
    log::info!(
        "[{tag}] coda min={min} max={max} vuota {empty_reads}/{reads} letture | svuotamenti \
         {underruns} (primo a {first_underrun_us} us)"
    );
    for (k, c) in samples.chunks(12).enumerate() {
        log::info!("[{tag}] KB letti dal DMA e coda, da {} ms: {:?}", k * 12 + 1, KbDepth(c));
    }
}

#[allow(dead_code)]
struct KbDepth<'a>(&'a [(u32, u16)]);
impl core::fmt::Debug for KbDepth<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for (sar, d) in self.0 {
            write!(f, "{}/{} ", *sar as i32 / 1024, d)?;
        }
        Ok(())
    }
}

/// Conta i pixel che nella PSRAM vera (letta dall'alias senza cache, 0x4000_0000 più in alto)
/// differiscono da quelli attesi.
#[allow(dead_code)]
pub fn check_psram(tag: &str, fb_addr: u32, w: usize, h: usize, expect: impl Fn(usize, usize) -> u16) {
    let base = (fb_addr + 0x4000_0000) as *const u16;
    let mut bad = 0u32;
    let mut first = None;
    for y in 0..h {
        for x in 0..w {
            // SAFETY: l'alias copre la stessa PSRAM del framebuffer (esp-hal usa 0x8800_0000 per
            // 0x4800_0000) e l'indice resta dentro w*h pixel.
            let v = unsafe { base.add(y * w + x).read_volatile() };
            if v != expect(x, y) {
                bad += 1;
                first.get_or_insert((x, y, v, expect(x, y)));
            }
        }
    }
    log::info!("[{tag}] PSRAM: {bad} pixel diversi su {}, primo {first:?}", w * h);
}
