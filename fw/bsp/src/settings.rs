//! Dove stanno le impostazioni: la partizione "nvs" di 24 KB che espflash prevede già. Caricare un
//! firmware nuovo non la tocca.

use esp_hal::{
    Blocking,
    flash::{Error, Flash},
};
use rusty_settings::{SECTOR, Store, WORDS};

/// Tabella delle partizioni: indirizzo e formato in `esp_flash_partitions.h` di ESP-IDF
/// (`esp_partition_info_t`, 32 byte: sigla, tipo, sottotipo, inizio, dimensione, nome).
const TABLE: u32 = 0x8000;
const ENTRY_MAGIC: u32 = 0x50AA;
/// Tipo 1 (dati), sottotipo 2 (NVS).
const NVS: u32 = 0x0201_0000 | ENTRY_MAGIC;

pub struct Region {
    flash: Flash<'static, Blocking>,
    start: u32,
    sectors: u32,
}

impl Region {
    /// `None` se la scheda non ha la partizione.
    pub fn find(mut flash: Flash<'static, Blocking>) -> Option<Self> {
        let mut table = [0; WORDS];
        flash.read(TABLE, &mut table).ok()?;
        let entry = table.as_chunks::<8>().0.iter().take_while(|e| e[0] as u16 as u32 == ENTRY_MAGIC).find(|e| e[0] == NVS)?;
        let (start, sectors) = (entry[1], entry[2] / SECTOR);
        (start.is_multiple_of(SECTOR) && sectors >= 2).then_some(Self { flash, start, sectors })
    }

    fn at(&self, at: u32, len: u32) -> u32 {
        assert!(at + len <= self.sectors * SECTOR, "fuori dalla zona delle impostazioni");
        self.start + at
    }
}

/// Gli ultimi byte della flash, lontani dal programma che comincia da 64 KB e ne occupa un paio di milioni.
pub struct Tail<'a> {
    flash: &'a mut Flash<'static, Blocking>,
    start: u32,
    sectors: u32,
}

impl Region {
    pub fn tail(&mut self, bytes: u32) -> Tail<'_> {
        const END: u32 = crate::FLASH_MB as u32 * 1024 * 1024;
        assert!(bytes.is_multiple_of(SECTOR) && bytes <= 1 << 20);
        Tail { flash: &mut self.flash, start: END - bytes, sectors: bytes / SECTOR }
    }
}

impl Tail<'_> {
    fn at(&self, at: u32, len: u32) -> u32 {
        assert!(at + len <= self.sectors * SECTOR, "fuori dalla zona delle app");
        self.start + at
    }
}

impl Store for Tail<'_> {
    type Error = Error;

    fn sectors(&self) -> u32 {
        self.sectors
    }

    fn read(&mut self, at: u32, page: &mut [u32; WORDS]) -> Result<(), Error> {
        // La flash vuole memoria interna, e questa pagina può stare in PSRAM.
        let mut inner = [0; WORDS];
        self.flash.read(self.at(at, 4 * WORDS as u32), &mut inner)?;
        *page = inner;
        Ok(())
    }

    fn write(&mut self, at: u32, page: &[u32; WORDS]) -> Result<(), Error> {
        let at = self.at(at, 4 * WORDS as u32);
        let inner = *page;
        // SAFETY: `at` controlla che si resti negli ultimi byte della flash: il programma finisce milioni di byte prima, e
        // nessuno li mappa in memoria.
        unsafe { self.flash.write(at, &inner) }
    }

    fn erase(&mut self, sector: u32) -> Result<(), Error> {
        let from = self.at(sector * SECTOR, SECTOR);
        // SAFETY: come sopra.
        unsafe { self.flash.erase(from, from + SECTOR) }
    }
}

impl Store for Region {
    type Error = Error;

    fn sectors(&self) -> u32 {
        self.sectors
    }

    fn read(&mut self, at: u32, page: &mut [u32; WORDS]) -> Result<(), Error> {
        self.flash.read(self.at(at, 4 * WORDS as u32), page)
    }

    fn write(&mut self, at: u32, page: &[u32; WORDS]) -> Result<(), Error> {
        let at = self.at(at, 4 * WORDS as u32);
        // SAFETY: `at` controlla che si resti nella partizione delle impostazioni, che non contiene
        // codice né dati del programma e che nessuno mappa in memoria.
        unsafe { self.flash.write(at, page) }
    }

    fn erase(&mut self, sector: u32) -> Result<(), Error> {
        let from = self.at(sector * SECTOR, SECTOR);
        // SAFETY: come sopra.
        unsafe { self.flash.erase(from, from + SECTOR) }
    }
}
