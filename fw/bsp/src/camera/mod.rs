//! La camera: sensore OV02C10, ricevitore MIPI-CSI, processore d'immagine e trasferimento in PSRAM.
//!
//! ```text
//! sensore --RAW10--> MIPI-CSI --> ISP (colori) --RGB565--> ponte --> VDMA --> PSRAM
//!                                          PSRAM --> PPA (metà) --> anteprima --> schermo
//! ```
//! La CPU non tocca mai un pixel, e non ha nemmeno modo di leggerli: le immagini sono [`Image`], che
//! passa solo da un blocco dell'hardware all'altro. Le fonti dei registri sono in testa a ogni file.
//!
//! [`Camera`] va a un task, che ne consuma un quadro alla volta; [`Preview`] a chi disegna lo schermo.

mod csi;
mod isp;
mod sensor;

use crate::{
    i2c::Bus,
    pixels::{self, Image, Shrink, Stamp},
};
use core::cell::{Cell, UnsafeCell};
use critical_section::Mutex;
use csi::Csi;
use esp_hal::peripherals::VDMA_CH1;
use isp::{Isp, Mosaic};
use rusty_camera::{Plan, Reading, Sensor};
use static_cell::StaticCell;

/// Size of the image the sensor sends in the mode of the `ov02c10` crate.
pub const W: usize = ov02c10::WIDTH as usize;
pub const H: usize = ov02c10::HEIGHT as usize;
/// Un quadro in RGB565. È un multiplo dei 128 byte della riga di cache: 1288 × 728 × 2 = 14651 × 128.
pub const FRAME_BYTES: usize = W * H * 2;
const _: () = assert!(FRAME_BYTES % crate::cache::LINE_BYTES == 0);
/// L'anteprima: metà esatta.
pub const SMALL: (usize, usize) = (W / 2, H / 2);
/// Quanto vale il buio su 255: 64 su 1023, dal driver di Linux, e le misure al buio tornano.
const BLACK: u8 = 16;

pub const SENSOR: Sensor = Sensor {
    // Misurato: 1164 righe in 33176 us. Dai registri del sensore ne verrebbero 28148.
    line_ns: 28_502,
    lines_min: sensor::EXPOSURE_MIN,
    lines_max: sensor::EXPOSURE_MAX,
    lines_slow: sensor::EXPOSURE_SLOW,
    analog_max: sensor::ANALOG_MAX as u16,
    digital_max: 4096,
};

/// Nessuna regolazione vale così: la prima si scrive sempre tutta.
const UNKNOWN: (u16, u8, u16) = (0, 0, 0);

#[derive(Debug)]
pub enum Fault {
    Sensor(sensor::Fault),
    Pixels(pixels::Fault),
    /// I quadri non arrivano.
    Silent,
}

impl<E: Into<sensor::Fault>> From<E> for Fault {
    fn from(e: E) -> Self {
        Self::Sensor(e.into())
    }
}

/// Le anteprime: una si scrive, una è la più nuova, una forse si sta copiando sullo schermo.
struct Pool {
    images: [UnsafeCell<Image>; 3],
    turns: Mutex<Cell<Turns>>,
}

#[derive(Clone, Copy, Default)]
struct Turns {
    newest: Option<u8>,
    held: Option<u8>,
    /// Quante ne sono passate.
    count: u32,
}

// SAFETY: un'immagine la usa solo chi se l'è assegnata dentro una sezione critica: la camera quella che
// non è né `newest` né `held`, lo schermo quella che ha messo in `held`.
unsafe impl Sync for Pool {}

impl Pool {
    fn turn<R>(&self, f: impl FnOnce(&mut Turns) -> R) -> R {
        critical_section::with(|cs| {
            let cell = self.turns.borrow(cs);
            let mut t = cell.get();
            let r = f(&mut t);
            cell.set(t);
            r
        })
    }
}

pub struct Camera {
    bus: &'static Bus,
    channel: Option<VDMA_CH1<'static>>,
    running: Option<(Csi, Isp)>,
    /// Il sensore ha già la sua tabella: da fermo se la ricorda.
    loaded: bool,
    /// The sensor driver: it remembers the exposure, to change the frame length in the right order.
    sensor: sensor::Ov02c10,
    /// Righe, guadagno analogico e digitale che il sensore ha adesso.
    exposed: (u16, u8, u16),
    frames: [Image; 2],
    /// Quale dei due si sta riempiendo.
    filling: usize,
    shrink: Shrink,
    pool: &'static Pool,
}

/// Prepara tutto senza accendere niente. `memory` è PSRAM: ne prende 5,2 MB dall'inizio. Si chiama una
/// volta sola.
pub fn new(bus: &'static Bus, channel: VDMA_CH1<'static>, shrink: Shrink, stamp: Stamp, memory: &mut &'static mut [u8]) -> (Camera, Preview) {
    static POOL: StaticCell<Pool> = StaticCell::new();
    let frames = [Image::take(memory, W, H), Image::take(memory, W, H)];
    let images = core::array::from_fn(|_| UnsafeCell::new(Image::take(memory, SMALL.0, SMALL.1)));
    let pool: &Pool = POOL.init(Pool { images, turns: Mutex::new(Cell::new(Turns::default())) });
    (Camera { bus, channel: Some(channel), running: None, loaded: false, sensor: sensor::Ov02c10::new(), exposed: UNKNOWN, frames, filling: 0, shrink, pool }, Preview { pool, stamp })
}

