//! Il sistema finto, per far girare un'app sul PC: due fili veri, memoria presa dal PC, e uno schermo che è di chi la lancia.
//!
//! ```ignore
//! let code = rusty_sdk::pc::run(orologio::main, false, Box::new(Finestra::new()));
//! ```
//!
//! Un'app per processo: le sue variabili statiche non tornano com'erano.

use rusty_abi::{FRAMES, Input};
pub use rusty_files::pc::Reader;
#[cfg(feature = "alloc")]
use rusty_files::pc::{Parcel, Place};
use std::{
    boxed::Box,
    cell::Cell,
    println,
    sync::{
        Condvar, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
    vec,
};

pub const WIDTH: usize = rusty_hal::SCREEN_W;
pub const HEIGHT: usize = rusty_hal::SCREEN_H;

/// Che cosa c'è al posto della scheda.
pub trait Board: Send {
    /// Un quadro nuovo. Se restituisce falso l'app finisce, come quando l'utente la chiude.
    fn show(&mut self, frame: &[u16]) -> bool;
    /// Il prossimo stato delle dita.
    fn input(&mut self) -> Input;
    /// Il lettore di microSD, per un'app che ne ha il permesso. Lo si chiede una volta, all'inizio.
    fn reader(&mut self) -> Option<Reader> {
        None
    }
}

struct System {
    #[cfg_attr(not(feature = "alloc"), allow(dead_code))]
    files: Option<rusty_files::pc::Service>,
    board: Mutex<Box<dyn Board>>,
    born: Instant,
    /// Le sveglie dei due fili.
    awake: [(Mutex<bool>, Condvar); 2],
    frames: usize,
    back: AtomicUsize,
}

static SYSTEM: OnceLock<System> = OnceLock::new();

std::thread_local! {
    static ME: Cell<usize> = const { Cell::new(0) };
}

fn system() -> &'static System {
    SYSTEM.get().expect("le app sul PC partono con `pc::run`")
}

/// L'app è finita, con questo codice: attraversa la pila fino a [`run`].
struct Over(u32);

/// Esegue l'app finché non finisce, e ne restituisce il codice.
pub fn run(main: fn(crate::App), english: bool, mut board: Box<dyn Board>) -> u32 {
    let files = board.reader().map(|r| rusty_files::pc::Service::start(r, || unpark(0)));
    // I framebuffer e le stanze sono allineati come sulla scheda.
    #[repr(C, align(64))]
    #[derive(Clone, Copy)]
    struct Line([u8; 64]);
    let memory = |bytes: usize| vec![Line([0; 64]); bytes.div_ceil(64)].leak().as_mut_ptr() as usize;
    let frames = memory(WIDTH * HEIGHT * 2 * FRAMES);
    assert!(
        SYSTEM
            .set(System { files, board: Mutex::new(board), born: Instant::now(), awake: Default::default(), frames, back: AtomicUsize::new(0) })
            .is_ok(),
        "un'app per processo"
    );
    let runner = thread::spawn(move || {
        // SAFETY: memoria presa qui, della misura giusta, e di nessun altro.
        let app = unsafe {
            crate::App {
                fast: core::slice::from_raw_parts_mut(memory(128 * 1024) as *mut u8, 128 * 1024),
                screen: crate::Screen::on(
                    core::array::from_fn(|i| (frames + i * WIDTH * HEIGHT * 2) as *mut u16),
                    [(); 2].map(|()| &mut *(memory(rusty_abi::ROOM) as *mut rusty_compose::Room)),
                    (WIDTH, HEIGHT),
                    0,
                ),
                english,
            }
        };
        main(app);
    });
    match runner.join() {
        Ok(()) => 0,
        Err(e) => e.downcast_ref::<Over>().map_or(rusty_abi::PANIC, |o| o.0),
    }
}

pub fn exit(code: u32) -> ! {
    std::panic::resume_unwind(Box::new(Over(code)))
}

pub fn log(text: &[u8]) {
    println!("app: {}", std::string::String::from_utf8_lossy(text));
}

pub fn now() -> u64 {
    system().born.elapsed().as_micros() as u64
}

pub fn park_until(deadline: u64) {
    let (lock, bell) = &system().awake[ME.get()];
    // Il primo filo si sveglia almeno una volta a quadro: il mouse non suona.
    let most = if ME.get() == 0 { 16_000 } else { u64::MAX };
    let patience = Duration::from_micros(deadline.saturating_sub(now()).min(most).min(1 << 40));
    let mut awake = bell.wait_timeout_while(lock.lock().unwrap(), patience, |awake| !*awake).unwrap().0;
    *awake = false;
}

pub fn unpark(thread: u32) {
    let (lock, bell) = &system().awake[thread as usize];
    *lock.lock().unwrap() = true;
    bell.notify_one();
}

pub fn thread(f: extern "C" fn(usize) -> !) {
    thread::spawn(move || {
        ME.set(1);
        f(0)
    });
}

pub fn input() -> Input {
    system().board.lock().unwrap().input()
}

/// # Safety
/// Vedi [`rusty_compose::Copier::start`].
pub unsafe fn copy(to: *mut u8, from: *const u8, len: usize) {
    assert!(to as usize % 64 == 0 && from as usize % 64 == 0 && len % 64 == 0 && len <= rusty_abi::ROOM / 2);
    // SAFETY: lo promette chi chiama.
    unsafe { to.copy_from_nonoverlapping(from, len) };
}

pub fn sync() {}

/// # Safety
/// Come sulla scheda: `data` è di chi risponde finché [`filed`] non dice che ha finito.
#[cfg(feature = "alloc")]
pub unsafe fn file(op: u32, file: u32, at: u64, path: &str, to: &str, data: (*mut u8, usize), fill: bool) -> Result<(), rusty_abi::Error> {
    use std::string::ToString;
    let files = system().files.as_ref().ok_or(rusty_abi::Error::Denied)?;
    let data = match data {
        (_, 0) => Place::None,
        (at, len) if fill => Place::To(at, len),
        (at, len) => Place::From(at, len),
    };
    // SAFETY: lo promette chi chiama.
    unsafe { files.begin(Parcel { op, file, path: path.to_string(), to: to.to_string(), data, at }) };
    Ok(())
}

#[cfg(feature = "alloc")]
pub fn filed() -> Option<rusty_abi::file::Answer> {
    system().files.as_ref()?.answer()
}

pub fn show() -> u32 {
    let s = system();
    let back = s.back.load(Ordering::Relaxed);
    // SAFETY: il framebuffer che l'app ha appena finito: in questa chiamata non lo tocca nessuno.
    let frame = unsafe { core::slice::from_raw_parts((s.frames + back * WIDTH * HEIGHT * 2) as *const u16, WIDTH * HEIGHT) };
    if !s.board.lock().unwrap().show(frame) {
        exit(0);
    }
    let back = (back + 1) % FRAMES;
    s.back.store(back, Ordering::Relaxed);
    back as u32
}
