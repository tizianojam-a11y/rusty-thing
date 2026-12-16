//! Chiama il sistema con ogni genere di bugia. Finisce con 0 se a tutte risponde con un errore e nient'altro.
#![no_std]
#![no_main]
use core::arch::asm;
use rusty_sdk::{
    App,
    abi::{Error, call},
    log,
};

rusty_sdk::app!(main);

fn ask(n: u32, a: u32, b: u32, c: u32) -> Result<u32, Error> {
    let r;
    // SAFETY: il sistema controlla tutto: è la prova.
    unsafe { asm!("ecall", in("a7") n, inlateout("a0") a => r, inlateout("a1") b => _, inlateout("a2") c => _, clobber_abi("C")) };
    Error::check(r)
}

fn main(app: App) {
    let mine = app.fast.as_mut_ptr() as u32;
    let code = main as *const () as u32 & !63;
    let end = mine + app.fast.len() as u32;
    let mut bad = 0;
    let mut want = |what: &str, got: Result<u32, Error>, want: Error| {
        if got != Err(want) {
            bad += 1;
            log!("  {what}: {got:?}, atteso {want:?}");
        }
    };
    use Error::*;
    for far in [0, 4, 0x4000_0000, 0x4800_0000, 0x4FF0_0000, 0x500A_5000, 0xFFFF_FFC0, end, end - 32] {
        want("scrive le dita fuori", ask(call::INPUT, far, 48, 0), Pointer);
        want("legge un testo fuori", ask(call::LOG, far, 64, 0), Pointer);
        want("copia verso fuori", ask(call::COPY, far & !63, mine, 16384), Pointer);
        want("copia da fuori", ask(call::COPY, mine, far & !63, 16384), Pointer);
    }
    want("dita nel codice", ask(call::INPUT, code, 48, 0), Pointer);
    want("copia sul codice", ask(call::COPY, code, mine, 64), Pointer);
    want("dita storte", ask(call::INPUT, mine + 1, 48, 0), Pointer);
    want("testo lunghissimo", ask(call::LOG, mine, u32::MAX, 0), Pointer);
    want("copia lunghissima", ask(call::COPY, mine, mine + 64, u32::MAX & !63), Value);
    want("copia troppo grande", ask(call::COPY, mine, mine + 32768, 16384 + 64), Value);
    want("copia storta", ask(call::COPY, mine + 4, mine + 4096, 64), Value);
    want("copia di 65 byte", ask(call::COPY, mine, mine + 4096, 65), Value);
    want("copia di niente", ask(call::COPY, mine, mine + 4096, 0), Value);
    want("filo che non c'è", ask(call::UNPARK, 2, 0, 0), Value);
    want("filo nel kernel", ask(call::THREAD, 0x4800_0000, 0, 0), Pointer);
    want("filo nei dati", ask(call::THREAD, mine, 0, 0), Pointer);
    for n in [10, 11, 100, 0x8000_0000, u32::MAX] {
        want("chiamata che non c'è", ask(n, mine, mine, mine), Unknown);
    }
    rusty_sdk::exit(bad);
}
