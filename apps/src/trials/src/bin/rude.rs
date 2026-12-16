//! Chiama il sistema con ogni genere di bugia. Finisce con 0 se a tutte risponde con un errore e nient'altro.
#![no_std]
#![no_main]
use core::arch::asm;
use rusty_sdk::{
    App,
    abi::{Error, Span, call, file::{self, Request}},
    log,
};

rusty_sdk::app!(main);

fn ask(n: u32, a: u32, b: u32, c: u32) -> Result<u32, Error> {
    let r;
    // SAFETY: il sistema controlla tutto: è la prova.
    unsafe { asm!("ecall", in("a7") n, inlateout("a0") a => r, inlateout("a1") b => _, inlateout("a2") c => _, clobber_abi("C")) };
    Error::check(r)
}

/// Le bugie sui file. Non cambiano niente sulla scheda: nessuna arriva fino a lei.
fn files(mine: u32, code: u32, end: u32, want: &mut impl FnMut(&str, Result<u32, Error>, Error)) {
    use Error::*;
    let send = |r: &Request| ask(call::FILE, r as *const Request as u32, size_of::<Request>() as u32, 0);
    let path = |start, len| Request { op: file::OPEN, path: Span { start, len }, ..Request::default() };
    let read = |op, start, len| Request { op, data: Span { start, len }, ..Request::default() };
    if send(&path(0, 2000)) == Err(Denied) {
        want("senza permesso, anche giusta", send(&path(mine, 1)), Denied);
        return;
    }
    for far in [0, 0x4000_0000, 0x4FF0_0000, 0x500A_5000, 0xFFFF_FFC0, end] {
        want("richiesta fuori", ask(call::FILE, far, 40, 0), Pointer);
        want("risposta fuori", ask(call::FILED, far, 24, 0), Pointer);
        want("percorso fuori", send(&path(far, 8)), Pointer);
        want("secondo percorso fuori", send(&Request { to: Span { start: far, len: 8 }, ..path(mine, 1) }), Pointer);
        want("legge verso fuori", send(&read(file::READ, far, 4096)), Pointer);
        want("scrive da fuori", send(&read(file::WRITE, far, 4096)), Pointer);
    }
    want("legge sul codice", send(&read(file::READ, code, 64)), Pointer);
    want("elenco sul codice", send(&read(file::NEXT, code, 64)), Pointer);
    want("legge storto", send(&read(file::READ, mine + 4, 64)), Value);
    want("legge 65 byte", send(&read(file::READ, mine, 65)), Value);
    want("legge troppo", send(&read(file::READ, mine, file::MOST + 64)), Value);
    want("percorso lungo", send(&path(mine, 1025)), Value);
    // SAFETY: memoria dell'app.
    unsafe { (mine as *mut u8).write(0xFF) };
    want("percorso senza senso", send(&path(mine, 1)), Name);
    want("risposta a niente", ask(call::FILED, mine, 24, 0), Busy);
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
    files(mine, code, end, &mut want);
    for n in [12, 100, 0x8000_0000, u32::MAX] {
        want("chiamata che non c'è", ask(n, mine, mine, mine), Unknown);
    }
    rusty_sdk::exit(bad);
}
