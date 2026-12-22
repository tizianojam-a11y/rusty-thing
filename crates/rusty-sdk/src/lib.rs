//! Per scrivere un'app di Rusty-thing.
//!
//! ```ignore
//! // src/lib.rs
//! #![no_std]
//! pub fn main(mut app: App) {
//!     let (dita, gamepad) = rusty_sdk::input();
//!     app.screen.draw(&Sfondo, 0..75);
//!     app.screen.show();
//! }
//! // src/main.rs
//! #![no_std]
//! #![no_main]
//! rusty_sdk::app!(orologio::main);
//! ```
//!
//! Quando `main` torna, l'app è finita. Lo stesso codice gira sulla scheda, dove parla col sistema ([`rusty_abi`]), e sul
//! PC, dove il sistema è finto ([`pc`]) e lo schermo è una finestra o un'immagine.
//!
//! Lo schermo si compone a fasce nella RAM interna, su due core, e nel framebuffer ci va il DMA: è lo stesso codice del
//! sistema ([`rusty_compose`]), quindi un'app disegna veloce quanto lui.

#![no_std]

#[cfg(not(target_os = "none"))]
extern crate std;
#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "alloc")]
pub mod aside;
#[cfg(feature = "alloc")]
pub mod files;
#[cfg(all(feature = "alloc", target_os = "none"))]
mod heap;
#[cfg(all(feature = "alloc", target_os = "none"))]
/// Byte in uso e byte in tutto della memoria dell'app (PSRAM).
pub use heap::usage as memory;
/// Sul PC la memoria non ha un tetto: come un'app con 64 MB tutti liberi.
#[cfg(all(feature = "alloc", not(target_os = "none")))]
pub fn memory() -> (usize, usize) {
    (0, 64 << 20)
}
#[cfg(feature = "jpeg")]
pub mod jpeg;
pub mod camera;
pub mod net;
#[cfg(not(target_os = "none"))]
pub mod pc;
pub mod sound;
#[cfg(feature = "alloc")]
pub mod video;
#[cfg(target_os = "none")]
#[path = "board.rs"]
mod sys;
#[cfg(not(target_os = "none"))]
use pc as sys;

