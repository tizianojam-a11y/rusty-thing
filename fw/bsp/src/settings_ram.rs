//! Le impostazioni quando la flash non si usa: stanno in PSRAM, e chi le apre le porta sulla microSD.
//! Stesse funzioni di `settings.rs`.

use core::{
    convert::Infallible,
    sync::atomic::{AtomicBool, Ordering},
};
use rusty_settings::{SECTOR, Store, WORDS};

const WORDS_IN_SECTOR: usize = SECTOR as usize / 4;
/// Come la partizione vera, e come la cassaforte delle app.
const SECTORS: usize = 6;
const VAULT: usize = 16;

#[esp_hal::ram(unstable(psram, zeroed))]
static mut ROOM: [[u32; WORDS_IN_SECTOR]; SECTORS + VAULT] = [[0; WORDS_IN_SECTOR]; SECTORS + VAULT];
static TAKEN: AtomicBool = AtomicBool::new(false);

pub struct Region(&'static mut [[u32; WORDS_IN_SECTOR]]);
pub struct Tail<'a>(&'a mut [[u32; WORDS_IN_SECTOR]]);

impl Region {
    /// Tutta vuota. Una volta sola per accensione.
    pub fn blank() -> Self {
        assert!(!TAKEN.swap(true, Ordering::AcqRel), "impostazioni già aperte");
        // SAFETY: di qui si passa una volta sola, e nessun altro nomina `ROOM`.
        let room = unsafe { &mut *(&raw mut ROOM) };
        room.as_flattened_mut().fill(u32::MAX);
        Self(room)
    }

    /// Tutto, cassaforte compresa: da riempire all'avvio e da copiare a ogni salvataggio.
    pub fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: parole viste come byte, nello stesso prestito: ogni contenuto va bene.
        unsafe { self.0.as_flattened_mut().align_to_mut::<u8>().1 }
    }

    pub fn tail(&mut self, bytes: u32) -> Tail<'_> {
        assert!(bytes as usize <= VAULT * SECTOR as usize);
        Tail(&mut self.0[SECTORS..][..(bytes / SECTOR) as usize])
    }
}

macro_rules! store {
    ($type:ty, |$s:ident| $room:expr) => {
        impl Store for $type {
            type Error = Infallible;

            fn sectors(&self) -> u32 {
                let $s = self;
                $room.len() as u32
            }

            fn read(&mut self, at: u32, page: &mut [u32; WORDS]) -> Result<(), Infallible> {
                let $s = self;
                page.copy_from_slice(&$room.as_flattened()[at as usize / 4..][..WORDS]);
                Ok(())
            }

            fn write(&mut self, at: u32, page: &[u32; WORDS]) -> Result<(), Infallible> {
                let $s = self;
                // Come la flash: scrivere può solo spegnere dei bit.
                for (to, from) in $room.as_flattened_mut()[at as usize / 4..].iter_mut().zip(page) {
                    *to &= from;
                }
                Ok(())
            }

            fn erase(&mut self, sector: u32) -> Result<(), Infallible> {
                let $s = self;
                $room[sector as usize].fill(u32::MAX);
                Ok(())
            }
        }
    };
}

store!(Region, |s| s.0[..SECTORS]);
store!(Tail<'_>, |s| s.0);
