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
    ask4(n, a, b, c, 0)
}

fn ask4(n: u32, a: u32, b: u32, c: u32, d: u32) -> Result<u32, Error> {
    let r;
    // SAFETY: il sistema controlla tutto: è la prova.
    unsafe { asm!("ecall", in("a7") n, inlateout("a0") a => r, inlateout("a1") b => _, inlateout("a2") c => _, inlateout("a3") d => _, clobber_abi("C")) };
    Error::check(r)
}

/// Le bugie sui file. Non cambiano niente sulla scheda: nessuna arriva fino a lei.
fn files(mine: u32, code: u32, end: u32, want: &mut impl FnMut(&str, Result<u32, Error>, Error)) {
    use Error::*;
    let send = |r: &Request| ask(call::FILE, r as *const Request as u32, size_of::<Request>() as u32, 0);
    let path = |start, len| Request { op: file::OPEN, path: Span { start, len }, ..Request::default() };
    let read = |op, start, len| Request { op, data: Span { start, len }, ..Request::default() };
    for far in [0, 0x4FF0_0000, 0xFFFF_FFC0, end] {
        want("chi apre, percorso fuori", ask4(call::OPENER, far, 8, mine, 8), Pointer);
        want("chi apre, nome fuori", ask4(call::OPENER, mine, 8, far, 8), Pointer);
    }
    want("chi apre, sul codice", ask4(call::OPENER, mine, 8, code, 8), Pointer);
    want("chi apre, percorso lungo", ask4(call::OPENER, mine, 1025, mine, 8), Value);
    want("chi apre, nessuno", ask4(call::OPENER, mine, 8, mine, 8), NotFound);
    if send(&path(0, 2000)) == Err(Denied) {
        want("passa senza permesso", ask4(call::HAND, mine, 8, mine, 8), Denied);
        want("senza permesso, anche giusta", send(&path(mine, 1)), Denied);
        return;
    }
    for far in [0, 0x4000_0000, 0x4FF0_0000, 0x500A_5000, 0xFFFF_FFC0, end] {
        want("passa un percorso fuori", ask4(call::HAND, far, 8, mine, 8), Pointer);
        want("passa uno stato fuori", ask4(call::HAND, mine, 8, far, 8), Pointer);
        want("richiesta fuori", ask(call::FILE, far, 40, 0), Pointer);
        want("risposta fuori", ask(call::FILED, far, 24, 0), Pointer);
        want("percorso fuori", send(&path(far, 8)), Pointer);
        want("secondo percorso fuori", send(&Request { to: Span { start: far, len: 8 }, ..path(mine, 1) }), Pointer);
        want("legge verso fuori", send(&read(file::READ, far, 4096)), Pointer);
        want("scrive da fuori", send(&read(file::WRITE, far, 4096)), Pointer);
    }
    want("passa un percorso lungo", ask4(call::HAND, mine, 1025, mine, 0), Value);
    want("passa uno stato lungo", ask4(call::HAND, mine, 8, mine, 1025), Value);
    want("passa a nessuno", ask4(call::HAND, mine, 8, mine, 8), NotFound);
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

/// Le bugie sulla rete e su ciò che si affida al sistema. Nessuna arriva fino a un altro computer.
fn outside(mine: u32, code: u32, end: u32, want: &mut impl FnMut(&str, Result<u32, Error>, Error)) {
    use Error::*;
    for far in [0, 0x4000_0000, 0x4FF0_0000, 0x500A_5000, 0xFFFF_FFC0, end] {
        want("caso fuori", ask(call::RANDOM, far, 64, 0), Pointer);
        want("ora fuori", ask(call::CLOCK, far, 0, 0), Pointer);
        want("affida da fuori", ask(call::KEEP, far, 64, 0), Pointer);
        want("ritrova fuori", ask(call::KEPT, far, 64, 0), Pointer);
    }
    want("caso sul codice", ask(call::RANDOM, code, 64, 0), Pointer);
    want("caso, troppo", ask(call::RANDOM, mine, 257, 0), Value);
    want("ora storta", ask(call::CLOCK, mine + 4, 0, 0), Pointer);
    want("affida troppo", ask(call::KEEP, mine, 3969, 0), Full);
    want("ritrova sul codice", ask(call::KEPT, code, 64, 0), Pointer);
    if ask(call::CONNECT, 0, 4, 80) == Err(Denied) {
        want("presa senza permesso", ask(call::CONNECT, mine, 4, 80), Denied);
        for n in [call::SEND, call::RECV, call::HANG_UP] {
            want("presa senza permesso", ask(n, 0, mine, 4), Denied);
        }
        return;
    }
    for far in [0, 0x4FF0_0000, 0xFFFF_FFC0, end] {
        want("nome fuori", ask(call::CONNECT, far, 8, 80), Pointer);
        want("spedisce da fuori", ask(call::SEND, 0, far, 64), Pointer);
        want("riceve fuori", ask(call::RECV, 0, far, 64), Pointer);
    }
    want("riceve sul codice", ask(call::RECV, 0, code, 64), Pointer);
    want("nome lungo", ask(call::CONNECT, mine, 254, 80), Value);
    want("nome vuoto", ask(call::CONNECT, mine, 0, 80), Value);
    want("porta zero", ask(call::CONNECT, mine, 4, 0), Value);
    want("porta enorme", ask(call::CONNECT, mine, 4, 65_536), Value);
    for n in [0, 3, 4, u32::MAX] {
        want("spedisce a nessuno", ask(call::SEND, n, mine, 8), Gone);
        want("riceve da nessuno", ask(call::RECV, n, mine, 8), Gone);
    }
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
    outside(mine, code, end, &mut want);
    for n in [22, 100, 0x8000_0000, u32::MAX] {
        want("chiamata che non c'è", ask(n, mine, mine, mine), Unknown);
    }
    rusty_sdk::exit(bad);
}