use core::{
    cell::UnsafeCell,
    fmt::{self, Write},
    marker::PhantomData,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
pub use rusty_abi as abi;
#[cfg(target_os = "none")]
use rusty_abi::Start;
use rusty_abi::{FRAMES, Input};
pub use rusty_compose::{BAND, Picture};
use rusty_compose::{Copier, Crew, Floor, Room};
pub use rusty_hal::{Pad, TouchPoint, TouchState, button};

/// Il programma: `rusty_sdk::app!(funzione)`, dove la funzione prende un [`App`].
#[macro_export]
macro_rules! app {
    ($main:path) => {
        /// Da qui parte il sistema.
        #[unsafe(no_mangle)]
        extern "C" fn _start(start: *const $crate::abi::Start) -> ! {
            // SAFETY: la chiama solo il sistema, una volta, con la struttura che ha preparato.
            unsafe { $crate::enter(start, $main) }
        }
    };
}

/// Ciò che un'app trova quando parte.
pub struct App {
    pub screen: Screen,
    /// Memoria interna: poca e veloce, per ciò che si legge di continuo.
    pub fast: &'static mut [u8],
    /// L'utente non ha scelto l'italiano: un'app che ha solo italiano e inglese mostra l'inglese.
    pub english: bool,
    /// La lingua scelta, come la numera [`abi::Start::language`]: 0 italiano, 1 inglese, 2 tedesco, 3 francese, 4
    /// spagnolo, 5 cinese, 6 russo.
    pub language: u8,
    /// Il file da aprire, se la si è aperta per quello: un percorso come quelli di [`files`].
    pub document: Option<&'static str>,
    /// Ciò che aveva lasciato con [`files::hand`], se riparte dopo; altrimenti vuoto.
    pub state: &'static [u8],
    /// Com'è andata l'app installata a cui aveva passato la mano: vedi [`abi::Start::tale`].
    pub tale: &'static str,
}

/// Prepara l'app e la esegue.
///
/// # Safety
/// `start` è la struttura preparata dal sistema, e questa funzione si chiama una volta sola.
#[cfg(target_os = "none")]
#[doc(hidden)]
pub unsafe fn enter(start: *const Start, main: fn(App)) -> ! {
    // SAFETY: lo promette chi chiama.
    let start = unsafe { *start };
    if start.version < abi::VERSION {
        exit(abi::TOO_OLD);
    }
    ZONE.store(start.zone as u8, core::sync::atomic::Ordering::Relaxed);
    for (to, span) in FONTS.iter().zip(start.fonts) {
        to.0.store(span.start, core::sync::atomic::Ordering::Relaxed);
        to.1.store(span.len, core::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(all(feature = "alloc", target_os = "none"))]
    // SAFETY: la memoria libera è nostra e nessun altro la usa; siamo all'inizio, e una volta sola.
    unsafe {
        heap::give(start.heap)
    };
    // SAFETY: lo promette il sistema: memoria dell'app, già a zero, che nessun altro usa.
    let app = unsafe {
        App {
            screen: Screen::on(
                start.frames.map(sys::pointer),
                start.rooms.map(|r| &mut *sys::pointer::<Room>(r)),
                (start.width as usize, start.height as usize),
                start.back as usize % FRAMES,
            ),
            fast: core::slice::from_raw_parts_mut(sys::pointer(start.fast.start), start.fast.len as usize),
            english: start.language != 0,
            language: start.language as u8,
            document: core::str::from_utf8(core::slice::from_raw_parts(sys::pointer(start.document.start), start.document.len as usize)).ok().filter(|d| !d.is_empty()),
            state: core::slice::from_raw_parts(sys::pointer(start.state.start), start.state.len as usize),
            tale: core::str::from_utf8(core::slice::from_raw_parts(sys::pointer(start.tale.start), start.tale.len as usize)).unwrap_or_default(),
        }
    };
    main(app);
    exit(0)
}

/// Il fuso orario scelto dall'utente, come lo numera `rusty_time::Zone::from_number`.
pub fn zone() -> u8 {
    ZONE.load(core::sync::atomic::Ordering::Relaxed)
}

static ZONE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// I caratteri di `rusty-type` (regolare, grassetto, corsivo, grassetto corsivo): li tiene il sistema, una volta sola per tutte le
/// app. Vedi [`abi::Start::fonts`].
#[cfg(target_os = "none")]
pub fn fonts() -> [&'static [u8]; 4] {
    use core::sync::atomic::Ordering::Relaxed;
    core::array::from_fn(|i| match FONTS[i].1.load(Relaxed) {
        0 => &[][..],
        // SAFETY: il sistema li lascia lì, in sola lettura, finché l'app c'è.
        len => unsafe { core::slice::from_raw_parts(sys::pointer::<u8>(FONTS[i].0.load(Relaxed)), len as usize) },
    })
}

#[cfg(target_os = "none")]
static FONTS: [(core::sync::atomic::AtomicU32, core::sync::atomic::AtomicU32); 4] =
    [const { (core::sync::atomic::AtomicU32::new(0), core::sync::atomic::AtomicU32::new(0)) }; 4];

/// Microsecondi dall'accensione.
pub fn now() -> u64 {
    sys::now()
}

/// Microsecondi dal 1970, ora universale. `None` finché la scheda non l'ha saputa da internet.
pub fn clock() -> Option<i64> {
    sys::clock()
}

/// Numeri imprevedibili, dal generatore del chip.
pub fn random(to: &mut [u8]) {
    sys::random(to);
}

/// Affida al sistema ciò che l'app vuole ritrovare la prossima volta, al massimo [`abi::KEPT`] byte, al posto di ciò che
/// c'era. Niente byte: dimentica. Le altre app non lo vedono. È nella memoria della scheda, non cifrato.
pub fn keep(what: &[u8]) -> Result<(), abi::Error> {
    sys::keep(what)
}

/// Ciò che l'app aveva affidato con [`keep`]: quanti byte ha scritto in `to`.
pub fn kept(to: &mut [u8]) -> Option<usize> {
    sys::kept(to).ok()
}

/// Ferma l'app finché non c'è un tocco nuovo, la risposta di un file, o arriva `deadline`. Intanto il core è di chi ne ha bisogno, o riposa. Può
/// tornare anche prima, senza motivo.
pub fn wait_until(deadline: u64) {
    sys::park_until(deadline);
}

/// Chiude l'app. Zero se è andato tutto bene.
pub fn exit(code: u32) -> ! {
    sys::exit(code)
}

/// Le dita e il gamepad in questo istante.
pub fn input() -> (TouchState, Pad) {
    let i: Input = sys::input();
    let mut touch = TouchState { count: i.count.min(abi::FINGERS as u16) as u8, ..TouchState::default() };
    for (to, f) in touch.points.iter_mut().zip(i.fingers) {
        *to = TouchPoint { id: f.id as u8, x: f.x, y: f.y };
    }
    let pad = Pad { left: i.left.into(), right: i.right.into(), triggers: i.triggers.into(), buttons: i.buttons };
    (touch, pad)
}

/// Una riga nel registro del sistema.
#[macro_export]
macro_rules! log {
    ($($a:tt)*) => { $crate::log_fmt(format_args!($($a)*)) };
}

#[doc(hidden)]
pub fn log_fmt(args: fmt::Arguments) {
    struct Text([u8; 256], usize);
    impl Write for Text {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            let mut n = s.len().min(self.0.len() - self.1);
            while !s.is_char_boundary(n) {
                n -= 1;
            }
            self.0[self.1..][..n].copy_from_slice(&s.as_bytes()[..n]);
            self.1 += n;
            if n == s.len() { Ok(()) } else { Err(fmt::Error) }
        }
    }
    let mut t = Text([0; 256], 0);
    let _ = t.write_fmt(args);
    sys::log(&t.0[..t.1]);
}

/// I fili dell'app: 0 è quello di `main`, 1 quello che aiuta a comporre.
struct Threads;

impl Floor for Threads {
    type Thread = u32;
    fn me() -> u32 {
        0
    }
    fn park() {
        sys::park_until(u64::MAX);
    }
    fn unpark(thread: u32) {
        sys::unpark(thread);
    }
}

/// Le copie del DMA: una per filo, le tiene il sistema.
struct Copies;

impl Copier for Copies {
    unsafe fn start(&mut self, to: *mut u8, from: *const u8, len: usize) {
        // SAFETY: lo stesso contratto.
        unsafe { sys::copy(to, from, len) }
    }
    fn finish(&mut self) {
        sys::sync();
    }
}

static CREW: Crew<Threads> = Crew::new();
/// La memoria per comporre del secondo filo, finché non parte.
static SECOND: Handover = Handover(UnsafeCell::new(None));
static STARTED: AtomicBool = AtomicBool::new(false);

struct Handover(UnsafeCell<Option<&'static mut Room>>);
// SAFETY: lo scrive `Screen::new` prima che il secondo filo esista, e poi lo legge solo lui.
unsafe impl Sync for Handover {}

extern "C" fn helper(_: usize) -> ! {
    // SAFETY: il filo parte una volta sola, dopo che `Screen::new` ha scritto.
    let room = unsafe { (*SECOND.0.get()).take() }.expect("secondo filo partito due volte");
    #[cfg(feature = "alloc")]
    aside::Side::new(room).run();
    #[cfg(not(feature = "alloc"))]
    {
        let mut seen = 0;
        loop {
            if !CREW.help(&mut seen, room, &mut Copies) {
                Threads::park();
            }
        }
    }
}

/// Fa partire il secondo filo, la prima volta che serve.
fn launch() {
    if !STARTED.swap(true, Ordering::Relaxed) {
        sys::thread(helper);
    }
}

/// Lo schermo, tutto dell'app.
pub struct Screen {
    frames: [*mut u16; FRAMES],
    width: usize,
    height: usize,
    room: &'static mut Room,
    only_here: PhantomData<*mut u16>,
}

/// In quale framebuffer si disegna: lo dice il sistema ogni volta che se ne manda uno a schermo.
static BACK: AtomicUsize = AtomicUsize::new(0);

/// [`Screen::show`], anche per chi manda a schermo i quadri di un video ([`video::present`]) mentre altri tengono lo schermo.
fn present() {
    BACK.store(sys::show() as usize % FRAMES, Ordering::Relaxed);
}

/// Il disegno di [`Screen::over`]: ogni fascia comincia da ciò che nel framebuffer c'è già.
struct Over<'a> {
    picture: &'a dyn Picture,
    fb: *mut u16,
}

// SAFETY: dal framebuffer si legge soltanto, e ogni filo solo la fascia che compone lui, prima che ci torni.
unsafe impl Sync for Over<'_> {}

impl Picture for Over<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y0: usize) {
        // SAFETY: `compose` dà solo fasce che stanno nel framebuffer, e nessuno scrive questa finché non è composta.
        rows.copy_from_slice(unsafe { core::slice::from_raw_parts(self.fb.add(y0 * width), rows.len()) });
        self.picture.paint(rows, width, y0);
    }
}

