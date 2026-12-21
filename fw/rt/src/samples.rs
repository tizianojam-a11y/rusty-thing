//! Profilatore a campioni: dove si trovano le app quando il timer le interrompe.
//!
//! Con [`start`] il cambio di contesto scatta almeno ogni [`PERIOD_US`] e annota l'istruzione di un'app, se girava
//! un'app; il bit basso dice il core (le istruzioni stanno a indirizzi pari). [`stop`]
//! restituisce i campioni. Il timer è asincrono rispetto al codice dell'app: la frequenza di un indirizzo fra i
//! campioni stima la frazione di tempo passata lì.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// Ogni quanto si prende un campione, al più: in 256 KB ce ne stanno 32768, un minuto abbondante di un'app su due core.
pub const PERIOD_US: u64 = 2500;

static ON: AtomicBool = AtomicBool::new(false);
static RING: AtomicUsize = AtomicUsize::new(0);
static LEN: AtomicUsize = AtomicUsize::new(0);
static TAKEN: AtomicUsize = AtomicUsize::new(0);

/// Dà al profilatore la memoria per i campioni, una volta all'avvio.
pub fn give(buffer: &'static mut [AtomicU32]) {
    LEN.store(buffer.len(), Ordering::Relaxed);
    RING.store(buffer.as_ptr() as usize, Ordering::Release);
}

/// Comincia a campionare da capo; quando la memoria è piena i campioni in più si contano e basta.
pub fn start() {
    if RING.load(Ordering::Acquire) != 0 {
        TAKEN.store(0, Ordering::Relaxed);
        ON.store(true, Ordering::Release);
    }
}

/// Smette e restituisce i campioni presi, a coppie (istruzione col core nel bit basso, `ra` dell'app), e quanti erano in
/// tutto (anche quelli che non ci stavano).
pub fn stop() -> (&'static mut [u32], usize) {
    ON.store(false, Ordering::Release);
    let taken = TAKEN.load(Ordering::Acquire);
    let (ring, len) = (RING.load(Ordering::Acquire), LEN.load(Ordering::Relaxed));
    if ring == 0 {
        return (&mut [], 0);
    }
    // SAFETY: memoria data a `give` per sempre; con `ON` spento il cambio di contesto non ci scrive più, e chi chiama
    // `stop` è il solo a usarla fino al prossimo `start`.
    (unsafe { core::slice::from_raw_parts_mut(ring as *mut u32, (2 * taken).min(len & !1)) }, taken)
}

pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Dal cambio di contesto, a interruzioni spente: `mepc` del task interrotto. Se è fermo in `user::resume` girava
/// un'app, e il punto dove si trovava l'ha messo da parte `user::from_user`.
#[esp_hal::ram]
pub(crate) fn note(core: usize, mepc: u32, ra: u32) {
    if !on() || mepc != crate::user::resume_address() {
        return;
    }
    let mepc = crate::user::USER_PC[core & 1].load(Ordering::Relaxed);
    let n = TAKEN.fetch_add(1, Ordering::Relaxed);
    if 2 * n + 1 < LEN.load(Ordering::Relaxed) {
        // SAFETY: `RING` e `LEN` vengono da un `&'static mut [AtomicU32]` dato a `give`, e `2 n + 1` è dentro.
        let slot = |k: usize| unsafe { &*(RING.load(Ordering::Relaxed) as *const AtomicU32).add(k) };
        slot(2 * n).store(mepc & !1 | core as u32 & 1, Ordering::Relaxed);
        slot(2 * n + 1).store(ra, Ordering::Relaxed);
    }
}
