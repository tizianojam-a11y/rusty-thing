//! Le chiamate al sistema, sulla scheda. Ognuna è un `ecall`: 173 cicli andata e ritorno (docs/bench/bench.md).

use core::arch::asm;
use rusty_abi::{Error, Input, Span, call};

/// Le chiamate rispettano la convenzione del C: si perdono solo i registri che perderebbe una funzione.
///
/// # Safety
/// Gli argomenti rispettano ciò che dice [`call`] di quella chiamata.
#[inline(always)]
unsafe fn ask(number: u32, args: [u32; 4]) -> (u32, u32) {
    let (a, b);
    // SAFETY: il sistema torna qui con pila e registri com'erano, tranne quelli dichiarati.
    unsafe {
        asm!("ecall", in("a7") number, inlateout("a0") args[0] => a, inlateout("a1") args[1] => b, inlateout("a2") args[2] => _,
             inlateout("a3") args[3] => _, clobber_abi("C"))
    };
    (a, b)
}

/// Per le chiamate che non possono fallire, se l'SDK è giusto.
#[track_caller]
fn sure(a0: u32) -> u32 {
    match Error::check(a0) {
        Ok(n) => n,
        Err(e) => panic!("il sistema dice {e:?}"),
    }
}

pub fn pointer<T>(at: u32) -> *mut T {
    at as usize as *mut T
}

pub fn exit(code: u32) -> ! {
    loop {
        // SAFETY: non ha puntatori.
        unsafe { ask(call::EXIT, [code, 0, 0, 0]) };
    }
}

pub fn log(text: &[u8]) {
    // SAFETY: `text` è della lunghezza detta.
    unsafe { ask(call::LOG, [text.as_ptr() as u32, text.len() as u32, 0, 0]) };
}

pub fn now() -> u64 {
    // SAFETY: non ha puntatori.
    let (low, high) = unsafe { ask(call::NOW, [0; 4]) };
    low as u64 | (high as u64) << 32
}

pub fn park_until(deadline: u64) {
    // SAFETY: non ha puntatori.
    unsafe { ask(call::PARK, [deadline as u32, (deadline >> 32) as u32, 0, 0]) };
}

pub fn unpark(thread: u32) {
    // SAFETY: non ha puntatori.
    sure(unsafe { ask(call::UNPARK, [thread, 0, 0, 0]) }.0);
}

pub fn thread(f: extern "C" fn(usize) -> !) {
    // SAFETY: `f` non torna mai, e il sistema le dà una pila.
    sure(unsafe { ask(call::THREAD, [f as usize as u32, 0, 0, 0]) }.0);
}

pub fn input() -> Input {
    let mut input = Input::default();
    // SAFETY: il sistema scrive al massimo i byte detti.
    sure(unsafe { ask(call::INPUT, [&raw mut input as u32, size_of::<Input>() as u32, 0, 0]) }.0);
    input
}

/// # Safety
/// Vedi [`rusty_compose::Copier::start`].
pub unsafe fn copy(to: *mut u8, from: *const u8, len: usize) {
    // SAFETY: lo promette chi chiama, e il sistema controlla che la memoria sia nostra.
    sure(unsafe { ask(call::COPY, [to as u32, from as u32, len as u32, 0]) }.0);
}

/// Comincia a sciogliere una foto, o smette.
///
/// # Safety
/// `data` si può leggere e `bands` è dell'app, e nessuno le usa se non come dice [`call::BAND`], finché non si smette.
#[cfg(feature = "jpeg")]
pub unsafe fn jpeg(plan: Option<&rusty_abi::jpeg::Plan>) -> Result<(u32, u32), Error> {
    let (at, len) = plan.map_or((0, 0), |p| (&raw const *p as u32, size_of::<rusty_abi::jpeg::Plan>() as u32));
    // SAFETY: lo promette chi chiama.
    let (a, b) = unsafe { ask(call::JPEG, [at, len, 0, 0]) };
    Error::check(a).map(|rows| (rows, b))
}

#[cfg(feature = "jpeg")]
pub fn band() -> Result<u32, Error> {
    // SAFETY: non ha puntatori; la memoria è quella data a [`jpeg`].
    Error::check(unsafe { ask(call::BAND, [0; 4]) }.0)
}

