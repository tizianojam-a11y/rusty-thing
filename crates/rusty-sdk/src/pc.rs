//! Il sistema finto, per far girare un'app sul PC: due fili veri, memoria presa dal PC, e uno schermo che è di chi la lancia.
//!
//! ```ignore
//! let code = rusty_sdk::pc::run(orologio::main, 0, Box::new(Finestra::new()));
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
    /// Il file con cui si apre l'app, e lo stato che deve ritrovare.
    fn start(&mut self) -> (std::string::String, vec::Vec<u8>) {
        Default::default()
    }
    /// Il fuso orario, come lo numera `rusty_time::Zone`: l'Europa centrale, se non si dice altro.
    fn zone(&self) -> u8 {
        0
    }

    /// Com'è andata l'app provata, se si riparte dopo.
    fn tale(&mut self) -> std::string::String {
        Default::default()
    }
    /// Come si chiama l'app che apre questo file.
    fn opener(&mut self, _path: &str) -> Option<std::string::String> {
        None
    }
    /// L'app ha passato la mano per questo file, lasciando questo stato: finisce qui.
    fn hand(&mut self, _path: &str, _state: &[u8]) {}
    /// La camera: dove mettere l'anteprima (e se allo specchio), o `None` per spegnerla. `true` se dà già immagini.
    /// L'anteprima la disegna la scheda finta in `show`, nel rettangolo dato.
    fn camera(&mut self, _at: Option<(usize, usize, bool)>) -> Result<bool, rusty_abi::Error> {
        Err(rusty_abi::Error::Gone)
    }
    /// Un quadro intero della camera, in JPEG.
    fn snap(&mut self, _to: &mut [u8], _quality: u8) -> Result<usize, rusty_abi::Error> {
        Err(rusty_abi::Error::Busy)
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
/// `language` come [`crate::App::language`].
pub fn run(main: fn(crate::App), language: u8, mut board: Box<dyn Board>) -> u32 {
    let ((document, state), tale) = (board.start(), board.tale());
    crate::ZONE.store(board.zone(), core::sync::atomic::Ordering::Relaxed);
    let files = board.reader().map(|r| rusty_files::pc::Service::start(r, || unpark(0)));
    // I framebuffer e le stanze sono allineati come sulla scheda.
    #[repr(C, align(128))]
    #[derive(Clone, Copy)]
    struct Line([u8; 128]);
    let memory = |bytes: usize| vec![Line([0; 128]); bytes.div_ceil(128)].leak().as_mut_ptr() as usize;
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
                english: language != 0,
                language,
                document: Some(&*document.leak()).filter(|d| !d.is_empty()),
                state: state.leak(),
                tale: tale.leak(),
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

/// Ciò che le app hanno chiesto al suono, in ordine: sul PC non suona niente, ma i test possono guardare qui.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    /// Una banca, con quanti effetti e brani.
    Bank(usize, usize),
    /// Un effetto, e volume, posizione e quarti di semitono come in [`rusty_abi::sound::play`].
    Effect(u32, (u8, i8, i8)),
    Music(u32),
    Jingle(u32),
    Intensity(u32),
    /// Un suono del sistema, numerato come `rusty_audio::sounds::Cue`.
    System(u32, (u8, i8, i8)),
    /// Il microfono acceso o spento.
    Listen(bool),
    TapeStop,
}

/// Il microfono del PC: i test ci mettono i campioni che l'app sentirà.
pub static MIC: Mutex<std::collections::VecDeque<i16>> = Mutex::new(std::collections::VecDeque::new());
/// Il nastro del PC: i campioni che l'app ha mandato a suonare, tutti. Quanti ne restano lo dice [`TAPE_END`].
pub static TAPE: Mutex<std::vec::Vec<i16>> = Mutex::new(std::vec::Vec::new());

/// Quando il nastro sarà vuoto: scorre a tempo vero, 48 campioni al millesimo, come sulla scheda.
static TAPE_END: Mutex<Option<std::time::Instant>> = Mutex::new(None);
/// Ne tiene un secondo.
const TAPE_LONG: usize = 48_000;

fn tape_left() -> usize {
    let left = TAPE_END.lock().unwrap().map_or(std::time::Duration::ZERO, |end| end.saturating_duration_since(std::time::Instant::now()));
    (left.as_micros() as usize * 48).div_ceil(1000)
}

/// Quanti campioni prende, dei `n` che gli si danno.
fn tape_take(n: usize) -> usize {
    let n = n.min(TAPE_LONG.saturating_sub(tape_left()));
    let mut end = TAPE_END.lock().unwrap();
    let t = std::time::Instant::now();
    *end = Some(end.map_or(t, |e| e.max(t)) + std::time::Duration::from_nanos(n as u64 * 1_000_000 / 48));
    n
}

pub static HEARD: Mutex<std::vec::Vec<Heard>> = Mutex::new(std::vec::Vec::new());

pub fn sound(operation: u32, a: u32, b: u32) -> Result<u32, rusty_abi::Error> {
    use rusty_abi::sound as op;
    let heard = match operation {
        op::EFFECT => Heard::Effect(a, op::unplay(b)),
        op::MUSIC => Heard::Music(a),
        op::JINGLE => Heard::Jingle(a),
        op::INTENSITY => Heard::Intensity(a),
        op::SYSTEM => Heard::System(a, op::unplay(b)),
        op::LISTEN => Heard::Listen(a != 0),
        op::TAPE_STOP => {
            *TAPE_END.lock().unwrap() = None;
            Heard::TapeStop
        }
        op::LEVEL => return Ok(MIC.lock().unwrap().iter().take(240).map(|s| s.unsigned_abs() as u32).max().unwrap_or(0)),
        op::TAPE_LEFT => return Ok(tape_left() as u32),
        _ => return Err(rusty_abi::Error::Value),
    };
    HEARD.lock().unwrap().push(heard);
    Ok(0)
}

pub fn sound_samples(operation: u32, at: *const i16, len: usize) -> Result<u32, rusty_abi::Error> {
    use rusty_abi::sound as op;
    match operation {
        op::HEARD => {
            let mut mic = MIC.lock().unwrap();
            let n = len.min(mic.len());
            for k in 0..n {
                // SAFETY: chi chiama dà `len` campioni scrivibili da `at` (lo fa `sound::heard` con una fetta).
                unsafe { at.cast_mut().add(k).write(mic.pop_front().unwrap_or(0)) };
            }
            Ok(n as u32)
        }
        op::TAPE => {
            // SAFETY: chi chiama dà `len` campioni leggibili da `at` (lo fa `sound::tape` con una fetta).
            let samples = unsafe { core::slice::from_raw_parts(at, len) };
            let n = tape_take(len);
            TAPE.lock().unwrap().extend_from_slice(&samples[..n]);
            Ok(n as u32)
        }
        op::TAPE_STEREO => {
            // SAFETY: come sopra (lo fa `sound::tape_stereo`). Sul PC il nastro è mono: la media dei due canali.
            let values = unsafe { core::slice::from_raw_parts(at, len) };
            let n = tape_take(len / 2);
            TAPE.lock().unwrap().extend(values[..2 * n].chunks_exact(2).map(|p| ((p[0] as i32 + p[1] as i32) / 2) as i16));
            Ok(2 * n as u32)
        }
        _ => Err(rusty_abi::Error::Value),
    }
}

/// La banca si legge davvero, come sulla scheda: così i suoi errori si vedono già sul PC.
pub fn sound_bank(bytes: &[u8]) -> Result<u32, rusty_abi::Error> {
    use rusty_audio::bank::Bank;
    if bytes.len() > rusty_abi::sound::MOST as usize {
        return Err(rusty_abi::Error::Full);
    }
    let words = std::vec![0u64; Bank::BYTES / 8 + 1].leak();
    // SAFETY: memoria appena presa e lasciata andare, che nessuno usa più: diventa byte.
    let memory = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), words.len() * 8) };
    let bank = Bank::new(memory).ok_or(rusty_abi::Error::Unknown)?;
    // SAFETY: banca nuova, che nessuno usa.
    let (effects, songs) = unsafe { bank.load(bytes) }.map_err(|_| rusty_abi::Error::Format)?;
    HEARD.lock().unwrap().push(Heard::Bank(effects, songs));
    Ok((effects | songs << 16) as u32)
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
    // Come la scheda (`fw/system/src/app.rs`): dove scrive il DMA vuole righe di cache intere.
    if data.1 > rusty_abi::file::MOST as usize || fill && (data.0 as usize | data.1) % 64 != 0 {
        return Err(rusty_abi::Error::Value);
    }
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

