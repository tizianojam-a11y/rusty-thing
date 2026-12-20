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

/// Un programma nella flash. Si guarda solo con [`Program::read`]. Quelli grandi hanno un nome per la microSD.
#[derive(Clone, Copy)]
pub struct Program(&'static [u8], Option<&'static str>);

/// Allineato come piace a chi copia.
#[repr(align(64))]
pub struct File<const N: usize>(pub [u8; N]);

impl Program {
    /// # Safety
    /// `file` sta nella sezione `.apps`.
    pub const unsafe fn new<const N: usize>(file: &'static File<N>) -> Self {
        Self(&file.0, None)
    }

    /// Come [`Program::new`], per uno grande che con l'avvio dal PC si legge dalla microSD.
    ///
    /// # Safety
    /// `file` sta nella sezione `.apps.card`.
    pub const unsafe fn big<const N: usize>(file: &'static File<N>, name: &'static str) -> Self {
        Self(&file.0, Some(name))
    }

    /// Dove leggerlo sulla microSD, se ormai sta lì: la cartella e il nome, e l'impronta che deve avere.
    pub fn on_card(self) -> Option<(heapless::String<32>, &'static str, [u8; 32])> {
        let name = self.1?;
        card::place(name)
    }

    /// `None` se all'avvio la flash non si è trovata.
    pub fn read<T>(self, f: impl FnOnce(&[u8]) -> T) -> Option<T> {
        let _turn = Turn::take();
        // Quelli spostati sulla microSD qui non ci sono più: la loro memoria è delle app. Con l'avvio dal PC quelli grandi
        // qui sono compressi, e si leggono solo dalla microSD.
        (READY.load(Ordering::Acquire) && (self.1.is_none() || !cfg!(feature = "usb-boot") && card::moved().is_none())).then(|| f(self.0))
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

/// Come [`program!`], per un programma grande: con l'avvio dal PC viaggia compresso (`build.rs`), si scioglie sulla
/// microSD, e il suo posto va alle app.
#[macro_export]
macro_rules! big_program {
    ($name:literal) => {{
        const SIZE: usize = include_bytes!(concat!(env!("PACKED"), "/", $name)).len();
        #[unsafe(link_section = ".apps.card")]
        static FILE: $crate::programs::File<SIZE> = $crate::programs::File(*include_bytes!(concat!(env!("PACKED"), "/", $name)));
        // SAFETY: lo dice la riga sopra.
        unsafe { $crate::programs::Program::big(&FILE, $name) }
    }};
}

/// L'impronta di un programma: SHA-256. Chi ha solo la microSD non può cambiarne uno senza che il sistema se ne accorga.
pub fn fingerprint(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).into()
}

/// I programmi grandi sulla microSD, con l'avvio dal PC (ADR 0025).
///
/// Senza flash i programmi delle app arrivano col sistema e stanno in PSRAM, e aprendo un'app se ne fa un'altra copia: i
/// grandi tolgono alle app la memoria due volte. All'avvio il task della microSD li copia in `rusty-thing/programmi`, la
/// cartella che le app non possono cambiare, se non ci sono già uguali; poi `main` dà la loro PSRAM alle app, e si aprono
/// da lì, controllando l'impronta. Senza microSD, o se la copia non riesce, resta tutto come prima.
pub mod card {
    use core::sync::atomic::{AtomicU8, Ordering};

    pub const FOLDER: &str = "rusty-thing";
    pub const SHELF: &str = "programmi";

    /// Com'è andata la copia: non ancora, sul volume n, o no.
    static COPIED: AtomicU8 = AtomicU8::new(WAITING);
    pub const WAITING: u8 = 0;
    pub const FAILED: u8 = u8::MAX;
    /// Il volume da cui si leggono, quando la loro PSRAM è già delle app.
    static MOVED: AtomicU8 = AtomicU8::new(0);