pub fn sync() {
    // SAFETY: non ha puntatori.
    unsafe { ask(call::SYNC, [0; 4]) };
}

/// Comincia un'operazione sui file. `data`: la memoria, quanta, e se è il sistema a riempirla.
///
/// # Safety
/// `data` è memoria dell'app, e nessuno la usa finché [`filed`] non dà la risposta.
#[cfg(feature = "alloc")]
pub unsafe fn file(op: u32, file: u32, at: u64, path: &str, to: &str, data: (*mut u8, usize), _fill: bool) -> Result<(), Error> {
    let text = |s: &str| Span { start: s.as_ptr() as u32, len: s.len() as u32 };
    let ask = rusty_abi::file::Request { op, file, path: text(path), to: text(to), data: Span { start: data.0 as u32, len: data.1 as u32 }, at };
    // SAFETY: il sistema copia richiesta e percorsi prima di tornare; di `data` risponde chi chiama.
    Error::check(unsafe { self::ask(call::FILE, [&raw const ask as u32, size_of_val(&ask) as u32, 0, 0]) }.0).map(|_| ())
}

/// La risposta all'ultima [`file`], se è pronta.
#[cfg(feature = "alloc")]
pub fn filed() -> Option<rusty_abi::file::Answer> {
    let mut answer = rusty_abi::file::Answer::default();
    // SAFETY: il sistema scrive al massimo i byte detti.
    match Error::check(unsafe { ask(call::FILED, [&raw mut answer as u32, size_of_val(&answer) as u32, 0, 0]) }.0) {
        Err(Error::Busy) => None,
        r => (sure(r.map_or_else(Error::code, |n| n)), Some(answer)).1,
    }
}

pub fn show() -> u32 {
    // SAFETY: non ha puntatori.
    sure(unsafe { ask(call::SHOW, [0; 4]) }.0)
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    crate::log!("{info}");
    exit(rusty_abi::PANIC)
}

/// Come si chiama l'app che apre questo file, scritto in `to`.
#[cfg(feature = "alloc")]
pub fn opener(path: &str, to: &mut [u8]) -> Option<usize> {
    // SAFETY: il sistema legge il percorso e scrive al massimo i byte detti.
    let (n, _) = unsafe { ask(call::OPENER, [path.as_ptr() as u32, path.len() as u32, to.as_mut_ptr() as u32, to.len() as u32]) };
    Error::check(n).ok().map(|n| n as usize)
}

/// Passa la mano a chi apre questo file. Torna solo se non si può.
#[cfg(feature = "alloc")]
pub fn hand(path: &str, state: &[u8]) -> Error {
    // SAFETY: il sistema legge i byte detti, e poi l'app è finita.
    let (n, _) = unsafe { ask(call::HAND, [path.as_ptr() as u32, path.len() as u32, state.as_ptr() as u32, state.len() as u32]) };
    Error::check(n).err().unwrap_or(Error::Unknown)
}

pub fn sound(operation: u32, a: u32, b: u32) -> Result<u32, Error> {
    debug_assert!(operation != rusty_abi::sound::BANK);
    // SAFETY: queste operazioni non portano indirizzi, solo numeri.
    Error::check(unsafe { ask(call::SOUND, [operation, a, b, 0]) }.0)
}

/// Le operazioni del suono che portano campioni: il microfono ([`rusty_abi::sound::HEARD`]) e il nastro
/// ([`rusty_abi::sound::TAPE`]).
pub fn sound_samples(operation: u32, at: *const i16, len: usize) -> Result<u32, Error> {
    // SAFETY: il sistema legge o scrive al più `len` campioni da `at`, prima di tornare, e controlla la memoria.
    Error::check(unsafe { ask(call::SOUND, [operation, at as u32, len as u32, 0]) }.0)
}

#[cfg_attr(not(feature = "alloc"), allow(dead_code))]
pub fn sound_bank(bytes: &[u8]) -> Result<u32, Error> {
    // SAFETY: il sistema legge i byte detti, prima di tornare.
    Error::check(unsafe { ask(call::SOUND, [rusty_abi::sound::BANK, bytes.as_ptr() as u32, bytes.len() as u32, 0]) }.0)
}

