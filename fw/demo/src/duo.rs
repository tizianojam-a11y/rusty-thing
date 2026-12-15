//! Composizione di un frame su due core.
//!
//! Lo schermo è diviso in fasce di [`BAND`] righe. I due core se le prendono da un contatore
//! comune, così chi trova righe leggere ne fa di più. Ogni fascia si compone nella RAM interna e
//! va nel framebuffer in PSRAM una volta sola: i layer sovrapposti non toccano la PSRAM. La copia
//! la fa il DMA, un canale per core, mentre il core compone già la fascia successiva: scritta dalla
//! CPU costerebbe 14 ms a frame (87 MB/s, docs/bench/bench.md).

use core::{
    ptr::null_mut,
    sync::atomic::{AtomicPtr, AtomicU8, AtomicU32, Ordering},
};
use esp_hal::{
    Blocking,
    dma::{BurstSize, DmaDescriptor, DmaError, Mem2Mem, Mem2MemCapableChannel, Mem2MemEngine, SimpleMem2Mem},
};
use rusty_rt as rt;
use rusty_ppu::{FrameStats, Scene, render_band};

/// Righe per fascia: 16 KB di RAM interna per core a 1024 pixel di larghezza.
pub const BAND: usize = 8;
pub const BAND_PIXELS: usize = 1024 * BAND;

/// Memoria interna di un core: una fascia in composizione, una in viaggio verso la PSRAM.
/// Allineata alla riga di cache, come vuole il DMA.
#[repr(C, align(64))]
pub struct LaneMemory {
    bands: [[u16; BAND_PIXELS]; 2],
    rx: [DmaDescriptor; DESCRIPTORS],
    tx: [DmaDescriptor; DESCRIPTORS],
}

/// Un descrittore porta al massimo 4095 byte: cinque bastano per i 16 KB di una fascia.
const DESCRIPTORS: usize = 8;

impl LaneMemory {
    pub const fn new() -> Self {
        Self {
            bands: [[0; BAND_PIXELS]; 2],
            rx: [DmaDescriptor::EMPTY; DESCRIPTORS],
            tx: [DmaDescriptor::EMPTY; DESCRIPTORS],
        }
    }
}

/// Ciò che serve a un core per comporre: le sue due fasce e il suo canale DMA.
pub struct Lane<E: Mem2MemEngine> {
    bands: &'static mut [[u16; BAND_PIXELS]; 2],
    dma: SimpleMem2Mem<'static, Blocking, E>,
}

impl<E: Mem2MemEngine> Lane<E> {
    pub fn new(mem: &'static mut LaneMemory, channel: impl Mem2MemCapableChannel<'static, Engine = E>) -> Result<Self, DmaError> {
        let dma = Mem2Mem::new(channel).with_descriptors(&mut mem.rx, &mut mem.tx, Some(BurstSize::Size64))?;
        Ok(Self { bands: &mut mem.bands, dma })
    }

    pub fn scratch(&mut self) -> &mut [u16] {
        &mut self.bands[0]
    }
}

struct Job {
    scene: AtomicPtr<Scene<'static>>,
    fb: AtomicPtr<u16>,
    width: AtomicU32,
    bands: AtomicU32,
    /// Prossima fascia da comporre.
    next: AtomicU32,
    /// Numero d'ordine del frame richiesto dal core 0.
    posted: AtomicU32,
    /// Ultimo frame che il core 1 ha finito di toccare.
    finished: AtomicU32,
    dropped: AtomicU32,
    /// Il task da svegliare a frame finito.
    owner: AtomicU8,
}

static JOB: Job = Job {
    scene: AtomicPtr::new(null_mut()),
    fb: AtomicPtr::new(null_mut()),
    width: AtomicU32::new(0),
    bands: AtomicU32::new(0),
    next: AtomicU32::new(0),
    posted: AtomicU32::new(0),
    finished: AtomicU32::new(0),
    dropped: AtomicU32::new(0),
    owner: AtomicU8::new(0),
};

