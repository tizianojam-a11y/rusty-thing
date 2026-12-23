//! I quadri di un video girato qui, uno JPEG l'uno, dalla microSD allo schermo senza che la CPU li tocchi: li scioglie il chip
//! ([`Sheet`]), li rimpicciolisce e li mette a schermo il PPA. Quando rimpiccioliva la CPU se ne vedevano quattro al secondo.
//!
//! Le tre cose vanno insieme: mentre il PPA mostra un quadro il chip scioglie quello dopo, e la microSD legge quello dopo
//! ancora. I comandi si disegnano sopra come nei film ([`Hand`]).

use crate::{
    store,
    ui::{H, W},
};
use alloc::{boxed::Box, rc::Rc, vec::Vec};
use rusty_play::player::{Cover, Hand};
use rusty_sdk::{
    Screen,
    files::{self, File, Task},
    jpeg::{Blank, Sheet},
    log, now, video,
};

/// Quanto ci mette il PPA con un quadro della camera. Prima è inutile guardare: chi manda il quadro lo aspetta comunque.
const PPA_US: u64 = 13_000;
/// Oltre tanti quadri di anticipo, quello pronto viene da un altro punto del video.
const AHEAD: usize = 3;

pub struct Reel {
    file: Rc<File>,
    /// Da dove si contano i pezzi, nel file; e di ogni quadro il posto e la lunghezza. Più quadri possono essere lo stesso.
    movi: u64,
    frames: Vec<(u32, u32)>,
    frame_us: u64,
    /// L'ultimo quadro chiesto alla microSD, quello che sta leggendo, quello letto, quello sciolto, e quello a schermo.
    last: Option<usize>,
    reading: Option<Task<(usize, Option<Vec<u8>>)>>,
    data: Option<(usize, Vec<u8>)>,
    ready: Option<(usize, Sheet)>,
    shown: Option<(usize, Sheet)>,
    /// La memoria per sciogliere: in tutto sono due, e una è sempre a schermo.
    free: Vec<Sheet>,
    /// Da quando il PPA ha un quadro, e dove lo mette.
    pending: Option<u64>,
    place: [usize; 4],
    hand: Hand,
    /// Non se ne è visto neanche uno.
    pub failed: Option<Blank>,
    // Per il registro.
    count: u32,
    pub skipped: u32,
    melted: (u32, u64),
    slowest_us: u64,
    /// Letture chieste, e quelle tornate senza dati.
    asked: u32,
    empty: u32,
    broken: u32,
    /// La seconda memoria non c'è: si scioglie nell'unica, appena il PPA l'ha copiata sullo schermo.
    single: bool,
}

/// Dove va un'immagine di `w` × `h` punti: il pezzo da mostrare, la scala in sedicesimi, e il rettangolo sullo schermo.
///
/// Il PPA va a sedicesimi: la scala giusta di solito sta in mezzo a due. Con quella sopra si riempie lo schermo e si perde un
/// po' di bordo; si prende se è al più 3 punti su 100, altrimenti quella sotto.
const fn place(w: usize, h: usize) -> ([usize; 4], usize, [usize; 4]) {
    const fn min(a: usize, b: usize) -> usize {
        if a < b { a } else { b }
    }
    let low = min(W * 16 / w, H * 16 / h);
    let high = low + 1;
    let (cw, ch) = (min(w, W * 16 / high) & !1, min(h, H * 16 / high) & !1);
    let (scale, cw, ch) = if low == 0 || (w - cw) * 100 <= w * 3 && (h - ch) * 100 <= h * 3 { (high, cw, ch) } else { (low, w & !1, h & !1) };
    let (ow, oh) = (cw * scale / 16, ch * scale / 16);
    ([(w - cw) / 2 & !1, (h - ch) / 2 & !1, cw, ch], scale, [(W - ow) / 2 & !1, (H - oh) / 2 & !1, ow, oh])
}