    /// Le impronte, fatte all'avvio sulla copia in PSRAM: per ogni nome.
    static PRINTS: critical_section::Mutex<core::cell::RefCell<heapless::Vec<(&'static str, [u8; 32]), 8>>> =
        critical_section::Mutex::new(core::cell::RefCell::new(heapless::Vec::new()));

    pub fn remember(name: &'static str, print: [u8; 32]) {
        critical_section::with(|cs| {
            let mut p = PRINTS.borrow_ref_mut(cs);
            p.retain(|(n, _)| *n != name);
            let _ = p.push((name, print));
        });
    }

    pub fn copied(volume: Option<u8>) {
        COPIED.store(volume.unwrap_or(FAILED), Ordering::Release);
    }

    /// `WAITING`, `FAILED` o il volume.
    pub fn copy_state() -> u8 {
        COPIED.load(Ordering::Acquire)
    }

    /// Da qui in poi si leggono dalla microSD. Lo chiama `main` quando dà la loro memoria alle app.
    pub fn moved_to(volume: u8) {
        MOVED.store(volume, Ordering::Release);
    }

    pub fn moved() -> Option<u8> {
        Some(MOVED.load(Ordering::Acquire)).filter(|&v| v != 0)
    }

    pub(super) fn place(name: &'static str) -> Option<(heapless::String<32>, &'static str, [u8; 32])> {
        let volume = moved()?;
        let print = critical_section::with(|cs| PRINTS.borrow_ref(cs).iter().find(|(n, _)| *n == name).map(|p| p.1))?;
        let mut folder = heapless::String::new();
        core::fmt::write(&mut folder, format_args!("{volume}/{FOLDER}/{SHELF}")).ok()?;
        Some((folder, name, print))
    }
}

/// La copia dei programmi grandi sulla microSD, dal suo task, all'avvio. `room` è una memoria sua, a righe di cache.
#[cfg(feature = "usb-boot")]
#[inline(never)]
pub fn to_card(card: &mut rusty_sd::Sd, desk: &mut rusty_fs::Desk, room: &mut [u8], programs: &[(&str, Program)]) {
    let t = rt::now();
    let big = || programs.iter().filter_map(|(_, p)| p.1.map(|name| (name, p.0)));
    if big().next().is_none() {
        card::copied(None);
        return;
    }
    let _turn = Turn::take();
    for (name, data) in big() {
        match packed(data) {
            Some(p) => card::remember(name, p.print),
            None => log::error!("programmi grandi: {name} non è compresso come dice build.rs"),
        }
    }
    let printed = rt::now();
    let mut wrote = 0;
    let done = (|| {
        let parts = rusty_fs::parts(&mut *card)?;
        for (i, &part) in parts.iter().enumerate() {
            match shelve(&mut *card, part, desk, room, big(), &mut wrote) {
                Ok(()) => return Ok(i as u8 + 1),
                Err(rusty_fs::Fault::NotFound) => continue,
                Err(e) => return Err(e),
            }
        }
        Err(rusty_fs::Fault::NotFound)
    })();
    match done {
        Ok(volume) => log::info!(
            "programmi grandi: sulla microSD, volume {volume}; {} KB scritti in {} ms, impronte in {} ms",
            wrote / 1024,
            (rt::now() - printed) / 1000,
            (printed - t) / 1000
        ),
        Err(ref e) => log::warn!("programmi grandi: restano in PSRAM, {e:?}"),
    }
    card::copied(done.ok());
}

/// Nel volume che ha la cartella del sistema. `NotFound` se non è questo.
#[cfg(feature = "usb-boot")]
#[inline(never)]
fn shelve<'a>(
    card: &mut rusty_sd::Sd,
    part: rusty_fs::Part,
    desk: &mut rusty_fs::Desk,
    room: &mut [u8],
    big: impl Iterator<Item = (&'a str, &'a [u8])>,
    wrote: &mut usize,
) -> Result<(), rusty_fs::Fault<rusty_sd::Fault>> {
    use rusty_fs::{Fault, Stamp, Time, Volume};
    let now = Stamp { time: Time { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 }, zone: None };
    let mut volume = Volume::open(card, part, desk)?;
    let root = volume.root();
    let system = volume.find(root, card::FOLDER)?.dir().ok_or(Fault::NotFound)?;
    let shelf = match volume.find(system.clone(), card::SHELF) {
        Ok(e) => e.dir().ok_or(Fault::Exists)?,
        Err(Fault::NotFound) => {
            volume.make_dir(&system, card::SHELF, now)?;
            volume.find(system, card::SHELF)?.dir().ok_or(Fault::Broken)?
        }
        Err(e) => return Err(e),
    };
    let (window, room) = room.split_at_mut(WINDOW);
    for (name, data) in big {
        let Some(p) = packed(data) else { continue };
        let print = p.print;
        let mut stamp: heapless::String<40> = heapless::String::new();
        let _ = core::fmt::write(&mut stamp, format_args!("{name}.impronta"));
        // Uguale se l'impronta scritta accanto è la sua e il file è lungo uguale: allora non si riscrive.
        let same = match (volume.find(shelf.clone(), name), volume.find(shelf.clone(), &stamp)) {
            (Ok(program), Ok(seal)) => match (program.file(), seal.file()) {
                (Some(program), Some(mut seal)) if program.size() == p.len as u64 && seal.size() == 32 => {
                    let got = volume.read(&mut seal, 0, &mut room[..512])?;
                    got == 32 && room[..32] == print
                }
                _ => false,
            },
            _ => false,
        };
        if same {
            continue;
        }
        // Prima il programma, poi l'impronta: se si spegne a metà, alla prossima non tornano e si riscrive.
        let mut draft = volume.draft(p.len as u64)?;
        let mut filled = 0;
        let out = unpack(p.stream, window, |piece| {
            // Si raccoglie in `room`, a righe di cache, e si scrive quando è piena.
            let mut piece = piece;
            while !piece.is_empty() {
                let n = piece.len().min(room.len() - filled);
                room[filled..filled + n].copy_from_slice(&piece[..n]);
                filled += n;
                piece = &piece[n..];
                if filled == room.len() {
                    volume.push(&mut draft, room)?;
                    filled = 0;
                }
            }
            Ok(())
        })?;
        if filled > 0 {
            volume.push(&mut draft, &room[..filled])?;
        }
        if out != p.len as usize {
            log::error!("programmi grandi: {name} sciolto è lungo {out} invece di {}", p.len);
            return Err(Fault::Broken);
        }
        volume.save(draft, &shelf, name, now)?;
        volume.put(&shelf, &stamp, &print, now)?;
        volume.sync()?;
        *wrote += out;
    }
    Ok(())
}

#[cfg(feature = "usb-boot")]
type Fault = rusty_fs::Fault<rusty_sd::Fault>;

/// La finestra del flusso deflate: 32 KB, il più lontano a cui può guardare indietro.
#[cfg(feature = "usb-boot")]
const WINDOW: usize = 32 * 1024;

/// Un programma grande come lo scrive `build.rs`.
#[cfg(feature = "usb-boot")]
struct Packed<'a> {
    len: u32,
    print: [u8; 32],
    stream: &'a [u8],
}

