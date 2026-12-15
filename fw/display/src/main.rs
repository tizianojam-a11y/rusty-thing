//! rusty-display: fase 1. Accende il pannello 1024x600 via MIPI-DSI e mostra un'immagine di prova.
//!
//! Ordine delle operazioni, lo stesso del firmware di fabbrica (`bsp_display_new`):
//! PSRAM per il framebuffer, reset del pannello, bus DSI, comandi di inizializzazione,
//! modo video, retroilluminazione. I dati del pannello stanno in `jd9165.rs`.

#![no_std]
#![no_main]

mod diag;
mod jd9165;

use esp_backtrace as _;
use esp_hal::{
    Blocking,
    delay::Delay,
    gpio::{Level, Output, OutputConfig},
    main,
    mipi_dsi::{
        Config as DsiConfig,
        DataLanes,
        MipiDsi,
        dpi::{ColorFormat, DpiClockSource, DpiConfig, FrameTiming},
    },
    psram::{Psram, PsramConfig},
    time::{Duration, Instant},
    usb::usb_serial_jtag::{Config as UsbConfig, TxConfig, UsbSerialJtag, UsbSerialJtagTx},
};
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

const W: usize = jd9165::WIDTH;
const H: usize = jd9165::HEIGHT;
/// RGB565: due byte per pixel, little-endian.
const FB_BYTES: usize = W * H * 2;

/// Lato del quadrato che rimbalza, in pixel.
const BOX: usize = 48;

const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3)
}

const WHITE: u16 = rgb565(255, 255, 255);

/// Le otto barre classiche: bianco, giallo, ciano, verde, magenta, rosso, blu, nero.
/// Servono a controllare a occhio ordine dei colori e geometria.
const BARS: [u16; 8] = [
    WHITE,
    rgb565(255, 255, 0),
    rgb565(0, 255, 255),
    rgb565(0, 255, 0),
    rgb565(255, 0, 255),
    rgb565(255, 0, 0),
    rgb565(0, 0, 255),
    rgb565(0, 0, 0),
];

#[inline]
fn put(fb: &mut [u8], x: usize, y: usize, c: u16) {
    let i = (y * W + x) * 2;
    fb[i..i + 2].copy_from_slice(&c.to_le_bytes());
}

/// Colore dello sfondo di prova nel punto (x, y).
fn background(x: usize, y: usize) -> u16 {
    if x == 0 || y == 0 || x == W - 1 || y == H - 1 {
        // Cornice di un pixel: se manca un lato, le temporizzazioni sono sbagliate.
        WHITE
    } else if y < 360 {
        BARS[x * 8 / W]
    } else if y < 440 {
        // Scala di grigi su 32 gradini.
        let v = (x * 32 / W * 8) as u8;
        rgb565(v, v, v)
    } else if y < 480 {
        rgb565((x * 256 / W) as u8, 0, 0)
    } else if y < 520 {
        rgb565(0, (x * 256 / W) as u8, 0)
    } else if y < 560 {
        rgb565(0, 0, (x * 256 / W) as u8)
    } else {
        // Scacchiera fine: mostra se i pixel arrivano uno a uno.
        if (x / 8 + y / 8) % 2 == 0 { WHITE } else { 0 }
    }
}

fn draw_background(fb: &mut [u8]) {
    for y in 0..H {
        for x in 0..W {
            put(fb, x, y, background(x, y));
        }
    }
}

fn fill_box(fb: &mut [u8], x0: usize, y0: usize, color: Option<u16>) {
    for y in y0..y0 + BOX {
        for x in x0..x0 + BOX {
            put(fb, x, y, color.unwrap_or_else(|| background(x, y)));
        }
    }
}

