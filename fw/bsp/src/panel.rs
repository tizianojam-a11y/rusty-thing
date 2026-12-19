//! Il pannello 1024x600 come [`rusty_hal::Display`]: tre framebuffer in PSRAM e cambio al vsync.

use core::{
    cell::RefCell,
    future::poll_fn,
    pin::pin,
    ptr::null,
    sync::atomic::{AtomicUsize, Ordering},
    task::{Context, RawWaker, RawWakerVTable, Waker},
};
use critical_section::Mutex;
use esp_hal::{
    delay::Delay,
    gpio::{Level, Output, OutputConfig},
    mipi_dsi::{
        Config as DsiConfig, DataLanes, MipiDsi,
        dpi::{ColorFormat, CommitTimeout, DpiClockSource, DpiConfig, DsiDpi, FrameTiming},
    },
    peripherals::{GPIO0, MIPI_DSI, PSRAM, VDMA_CH0},
    psram::{Psram, PsramConfig},
    time::Duration,
};
use rusty_hal::Display;

use crate::{cache, jd9165};

pub const W: usize = jd9165::WIDTH;
pub const H: usize = jd9165::HEIGHT;
/// RGB565: due byte per pixel. 1.228.800 byte, multiplo dei 64 della riga di cache.
pub const FB_BYTES: usize = W * H * 2;
/// Uno a schermo, uno in attesa del vsync, uno in cui disegnare: la PPU non aspetta mai.
pub const BUFFERS: usize = 3;

/// L'indirizzo del framebuffer sullo schermo, per chi lo legge senza disegnarci (la trasmissione). Col terzo buffer
/// non lo si ridisegna prima di due [`present`](Display::present): a 60 Hz, 33 ms.
pub static FRONT: AtomicUsize = AtomicUsize::new(0);

/// Chi aspetta che un quadro sia a schermo.
static WAITING: Mutex<RefCell<Option<Waker>>> = Mutex::new(RefCell::new(None));

/// Il campanello che si dà al driver. Lui non lo toglie dopo averlo suonato, e lo suona a ogni quadro per sempre: quello di
/// un task lo sveglierebbe 60 volte al secondo anche quando non ha niente da disegnare. Questo avvisa una volta sola.
static BELL: RawWakerVTable = RawWakerVTable::new(|_| RawWaker::new(null(), &BELL), ring, ring, |_| {});

fn ring(_: *const ()) {
    if let Some(w) = critical_section::with(|cs| WAITING.borrow(cs).take()) {
        w.wake();
    }
}

pub struct Panel {
    /// Primo framebuffer: gli altri lo seguono.
    first: usize,
    dpi: DsiDpi<'static>,
}

/// Accende PSRAM, bus DSI e pannello, e parte con uno schermo nero. La luce resta al chiamante.
///
/// Restituisce anche la PSRAM che avanza dopo i framebuffer.
pub fn init(
    dsi: MIPI_DSI<'static>,
    vdma: VDMA_CH0<'static>,
    psram: PSRAM<'static>,
    reset: GPIO0<'static>,
) -> (Panel, &'static mut [u8]) {
    let delay = Delay::new();
    let mut reset = Output::new(reset, Level::High, OutputConfig::default());

    let psram = Psram::new(psram, PsramConfig::default());
    let (ptr, len) = psram.raw_parts();
    assert!(len >= FB_BYTES * BUFFERS, "PSRAM assente o troppo piccola");
    const { assert!(FB_BYTES % cache::LINE_BYTES == 0) };
    assert!(ptr as usize % cache::LINE_BYTES == 0, "il framebuffer deve essere allineato alla riga di cache");
    // SAFETY: `raw_parts` dà l'intervallo di PSRAM mappato, che nessun altro usa: il singleton
    // PSRAM è stato consumato qui sopra, quindi questa funzione gira una volta sola. La memoria
    // resta mappata per tutto il programma e u8 accetta qualsiasi contenuto.
    let all: &'static mut [u8] = unsafe { core::slice::from_raw_parts_mut(ptr, len) };
    let (fbs, rest) = all.split_at_mut(FB_BYTES * BUFFERS);
    fbs.fill(0);
    let first = fbs.as_ptr() as usize;
    let (a, fbs) = fbs.split_at_mut(FB_BYTES);
    let (b, c) = fbs.split_at_mut(FB_BYTES);

    delay.delay_millis(jd9165::RESET_HIGH_MS);
    reset.set_low();
    delay.delay_millis(jd9165::RESET_LOW_MS);
    reset.set_high();
    delay.delay_millis(jd9165::RESET_WAIT_MS);

    let mut bus = MipiDsi::new(
        dsi,
        vdma,
        DsiConfig::default()
            .with_num_data_lanes(DataLanes::_2)
            .with_lane_bit_rate_mbps(jd9165::LANE_MBPS),
    )
    .expect("configurazione DSI rifiutata");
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
            &[a, b, c],
        )
        .expect("configurazione DPI rifiutata");
    dpi.wait_for_vsync();
    FRONT.store(first, Ordering::Release);
    (Panel { first, dpi }, rest)
}