/// Come si chiama l'app che apre questo file, scritto in `to`.
#[cfg(feature = "alloc")]
pub fn opener(path: &str, to: &mut [u8]) -> Option<usize> {
    let name = system().board.lock().unwrap().opener(path)?;
    let n = name.floor_char_boundary(to.len());
    to[..n].copy_from_slice(&name.as_bytes()[..n]);
    Some(n)
}

#[cfg(feature = "alloc")]
pub fn hand(path: &str, state: &[u8]) -> rusty_abi::Error {
    let s = system();
    if s.files.is_none() {
        return rusty_abi::Error::Denied;
    }
    let mut board = s.board.lock().unwrap();
    if board.opener(path).is_none() {
        return rusty_abi::Error::NotFound;
    }
    board.hand(path, state);
    drop(board);
    exit(0)
}

pub fn camera(x: u32, y: u32, mode: u32) -> Result<u32, rusty_abi::Error> {
    use rusty_abi::camera::{LIVE, MIRROR, ON};
    let at = (mode & ON != 0).then_some((x as usize, y as usize, mode & MIRROR != 0));
    system().board.lock().unwrap().camera(at).map(|live| if live { LIVE } else { 0 })
}

pub fn snap(to: &mut [u8], quality: u8) -> Result<usize, rusty_abi::Error> {
    system().board.lock().unwrap().snap(to, quality)
}