impl Screen {
    /// # Safety
    /// I framebuffer hanno `size` pixel, come le stanze sono dell'app e nessun altro li usa. Una volta sola.
    unsafe fn on(frames: [*mut u16; FRAMES], [room, second]: [&'static mut Room; 2], size: (usize, usize), back: usize) -> Self {
        const { assert!(size_of::<Room>() == abi::ROOM) };
        // SAFETY: il secondo filo non esiste ancora.
        unsafe { *SECOND.0.get() = Some(second) };
        BACK.store(back, Ordering::Relaxed);
        Self { frames, width: size.0, height: size.1, room, only_here: PhantomData }
    }

    /// Larghezza e altezza in pixel.
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Quante fasce di [`BAND`] righe ha lo schermo.
    pub fn bands(&self) -> usize {
        self.height / BAND
    }

    /// In quale dei tre framebuffer si disegna adesso: ognuno ricorda ciò che ci si era disegnato l'ultima volta.
    pub fn back_index(&self) -> usize {
        BACK.load(Ordering::Relaxed)
    }

    /// Compone le fasce `bands`, in ordine crescente e senza ripetizioni: si ridisegna solo ciò che è cambiato.
    ///
    /// # Panics
    /// Se una fascia non esiste o si ripete.
    pub fn draw(&mut self, picture: &dyn Picture, bands: impl Iterator<Item = usize>) {
        launch();
        let len = self.width * self.height;
        // SAFETY: framebuffer dell'app, in RGB565; `self` è in prestito esclusivo, e il sistema non manda a schermo quello in
        // cui si disegna.
        let fb = unsafe { core::slice::from_raw_parts_mut(self.frames[self.back_index()], len) };
        let (width, room) = (self.width, &mut *self.room);
        let compose = |helper| CREW.compose(picture, fb, width, bands, room, &mut Copies, helper);
        #[cfg(feature = "alloc")]
        aside::compose(compose);
        #[cfg(not(feature = "alloc"))]
        compose(Some(1));
    }

    /// Come [`Screen::draw`], ma sopra a ciò che nel framebuffer c'è già, anche il quadro di un video appena dato al PPA
    /// ([`video::show`]): lo aspetta, e `picture` trova le sue righe così come sono. Costa la lettura della PSRAM.
    ///
    /// # Panics
    /// Come [`Screen::draw`].
    pub fn over(&mut self, picture: &dyn Picture, bands: impl Iterator<Item = usize> + Clone) {
        let n = self.width * BAND;
        let fb = self.frames[self.back_index()];
        for b in bands.clone() {
            assert!(b < self.bands(), "fascia fuori dallo schermo");
            // SAFETY: la fascia sta nel framebuffer, controllata qui sopra, e il prestito finisce con la chiamata.
            let _ = sys::under(unsafe { core::slice::from_raw_parts(fb.add(b * n), n) });
        }
        self.draw(&Over { picture, fb }, bands);
    }

    /// Manda a schermo ciò che si è disegnato, al prossimo quadro del pannello. Aspetta solo se quello prima non è ancora
    /// arrivato: così il ciclo va al passo del pannello.
    pub fn show(&mut self) {
        present();
    }
}