#[main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default());
    // Log sulla USB-Serial/JTAG del P4 (COM3 sul PC), come fw/hello.
    //
    // Non si usa `esp_log::init_usb!`: il suo trasmettitore aspetta fino a 50 ms che il PC legga,
    // con le interruzioni bloccate. Se nessuno legge la seriale, sono più di due quadri: il DMA
    // del display esaurisce i suoi due descrittori, che l'interruzione di fine quadro deve
    // rinnovare, e si ferma per sempre. Con 2 ms il messaggio si perde, l'immagine no.
    static LOG_TX: StaticCell<UsbSerialJtagTx<'static, Blocking>> = StaticCell::new();
    let (_, mut log_tx) = UsbSerialJtag::new(
        peripherals.USB_DEVICE,
        peripherals.GPIO25,
        peripherals.GPIO24,
        UsbConfig::default(),
    )
    .expect("USB-Serial/JTAG non disponibile")
    .split();
    log_tx
        .apply_config(&TxConfig::default().with_timeout(Duration::from_millis(2)))
        .expect("configurazione della seriale rifiutata");
    esp_log::init(LOG_TX.init(log_tx));
    let delay = Delay::new();

    log::info!("rusty-thing  |  ESP32-P4  |  fase 1: display");

    // Retroilluminazione spenta finché il pannello non mostra un'immagine valida.
    let mut backlight = Output::new(peripherals.GPIO23, Level::Low, OutputConfig::default());
    let mut reset = Output::new(peripherals.GPIO0, Level::High, OutputConfig::default());

    // 1. PSRAM: il framebuffer da 1,2 MB non sta nella RAM interna.
    let psram = Psram::new(peripherals.PSRAM, PsramConfig::default());
    let (psram_ptr, psram_len) = psram.raw_parts();
    log::info!("PSRAM: {} MB a {:p}", psram_len / (1024 * 1024), psram_ptr);
    assert!(psram_len >= FB_BYTES, "PSRAM assente o troppo piccola");
    assert!(psram_ptr as usize % 64 == 0, "il framebuffer deve essere allineato a 64 byte");
    // SAFETY: `raw_parts` restituisce l'intervallo di PSRAM mappato e non usato da altri
    // (qui non c'è un allocatore sulla PSRAM); `FB_BYTES` ci sta, come controllato sopra.
    // Questo è l'unico riferimento a quella memoria e vive per tutto il programma, perché
    // `main` non ritorna mai.
    let fb: &'static mut [u8] = unsafe { core::slice::from_raw_parts_mut(psram_ptr, FB_BYTES) };
    draw_background(fb);

    // 2. Reset del pannello: alto, impulso basso, poi attesa.
    delay.delay_millis(jd9165::RESET_HIGH_MS);
    reset.set_low();
    delay.delay_millis(jd9165::RESET_LOW_MS);
    reset.set_high();
    delay.delay_millis(jd9165::RESET_WAIT_MS);

    // 3. Bus DSI: accende l'LDO del D-PHY, aggancia il PLL, entra in modo comandi.
    log::info!("DSI: {} linee a {} Mbps", jd9165::LANES, jd9165::LANE_MBPS);
    let mut bus = MipiDsi::new(
        peripherals.MIPI_DSI,
        peripherals.VDMA_CH0,
        DsiConfig::default()
            .with_num_data_lanes(DataLanes::_2)
            .with_lane_bit_rate_mbps(jd9165::LANE_MBPS),
    )
    .expect("configurazione DSI rifiutata");
    log::info!("DSI: PLL agganciato");

    // 4. Comandi di inizializzazione del JD9165.
    {
        let mut dbi = bus.dbi(0);
        dbi.write_cmd(jd9165::MADCTL.0, jd9165::MADCTL.1).unwrap();
        for &(cmd, params, wait_ms) in jd9165::INIT {
            dbi.write_cmd(cmd, params).unwrap();
            if wait_ms > 0 {
                delay.delay_millis(wait_ms);
            }
        }
    }
    log::info!("JD9165: {} comandi inviati", jd9165::INIT.len() + 1);

    // 5. Modo video: da qui il DMA manda il framebuffer al pannello a ogni quadro.
    let mut dpi = bus
        .dpi(
            DpiConfig {
                virtual_channel: 0,
                pixel_clock_mhz: jd9165::PIXEL_CLOCK_MHZ,
                dpi_clk_src: DpiClockSource::PllF240m,
                in_color_format: ColorFormat::Rgb565,
                out_color_format: ColorFormat::Rgb565,
                timing: FrameTiming {
                    h_active: W as u32,
                    hsw: jd9165::HSYNC,
                    hbp: jd9165::HBP,
                    hfp: jd9165::HFP,
                    v_active: H as u32,
                    vsw: jd9165::VSYNC,
                    vbp: jd9165::VBP,
                    vfp: jd9165::VFP,
                },
            },
            &[fb],
        )
        .expect("configurazione DPI rifiutata");
    dpi.wait_for_vsync();
    backlight.set_high();
    log::info!("display acceso: {W}x{H} RGB565, PSRAM {} MB", psram_len / (1024 * 1024));
    // Un quadrato che rimbalza, un passo per quadro: mostra che l'immagine è viva e misura
    // i quadri al secondo reali del pannello.
    let (mut x, mut y) = (100usize, 100usize);
    let (mut dx, mut dy) = (3isize, 2isize);
    let mut frames: u32 = 0;
    let mut seconds: u32 = 0;
    let mut t0 = Instant::now();
    loop {
        dpi.wait_for_vsync();
        {
            let fb = dpi.framebuffer_mut();
            fill_box(fb, x, y, None);
            let nx = x as isize + dx;
            if nx < 1 || nx as usize + BOX > W - 1 {
                dx = -dx;
            }
            let ny = y as isize + dy;
            if ny < 1 || ny as usize + BOX > H - 1 {
                dy = -dy;
            }
            x = (x as isize + dx) as usize;
            y = (y as isize + dy) as usize;
            fill_box(fb, x, y, Some(rgb565(255, 128, 0)));
        }
        // Con un solo framebuffer `commit` serve a scaricare la cache della CPU sulla PSRAM.
        dpi.commit();

        frames += 1;
        if t0.elapsed().as_millis() >= 1000 {
            log::info!("{frames} quadri/s");
            frames = 0;
            seconds += 1;
            // Salute del percorso video: st1 deve restare 0 e la coda non deve essere vuota.
            if seconds % 10 == 1 {
                diag::log_status("video");
            }
            t0 = Instant::now();
        }
    }
}
