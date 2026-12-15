//! Composizione di un quadro su due core.
//!
//! Lo schermo è diviso in fasce di [`BAND`] righe. I due core se le prendono da un elenco comune,
//! così chi trova righe leggere ne fa di più. Ogni fascia si compone nella RAM interna e va nel
//! framebuffer in PSRAM una volta sola: gli strati sovrapposti non toccano la PSRAM. La copia la fa
//! il DMA, un canale per core, mentre il core compone già la fascia successiva: scritta dalla CPU
//! costerebbe 14 ms a quadro (87 MB/s, docs/bench/bench.md).
//!
//! Cosa disegnare lo dice un [`Picture`]: le scene della PPU, o l'interfaccia, che fa comporre solo
//! le fasce cambiate.

#![no_std]

use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicU32, Ordering},
};
use esp_hal::{
    Blocking,
    dma::{BurstSize, DmaDescriptor, DmaError, Mem2Mem, Mem2MemCapableChannel, Mem2MemEngine, SimpleMem2Mem},
};
use rusty_rt as rt;

/// Righe per fascia: 16 KB di RAM interna per core a 1024 pixel di larghezza.
pub const BAND: usize = 8;
pub const BAND_PIXELS: usize = 1024 * BAND;

/// Qualcosa che sa disegnare una fascia qualsiasi dello schermo, anche da due core insieme.
pub trait Picture: Sync {
    /// Riempie `rows`, righe intere di `width` pixel, la prima delle quali è la riga `y`.
    fn paint(&self, rows: &mut [u16], width: usize, y: usize);
}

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

