//! Il nastro: campioni che un'app manda da suonare così come sono (48 kHz, mono o stereo), per esempio una registrazione
//! che si riascolta o il suono di un video. Il task del suono li somma al resto del mix, che va alla cassa e (stereo) alla
//! trasmissione.
//!
//! Una coda di un secondo di coppie sinistro-destro in PSRAM, con un solo scrittore (l'app, dentro la sua chiamata) e un solo lettore (il task
//! del suono): contatori atomici dei campioni messi e suonati da sempre, come per il microfono ([`crate::mic`]).

use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

use rusty_audio::RATE;

/// Un secondo.
const LONG: usize = RATE as usize;
/// La memoria in PSRAM: due canali a 16 bit.
pub const MEMORY: usize = LONG * 4;

static STORE: AtomicPtr<[i16; 2]> = AtomicPtr::new(core::ptr::null_mut());
static HEAD: AtomicU32 = AtomicU32::new(0);
static TAIL: AtomicU32 = AtomicU32::new(0);
/// Chi ha chiesto di fermarsi: il lettore butta i campioni messi fino a `DROP_TO`, non quelli arrivati dopo (chi riparte
/// subito dopo lo stop non perde l'inizio: trovato sulla scheda, se ne perdevano 0,64 s).
static DROP: AtomicBool = AtomicBool::new(false);
static DROP_TO: AtomicU32 = AtomicU32::new(0);

/// `memory` lunga [`MEMORY`], allineata a 4.
pub fn give(memory: &'static mut [u8]) {
    assert!(memory.len() >= MEMORY && memory.as_ptr().align_offset(4) == 0);
    STORE.store(memory.as_mut_ptr().cast(), Ordering::Release);
}

/// Mette in coda quanti più campioni mono ci stanno (uguali nei due canali), e dice quanti.
pub fn put(samples: &[i16]) -> usize {
    put_with(samples.len(), |k| [samples[k]; 2])
}

/// Mette in coda quante più coppie sinistro-destro ci stanno, e dice quante.
pub fn put_stereo(pairs: &[[i16; 2]]) -> usize {
    put_with(pairs.len(), |k| pairs[k])
}

fn put_with(len: usize, pair: impl Fn(usize) -> [i16; 2]) -> usize {
    let store = STORE.load(Ordering::Acquire);
    if store.is_null() {
        return 0;
    }
    let head = HEAD.load(Ordering::Relaxed);
    let used = head.wrapping_sub(start()) as usize;
    let n = len.min(LONG - used.min(LONG));
    for k in 0..n {
        // SAFETY: `STORE` punta a `LONG` coppie che vivono per sempre; l'indice è preso modulo `LONG`, oltre `head`, dove
        // il lettore non legge.
        unsafe { store.add(head.wrapping_add(k as u32) as usize % LONG).write_volatile(pair(k)) };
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

/// Somma le prossime coppie a `block` (stereo alternato), col tetto ai limiti. Dice se ce n'erano.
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
        pair[0] = pair[0].saturating_add(s[0]);
        pair[1] = pair[1].saturating_add(s[1]);
    }
    TAIL.store(tail.wrapping_add(n as u32), Ordering::Release);
    true
}
