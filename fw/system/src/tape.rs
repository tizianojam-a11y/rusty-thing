//! Il nastro: campioni che un'app manda da suonare così come sono (mono, 48 kHz), per esempio una registrazione che si
//! riascolta. Il task del suono li somma al resto del mix, che va alla cassa e alla trasmissione.
//!
//! Una coda di un secondo in PSRAM, con un solo scrittore (l'app, dentro la sua chiamata) e un solo lettore (il task
//! del suono): contatori atomici dei campioni messi e suonati da sempre, come per il microfono ([`crate::mic`]).

use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

use rusty_audio::RATE;

/// Un secondo.
const LONG: usize = RATE as usize;
/// La memoria in PSRAM.
pub const MEMORY: usize = LONG * 2;

static STORE: AtomicPtr<i16> = AtomicPtr::new(core::ptr::null_mut());
static HEAD: AtomicU32 = AtomicU32::new(0);
static TAIL: AtomicU32 = AtomicU32::new(0);
/// Chi ha chiesto di fermarsi: il lettore butta i campioni messi fino a `DROP_TO`, non quelli arrivati dopo (chi riparte
/// subito dopo lo stop non perde l'inizio: trovato sulla scheda, se ne perdevano 0,64 s).
static DROP: AtomicBool = AtomicBool::new(false);
static DROP_TO: AtomicU32 = AtomicU32::new(0);

/// `memory` lunga [`MEMORY`], allineata a 2.
pub fn give(memory: &'static mut [u8]) {
    assert!(memory.len() >= MEMORY && memory.as_ptr().align_offset(2) == 0);
    STORE.store(memory.as_mut_ptr().cast(), Ordering::Release);
}

/// Mette in coda quanti più campioni ci stanno, e dice quanti.
pub fn put(samples: &[i16]) -> usize {
    let store = STORE.load(Ordering::Acquire);
    if store.is_null() {
        return 0;
    }
    let head = HEAD.load(Ordering::Relaxed);
    let used = head.wrapping_sub(start()) as usize;
    let n = samples.len().min(LONG - used.min(LONG));
    for (k, s) in samples[..n].iter().enumerate() {
        // SAFETY: `STORE` punta a `LONG` campioni che vivono per sempre; l'indice è preso modulo `LONG`, oltre `head`, dove
        // il lettore non legge.
        unsafe { store.add(head.wrapping_add(k as u32) as usize % LONG).write_volatile(*s) };
    }
    HEAD.store(head.wrapping_add(n as u32), Ordering::Release);
    n
}

/// Da dove si legge: dopo uno stop non ancora visto dal lettore, da dove si fermerà.
fn start() -> u32 {
    let tail = TAIL.load(Ordering::Acquire);
    if DROP.load(Ordering::Acquire) {
        let to = DROP_TO.load(Ordering::Acquire);
        // `to` è fra la coda e la testa, a meno che il lettore non l'abbia già passato.
        if to.wrapping_sub(tail) as usize <= LONG {
            return to;
        }
    }
    tail
}

/// Campioni ancora da suonare.
pub fn left() -> u32 {
    HEAD.load(Ordering::Acquire).wrapping_sub(start())
}

/// Butta quello che c'è adesso in coda: lo fa il lettore al prossimo blocco. Ciò che arriva dopo suona.
pub fn stop() {
    DROP_TO.store(HEAD.load(Ordering::Acquire), Ordering::Release);
    DROP.store(true, Ordering::Release);
}

/// Somma i prossimi campioni a `block` (stereo alternato), uguali nei due canali e col tetto ai limiti. Dice se ce
/// n'erano.
pub fn mix(block: &mut [i16]) -> bool {
    if DROP.swap(false, Ordering::AcqRel) {
        let (to, tail) = (DROP_TO.load(Ordering::Acquire), TAIL.load(Ordering::Relaxed));
        if to.wrapping_sub(tail) as usize <= LONG {
            TAIL.store(to, Ordering::Release);
        }
    }
    let store = STORE.load(Ordering::Acquire);
    let (head, tail) = (HEAD.load(Ordering::Acquire), TAIL.load(Ordering::Relaxed));
    let n = (head.wrapping_sub(tail) as usize).min(block.len() / 2);
    if store.is_null() || n == 0 {
        return false;
    }
    for (k, pair) in block.as_chunks_mut::<2>().0[..n].iter_mut().enumerate() {
        // SAFETY: come in `put`; qui si legge solo fra `tail` e `head`, dove lo scrittore non scrive.
        let s = unsafe { store.add(tail.wrapping_add(k as u32) as usize % LONG).read_volatile() };
        pair[0] = pair[0].saturating_add(s);
        pair[1] = pair[1].saturating_add(s);
    }
    TAIL.store(tail.wrapping_add(n as u32), Ordering::Release);
    true
}