/// Compone fasce finché ce ne sono.
///
/// # Safety
/// `fb` deve puntare a `bands * BAND * width` pixel validi, scritti solo da chi partecipa a questo
/// frame, e restare valido finché tutti i partecipanti non sono usciti da questa funzione.
unsafe fn work<E: Mem2MemEngine>(scene: &Scene, fb: *mut u16, width: usize, bands: u32, lane: &mut Lane<E>) -> FrameStats {
    let mut stats = FrameStats::default();
    let n = width * BAND;
    let [front, back] = lane.bands;
    let (mut front, mut back) = (&mut front[..n], &mut back[..n]);
    let claim = || Some(JOB.next.fetch_add(1, Ordering::Relaxed)).filter(|b| *b < bands);

    let mut ready = claim();
    if let Some(b) = ready {
        stats += render_band(scene, front, width, b as usize * BAND);
    }
    while let Some(b) = ready {
        // SAFETY: `claim` consegna ogni fascia a un solo core, quindi le destinazioni non si
        // sovrappongono; stanno nel framebuffer per il contratto di questa funzione.
        let dst = unsafe { core::slice::from_raw_parts_mut(fb.add(b as usize * n).cast::<u8>(), n * 2) };
        // SAFETY: stessa memoria di `front`, vista a byte.
        let src = unsafe { core::slice::from_raw_parts(front.as_ptr().cast::<u8>(), n * 2) };
        let copy = lane.dma.start_transfer(dst, src).expect("copia DMA della fascia");
        ready = claim();
        if let Some(b) = ready {
            stats += render_band(scene, back, width, b as usize * BAND);
        }
        copy.wait().expect("copia DMA della fascia");
        core::mem::swap(&mut front, &mut back);
    }
    stats
}

/// Accende le istruzioni vettoriali usate dalla PPU. Ogni core la chiama prima di comporre.
pub fn enable_vectors() {
    let rev = esp_hal::efuse::chip_revision();
    assert!(rev >= esp_hal::efuse::ChipRevision::from_combined(300), "la PPU vettoriale vuole un ESP32-P4 v3.0 o successivo");
    // SAFETY: revisione del chip appena verificata.
    unsafe { rusty_ppu::pie::enable() };
}

/// Ciclo del task che compone sul secondo core: aspetta un frame, aiuta, segnala.
pub fn worker<E: Mem2MemEngine>(mut lane: Lane<E>) -> ! {
    enable_vectors();
    let mut seen = 0;
    loop {
        let posted = JOB.posted.load(Ordering::Acquire);
        if posted == seen {
            rt::park();
            continue;
        }
        seen = posted;
        // SAFETY: `render` pubblica scena e framebuffer prima di `posted` (Release/Acquire) e non
        // ritorna, quindi li tiene vivi, finché `finished` non vale `posted`.
        let stats = unsafe {
            work(
                &*JOB.scene.load(Ordering::Relaxed),
                JOB.fb.load(Ordering::Relaxed),
                JOB.width.load(Ordering::Relaxed) as usize,
                JOB.bands.load(Ordering::Relaxed),
                &mut lane,
            )
        };
        JOB.dropped.store(stats.sprites_dropped, Ordering::Relaxed);
        // Da qui scena e framebuffer possono sparire: il numero del task si legge prima.
        let owner = JOB.owner.load(Ordering::Relaxed);
        JOB.finished.store(posted, Ordering::Release);
        rt::Task::from_id(owner).unpark();
    }
}

/// Compone la scena in `fb`. Con `helper` partecipa anche il secondo core: è il task che esegue
/// [`worker`]. Solo il core 0 può chiamarla. Restituisce gli sprite scartati.
pub fn render<E: Mem2MemEngine>(scene: &Scene, fb: &mut [u16], width: usize, lane: &mut Lane<E>, helper: Option<rt::Task>) -> u32 {
    assert!(width * BAND <= BAND_PIXELS && fb.len() % (width * BAND) == 0);
    let bands = (fb.len() / (width * BAND)) as u32;
    JOB.next.store(0, Ordering::Relaxed);
    let id = JOB.posted.load(Ordering::Relaxed).wrapping_add(1);
    if let Some(helper) = helper {
        JOB.scene.store((scene as *const Scene).cast_mut().cast(), Ordering::Relaxed);
        JOB.fb.store(fb.as_mut_ptr(), Ordering::Relaxed);
        JOB.width.store(width as u32, Ordering::Relaxed);
        JOB.bands.store(bands, Ordering::Relaxed);
        JOB.owner.store(rt::Task::current().id(), Ordering::Relaxed);
        JOB.posted.store(id, Ordering::Release);
        helper.unpark();
    }
    // SAFETY: `fb` è preso in prestito per tutta la funzione e misura esattamente `bands` fasce;
    // l'altro core ne esce prima del `return`, per l'attesa qui sotto.
    let mut dropped = unsafe { work(scene, fb.as_mut_ptr(), width, bands, lane) }.sprites_dropped;
    if helper.is_some() {
        while JOB.finished.load(Ordering::Acquire) != id {
            rt::park();
        }
        dropped += JOB.dropped.load(Ordering::Relaxed);
    }
    dropped
}