#[cfg(feature = "usb-boot")]
fn packed(data: &[u8]) -> Option<Packed<'_>> {
    let (head, stream) = data.split_at_checked(40)?;
    (head[..4] == *b"RZ1\0").then(|| Packed { len: u32::from_le_bytes(head[4..8].try_into().unwrap()), print: head[8..40].try_into().unwrap(), stream })
}

/// Lo stato di chi scioglie: 11 KB, fuori dalla pila. Tutto a zero è il suo inizio: lo dice `DecompressorOxide::new` di
/// miniz_oxide 0.9 ("all fields set to 0"), e il primo stato, `Start`, vale 0.
#[cfg(feature = "usb-boot")]
static INFLATE: static_cell::ConstStaticCell<core::mem::MaybeUninit<miniz_oxide::inflate::core::DecompressorOxide>> =
    static_cell::ConstStaticCell::new(core::mem::MaybeUninit::zeroed());

/// Scioglie `stream` nella finestra, e passa i pezzi sciolti a `put`. Torna quanti byte sono venuti.
#[cfg(feature = "usb-boot")]
fn unpack(stream: &[u8], window: &mut [u8], mut put: impl FnMut(&[u8]) -> Result<(), Fault>) -> Result<usize, Fault> {
    use miniz_oxide::inflate::{TINFLStatus, core::decompress};
    static STATE: core::sync::atomic::AtomicPtr<miniz_oxide::inflate::core::DecompressorOxide> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
    let mut state = STATE.load(Ordering::Acquire);
    if state.is_null() {
        // SAFETY: si prende una volta sola, ed è tutta a zero, che per lei è un valore valido (vedi `INFLATE`).
        state = unsafe { INFLATE.take().assume_init_mut() };
        STATE.store(state, Ordering::Release);
    }
    // SAFETY: la usa solo questa funzione, dal task della microSD, una chiamata per volta.
    let d = unsafe { &mut *state };
    d.init();
    let (mut at, mut pos, mut total) = (0, 0, 0);
    loop {
        let (status, used, made) = decompress(d, &stream[at..], window, pos, 0);
        at += used;
        put(&window[pos..pos + made])?;
        total += made;
        pos = (pos + made) & (window.len() - 1);
        match status {
            TINFLStatus::Done => return Ok(total),
            TINFLStatus::HasMoreOutput => {}
            _ => return Err(rusty_fs::Fault::Broken),
        }
    }
}