/// Il PPA finto: converte e ingrandisce con la CPU, al punto più vicino, nel framebuffer in cui si disegna. Le misure le
/// controlla come la scheda.
pub fn video(plan: &rusty_abi::video::Plan, bytes: &[u8]) -> Result<(), rusty_abi::Error> {
    use rusty_abi::{
        Error,
        video::{BT709, FULL, POINTS, least, line, scaled},
    };
    let [cx, cy, cw, ch] = plan.crop.map(u32::from);
    let (w, h) = (plan.width as u32, plan.height as u32);
    let [ax, ay] = plan.at.map(u32::from);
    let [sx, sy] = plan.scale.map(u32::from);
    let even = [cx, cy, cw, ch, w, h, ax, ay].iter().all(|n| n % 2 == 0);
    let inside = cw > 0 && ch > 0 && cx + cw <= w && cy + ch <= h && line(w as usize, plan.colors) * h as usize <= bytes.len();
    let (ow, oh) = (scaled(cw, sx), scaled(ch, sy));
    if !(even && inside && (least(plan.colors)..4096).contains(&sx) && (least(plan.colors)..4096).contains(&sy) && ow > 0 && oh > 0 && ax + ow <= WIDTH as u32 && ay + oh <= HEIGHT as u32) {
        return Err(Error::Value);
    }
    if bytes.as_ptr() as usize % 128 != 0 || bytes.len() % 128 != 0 {
        return Err(Error::Pointer);
    }
    let s = system();
    let back = s.back.load(Ordering::Relaxed);
    // SAFETY: il framebuffer in cui l'app disegna, e lei adesso è qui.
    let frame = unsafe { core::slice::from_raw_parts_mut((s.frames + back * WIDTH * HEIGHT * 2) as *mut u16, WIDTH * HEIGHT) };
    let (kr, kb) = if plan.colors & BT709 != 0 { (0.2126, 0.0722) } else { (0.299, 0.114) };
    let full = plan.colors & FULL != 0;
    let stride = line(w as usize, plan.colors);
    for oy in 0..oh {
        let sy_ = (cy + oy * 16 / sy) as usize;
        for ox in 0..ow {
            let sx_ = (cx + ox * 16 / sx) as usize;
            if plan.colors & POINTS != 0 {
                let at = sy_ * stride + sx_ * 2;
                frame[(ay + oy) as usize * WIDTH + (ax + ox) as usize] = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
                continue;
            }
            let (even_row, pair) = (sy_ & !1, sx_ / 2 * 3);
            let luma = bytes[sy_ * stride + pair + 1 + sx_ % 2] as f32;
            let (u, v) = (bytes[even_row * stride + pair] as f32 - 128.0, bytes[(even_row + 1) * stride + pair] as f32 - 128.0);
            let (luma, scale) = if full { (luma, 1.0) } else { ((luma - 16.0) * 255.0 / 219.0, 255.0 / 224.0) };
            let (u, v) = (u * scale, v * scale);
            let r = luma + 2.0 * (1.0 - kr) * v;
            let b = luma + 2.0 * (1.0 - kb) * u;
            let g = (luma - kr * r - kb * b) / (1.0 - kr - kb);
            let c = |x: f32| x.round().clamp(0.0, 255.0) as u16;
            frame[(ay + oy) as usize * WIDTH + (ax + ox) as usize] = (c(r) >> 3) << 11 | (c(g) >> 2) << 5 | c(b) >> 3;
        }
    }
    Ok(())
}