impl Default for LaneMemory {
    fn default() -> Self {
        Self::new()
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

    /// Una fascia di RAM interna libera, per misure e controlli.
    pub fn scratch(&mut self) -> &mut [u16] {
        &mut self.bands[0]
    }
}

/// Un quadro da comporre.
#[derive(Clone, Copy)]
struct Job {
    picture: *const (dyn Picture + 'static),
    fb: *mut u16,
    width: usize,
    /// Le fasce da comporre, in ordine.
    bands: [u8; MAX_BANDS],
    count: u32,
    /// Il task da svegliare a quadro finito.
    owner: Option<rt::Task>,
}

/// Fasce di uno schermo, al massimo.
pub const MAX_BANDS: usize = 128;

struct Nothing;

impl Picture for Nothing {
    fn paint(&self, _: &mut [u16], _: usize, _: usize) {}
}

struct Shared {
    job: UnsafeCell<Job>,
    /// Prossima voce di `bands` da comporre.
    next: AtomicU32,
    /// Numero d'ordine dell'ultimo quadro richiesto.
    posted: AtomicU32,
    /// Ultimo quadro che l'aiutante ha finito di toccare.
    finished: AtomicU32,
}

// SAFETY: `job` lo scrive solo `compose`, quando l'aiutante non sta lavorando (`finished` vale
// `posted`); lui lo legge solo tra la pubblicazione di `posted` e quella di `finished`.
unsafe impl Sync for Shared {}

static SHARED: Shared = Shared {
    job: UnsafeCell::new(Job { picture: &Nothing, fb: core::ptr::null_mut(), width: 0, bands: [0; MAX_BANDS], count: 0, owner: None }),
    next: AtomicU32::new(0),
    posted: AtomicU32::new(0),
    finished: AtomicU32::new(0),
};

/// Compone fasce finché ce ne sono.
///
/// # Safety
/// `picture` deve essere viva; `fb` deve contenere tutte le fasce elencate, senza ripetizioni, ed
/// essere scritto solo da chi partecipa a questo quadro, finché tutti non sono usciti da qui.
unsafe fn work<E: Mem2MemEngine>(job: &Job, lane: &mut Lane<E>) {
    // SAFETY: viva per il contratto di questa funzione.
    let picture = unsafe { &*job.picture };
    let n = job.width * BAND;
    let [front, back] = lane.bands;
    let (mut front, mut back) = (&mut front[..n], &mut back[..n]);
    let claim = || job.bands[..job.count as usize].get(SHARED.next.fetch_add(1, Ordering::Relaxed) as usize).map(|b| *b as usize);

    let mut ready = claim();
    if let Some(b) = ready {
        picture.paint(front, job.width, b * BAND);
    }
    while let Some(b) = ready {
        // SAFETY: `claim` consegna ogni fascia a un solo core, quindi le destinazioni non si
        // sovrappongono; stanno nel framebuffer per il contratto di questa funzione.
        let dst = unsafe { core::slice::from_raw_parts_mut(job.fb.add(b * n).cast::<u8>(), n * 2) };
        // SAFETY: stessa memoria di `front`, vista a byte.
        let src = unsafe { core::slice::from_raw_parts(front.as_ptr().cast::<u8>(), n * 2) };
        let copy = lane.dma.start_transfer(dst, src).expect("copia DMA della fascia");
        ready = claim();
        if let Some(b) = ready {
            picture.paint(back, job.width, b * BAND);
        }
        copy.wait().expect("copia DMA della fascia");
        core::mem::swap(&mut front, &mut back);
    }
}

/// Ciclo del task che compone sul secondo core: aspetta un quadro, aiuta, segnala.
pub fn worker<E: Mem2MemEngine>(mut lane: Lane<E>) -> ! {
    let mut seen = 0;
    loop {
        let posted = SHARED.posted.load(Ordering::Acquire);
        if posted == seen {
            rt::park();
            continue;
        }
        seen = posted;
        // SAFETY: `compose` ha scritto il lavoro prima di `posted` e non lo tocca, né ritorna,
        // finché `finished` non vale `posted`: tutto resta vivo e fermo.
        let job = unsafe { &*SHARED.job.get() };
        let owner = job.owner;
        // SAFETY: come sopra; le fasce le ha controllate `compose`.
        unsafe { work(job, &mut lane) };
        // Da qui immagine e framebuffer possono sparire.
        SHARED.finished.store(posted, Ordering::Release);
        if let Some(owner) = owner {
            owner.unpark();
        }
    }
}

/// Compone in `fb` le fasce `bands` di `picture`, in ordine crescente e senza ripetizioni. Con
/// `helper`, il task che esegue [`worker`], partecipa anche il secondo core.
///
/// Un solo task può chiamarla: il lavoro da dividere è uno.
pub fn compose<E: Mem2MemEngine>(
    picture: &dyn Picture,
    fb: &mut [u16],
    width: usize,
    bands: impl Iterator<Item = usize>,
    lane: &mut Lane<E>,
    helper: Option<rt::Task>,
) {
    assert!(width * BAND <= BAND_PIXELS);
    let total = fb.len() / (width * BAND);
    // SAFETY: cambia solo la durata dichiarata: `picture` si usa solo prima di ritornare.
    let picture: *const (dyn Picture + 'static) = unsafe { core::mem::transmute(picture as *const dyn Picture) };
    let mut job = Job { picture, fb: fb.as_mut_ptr(), width, bands: [0; MAX_BANDS], count: 0, owner: Some(rt::Task::current()) };
    let mut above = None;
    for b in bands {
        assert!(b < total && above.is_none_or(|a| a < b), "fascia fuori dallo schermo o ripetuta");
        (job.bands[job.count as usize], above) = (b as u8, Some(b));
        job.count += 1;
    }
    // Per una fascia sola svegliare l'altro core costa più che comporla.
    let helper = helper.filter(|_| job.count > 1);
    SHARED.next.store(0, Ordering::Relaxed);
    let id = SHARED.posted.load(Ordering::Relaxed).wrapping_add(1);
    if let Some(helper) = helper {
        // SAFETY: l'aiutante ha finito il quadro precedente, altrimenti `compose` non sarebbe
        // tornata, e non guarda questo finché non si pubblica `posted`.
        unsafe { *SHARED.job.get() = job };
        SHARED.posted.store(id, Ordering::Release);
        helper.unpark();
    }
    // SAFETY: `fb` è in prestito per tutta la funzione e contiene le fasce, controllate sopra;
    // l'altro core ne esce prima del ritorno, per l'attesa qui sotto.
    unsafe { work(&job, lane) };
    if helper.is_some() {
        while SHARED.finished.load(Ordering::Acquire) != id {
            rt::park();
        }
    }
}
