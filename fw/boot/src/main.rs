//! Legge `rusty-thing/sistema.bin` dalla microSD, lo controlla e lo fa partire. Se non c'è, riprova: si può mettere la
//! scheda quando si vuole, e intanto lo schermo dà un lampo al secondo. Se il file è rovinato parte quello di prima.
//!
//! È l'unico programma nella flash, dove si può scrivere una volta sola (docs/log.md, 16 dicembre 2026): tutto ciò che
//! può cambiare sta sulla scheda. `tools/sdimage.py` lo manda anche dal PC: compilato con `save` porta con sé il file da
//! mettere sulla microSD.

#![no_std]
#![no_main]

mod hop;

use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
    gpio::{Level, Output, OutputConfig},
    main,
    sdmmc::{Config, SdHostController, SlotConfig},
};
use log::{info, warn};
use rusty_boot::{BLOCK, Bad, DESK, Image, Sum};
use rusty_bsp::usb_log;
use rusty_fs::{Desk, Dir, Fault, Part, Volume, parts};
#[cfg(feature = "save")]
use rusty_fs::{Stamp, Time};
use rusty_rt as rt;
use rusty_sd::Sd;
use static_cell::{ConstStaticCell, StaticCell};

esp_bootloader_esp_idf::esp_app_desc!();

const FOLDER: &str = "rusty-thing";
const FILE: &str = "sistema.bin";
/// Il sistema di prima dell'ultimo aggiornamento.
const BEFORE: &str = "sistema-prima.bin";
/// Quanto si aspetta prima di riprovare, e quanto dura il lampo.
const AGAIN: u64 = 1_000_000;
const FLASH: u64 = 30_000;

/// In cima alla PSRAM il PC lascia detto se c'è un file da salvare: questa parola, quanti byte, e l'ora da scriverci.
#[cfg(feature = "save")]
const NOTE: u32 = 0x49FF_FF00;
#[cfg(feature = "save")]
const SAVE: u32 = u32::from_le_bytes(*b"SAVE");
/// Fine della scrivania: qui sta l'elenco dei pezzi per il sistema.
const LIST: u32 = DESK.end - 4096;

#[derive(Debug)]
#[allow(dead_code, reason = "i dettagli si leggono nel registro, con Debug")]
enum Trouble {
    Card(rusty_sd::Fault),
    Volume(Fault<rusty_sd::Fault>),
    Bad(Bad),
    /// Il pezzo che va lì è rovinato.
    Sum(u32),
    /// I pezzi in attesa non ci stanno.
    Room,
}

impl From<Fault<rusty_sd::Fault>> for Trouble {
    fn from(e: Fault<rusty_sd::Fault>) -> Self {
        Self::Volume(e)
    }
}

#[main]
fn main() -> ! {
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    usb_log::init(p.USB_DEVICE, p.GPIO25, p.GPIO24);
    rt::start(10);
    info!("avvio: cerco il sistema sulla microSD");
    static HOST: StaticCell<SdHostController> = StaticCell::new();
    let host: &'static SdHostController = HOST.init(SdHostController::new(p.SDHOST, Config::default()).expect("controller SDIO"));
    let slot = host
        .slot::<0>(SlotConfig::default())
        .expect("slot 0")
        .with_clk(p.GPIO43)
        .with_cmd(p.GPIO44)
        .with_data0(p.GPIO39)
        .with_data1(p.GPIO40)
        .with_data2(p.GPIO41)
        .with_data3(p.GPIO42)
        .into_async();
    // Il chip radio non è ancora acceso: il controller è tutto della microSD.
    let mut card = Sd::new(slot, |_| true);
    static DESKTOP: ConstStaticCell<Desk> = ConstStaticCell::new(Desk::new());
    let desk = DESKTOP.take();
    // La luce dello schermo (docs/hardware.md). Il pannello non è acceso: si vede solo un chiarore.
    let mut light = Output::new(p.GPIO23, Level::Low, OutputConfig::default());
    let mut again = false;
    loop {
        if let Err(e) = attempt(&mut card, desk) {
            warn!("avvio: {e:?}");
        }
        // Il primo errore può essere un contatto: non si spaventa nessuno.
        if core::mem::replace(&mut again, true) {
            light.set_high();
            rt::sleep(FLASH);
            light.set_low();
        }
        rt::sleep(AGAIN);
    }
}

/// Torna solo se non si può partire.
fn attempt(card: &mut Sd, desk: &mut Desk) -> Result<(), Trouble> {
    card.open().map_err(Trouble::Card)?;
    let found = parts(card)?;
    let mut last = Trouble::Volume(Fault::NotFound);
    for &part in found.iter() {
        if let Err(e) = from_volume(card, part, desk) {
            last = e;
        }
    }
    Err(last)
}

fn from_volume(card: &mut Sd, part: Part, desk: &mut Desk) -> Result<(), Trouble> {
    let mut volume = Volume::open(card, part, desk)?;
    #[cfg(feature = "save")]
    save(&mut volume)?;
    let folder = volume.find(volume.root(), FOLDER)?.dir().ok_or(Trouble::Volume(Fault::NotFound))?;
    if let Err(e) = from_file(&mut volume, folder, FILE) {
        warn!("avvio: {FILE}, {e:?}");
    }
    from_file(&mut volume, folder, BEFORE)
}