impl Camera {
    /// Accende. `pause` aspetta tanti microsecondi. Il display dev'essere già acceso.
    pub async fn open(&mut self, pause: impl Fn(u64)) -> Result<(), Fault> {
        if !self.loaded {
            sensor::init(self.bus, &mut self.sensor).await?;
            pause(ov02c10::RESET_PAUSE_MS as u64 * 1000);
            sensor::load(self.bus, &mut self.sensor).await?;
            self.loaded = true;
            self.exposed = UNKNOWN;
        }
        let mut csi = Csi::new(self.channel.take().expect("camera già accesa"));
        let mut isp = Isp::new(Mosaic::Gbrg);
        isp.prepare(BLACK);
        isp.enable(true);
        // SAFETY: l'immagine è lunga un quadro e allineata, e finché si riempie non la usa nessuno.
        unsafe { csi.arm(self.frames[self.filling].pointer()) };
        csi.enable(true);
        self.running = Some((csi, isp));
        let started = sensor::stream(self.bus, &mut self.sensor, true).await;
        if started.is_err() {
            self.close().await;
        }
        Ok(started?)
    }

    /// Spegne tutto ciò che si può spegnere. L'ultima immagine non si vede più.
    pub async fn close(&mut self) {
        self.pool.turn(|t| t.newest = None);
        if let Some((csi, isp)) = self.running.take() {
            if sensor::stream(self.bus, &mut self.sensor, false).await.is_err() {
                // Il sensore non ha sentito: la prossima volta si ricomincia da capo.
                self.loaded = false;
            }
            // In quest'ordine: i registri del processore vivono con l'orologio del ricevitore.
            isp.off();
            self.channel = Some(csi.off());
        }
    }

    /// Aspetta un quadro e ne fa l'anteprima. `false`: era incompleto, si passa al prossimo.
    pub async fn frame(&mut self, mirror: bool, pause: impl Fn(u64)) -> Result<bool, Fault> {
        let (csi, isp) = self.running.as_mut().expect("camera spenta");
        isp.frame().await;
        for _ in 0..10 {
            if csi.done() {
                break;
            }
            pause(40);
        }
        let whole = csi.done() && csi.whole();
        let full = self.filling;
        if whole {
            self.filling = 1 - full;
        }
        // SAFETY: come in `open`; l'altra immagine si è finita di ridurre un quadro fa.
        unsafe { csi.arm(self.frames[self.filling].pointer()) };
        if !whole {
            return Ok(false);
        }
        let free = self.pool.turn(|t| (0..3).find(|&i| t.newest != Some(i) && t.held != Some(i))).expect("tre immagini, due in uso");
        // SAFETY: `free` non è di nessuno, e a sceglierla è solo la camera (vedi `Pool`).
        let small = unsafe { &mut *self.pool.images[free as usize].get() };
        self.shrink.half(&self.frames[full], small, mirror).await.map_err(Fault::Pixels)?;
        self.pool.turn(|t| {
            t.newest = Some(free);
            t.count = t.count.wrapping_add(1);
        });
        Ok(true)
    }

    /// Comprime in JPEG l'ultimo quadro intero, non specchiato, in `out` (PSRAM, allineato a 128). Va chiamata tra un
    /// [`Camera::frame`] e il successivo: fino ad allora quel quadro non lo tocca nessuno.
    pub fn snap(&mut self, out: &mut [u8], quality: u8, pause: fn()) -> Result<usize, crate::jpeg::Squeeze> {
        crate::jpeg::squeeze(&self.frames[1 - self.filling], out, quality, pause)
    }

    /// Le misure partono dal prossimo quadro.
    pub fn measure(&mut self) {
        self.running.as_mut().expect("camera spenta").1.measure();
    }

    pub fn reading(&self) -> Reading {
        self.running.as_ref().expect("camera spenta").1.reading()
    }

    /// Contrasto e colore, come in [`rusty_camera::Look::strength`].
    pub fn set_strength(&mut self, (contrast, color): (u8, u8)) {
        self.running.as_mut().expect("camera spenta").1.set_strength(contrast, color);
    }

    /// Le regolazioni per i prossimi quadri.
    pub async fn apply(&mut self, plan: &Plan) -> Result<(), Fault> {
        self.running.as_mut().expect("camera spenta").1.set_colors(plan.gains, &plan.matrix);
        // Il filo è lo stesso del touch: ci passa solo ciò che cambia.
        let (lines, analog, digital) = self.exposed;
        if plan.lines != lines {
            sensor::set_exposure(self.bus, &mut self.sensor, plan.lines).await?;
            self.exposed.0 = plan.lines;
        }
        if plan.analog != analog {
            sensor::set_analog(self.bus, &mut self.sensor, plan.analog).await?;
            self.exposed.1 = plan.analog;
        }
        if plan.digital != digital {
            sensor::set_digital(self.bus, &mut self.sensor, plan.digital).await?;
            self.exposed.2 = plan.digital;
        }
        Ok(())
    }
}

/// L'anteprima, per chi disegna lo schermo.
pub struct Preview {
    pool: &'static Pool,
    stamp: Stamp,
}

impl Preview {
    /// Cambia a ogni immagine nuova.
    pub fn count(&self) -> u32 {
        self.pool.turn(|t| t.count)
    }

    /// Mette l'immagine più nuova in `screen`, largo `width`. `false` se non ce n'è.
    pub async fn put(&mut self, screen: &mut [u16], width: usize, at: (usize, usize)) -> Result<bool, pixels::Fault> {
        let Some(i) = self.pool.turn(|t| {
            t.held = t.newest;
            t.held
        }) else {
            return Ok(false);
        };
        // SAFETY: finché è in `held` la camera non la sceglie (vedi `Pool`).
        let image = unsafe { &*self.pool.images[i as usize].get() };
        let done = self.stamp.put(image, screen, width, at).await;
        self.pool.turn(|t| t.held = None);
        done.map(|()| true)
    }
}