impl Panel {
    /// Quale dei [`BUFFERS`] buffer è quello che restituirà [`back_buffer`](Display::back_buffer).
    pub fn back_index(&mut self) -> usize {
        (self.dpi.framebuffer_mut().as_ptr() as usize - self.first) / FB_BYTES
    }

    /// L'indirizzo del primo framebuffer: gli altri lo seguono, [`FB_BYTES`] l'uno.
    pub fn frames(&self) -> usize {
        self.first
    }

    /// Aspetta che l'ultimo [`present`](Display::present) sia arrivato a schermo: dopo, il prossimo
    /// non aspetta. La sveglia arriva dall'interruzione di fine quadro, al più dopo due quadri.
    pub async fn shown(&mut self) {
        // SAFETY: le funzioni di `BELL` non usano il puntatore e vanno bene da ogni core e da ogni interruzione: toccano solo
        // `WAITING`, in sezione critica.
        let bell = unsafe { Waker::from_raw(RawWaker::new(null(), &BELL)) };
        let mut done = pin!(self.dpi.wait_for_commit_async());
        poll_fn(|cx| {
            // Prima di guardare: se il quadro arriva adesso, la sveglia non si perde.
            critical_section::with(|cs| WAITING.borrow(cs).replace(Some(cx.waker().clone())));
            done.as_mut().poll(&mut Context::from_waker(&bell))
        })
        .await;
        critical_section::with(|cs| WAITING.borrow(cs).take());
    }
}

impl Display for Panel {
    type Error = CommitTimeout;

    fn size(&self) -> (usize, usize) {
        (W, H)
    }

    fn back_buffer(&mut self) -> &mut [u16] {
        let fb = self.dpi.framebuffer_mut();
        // SAFETY: il buffer è allineato a 64 byte e lungo un numero pari di byte; u16 accetta
        // qualsiasi contenuto, il P4 è little-endian come il pannello, e il prestito di `self`
        // impedisce un secondo riferimento alla stessa memoria.
        unsafe { core::slice::from_raw_parts_mut(fb.as_mut_ptr().cast(), fb.len() / 2) }
    }

    /// Mette in coda il buffer appena disegnato. Aspetta solo se quello precedente non è ancora
    /// andato a schermo: è ciò che tiene il ciclo a 60 Hz e impedisce di disegnare nel buffer che
    /// il DMA sta leggendo.
    fn present(&mut self) -> Result<(), CommitTimeout> {
        self.dpi.wait_for_commit(Duration::from_millis(100))?;
        let shown = self.dpi.framebuffer_mut().as_ptr() as usize;
        self.dpi.commit();
        FRONT.store(shown, Ordering::Release);
        Ok(())
    }
}