/// Sul PC la memoria è una sola.
pub fn under(_: &[u16]) -> Result<(), rusty_abi::Error> {
    Ok(())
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

/// La rete del PC, e la sua cassaforte: un file in meno, perché qui vive in memoria.
mod outside {
    use rusty_abi::Error;
    use std::{
        io::{ErrorKind, Read, Write},
        net::TcpStream,
        string::ToString,
        sync::{Arc, Mutex},
        thread,
        time::{SystemTime, UNIX_EPOCH},
        vec::Vec,
    };

    enum Wire {
        Opening,
        Open(TcpStream),
        Over(Error),
    }
    static WIRES: Mutex<Vec<Option<Arc<Mutex<Wire>>>>> = Mutex::new(Vec::new());
    /// Server finti: chi cerca questo nome a questa porta trova quest'altra, su questo PC.
    pub static STAND_INS: Mutex<Vec<(&'static str, u16, u16)>> = Mutex::new(Vec::new());
    pub static KEPT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

    /// Sul PC quel chip non c'è: le foto le scioglie il programma.
    pub unsafe fn jpeg(_plan: Option<&rusty_abi::jpeg::Plan>) -> Result<(u32, u32), Error> {
        Err(Error::Unknown)
    }

    pub fn band() -> Result<u32, Error> {
        Err(Error::Unknown)
    }

    pub fn random(to: &mut [u8]) {
        getrandom::fill(to).expect("numeri a caso del PC");
    }

    pub fn clock() -> Option<i64> {
        SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|t| t.as_micros() as i64)
    }

    pub fn connect(name: &str, port: u16) -> Result<u32, Error> {
        let mut all = WIRES.lock().unwrap();
        if all.iter().flatten().count() == rusty_abi::SOCKETS {
            return Err(Error::Busy);
        }
        let wire = Arc::new(Mutex::new(Wire::Opening));
        let stand_in = STAND_INS.lock().unwrap().iter().find(|s| s.0 == name && s.1 == port).map(|s| s.2);
        let (name, port) = stand_in.map_or((name, port), |p| ("127.0.0.1", p));
        let (ours, name) = (wire.clone(), name.to_string());
        thread::spawn(move || {
            let done = match TcpStream::connect((&*name, port)) {
                Ok(s) => (s.set_nonblocking(true).unwrap(), s.set_nodelay(true).unwrap(), Wire::Open(s)).2,
                Err(e) if e.kind() == ErrorKind::ConnectionRefused => Wire::Over(Error::Refused),
                Err(_) => Wire::Over(Error::NotFound),
            };
            *ours.lock().unwrap() = done;
            super::unpark(0);
        });
        let n = all.iter().position(Option::is_none).unwrap_or(all.len());
        if n == all.len() {
            all.push(None);
        }
        all[n] = Some(wire);
        Ok(n as u32)
    }

    fn on(n: u32, f: impl FnOnce(&mut TcpStream) -> std::io::Result<usize>) -> Result<usize, Error> {
        let wire = WIRES.lock().unwrap().get(n as usize).cloned().flatten().ok_or(Error::Value)?;
        let mut wire = wire.lock().unwrap();
        match &mut *wire {
            Wire::Opening => Ok(0),
            Wire::Over(e) => Err(*e),
            Wire::Open(s) => match f(s) {
                Ok(0) => Err(Error::Over),
                Ok(n) => Ok(n),
                Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(0),
                Err(_) => Err(Error::Gone),
            },
        }
    }

    pub fn send(n: u32, from: &[u8]) -> Result<usize, Error> {
        if from.is_empty() { Ok(0) } else { on(n, |s| s.write(from)) }
    }

    pub fn recv(n: u32, to: &mut [u8]) -> Result<usize, Error> {
        if to.is_empty() { Ok(0) } else { on(n, |s| s.read(to)) }
    }

    pub fn hang_up(n: u32) {
        if let Some(w) = WIRES.lock().unwrap().get_mut(n as usize) {
            *w = None;
        }
    }

    pub fn keep(what: &[u8]) -> Result<(), Error> {
        if what.len() > rusty_abi::KEPT {
            return Err(Error::Full);
        }
        *KEPT.lock().unwrap() = what.to_vec();
        Ok(())
    }

    pub fn kept(to: &mut [u8]) -> Result<usize, Error> {
        let kept = KEPT.lock().unwrap();
        if kept.is_empty() {
            return Err(Error::NotFound);
        }
        let n = kept.len().min(to.len());
        to[..n].copy_from_slice(&kept[..n]);
        Ok(n)
    }
}
pub use outside::*;
