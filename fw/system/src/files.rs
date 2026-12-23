//! Le richieste sui file, dal filo dell'app al task della microSD e ritorno: una per volta.
//!
//! Il posto è uno solo e passa di mano con [`STATE`]: `FREE` è del task dello schermo, che ospita l'app; `ASKED` del task
//! della microSD; `DONE` di nuovo del primo. Nessuno aspetta l'altro, tranne alla fine: l'app non si libera della sua memoria
//! finché la richiesta in corso non ha avuto risposta.

use core::{
    cell::{Cell, UnsafeCell},
    sync::atomic::{AtomicU32, Ordering},
};
use critical_section::Mutex;
use rusty_abi::{
    Error,
    file::{self, Answer, Request},
};
use rusty_files::{Ask, Client, Data, Signal};
use rusty_fs::{Stamp, Time};
use rusty_net::ip;
use rusty_rt::{self as rt, Task};

const FREE: u32 = 0;
const ASKED: u32 = 1;
const DONE: u32 = 2;
static STATE: AtomicU32 = AtomicU32::new(FREE);
/// Dispari: c'è un'app che può usare i file. Cambia a ogni apertura e a ogni chiusura.
static SESSION: AtomicU32 = AtomicU32::new(0);
/// Chi serve i file, da svegliare.
static CLERK: Mutex<Cell<Option<Task>>> = Mutex::new(Cell::new(None));

/// Dopo tanto senza richieste, ciò che si è scritto si mette in ordine.
const REST_US: u64 = 500_000;

struct Post {
    ask: Request,
    fill: bool,
    path: [u8; file::PATH],
    to: [u8; file::PATH],
    answer: Answer,
}

struct Shared(UnsafeCell<Post>);
// SAFETY: lo tocca solo chi ha il turno, secondo `STATE`, e il passaggio è Release/Acquire.
unsafe impl Sync for Shared {}

static POST: Shared = Shared(UnsafeCell::new(Post {
    ask: Request { op: 0, file: 0, path: rusty_abi::Span { start: 0, len: 0 }, to: rusty_abi::Span { start: 0, len: 0 }, data: rusty_abi::Span { start: 0, len: 0 }, at: 0 },
    fill: false,
    path: [0; file::PATH],
    to: [0; file::PATH],
    answer: Answer { error: 0, value: 0, size: 0, changed: 0, flags: 0 },
}));

fn wake() {
    if let Some(task) = critical_section::with(|cs| CLERK.borrow(cs).get()) {
        task.unpark();
    }
}

/// Si apre un'app che può usare i file.
pub fn open() {
    STATE.store(FREE, Ordering::Release);
    SESSION.fetch_add(1, Ordering::AcqRel);
    wake();
}

/// L'app è finita. Quando torna, la sua memoria non la usa più nessuno.
pub fn close() {
    SESSION.fetch_add(1, Ordering::AcqRel);
    wake();
    while STATE.load(Ordering::Acquire) == ASKED {
        rt::park_until(rt::now() + 100_000);
    }
}

/// Copia la richiesta e la passa a chi serve i file.
///
/// # Safety
/// Lo chiama solo il task dello schermo. I percorsi sono lunghi al massimo [`file::PATH`]. La memoria indicata è dell'app, si
/// può usare come dice `fill`, e resta sua finché non c'è la risposta: l'app può solo rovinarsela.
pub unsafe fn begin(ask: &Request, fill: bool) -> Result<(), Error> {
    if STATE.load(Ordering::Acquire) != FREE {
        return Err(Error::Busy);
    }
    // SAFETY: è il nostro turno.
    let post = unsafe { &mut *POST.0.get() };
    for (span, to) in [(ask.path, &mut post.path), (ask.to, &mut post.to)] {
        let to = &mut to[..span.len as usize];
        if !to.is_empty() {
            // SAFETY: lo promette chi chiama.
            unsafe { (span.start as *const u8).copy_to_nonoverlapping(to.as_mut_ptr(), to.len()) };
        }
        if core::str::from_utf8(to).is_err() {
            return Err(Error::Name);
        }
    }
    (post.ask, post.fill) = (*ask, fill);
    STATE.store(ASKED, Ordering::Release);
    wake();
    Ok(())
}

