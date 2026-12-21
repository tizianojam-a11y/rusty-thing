//! I quadri pronti, mandati a schermo al loro momento anche nel mezzo di una decodifica.
//!
//! Decodificare un'immagine di riferimento tiene occupato il primo core per 50-100 ms: a guardare l'orologio solo fra
//! un'immagine e l'altra scadevano due quadri alla volta, e il lettore si credeva in ritardo e ne buttava altri (misurato:
//! docs/bench). Il decodificatore chiama invece [`turn`] a ogni fila di macroblocchi, un paio di millisecondi.
//!
//! Un quadro va a schermo in due tempi: si dà al PPA, che lo ingrandisce nel framebuffer mentre si continua a decodificare,
//! e quando ha finito si manda al pannello.

use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use rusty_h264::Frame;
use rusty_sdk::{aside::Shared, now, video};

/// Il PPA ingrandisce un quadro a tutto schermo in meno di così (misurato: 5,7 ms).
const PPA_US: u64 = 6_500;
/// Il pannello va a 60 quadri al secondo: dopo tanto quello di prima è arrivato di sicuro, e mandarne uno non aspetta.
const PANEL_US: u64 = 17_000;
/// Per quanto ci si fida dell'ultimo orologio letto: il suono può essersi fermato.
const TRUST_US: u64 = 150_000;

/// Lo tocca solo il primo filo dell'app: il lucchetto è sempre libero.
static STAGE: Shared<Stage> = Shared::new(Stage::new());

/// Il tempo della scheda a cui il video era a zero (i 32 bit bassi), per i due core; vale se `RUNS`.
static ZERO: AtomicU32 = AtomicU32::new(0);
static RUNS: AtomicBool = AtomicBool::new(false);

/// Il momento `at` del video (microsecondi) è già passato.
pub(crate) fn past(at: i64) -> bool {
    RUNS.load(Ordering::Acquire) && (now() as u32).wrapping_sub(ZERO.load(Ordering::Relaxed)).wrapping_sub(at as u32) as i32 > 0
}

/// Come sta un quadro sullo schermo.
#[derive(Clone, Copy, Default)]
pub(crate) struct Look {
    pub crop: [usize; 4],
    pub colors: u32,
    pub screen: (usize, usize),
}