fn from_file(volume: &mut Volume<&mut Sd>, folder: Dir, name: &str) -> Result<(), Trouble> {
    let t = rt::now();
    let mut file = volume.find(folder, name)?.file().ok_or(Trouble::Volume(Fault::NotFound))?;
    // Il primo blocco passa dalla scrivania: lì il DMA arriva di sicuro.
    let first = memory(DESK.start, BLOCK as u32);
    volume.read(&mut file, 0, first)?;
    let image = Image::parse(first.first_chunk().expect("un blocco")).map_err(Trouble::Bad)?;

    // Ciò che va sotto la scrivania per ora si mette sopra: lì sotto gira questo programma.
    let mut waiting = DESK.start;
    let mut placed = [0; rusty_boot::MOST];
    for (at, p) in placed.iter_mut().zip(image.pieces()) {
        *at = p.to;
        if p.to < DESK.start || p.inside() {
            *at = waiting;
            // Multipli di 128, una riga di cache: oltre non tocca a nessun altro.
            waiting += p.room();
            if waiting > LIST {
                return Err(Trouble::Room);
            }
        }
        let room = memory(*at, p.room());
        if volume.read(&mut file, p.at as u64, room)? != room.len() {
            return Err(Trouble::Volume(Fault::Broken));
        }
        let mut sum = Sum::default();
        sum.add(&room[..p.len as usize]);
        if sum.get() != p.sum {
            return Err(Trouble::Sum(p.to));
        }
    }
    info!("avvio: {} KB letti e controllati in {} ms, da {} ms acceso", image.size() >> 10, (rt::now() - t) / 1000, rt::now() / 1000);

    let list = memory(LIST, 4096);
    let mut words = list.as_chunks_mut::<4>().0.iter_mut();
    let mut put = |v: u32| *words.next().expect("elenco lungo") = v.to_le_bytes();
    let pairs = || placed.iter().copied().zip(image.pieces().iter().copied());
    put(pairs().filter(|(_, p)| !p.inside()).count() as u32);
    pairs().filter(|(_, p)| !p.inside()).for_each(|(at, p)| [p.to, p.len, p.sum, at].into_iter().for_each(&mut put));
    // SAFETY: il core 1 non è mai partito, la microSD ha finito (le letture aspettano il DMA), e i pezzi sono controllati.
    unsafe { hop::hop(image.entry, LIST, (rusty_bsp::PSRAM_MB as u32) << 20, pairs().filter(|(_, p)| p.inside())) }
}

/// Se il PC ha mandato un file nuovo lo mette sulla scheda, e tiene quello di prima.
#[cfg(feature = "save")]
fn save(volume: &mut Volume<&mut Sd>) -> Result<(), Trouble> {
    let note = memory(NOTE, 12);
    let word = |i: usize| u32::from_le_bytes(note[4 * i..4 * i + 4].try_into().expect("quattro byte"));
    let (size, time) = (word(1), word(2));
    if word(0) != SAVE || size < BLOCK as u32 || size > NOTE - DESK.start {
        return Ok(());
    }
    let data = memory(DESK.start, size);
    let image = Image::parse(data.first_chunk().expect("un blocco")).map_err(Trouble::Bad)?;
    if image.size() != size {
        return Err(Trouble::Bad(Bad::Sum));
    }
    let t = rt::now();
    let now = Stamp { time: Time::unpack(time), zone: None };
    let root = volume.root();
    let folder = match volume.find(volume.root(), FOLDER) {
        Err(Fault::NotFound) => {
            volume.make_dir(&root, FOLDER, now)?;
            volume.find(volume.root(), FOLDER)?
        }
        found => found?,
    };
    let folder = folder.dir().ok_or(Trouble::Volume(Fault::Exists))?;
    // In ogni momento almeno uno dei due c'è.
    if volume.find(folder, FILE).is_ok() {
        match volume.remove(&folder, BEFORE) {
            Ok(()) | Err(Fault::NotFound) => {}
            Err(e) => return Err(e.into()),
        }
        volume.rename(&folder, FILE, &folder, BEFORE)?;
    }
    volume.put(&folder, FILE, data, now)?;
    volume.sync()?;
    note[..4].fill(0);
    info!("avvio: {} KB scritti sulla microSD in {} ms", size >> 10, (rt::now() - t) / 1000);
    Ok(())
}

/// Un pezzo di PSRAM sopra la parte di questo programma (`_usb_boot_top` in `boot.x`).
fn memory(at: u32, len: u32) -> &'static mut [u8] {
    assert!(at >= DESK.start && at + len <= rusty_boot::PSRAM.end);
    // SAFETY: il programma finisce sotto `_usb_boot_top`, e la PSRAM dopo di lui non la chiede nessun altro a esp-hal
    // (`Psram::raw_parts`). Ogni contenuto va bene. Chi chiama non tiene due pezzi sovrapposti insieme: il primo blocco non si guarda più dopo `Image::parse`.
    unsafe { core::slice::from_raw_parts_mut(at as *mut u8, len as usize) }
}