/// La risposta, una volta sola. Lo chiama solo il task dello schermo.
pub fn answer() -> Option<Answer> {
    if STATE.load(Ordering::Acquire) != DONE {
        return None;
    }
    // SAFETY: è il nostro turno.
    let answer = unsafe { (*POST.0.get()).answer };
    STATE.store(FREE, Ordering::Release);
    Some(answer)
}

/// Una richiesta del sistema, aspettando la risposta.
///
/// # Safety
/// Come [`begin`].
unsafe fn ask(ask: &Request, fill: bool) -> Result<Answer, Error> {
    // SAFETY: lo promette chi chiama.
    unsafe { begin(ask, fill) }?;
    loop {
        if let Some(a) = answer() {
            return Error::check(a.error).map(|_| a);
        }
        rt::park_until(rt::now() + 100_000);
    }
}

/// Legge un file intero, quando nessuna app usa i file. `room` dà la memoria: almeno i byte che le si chiedono, con inizio e
/// lunghezza multipli di 64. Torna quanto è lungo il file.
pub fn load(path: &str, room: impl FnOnce(usize) -> Option<&'static mut [u8]>) -> Result<(&'static [u8], usize), Error> {
    if path.len() > file::PATH {
        return Err(Error::Name);
    }
    open();
    let read = || {
        let span = |at: *const u8, len: usize| rusty_abi::Span { start: at as u32, len: len as u32 };
        // SAFETY: il percorso si copia subito, e non c'è altra memoria.
        let it = unsafe { ask(&Request { op: file::OPEN, path: span(path.as_ptr(), path.len()), ..Request::default() }, false) }?;
        let size = usize::try_from(it.size).map_err(|_| Error::Full)?;
        let to = room(size.next_multiple_of(64)).ok_or(Error::Full)?;
        let mut at = 0;
        while at < size {
            let piece = &mut to[at..][..(size - at).next_multiple_of(64).min(file::MOST as usize)];
            // SAFETY: la memoria è solo nostra, e fino alla risposta non la si tocca.
            let got = unsafe { ask(&Request { op: file::READ, file: it.value, data: span(piece.as_ptr(), piece.len()), at: at as u64, ..Request::default() }, true) }?;
            if got.value == 0 {
                return Err(Error::Broken);
            }
            at += got.value as usize;
        }
        Ok((&*to, size))
    };
    let read = read();
    close();
    read
}

/// Scrive un file intero, per le prove. `room` è allineata a 64, e si scrive tutta: dopo i dati, zeri.
#[cfg(feature = "app-test")]
pub fn store(path: &str, data: &[u8], room: &mut [u8]) -> Result<(), Error> {
    open();
    room.fill(0);
    room[..data.len()].copy_from_slice(data);
    let size = room.len();
    let span = |at: *const u8, len: usize| rusty_abi::Span { start: at as u32, len: len as u32 };
    let path = span(path.as_ptr(), path.len());
    let write = || {
        // SAFETY: la memoria è solo nostra, e fino a ogni risposta non la si tocca.
        unsafe {
            let it = ask(&Request { op: file::CREATE, path, at: size as u64, ..Request::default() }, false)?.value;
            for piece in room.chunks(file::MOST as usize) {
                ask(&Request { op: file::WRITE, file: it, data: span(piece.as_ptr(), piece.len()), ..Request::default() }, false)?;
            }
            ask(&Request { op: file::COMMIT, file: it, path, ..Request::default() }, false).map(|_| ())
        }
    };
    let wrote = write();
    close();
    wrote
}