/// Chi disegna i comandi sul quadro e lo manda, in prestito per la durata di [`dressing`].
#[derive(Clone, Copy)]
struct Hook(*mut (dyn FnMut() + 'static));

// SAFETY: lo chiama solo [`turn`], che gira sul primo filo, quello che l'ha dato.
unsafe impl Send for Hook {}

pub(crate) struct Stage {
    /// In ordine di visione, col loro momento (microsecondi dal primo).
    pub ready: VecDeque<(u64, Arc<Frame>)>,
    /// Quello sullo schermo, o che il PPA sta ingrandendo.
    shown: Option<Arc<Frame>>,
    /// Quelli che non servono più, da ridare al decodificatore.
    pub back: Vec<Arc<Frame>>,
    pub look: Look,
    /// L'orologio del video, e quando lo si è letto (tempo della scheda).
    clock: Option<(u64, u64)>,
    /// Il tempo è fermo: vale quello letto, senza aggiungere quello passato.
    still: bool,
    /// I quadri li manda al pannello chi disegna i comandi, non [`turn`].
    pub by_hand: bool,
    /// E se c'è, eccolo: lo fa anche nel mezzo di una decodifica.
    hook: Option<Hook>,
    /// Quando si è dato al PPA il quadro non ancora mandato al pannello, e quando ci è andato l'ultimo.
    pending: Option<u64>,
    sent: u64,
    pub drawn: u32,
    pub skipped: u32,
}

impl Stage {
    const fn new() -> Self {
        let look = Look { crop: [0; 4], colors: 0, screen: (0, 0) };
        Self { ready: VecDeque::new(), shown: None, back: Vec::new(), look, clock: None, still: false, by_hand: false, hook: None, pending: None, sent: 0, drawn: 0, skipped: 0 }
    }

    fn turn(&mut self) -> bool {
        let Some((clock, at)) = self.clock else { return false };
        let t = now();
        if let Some(since) = self.pending {
            if self.by_hand || t < (since + PPA_US).max(self.sent + PANEL_US) {
                return false;
            }
            video::present();
            self.presented();
            return true;
        }
        let clock = if self.still { clock } else { clock + (t - at).min(TRUST_US) };
        while self.ready.len() > 1 && self.ready[1].0 <= clock {
            let (_, late) = self.ready.pop_front().unwrap();
            self.back.push(late);
            self.skipped += 1;
        }
        match self.ready.front() {
            Some(&(t, _)) if t <= clock => {}
            _ => return false,
        }
        let (_, frame) = self.ready.pop_front().unwrap();
        let ok = self.enlarge(&frame);
        if let Some(old) = self.shown.replace(frame) {
            self.back.push(old);
        }
        self.drawn += ok as u32;
        self.pending = ok.then(now);
        ok
    }

    /// Dove va un quadro: il pezzo da mostrare, l'ingrandimento in sedicesimi, e il rettangolo sullo schermo, il più grande
    /// che ci sta e centrato.
    fn place(&self, packed: &rusty_h264::packed::Packed) -> ([usize; 4], u32, [usize; 4]) {
        let Look { crop, screen, .. } = self.look;
        let (w, h) = (packed.width - crop[0] - crop[1], packed.height - crop[2] - crop[3]);
        let scale = video::fit(w as u32, h as u32, (screen.0 as u32, screen.1 as u32));
        let (ow, oh) = (video::scaled(w as u32, scale) as usize, video::scaled(h as u32, scale) as usize);
        let (x, y) = (screen.0.saturating_sub(ow) / 2 & !1, screen.1.saturating_sub(oh) / 2 & !1);
        ([crop[0], crop[2], w, h], scale, [x, y, ow, oh])
    }

    /// Dà il quadro al PPA.
    fn enlarge(&self, frame: &Frame) -> bool {
        let Some(packed) = &frame.packed else { return false };
        let (rect, scale, [x, y, ..]) = self.place(packed);
        video::show(packed.bytes(), (packed.width, packed.height), rect.map(|n| n as u16), [x as u16, y as u16], [scale as u16; 2], self.look.colors).is_ok()
    }

    /// Il rettangolo dello schermo che ha il quadro mostrato: `x`, `y`, larghezza, altezza.
    pub fn frame(&self) -> Option<[usize; 4]> {
        Some(self.place(self.shown.as_ref()?.packed.as_ref()?).2)
    }

    /// Un quadro è già andato a schermo.
    pub fn showing(&self) -> bool {
        self.shown.is_some()
    }

    /// Un quadro aspetta che chi disegna i comandi lo mandi, e non lo fa da sé [`turn`].
    pub fn waiting(&self) -> bool {
        self.by_hand && self.hook.is_none() && self.pending.is_some()
    }

    /// Ridà al PPA il quadro che c'è: i comandi sopra sono cambiati, e lui no.
    pub fn again(&mut self) {
        if self.pending.is_none()
            && let Some(frame) = self.shown.clone()
        {
            self.pending = self.enlarge(&frame).then(now);
        }
    }

    /// Il quadro in corso è andato al pannello.
    pub fn presented(&mut self) {
        self.pending = None;
        self.sent = now();
    }

    /// I quadri pronti non servono più: si riparte da un altro punto. Quello a schermo resta.
    pub fn restart(&mut self) {
        self.back.extend(self.ready.drain(..).map(|r| r.1));
        self.clock = None;
        RUNS.store(false, Ordering::Release);
    }

    /// Quando c'è qualcosa da fare, in tempo della scheda: il quadro da mandare al pannello, se c'è.
    pub fn wake(&self) -> Option<u64> {
        self.pending.map(|since| (since + PPA_US).max(self.sent + PANEL_US))
    }

    /// L'orologio del video vale `clock` adesso; `still`: ed è fermo, così nessun quadro è in ritardo.
    pub fn set_clock(&mut self, clock: u64, still: bool) {
        self.still = still;
        let t = now();
        self.clock = Some((clock, t));
        ZERO.store(t.wrapping_sub(clock) as u32, Ordering::Relaxed);
        RUNS.store(!still, Ordering::Release);
    }

    /// Finisce: manda al pannello il quadro in corso, così il PPA non legge più niente, e dimentica tutto.
    pub fn clear(&mut self) {
        if self.pending.is_some() {
            video::present();
        }
        *self = Self::new();
        RUNS.store(false, Ordering::Release);
    }
}

pub(crate) fn with<R>(f: impl FnOnce(&mut Stage) -> R) -> R {
    STAGE.with(f)
}

/// Manda a schermo ciò che è ora di mandare; quasi sempre non c'è niente, e costa la lettura dell'orologio. Dice se ha fatto
/// qualcosa. Solo dal primo filo.
pub(crate) fn turn() -> bool {
    // Mentre lavora non c'è: così non può richiamare sé stesso.
    let hook = STAGE.with(|s| if s.by_hand && s.wake().is_some_and(|w| now() >= w) { s.hook.take() } else { None });
    if let Some(hook) = hook {
        // SAFETY: `dressing` lo ha dato in prestito, e lo toglie prima di tornare: se c'è, chi l'ha dato è ancora lì sotto nella
        // pila, e non lo usa.
        unsafe { (*hook.0)() };
        STAGE.with(|s| s.hook = Some(hook));
        return true;
    }
    STAGE.with(Stage::turn)
}

/// Fa `work`, e intanto i quadri li veste e li manda `dress`, quando il PPA ha finito ed è ora: anche nel mezzo di una decodifica.
pub(crate) fn dressing<R>(dress: &mut dyn FnMut(), work: impl FnOnce() -> R) -> R {
    struct Lent;
    impl Drop for Lent {
        fn drop(&mut self) {
            STAGE.with(|s| s.hook = None);
        }
    }
    let at: *mut (dyn FnMut() + '_) = dress;
    // SAFETY: cambia solo la durata scritta nel tipo. `Lent` toglie il puntatore prima che il prestito finisca, anche se `work`
    // va in panico.
    let at = unsafe { core::mem::transmute::<*mut (dyn FnMut() + '_), *mut (dyn FnMut() + 'static)>(at) };
    STAGE.with(|s| s.hook = Some(Hook(at)));
    let _lent = Lent;
    work()
}
