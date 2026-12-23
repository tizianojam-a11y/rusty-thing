//! La microSD: 4 linee a 40 MHz, col DMA dritto nella memoria di chi chiede, anche in PSRAM.
//!
//! Il controller è lo stesso del chip radio, che sta sull'altro slot: ogni richiesta lo tiene occupato, e
//! intanto la radio aspetta. Perciò quelle lunghe si fanno a pezzi, e fra uno e l'altro si dà la
//! precedenza a chi sta sull'altro slot.

#![no_std]

use aligned::{A4, Aligned};
use block_device_driver::BlockDevice as _;
use esp_hal::{Async, sdmmc::Slot};
use rusty_fs::{BLOCK, Disk, DiskMut};
use rusty_rt as rt;
use sdio::{BlockDevice, MmcError, sd};


pub use sdio::MmcError as Fault;

/// Blocchi in una richiesta sola: 64 KB, 4 ms. Il chip radio intanto ha posto per 20 pacchetti.
pub const SLICE: usize = 128;
/// E quando l'altro slot tace: 256 KB, 15 ms. Ogni richiesta costa circa 1 ms prima di partire, e una scrittura in più
/// aspetta che la scheda abbia finito di registrare: con pezzi da 64 KB una registrazione della camera andava a 2 MB/s in 803
/// richieste.
pub const LONG_SLICE: usize = 512;
/// Le letture si allungano quando la radio tace da tanto: chi legge un file lungo lo riprende subito, e la radio passerebbe
/// di rado. Le scritture appena tace: si sveglia ogni 100 ms circa per il router, e non tacerebbe mai abbastanza.
const QUIET: u64 = 100_000;
/// Oltre, una lettura non finirà più. La specifica SD dà 100 ms alla scheda per cominciare a rispondere.
const PATIENCE: u64 = 1_000_000;

type Blocks = Aligned<A4, [u8; BLOCK]>;

/// Di qui passano i dati che il DMA non può toccare da dove sono: non allineati, o in flash. 64 KB in PSRAM, quanto una
/// richiesta intera ([`SLICE`]). Con 4 KB ogni richiesta portava 8 blocchi, e un video della camera, i cui quadri non
/// cominciano mai a 4 byte, si scriveva a 0,8 MB/s invece di 7 (2026-12-22).
type Passage = [Blocks; SLICE];

/// Se i dati stanno fra le costanti del programma. Quelle sono in flash, e il DMA della microSD non ci arriva:
/// `sdio` rifiuterebbe la richiesta (TRM ESP32-P4, capitolo SDHOST: solo RAM interna e PSRAM).
fn in_flash(data: &[u8]) -> bool {
    unsafe extern "C" {
        static _rodata_start: u8;
        static _rodata_end: u8;
    }
    // Del linker conta solo l'indirizzo: non si legge niente.
    (&raw const _rodata_start..&raw const _rodata_end).contains(&data.as_ptr())
}

/// Le attese del driver fermano il task, non il core.
struct Pause;

impl embedded_hal_async::delay::DelayNs for Pause {
    async fn delay_ns(&mut self, ns: u32) {
        rt::sleep((ns as u64).div_ceil(1000));
    }
}