// La camera: 1288 × 728 a 13 sedicesimi, tutta la larghezza, e 14 punti per lato in meno.
const _: () = {
    let (crop, scale, at) = place(1288, 728);
    assert!(crop[0] == 14 && crop[1] == 0 && crop[2] == 1260 && crop[3] == 728 && scale == 13);
    assert!(at[0] == 0 && at[1] == 4 && at[2] == 1023 && at[3] == 591);
    // Alla misura dello schermo resta com'è, e un quadrato non si taglia.
    let (_, scale, at) = place(W, H);
    assert!(scale == 16 && at[2] == W && at[3] == H);
    assert!(place(480, 480).2[3] <= H);
};

impl Reel {
    pub fn new(file: Rc<File>, movi: u64, frames: Vec<(u32, u32)>, frame_us: u32) -> Self {
        Self {
            file,
            movi,
            frames,
            frame_us: frame_us.max(1) as u64,
            last: None,
            reading: None,
            data: None,
            ready: None,
            shown: None,
            free: (0..2).map(|_| Sheet::default()).collect(),
            pending: None,
            place: [0; 4],
            hand: Hand::default(),
            failed: None,
            count: 0,
            skipped: 0,
            melted: (0, 0),
            slowest_us: 0,
            asked: 0,
            empty: 0,
            broken: 0,
            single: false,
        }
    }

    pub fn duration(&self) -> u64 {
        self.frames.len() as u64 * self.frame_us
    }

    /// Ciò che è pronto per dopo non serve più: ci si è fermati qui.
    pub fn forget(&mut self) {
        (self.reading, self.data) = (None, None);
        self.free.extend(self.ready.take().map(|r| r.1));
        self.last = self.shown.as_ref().map(|s| s.0);
    }

    fn same(&self, a: usize, b: usize) -> bool {
        a == b || self.frames[a].0 == self.frames[b].0
    }

    /// Il prossimo quadro da leggere, quando è ora di `want`.
    fn next(&mut self, want: usize, playing: bool) -> Option<usize> {
        let Some(last) = self.last else { return Some(want) };
        if !playing {
            return (!self.same(last, want)).then_some(want);
        }
        let on_time = last + 1 >= want && last <= want + AHEAD;
        let mut next = if on_time { last + 1 } else { want + 1 };
        while next < self.frames.len() && self.same(last, next) {
            next += 1;
        }
        // Un ritardo, non un salto con la barra.
        if next > last + 1 && next - last < 30 {
            self.skipped += (last + 1..next).filter(|&i| !self.same(i, i - 1)).count() as u32;
        }
        (next < self.frames.len()).then_some(next)
    }

