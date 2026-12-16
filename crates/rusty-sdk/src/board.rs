//! Le chiamate al sistema, sulla scheda. Ognuna è un `ecall`: 173 cicli andata e ritorno (docs/bench/bench.md).

use core::arch::asm;
use rusty_abi::{Error, Input, call};

/// Le chiamate rispettano la convenzione del C: si perdono solo i registri che perderebbe una funzione.
///
/// # Safety
/// Gli argomenti rispettano ciò che dice [`call`] di quella chiamata.
#[inline(always)]
unsafe fn ask(number: u32, args: [u32; 3]) -> (u32, u32) {
    let (a, b);
    // SAFETY: il sistema torna qui con pila e registri com'erano, tranne quelli dichiarati.
    unsafe {
        asm!("ecall", in("a7") number, inlateout("a0") args[0] => a, inlateout("a1") args[1] => b, inlateout("a2") args[2] => _,
             clobber_abi("C"))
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
        unsafe { ask(call::EXIT, [code, 0, 0]) };
    }
}

pub fn log(text: &[u8]) {
    // SAFETY: `text` è della lunghezza detta.
    unsafe { ask(call::LOG, [text.as_ptr() as u32, text.len() as u32, 0]) };
}

pub fn now() -> u64 {
    // SAFETY: non ha puntatori.
    let (low, high) = unsafe { ask(call::NOW, [0; 3]) };
    low as u64 | (high as u64) << 32
}

pub fn park_until(deadline: u64) {
    // SAFETY: non ha puntatori.
    unsafe { ask(call::PARK, [deadline as u32, (deadline >> 32) as u32, 0]) };
}

pub fn unpark(thread: u32) {
    // SAFETY: non ha puntatori.
    sure(unsafe { ask(call::UNPARK, [thread, 0, 0]) }.0);
}

pub fn thread(f: extern "C" fn(usize) -> !) {
    // SAFETY: `f` non torna mai, e il sistema le dà una pila.
    sure(unsafe { ask(call::THREAD, [f as usize as u32, 0, 0]) }.0);
}

pub fn input() -> Input {
    let mut input = Input::default();
    // SAFETY: il sistema scrive al massimo i byte detti.
    sure(unsafe { ask(call::INPUT, [&raw mut input as u32, size_of::<Input>() as u32, 0]) }.0);
    input
}

/// # Safety
/// Vedi [`rusty_compose::Copier::start`].
pub unsafe fn copy(to: *mut u8, from: *const u8, len: usize) {
    // SAFETY: lo promette chi chiama, e il sistema controlla che la memoria sia nostra.
    sure(unsafe { ask(call::COPY, [to as u32, from as u32, len as u32]) }.0);
}

pub fn sync() {
    // SAFETY: non ha puntatori.
    unsafe { ask(call::SYNC, [0; 3]) };
}

pub fn show() -> u32 {
    // SAFETY: non ha puntatori.
    sure(unsafe { ask(call::SHOW, [0; 3]) }.0)
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    crate::log!("{info}");
    exit(rusty_abi::PANIC)
}