pub fn random(to: &mut [u8]) {
    for piece in to.chunks_mut(256) {
        // SAFETY: il sistema scrive solo i byte detti.
        sure(unsafe { ask(call::RANDOM, [piece.as_mut_ptr() as u32, piece.len() as u32, 0, 0]) }.0);
    }
}

pub fn clock() -> Option<i64> {
    let mut now = 0i64;
    // SAFETY: il sistema scrive 8 byte, che vanno bene tutti.
    Error::check(unsafe { ask(call::CLOCK, [&raw mut now as u32, 0, 0, 0]) }.0).ok().map(|_| now)
}

pub fn connect(name: &str, port: u16) -> Result<u32, Error> {
    // SAFETY: il sistema copia il nome.
    Error::check(unsafe { ask(call::CONNECT, [name.as_ptr() as u32, name.len() as u32, port as u32, 0]) }.0)
}

pub fn send(socket: u32, from: &[u8]) -> Result<usize, Error> {
    // SAFETY: il sistema legge i byte detti, prima di tornare.
    Error::check(unsafe { ask(call::SEND, [socket, from.as_ptr() as u32, from.len() as u32, 0]) }.0).map(|n| n as usize)
}

pub fn recv(socket: u32, to: &mut [u8]) -> Result<usize, Error> {
    // SAFETY: il sistema scrive al massimo i byte detti, prima di tornare.
    Error::check(unsafe { ask(call::RECV, [socket, to.as_mut_ptr() as u32, to.len() as u32, 0]) }.0).map(|n| n as usize)
}

pub fn hang_up(socket: u32) {
    // SAFETY: non ha puntatori.
    unsafe { ask(call::HANG_UP, [socket, 0, 0, 0]) };
}

pub fn camera(x: u32, y: u32, mode: u32) -> Result<u32, Error> {
    // SAFETY: solo numeri.
    Error::check(unsafe { ask(call::CAMERA, [x, y, mode, 0]) }.0)
}

pub fn snap(to: &mut [u8], quality: u8) -> Result<usize, Error> {
    // SAFETY: il chip scrive al massimo i byte detti, prima che la chiamata torni.
    Error::check(unsafe { ask(call::SNAP, [to.as_mut_ptr() as u32, to.len() as u32, quality as u32, 0]) }.0).map(|n| n as usize)
}

/// `bytes` sono i byte che `plan` descrive: il sistema li legge col PPA dopo che la chiamata è tornata.
pub fn video(plan: &rusty_abi::video::Plan, _bytes: &[u8]) -> Result<(), Error> {
    // SAFETY: il sistema copia il piano prima di tornare; i byte del quadro restano dell'app, che li lascia stare fino a
    // `SHOW`.
    Error::check(unsafe { ask(call::VIDEO, [(plan as *const rusty_abi::video::Plan) as u32, size_of::<rusty_abi::video::Plan>() as u32, 0, 0]) }.0).map(drop)
}

/// Aspetta il PPA e fa vedere alla CPU ciò che i DMA hanno scritto in queste fasce del framebuffer in cui si disegna.
pub fn under(rows: &[u16]) -> Result<(), Error> {
    // SAFETY: il sistema non scrive niente: butta le copie vecchie che la cache ha di queste righe, che la CPU non scrive mai.
    Error::check(unsafe { ask(call::UNDER, [rows.as_ptr() as u32, size_of_val(rows) as u32, 0, 0]) }.0).map(drop)
}

pub fn keep(what: &[u8]) -> Result<(), Error> {
    // SAFETY: il sistema legge i byte detti, prima di tornare.
    Error::check(unsafe { ask(call::KEEP, [what.as_ptr() as u32, what.len() as u32, 0, 0]) }.0).map(|_| ())
}

pub fn kept(to: &mut [u8]) -> Result<usize, Error> {
    // SAFETY: il sistema scrive al massimo i byte detti, prima di tornare.
    Error::check(unsafe { ask(call::KEPT, [to.as_mut_ptr() as u32, to.len() as u32, 0, 0]) }.0).map(|n| n as usize)
}
