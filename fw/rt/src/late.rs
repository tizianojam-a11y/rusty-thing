//! Chi fa tardare le interruzioni. Il timer del kernel sa a che ora doveva scattare: se entra dopo,
//! qualcuno teneva le interruzioni spente, e l'istruzione a cui si torna è quella che le ha riaccese.
//!
//! `addr2line` (o `llvm-symbolizer`) sul firmware trasforma gli indirizzi in nomi.

use crate::timer::TICKS_PER_US;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use rusty_kernel::sched::CORES;

/// I casi peggiori, uno per colpevole: ritardo in scatti, istruzione interrotta, chi l'ha chiamata.
const WORST: usize = 6;
/// Gradini della distribuzione: fino a 1, 2, 4, 8, 16, 32, 64 us, e oltre.
pub const STEPS: usize = 8;

struct Core {
    worst: [[AtomicU32; 3]; WORST],
    steps: [AtomicU32; STEPS],
}

static LATE: [Core; CORES] = [const {
    Core { worst: [const { [const { AtomicU32::new(0) }; 3] }; WORST], steps: [const { AtomicU32::new(0) }; STEPS] }
}; CORES];

/// La chiama il cambio di contesto, a interruzioni spente: ogni core scrive solo i suoi.
pub(crate) fn note(core: usize, ticks: u64, [pc, ra]: [u32; 2]) {
    let l = &LATE[core];
    let ticks = ticks.min(u32::MAX as u64) as u32;
    let us = ticks / TICKS_PER_US as u32;
    l.steps[(u32::BITS - us.leading_zeros()).min(STEPS as u32 - 1) as usize].fetch_add(1, Relaxed);
    let slot = l.worst.iter().find(|w| w[1].load(Relaxed) == pc).or(l.worst.iter().min_by_key(|w| w[0].load(Relaxed)));
    if let Some(w) = slot
        && ticks > w[0].load(Relaxed)
    {
        for (cell, v) in w.iter().zip([ticks, pc, ra]) {
            cell.store(v, Relaxed);
        }
    }
}

/// Legge e azzera ciò che si sa di un core: distribuzione, e i casi peggiori come (ns, istruzione, chiamante).
pub fn take(core: usize) -> ([u32; STEPS], [(u32, u32, u32); WORST]) {
    let l = &LATE[core];
    let mut worst = [(0, 0, 0); WORST];
    for (out, w) in worst.iter_mut().zip(&l.worst) {
        *out = ((w[0].swap(0, Relaxed) as u64 * 1000 / TICKS_PER_US) as u32, w[1].swap(0, Relaxed), w[2].swap(0, Relaxed));
    }
    worst.sort_unstable_by(|a, b| b.cmp(a));
    (core::array::from_fn(|i| l.steps[i].swap(0, Relaxed)), worst)
}