    /// Porta avanti il video all'istante `t`, e a schermo i suoi quadri coi comandi sopra; `fresh`: i comandi sono cambiati. Torna
    /// entro quando ripassare. Si torna comunque quando la microSD risponde.
    pub fn play(&mut self, screen: &mut Screen, cover: Option<Cover>, fresh: bool, t: u64, playing: bool) -> u64 {
        if self.frames.is_empty() {
            return u64::MAX;
        }
        let want = ((t / self.frame_us) as usize).min(self.frames.len() - 1);
        if self.pending.is_some_and(|since| now() >= since + PPA_US) {
            self.hand.dress(screen, cover, self.place);
            self.pending = None;
        }
        if self.pending.is_none() {
            let due = |i: usize| !playing || i <= want || i > want + AHEAD;
            if self.ready.as_ref().is_some_and(|r| due(r.0)) {
                // Il PPA ha finito con quello di prima: la sua memoria è libera.
                let old = core::mem::replace(&mut self.shown, self.ready.take());
                self.free.extend(old.map(|o| o.1));
                self.count += 1;
                self.enlarge(screen);
            } else if fresh && !playing {
                self.enlarge(screen);
            }
        }
        // Prima si chiede il prossimo: la microSD lo legge mentre qui si scioglie questo.
        if let Some((i, data)) = files::poll(&mut self.reading) {
            self.empty += u32::from(data.is_none());
            self.data = data.map(|d| (i, d));
        }
        // Con una memoria sola si prende quella a schermo, quando il PPA ha finito di copiarla: lo schermo tiene l'immagine.
        if self.single && self.free.is_empty() && self.pending.is_none() && self.ready.is_none() && self.data.is_some() {
            self.free.extend(self.shown.take().map(|s| s.1));
        }
        if self.ready.is_none()
            && let Some((i, data)) = self.data.take_if(|_| !self.free.is_empty())
            && let Some(mut sheet) = self.free.pop()
        {
            self.ask(want, playing);
            let t = now();
            match sheet.read(&data) {
                Ok(()) => {
                    let us = now() - t;
                    (self.melted.0, self.melted.1, self.slowest_us) = (self.melted.0 + 1, self.melted.1 + us, self.slowest_us.max(us));
                    self.ready = Some((i, sheet));
                }
                // Un quadro rovinato si salta, ma se il primo non si vede il video non si guarda.
                Err(Blank::Memory) if !self.single && self.shown.is_some() => {
                    // Due quadri grandi non ci stanno: la memoria vuota si lascia, e si va con quella a schermo. Prima il
                    // video restava fermo sul primo quadro (misurato: 2867 quadri buttati su 2868).
                    let (used, total) = rusty_sdk::memory();
                    log!("video: memoria per un quadro solo ({} KB usati su {}), si scioglie in quella a schermo", used / 1024, total / 1024);
                    drop(sheet);
                    self.single = true;
                    self.data = Some((i, data));
                }
                Err(why) => {
                    if self.broken == 0 {
                        log!("video: il quadro {i} non si scioglie, {why:?}");
                    }
                    self.broken += 1;
                    self.free.push(sheet);
                    if self.shown.is_none() {
                        self.failed = Some(why);
                    }
                }
            }
        }
        self.ask(want, playing);
        let shown = self.pending.map_or(u64::MAX, |since| since + PPA_US);
        let ready = self.ready.as_ref().filter(|_| self.pending.is_none()).map_or(u64::MAX, |r| now() + (r.0 as u64 * self.frame_us).saturating_sub(t));
        shown.min(ready)
    }

    /// Chiede alla microSD il prossimo quadro, se non sta già leggendo.
    fn ask(&mut self, want: usize, playing: bool) {
        if self.reading.is_some() || self.data.is_some() {
            return;
        }
        let Some(i) = self.next(want, playing) else { return };
        self.last = Some(i);
        self.asked += 1;
        let (off, len) = self.frames[i];
        let (file, at) = (self.file.clone(), self.movi + off as u64 + 8);
        self.reading = Some(Box::pin(async move { (i, store::read(&file, at, len as usize).await.ok()) }));
    }

    /// Dà al PPA il quadro di [`Reel::shown`].
    fn enlarge(&mut self, screen: &mut Screen) {
        let Some((_, sheet)) = &self.shown else { return };
        self.hand.clean(screen);
        let (crop, scale, at) = place(sheet.size().0, sheet.size().1);
        self.place = at;
        let done = video::show(sheet.bytes(), sheet.whole(), crop.map(|n| n as u16), [at[0] as u16, at[1] as u16], [scale as u16; 2], video::POINTS);
        match done {
            Ok(()) => self.pending = Some(now()),
            Err(e) => log!("video: il PPA non prende il quadro, {e:?}"),
        }
    }
}

impl Drop for Reel {
    fn drop(&mut self) {
        // Il PPA potrebbe leggere ancora la memoria che si lascia.
        if self.pending.is_some() {
            video::present();
        }
        let (n, us) = self.melted;
        log!("video: chiuso, {} quadri mostrati e {} saltati; sciolti in {} us l'uno, il più lento {}; comandi su {} in {} ms; letture {}, vuote {}, rotte {}, l'ultima chiesta {:?}, in corso {}, letta {}, pronta {:?}, libere {}", self.count, self.skipped, us / n.max(1) as u64, self.slowest_us, self.hand.dressed, self.hand.dressed_us / 1000, self.asked, self.empty, self.broken, self.last, self.reading.is_some(), self.data.is_some(), self.ready.as_ref().map(|r| r.0), self.free.len());
    }
}