/// Ciò che si chiede alla scheda. Anche una scrittura si può ripetere: mette le stesse cose nello stesso posto.
enum What<'a> {
    Read(&'a mut [Blocks]),
    Write(&'a [Blocks]),
}

pub struct Sd {
    card: BlockDevice<sd::Card, Slot<'static, 0, Async>, Pause, BLOCK>,
    blocks: u64,
    /// Da quanto tace la radio, all'ultima richiesta.
    quiet: u64,
    recovered: u32,
    /// `None` solo mentre lo si usa.
    passage: Option<&'static mut Passage>,
    give_way: fn(u64) -> u64,
    tally: Tally,
}

/// Quanto si è scritto, dritto dalla memoria di chi chiama o passando dal passaggio: richieste, blocchi, microsecondi.
#[derive(Clone, Copy, Default, Debug)]
pub struct Tally {
    pub straight: (u32, u64, u64),
    pub through: (u32, u64, u64),
    /// Microsecondi passati a lasciare il motore alla radio, dentro quelli di sopra.
    pub radio: u64,
    /// Delle scritture: microsecondi a mandare i dati, e ad aspettare che la scheda li abbia registrati.
    pub moving: u32,
    pub waiting: u32,
}

// SAFETY: `Slot` in modo `Async` non passa da un core all'altro perché la sua interruzione resta legata al
// core che l'ha accesa, e solo quello può spegnerla. Qui non si spegne mai (non si torna in modo
// `Blocking`, e `Sd` non restituisce lo slot). Il resto esp-hal lo protegge fra i due core: il motore con
// un mutex, lo stato del trasferimento con una sezione critica, e il risveglio passa da un `Waker`.
unsafe impl Send for Sd {}

impl Sd {
    /// Non tocca la scheda: ci pensa [`Sd::open`]. `give_way` riceve quanti microsecondi si è tenuto il
    /// controller, torna quando si può riprendere, e dice da quanti microsecondi l'altro slot tace (zero se lavora).
    ///
    /// # Panics
    /// Alla seconda chiamata: lo slot è uno.
    pub fn new(slot: Slot<'static, 0, Async>, give_way: fn(u64) -> u64) -> Self {
        // Il passaggio sta in PSRAM, che si azzera all'avvio: lì vanno solo tipi fatti di zeri, e `Aligned` non lo dice.
        #[esp_hal::ram(unstable(psram, zeroed))]
        static mut PASSAGE: [[u32; BLOCK / 4]; SLICE] = [[0; BLOCK / 4]; SLICE];
        static TAKEN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
        assert!(!TAKEN.swap(true, core::sync::atomic::Ordering::AcqRel), "lo slot è uno");
        // SAFETY: si prende una volta sola (`TAKEN`). `Blocks` è `[u8; BLOCK]` allineato a 4, come `[u32; BLOCK / 4]`:
        // stessa misura e stesso allineamento, e ogni valore di byte va bene.
        let passage = unsafe { &mut *(&raw mut PASSAGE).cast::<Passage>() };
        Self { passage: Some(passage), card: BlockDevice::new_uninit(slot, Pause), blocks: 0, quiet: 0, recovered: 0, give_way, tally: Tally::default() }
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
    fn insist(&mut self, at: u64, mut what: What) -> Result<(), Fault> {
        let Err(e) = self.ask(at, &mut what) else { return Ok(()) };
        let (who, blocks) = (self.who(), self.blocks);
        self.open()?;
        if (self.who(), self.blocks) != (who, blocks) {
            self.blocks = 0;
            return Err(e);
        }
        self.recovered += 1;
        self.ask(at, &mut what)
    }

    /// I conti delle scritture da [`Sd::tally`] di prima.
    pub fn tally(&mut self) -> Tally {
        let (moving, waiting) = esp_hal::sdmmc::take_write_times();
        Tally { moving, waiting, ..core::mem::take(&mut self.tally) }
    }

    /// Presta il passaggio a `f` insieme alla scheda.
    fn through(&mut self, f: impl FnOnce(&mut Self, &mut Passage) -> Result<(), Fault>) -> Result<(), Fault> {
        let passage = core::mem::take(&mut self.passage).expect("passaggio già in uso");
        let r = f(self, passage);
        self.passage = Some(passage);
        r
    }

    /// Se `len` byte da `at` sono blocchi interi e stanno sulla scheda.
    fn check(&self, at: u64, len: usize) -> Result<(), Fault> {
        let end = at.checked_add((len / BLOCK) as u64);
        if len.is_multiple_of(BLOCK) && end.is_some_and(|end| end <= self.blocks) { Ok(()) } else { Err(MmcError::BlockSize) }
    }

    /// Quante volte si è dovuta riconoscere da capo.
    pub fn recovered(&self) -> u32 {
        self.recovered
    }

    /// Se la scheda di prima è ancora lì. Costa la lettura di un blocco.
    pub fn is_there(&mut self) -> bool {
        let mut one = Aligned([0; BLOCK]);
        self.ask(0, &mut What::Read(core::slice::from_mut(&mut one))).is_ok()
    }

    /// Frequenza del filo, in Hz.
    pub fn hz(&self) -> u32 {
        self.card.freq()
    }

    fn ask(&mut self, at: u64, what: &mut What) -> Result<(), Fault> {
        let t = rt::now();
        let r = match what {
            What::Read(to) => patient(self.card.read(at as u32, to)),
            // Torna quando la scheda ha finito di scrivere, non quando ha ricevuto.
            What::Write(from) => patient(self.card.write(at as u32, from)),
        };
        let done = rt::now();
        self.quiet = (self.give_way)(done - t);
        self.tally.radio += rt::now() - done;
        r
    }
}

fn patient<T>(f: impl Future<Output = Result<T, MmcError>>) -> Result<T, MmcError> {
    rt::block_on_until(f, rt::now() + PATIENCE).unwrap_or(Err(MmcError::Timeout))
}

impl rusty_files::Card for Sd {
    fn is_there(&mut self) -> bool {
        Sd::is_there(self)
    }
}

impl Disk for Sd {
    type Error = Fault;

    fn blocks(&self) -> u64 {
        self.blocks
    }

    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), Fault> {
        self.check(at, to.len())?;
        // SAFETY: `Aligned<A4, [u8; 512]>` sono gli stessi 512 byte con un allineamento di 4, e ogni
        // contenuto va bene. `align_to_mut` divide da sé ciò che non è allineato.
        let (head, whole, _) = unsafe { to.align_to_mut::<Blocks>() };
        if head.is_empty() {
            let (mut at, mut rest) = (at, whole);
            while !rest.is_empty() {
                let slice = if self.quiet > QUIET { LONG_SLICE } else { SLICE };
                let (piece, more) = rest.split_at_mut(slice.min(rest.len()));
                self.insist(at, What::Read(piece))?;
                (at, rest) = (at + piece.len() as u64, more);
            }
            return Ok(());
        }
        let mut at = at;
        for to in to.chunks_mut(size_of::<Passage>()) {
            let count = to.len() / BLOCK;
            self.through(|sd, passage| {
                sd.insist(at, What::Read(&mut passage[..count]))?;
                to.chunks_exact_mut(BLOCK).zip(passage).for_each(|(to, b)| to.copy_from_slice(&b[..]));
                Ok(())
            })?;
            at += count as u64;
        }
        Ok(())
    }
}

impl DiskMut for Sd {
    fn write(&mut self, at: u64, from: &[u8]) -> Result<(), Fault> {
        self.check(at, from.len())?;
        // SAFETY: come in `read`.
        let (head, whole, _) = unsafe { from.align_to::<Blocks>() };
        if head.is_empty() && !in_flash(from) {
            let (mut at, mut rest) = (at, whole);
            let t = rt::now();
            while !rest.is_empty() {
                let slice = if self.quiet > 0 { LONG_SLICE } else { SLICE };
                let (piece, more) = rest.split_at(slice.min(rest.len()));
                self.insist(at, What::Write(piece))?;
                (at, rest) = (at + piece.len() as u64, more);
                self.tally.straight.0 += 1;
            }
            self.tally.straight.1 += whole.len() as u64;
            self.tally.straight.2 += rt::now() - t;
            return Ok(());
        }
        let mut at = at;
        let t = rt::now();
        for from in from.chunks(size_of::<Passage>()) {
            let count = from.len() / BLOCK;
            self.through(|sd, passage| {
                from.chunks_exact(BLOCK).zip(passage.iter_mut()).for_each(|(from, b)| b.copy_from_slice(from));
                sd.insist(at, What::Write(&passage[..count]))
            })?;
            at += count as u64;
            self.tally.through.0 += 1;
        }
        self.tally.through.1 += (from.len() / BLOCK) as u64;
        self.tally.through.2 += rt::now() - t;
        Ok(())
    }
}