/// I due video più recenti di `1/Video` nel registro, per guardarli sul PC: righe `VID <lettera> <posizione> <base64>` da
/// 120 byte, e alla fine `VID <lettera> fine <byte> <crc32>`. Il nome non esce: le lettere vanno dal più vecchio. Solo lettura.
#[cfg(feature = "scarica")]
pub fn dump_videos(room: &'static mut [u8]) {
    use log::{info, warn};
    const FOLDER: &str = "1/Video";
    const LINE: usize = 120;
    open();
    let span = |at: *const u8, len: usize| rusty_abi::Span { start: at as u32, len: len as u32 };
    let run = |room: &mut [u8]| -> Result<(), Error> {
        // SAFETY: percorsi e memoria sono nostri, e fino a ogni risposta non li si tocca.
        let folder = unsafe { ask(&Request { op: file::OPEN, path: span(FOLDER.as_ptr(), FOLDER.len()), ..Request::default() }, false) }?.value;
        // I due più nuovi: (quando, byte, nome).
        let mut best: [(u32, u64, [u8; 96], usize); 2] = [(0, 0, [0; 96], 0); 2];
        let mut seen = 0;
        loop {
            let got = unsafe { ask(&Request { op: file::NEXT, file: folder, data: span(room.as_ptr(), 64 * 1024), ..Request::default() }, true) }?;
            if got.value == 0 {
                break;
            }
            let mut at = 0;
            while at + 16 <= got.value as usize {
                let e: file::Entry = unsafe { core::ptr::read_unaligned(room[at..].as_ptr().cast()) };
                let name = &room[at + 16..][..e.name as usize];
                at = (at + 16 + e.name as usize).next_multiple_of(8);
                if e.flags as u32 & file::IS_FOLDER != 0 || name.len() > 96 - FOLDER.len() - 1 || !(name.len() > 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".avi")) {
                    continue;
                }
                seen += 1;
                let mut full = [0; 96];
                let len = FOLDER.len() + 1 + name.len();
                full[..FOLDER.len()].copy_from_slice(FOLDER.as_bytes());
                full[FOLDER.len()] = b'/';
                full[FOLDER.len() + 1..len].copy_from_slice(name);
                let entry = (e.changed, e.size, full, len);
                if e.changed >= best[0].0 {
                    best = [entry, best[0]];
                } else if e.changed >= best[1].0 {
                    best[1] = entry;
                }
            }
        }
        let _ = unsafe { ask(&Request { op: file::CLOSE, file: folder, ..Request::default() }, false) };
        info!("scarica: {seen} video, si mandano i due più recenti");
        for (letter, (changed, size, path, len)) in [('A', best[1]), ('B', best[0])] {
            if len == 0 {
                continue;
            }
            let (d, t) = (changed >> 16, changed & 0xFFFF);
            info!("VID {letter} inizio {size} {:04}-{:02}-{:02} {:02}:{:02}:{:02}", 1980 + (d >> 9), (d >> 5) & 15, d & 31, t >> 11, (t >> 5) & 63, 2 * (t & 31));
            let it = unsafe { ask(&Request { op: file::OPEN, path: span(path.as_ptr(), len), ..Request::default() }, false) }?.value;
            let started = rt::now();
            let mut crc = 0xFFFF_FFFFu32;
            let mut at = 0u64;
            while at < size {
                let piece = &mut room[..file::MOST as usize];
                let got = unsafe { ask(&Request { op: file::READ, file: it, data: span(piece.as_ptr(), piece.len()), at, ..Request::default() }, true) }?.value as usize;
                if got == 0 {
                    break;
                }
                for chunk in piece[..got].chunks(LINE) {
                    for &b in chunk {
                        crc ^= b as u32;
                        for _ in 0..8 {
                            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
                        }
                    }
                    let mut text = [0u8; LINE / 3 * 4];
                    let n = base64(chunk, &mut text);
                    // L'anello del registro ha 4 KB: si aspetta che ci stia la riga, invece di perderla.
                    while rusty_bsp::usb_log::room() < 400 {
                        rt::park_until(rt::now() + 500);
                    }
                    info!("VID {letter} {at:08x} {}", core::str::from_utf8(&text[..n]).unwrap_or(""));
                    at += chunk.len() as u64;
                }
            }
            let _ = unsafe { ask(&Request { op: file::CLOSE, file: it, ..Request::default() }, false) };
            let ms = ((rt::now() - started) / 1000).max(1);
            info!("VID {letter} fine {at} {:08x} in {ms} ms ({} KB/s)", !crc, at / ms);
        }
        Ok(())
    };
    if let Err(e) = run(room) {
        warn!("scarica: fallito ({e:?})");
    }
    close();
}

