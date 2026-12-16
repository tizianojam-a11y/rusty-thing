//! Composizione di un quadro sulla scheda: [`rusty_compose`] coi task del kernel e i canali DMA.
//!
//! Cosa disegnare lo dice un [`Picture`]: le scene della PPU, o l'interfaccia, che fa comporre solo le fasce cambiate. Le
//! app usano lo stesso codice, ma copiano e aspettano con chiamate di sistema: i canali restano di qui, dentro [`Blits`].

#![no_std]

use esp_hal::{
    Blocking,
    dma::{BurstSize, DmaDescriptor, DmaError, Mem2Mem, Mem2MemCapableChannel, Mem2MemEngine, SimpleMem2Mem, SimpleMem2MemTransfer},
};
pub use rusty_compose::{BAND, BAND_PIXELS, MAX_BANDS, Picture, Room};
use rusty_compose::{Copier, Crew, Floor};
use rusty_rt as rt;

/// I descrittori del canale DMA di un core.
#[repr(C, align(64))]
pub struct LaneMemory {
    rx: [DmaDescriptor; DESCRIPTORS],
    tx: [DmaDescriptor; DESCRIPTORS],
}

/// Un descrittore porta al massimo 4095 byte: cinque bastano per i 16 KB di una fascia.
const DESCRIPTORS: usize = 8;
/// La copia più grande, in byte: una fascia.
pub const MAX_COPY: usize = BAND_PIXELS * 2;

impl LaneMemory {
    pub const fn new() -> Self {
        Self { rx: [DmaDescriptor::EMPTY; DESCRIPTORS], tx: [DmaDescriptor::EMPTY; DESCRIPTORS] }
    }
}

impl Default for LaneMemory {
    fn default() -> Self {
        Self::new()
    }
}

/// Ciò che serve a un core per comporre: le sue due fasce e il suo canale DMA.
pub struct Lane<E: Mem2MemEngine> {
    room: &'static mut Room,
    dma: SimpleMem2Mem<'static, Blocking, E>,
}

impl<E: Mem2MemEngine> Lane<E> {
    pub fn new(room: &'static mut Room, mem: &'static mut LaneMemory, channel: impl Mem2MemCapableChannel<'static, Engine = E>) -> Result<Self, DmaError> {
        let dma = Mem2Mem::new(channel).with_descriptors(&mut mem.rx, &mut mem.tx, Some(BurstSize::Size64))?;
        Ok(Self { room, dma })
    }

    /// La sua memoria per comporre. Fuori da [`compose`] non contiene niente che serva.
    pub fn room(&mut self) -> &mut Room {
        self.room
    }

    /// Una fascia di RAM interna libera, per misure e controlli.
    pub fn scratch(&mut self) -> &mut [u16] {
        &mut self.room.0[0]
    }

    /// Il canale DMA, per copiare altro.
    pub fn blits(&mut self) -> Blits<'_, E> {
        self.split().1
    }

    fn split(&mut self) -> (&mut Room, Blits<'_, E>) {
        (self.room, Blits { flying: None, dma: &mut self.dma })
    }
}

/// Copie di memoria che vanno da sole, una alla volta.
pub struct Blits<'a, E: Mem2MemEngine> {
    flying: Option<SimpleMem2MemTransfer<'a, 'static, Blocking, E>>,
    dma: *mut SimpleMem2Mem<'static, Blocking, E>,
}

impl<E: Mem2MemEngine> Blits<'_, E> {
    /// Comincia a copiare `len` byte, al massimo [`MAX_COPY`]. Prima aspetta la copia precedente.
    ///
    /// # Safety
    /// `to` e `from` sono validi per `len` byte, e fino al prossimo `copy` o [`wait`](Self::wait), o alla fine di questo
    /// oggetto, nessuno scrive `from` né tocca `to`. Se non sono multipli di 64 dà errore.
    pub unsafe fn copy(&mut self, to: *mut u8, from: *const u8, len: usize) -> Result<(), DmaError> {
        self.wait();
        if len == 0 || len > MAX_COPY {
            return Err(DmaError::OutOfDescriptors);
        }
        // SAFETY: valide per il contratto di questa funzione. `dma` viene da un riferimento esclusivo che dura quanto `self`,
        // e l'unico altro che ne era nato, `flying`, è appena finito.
        let (dma, to, from) = unsafe { (&mut *self.dma, core::slice::from_raw_parts_mut(to, len), core::slice::from_raw_parts(from, len)) };
        self.flying = Some(dma.start_transfer(to, from)?);
        Ok(())
    }

    pub fn wait(&mut self) {
        if let Some(copy) = self.flying.take() {
            copy.wait().expect("copia DMA");
        }
    }
}

impl<E: Mem2MemEngine> Copier for Blits<'_, E> {
    unsafe fn start(&mut self, to: *mut u8, from: *const u8, len: usize) {
        // SAFETY: lo stesso contratto.
        unsafe { self.copy(to, from, len) }.expect("copia DMA della fascia");
    }

    fn finish(&mut self) {
        self.wait();
    }
}

/// I fili sono i task del kernel.
struct Kernel;

impl Floor for Kernel {
    type Thread = rt::Task;
    fn me() -> rt::Task {
        rt::Task::current()
    }
    fn park() {
        rt::park();
    }
    fn unpark(task: rt::Task) {
        task.unpark();
    }
}

static CREW: Crew<Kernel> = Crew::new();

/// Ciclo del task che compone sul secondo core: aspetta un quadro, aiuta, segnala. Quando non ce n'è chiama `other`, che
/// può usare la corsia, e se restituisce falso il task si ferma finché qualcuno non lo sveglia.
pub fn worker<E: Mem2MemEngine>(mut lane: Lane<E>, mut other: impl FnMut(&mut Lane<E>) -> bool) -> ! {
    let mut seen = 0;
    loop {
        let (room, mut blits) = lane.split();
        let helped = CREW.help(&mut seen, room, &mut blits);
        drop(blits);
        if !helped && !other(&mut lane) {
            rt::park();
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
    let (room, mut blits) = lane.split();
    CREW.compose(picture, fb, width, bands, room, &mut blits, helper);
}
