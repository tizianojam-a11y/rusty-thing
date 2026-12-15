//! La microSD: 4 linee a 40 MHz, lette dal DMA dritto nella memoria di chi chiede, anche in PSRAM.
//!
//! Per ora **solo lettura**: qui dentro non c'è modo di scrivere su una scheda.
//!
//! Il controller è lo stesso del chip radio, che sta sull'altro slot: ogni lettura lo tiene occupato, e
//! intanto la radio aspetta. Perciò le letture lunghe si fanno a pezzi, e fra uno e l'altro si dà la
//! precedenza a chi sta sull'altro slot.

#![no_std]

use aligned::{A4, Aligned};
use block_device_driver::BlockDevice as _;
use esp_hal::{Async, sdmmc::Slot};
use rusty_fs::{BLOCK, Disk};
use rusty_rt as rt;
use sdio::{BlockDevice, MmcError, sd};

pub use sdio::MmcError as Fault;

/// Blocchi in una richiesta sola: 64 KB, 4 ms. Il chip radio intanto ha posto per 20 pacchetti.
pub const SLICE: usize = 128;
/// E quando l'altro slot tace: 256 KB, 15 ms. Ogni richiesta costa circa 1 ms prima di partire.
pub const LONG_SLICE: usize = 512;
/// Oltre, una lettura non finirà più. La specifica SD dà 100 ms alla scheda per cominciare a rispondere.
const PATIENCE: u64 = 1_000_000;

type Blocks = Aligned<A4, [u8; BLOCK]>;

/// Le attese del driver fermano il task, non il core.
struct Pause;

impl embedded_hal_async::delay::DelayNs for Pause {
    async fn delay_ns(&mut self, ns: u32) {
        rt::sleep((ns as u64).div_ceil(1000));
    }
}

pub struct Sd {
    card: BlockDevice<sd::Card, Slot<'static, 0, Async>, Pause, BLOCK>,
    blocks: u64,
    slice: usize,
    recovered: u32,
    give_way: fn(u64) -> bool,
}

// SAFETY: `Slot` in modo `Async` non passa da un core all'altro perché la sua interruzione resta legata al
// core che l'ha accesa, e solo quello può spegnerla. Qui non si spegne mai (non si torna in modo
// `Blocking`, e `Sd` non restituisce lo slot). Il resto esp-hal lo protegge fra i due core: il motore con
// un mutex, lo stato del trasferimento con una sezione critica, e il risveglio passa da un `Waker`.
unsafe impl Send for Sd {}

impl Sd {
    /// Non tocca la scheda: ci pensa [`Sd::open`]. `give_way` riceve quanti microsecondi si è tenuto il
    /// controller, torna quando si può riprendere, e dice se l'altro slot tace.
    pub fn new(slot: Slot<'static, 0, Async>, give_way: fn(u64) -> bool) -> Self {
        Self { card: BlockDevice::new_uninit(slot, Pause), blocks: 0, slice: SLICE, recovered: 0, give_way }
    }

    /// Riconosce la scheda inserita. Si può richiamare dopo averla cambiata.
    pub fn open(&mut self) -> Result<(), Fault> {
        self.blocks = 0;
        patient(self.card.reacquire(40_000_000))?;
        self.blocks = self.card.card().csd.card_size() / BLOCK as u64;
        Ok(())
    }

    /// Chi è la scheda: costruttore e numero di serie.
    fn who(&self) -> (u8, u32) {
        let cid = &self.card.card().cid;
        (cid.manufacturer_id(), cid.serial())
    }

    /// Una richiesta, e se va male una seconda dopo aver riconosciuto la scheda da capo: un disturbo sul
    /// filo la lascia in uno stato da cui non esce da sola. Mai con una scheda diversa: i suoi blocchi
    /// non sono quelli chiesti.
    fn insist(&mut self, at: u64, to: &mut [Blocks]) -> Result<(), Fault> {
        let Err(e) = self.ask(at, to) else { return Ok(()) };
        let (who, blocks) = (self.who(), self.blocks);
        self.open()?;
        if (self.who(), self.blocks) != (who, blocks) {
            self.blocks = 0;
            return Err(e);
        }
        self.recovered += 1;
        self.ask(at, to)
    }

    /// Quante volte si è dovuta riconoscere da capo.
    pub fn recovered(&self) -> u32 {
        self.recovered
    }

    /// Se la scheda di prima è ancora lì. Costa la lettura di un blocco.
    pub fn is_there(&mut self) -> bool {
        let mut one = Aligned([0; BLOCK]);
        self.ask(0, core::slice::from_mut(&mut one)).is_ok()
    }

    /// Frequenza del filo, in Hz.
    pub fn hz(&self) -> u32 {
        self.card.freq()
    }

    fn ask(&mut self, at: u64, to: &mut [Blocks]) -> Result<(), Fault> {
        let t = rt::now();
        let r = patient(self.card.read(at as u32, to));
        self.slice = if (self.give_way)(rt::now() - t) { LONG_SLICE } else { SLICE };
        r
    }
}

fn patient<T>(f: impl Future<Output = Result<T, MmcError>>) -> Result<T, MmcError> {
    rt::block_on_until(f, rt::now() + PATIENCE).unwrap_or(Err(MmcError::Timeout))
}

impl Disk for Sd {
    type Error = Fault;

    fn blocks(&self) -> u64 {
        self.blocks
    }

    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), Fault> {
        let count = to.len() / BLOCK;
        if !to.len().is_multiple_of(BLOCK) || at.checked_add(count as u64).is_none_or(|end| end > self.blocks) {
            return Err(MmcError::BlockSize);
        }
        // SAFETY: `Aligned<A4, [u8; 512]>` sono gli stessi 512 byte con un allineamento di 4, e ogni
        // contenuto va bene. `align_to_mut` divide da sé ciò che non è allineato.
        let (head, whole, _) = unsafe { to.align_to_mut::<Blocks>() };
        if head.is_empty() {
            let (mut at, mut rest) = (at, whole);
            while !rest.is_empty() {
                let (piece, more) = rest.split_at_mut(self.slice.min(rest.len()));
                self.insist(at, piece)?;
                (at, rest) = (at + piece.len() as u64, more);
            }
            return Ok(());
        }
        // Memoria non allineata a 4 byte: un blocco per volta, passando da qui.
        let mut one = Aligned([0; BLOCK]);
        for (i, to) in to.chunks_exact_mut(BLOCK).enumerate() {
            self.insist(at + i as u64, core::slice::from_mut(&mut one))?;
            to.copy_from_slice(&one[..]);
        }
        Ok(())
    }
}