#[cfg(feature = "scarica")]
fn base64(data: &[u8], out: &mut [u8]) -> usize {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut n = 0;
    for c in data.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            out[n + k] = if k <= c.len() { ABC[(v >> (18 - 6 * k)) as usize & 63] } else { b'=' };
        }
        n += 4;
    }
    n
}

/// Un'app che usa i file, vista dal task della microSD.
pub struct Session {
    number: u32,
    screen: Task,
}

impl Session {
    /// Quella aperta adesso, se c'è. `screen` la ospita, e si sveglia a ogni risposta. Lo chiama solo il task della microSD.
    pub fn open(screen: Task) -> Option<Self> {
        critical_section::with(|cs| CLERK.borrow(cs).set(Some(Task::current())));
        let number = SESSION.load(Ordering::Acquire);
        (number % 2 == 1).then_some(Self { number, screen })
    }
}

impl Client for Session {
    fn wait(&mut self, untidy: bool) -> Signal {
        let until = if untidy { rt::now() + REST_US } else { u64::MAX };
        loop {
            if STATE.load(Ordering::Acquire) == ASKED {
                return Signal::Ask;
            }
            if SESSION.load(Ordering::Acquire) != self.number {
                return Signal::Over;
            }
            if rt::now() >= until {
                return Signal::Rest;
            }
            #[cfg(feature = "usb-boot")]
            if crate::keep::due() {
                return Signal::Rest;
            }
            rt::park_until(until);
        }
    }

    fn ask(&mut self) -> Ask<'_> {
        debug_assert_eq!(STATE.load(Ordering::Acquire), ASKED);
        // SAFETY: tra `wait` e `reply` è il turno del task della microSD.
        let post = unsafe { &*POST.0.get() };
        let text = |b: &'static [u8], len: u32| core::str::from_utf8(&b[..len as usize]).unwrap_or_default();
        let (at, len) = (post.ask.data.start as usize, post.ask.data.len as usize);
        // SAFETY: memoria dell'app, controllata prima di `begin` e che non si libera prima della risposta. Qui ci si scrive o
        // la si copia sulla scheda, senza decidere niente in base a ciò che contiene: se l'app la cambia intanto, rovina solo
        // ciò che è suo.
        let data = unsafe {
            match (len, post.fill) {
                (0, _) => Data::None,
                (_, true) => Data::To(core::slice::from_raw_parts_mut(at as *mut u8, len)),
                (_, false) => Data::From(core::slice::from_raw_parts(at as *const u8, len)),
            }
        };
        Ask { op: post.ask.op, file: post.ask.file, path: text(&post.path, post.ask.path.len), to: text(&post.to, post.ask.to.len), data, at: post.ask.at }
    }

    fn reply(&mut self, answer: Answer) {
        // SAFETY: come in `ask`, e i prestiti che ha dato sono finiti.
        unsafe { (*POST.0.get()).answer = answer };
        STATE.store(DONE, Ordering::Release);
        self.screen.unpark();
    }

    fn now(&self) -> Stamp {
        // Senza internet l'ora non si sa: meglio una data chiaramente finta che una quasi giusta.
        let Some(at) = ip::clock() else {
            return Stamp { time: Time { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 }, zone: None };
        };
        let zone = crate::memory::zone();
        let t = zone.local(at);
        let time = Time { year: t.year as u16, month: t.month, day: t.day, hour: t.hour, minute: t.minute, second: t.second };
        // In quarti d'ora: exFAT conta così.
        Stamp { time, zone: Some(zone.offset(at) as i8 * 4) }
    }
}
