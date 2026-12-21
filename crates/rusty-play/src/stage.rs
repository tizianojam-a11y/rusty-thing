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
    /// Quando si è dato al PPA il quadro non ancora mandato al pannello, e quando ci è andato l'ultimo.
    pending: Option<u64>,
    sent: u64,
    pub drawn: u32,
    pub skipped: u32,
}

impl Stage {
    const fn new() -> Self {
        let look = Look { crop: [0; 4], colors: 0, screen: (0, 0) };
        Self { ready: VecDeque::new(), shown: None, back: Vec::new(), look, clock: None, pending: None, sent: 0, drawn: 0, skipped: 0 }
    }

    fn turn(&mut self) -> bool {
        let Some((clock, at)) = self.clock else { return false };
        let t = now();
        if let Some(since) = self.pending {
            if t < (since + PPA_US).max(self.sent + PANEL_US) {
                return false;
            }
            video::present();
            self.pending = None;
            self.sent = now();
            return true;
        }
        let clock = clock + (t - at).min(TRUST_US);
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

    /// Dà il quadro al PPA, ingrandito quanto ci sta e centrato.
    fn enlarge(&self, frame: &Frame) -> bool {
        let Some(packed) = &frame.packed else { return false };
        let Look { crop, colors, screen } = self.look;
        let (w, h) = (packed.width - crop[0] - crop[1], packed.height - crop[2] - crop[3]);
        let (sw, sh) = (screen.0 as u32, screen.1 as u32);
        let scale = video::fit(w as u32, h as u32, (sw, sh));
        let (ow, oh) = (video::scaled(w as u32, scale), video::scaled(h as u32, scale));
        let at = [((sw - ow) / 2 & !1) as u16, ((sh - oh) / 2 & !1) as u16];
        let rect = [crop[0] as u16, crop[2] as u16, w as u16, h as u16];
        video::show(packed.bytes(), (packed.width, packed.height), rect, at, [scale as u16; 2], colors).is_ok()
    }

    /// Quando c'è qualcosa da fare, in tempo della scheda: il quadro da mandare al pannello, se c'è.
    pub fn wake(&self) -> Option<u64> {
        self.pending.map(|since| (since + PPA_US).max(self.sent + PANEL_US))
    }

    /// L'orologio del video vale `clock` adesso.
    pub fn set_clock(&mut self, clock: u64) {
        let t = now();
        self.clock = Some((clock, t));
        ZERO.store(t.wrapping_sub(clock) as u32, Ordering::Relaxed);
        RUNS.store(true, Ordering::Release);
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
    STAGE.with(Stage::turn)
}
