//! I programmi delle app del sistema. Stanno nella flash, e si leggono da lì solo per aprire un'app (`apps.x`).
//!
//! La flash non risponde mentre la si scrive: chi legge un programma e chi salva le impostazioni si aspettano.

use core::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(feature = "usb-boot"))]
use esp_hal::{Blocking, flash::Flash};
use rusty_rt as rt;

unsafe extern "C" {
    static _apps_start: u8;
    static _apps_end: u8;
}

/// Con l'avvio dal PC i programmi sono già in PSRAM, ai loro indirizzi.
#[cfg(feature = "usb-boot")]
pub fn map() {
    READY.store(true, Ordering::Release);
    log::info!("programmi delle app: {} KB, in PSRAM", (&raw const _apps_end as usize - &raw const _apps_start as usize) / 1024);
}

/// Rimette i programmi ai loro indirizzi. All'avvio, con un core solo.
#[cfg(not(feature = "usb-boot"))]
pub fn map(flash: &mut Flash<'static, Blocking>) {
    let span = (&raw const _apps_start) as u32..(&raw const _apps_end) as u32;
    let len = span.len();
    match rusty_bsp::shelf::map(flash, span) {
        Ok(true) => {
            READY.store(true, Ordering::Release);
            log::info!("programmi delle app: {} KB, nella flash", len / 1024);
        }
        other => log::error!("programmi delle app: non si trovano, {other:?}"),
    }
}

static READY: AtomicBool = AtomicBool::new(false);
static TAKEN: AtomicBool = AtomicBool::new(false);

/// La flash è di chi ha questo, e torna libera quando lo lascia.
pub struct Turn(());

impl Turn {
    /// Aspetta che sia libera. Si tiene per poco: il tempo di un programma, o di un settore.
    pub fn take() -> Self {
        while TAKEN.swap(true, Ordering::Acquire) {
            rt::sleep(500);
        }
        Self(())
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        TAKEN.store(false, Ordering::Release);
    }
}

/// Un programma nella flash. Si guarda solo con [`Program::read`].
#[derive(Clone, Copy)]
pub struct Program(&'static [u8]);

/// Allineato come piace a chi copia.
#[repr(align(64))]
pub struct File<const N: usize>(pub [u8; N]);

impl Program {
    /// # Safety
    /// `file` sta nella sezione `.apps`.
    pub const unsafe fn new<const N: usize>(file: &'static File<N>) -> Self {
        Self(&file.0)
    }

    /// `None` se all'avvio la flash non si è trovata.
    pub fn read<T>(self, f: impl FnOnce(&[u8]) -> T) -> Option<T> {
        let _turn = Turn::take();
        READY.load(Ordering::Acquire).then(|| f(self.0))
    }
}

/// Il programma che `build.rs` ha compilato con questo nome.
#[macro_export]
macro_rules! program {
    ($name:literal) => {{
        const SIZE: usize = include_bytes!(concat!(env!("APPS"), "/", $name)).len();
        #[unsafe(link_section = ".apps")]
        static FILE: $crate::programs::File<SIZE> = $crate::programs::File(*include_bytes!(concat!(env!("APPS"), "/", $name)));
        // SAFETY: lo dice la riga sopra.
        unsafe { $crate::programs::Program::new(&FILE) }
    }};
}
