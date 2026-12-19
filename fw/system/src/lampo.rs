//! Il lampo dell'apertura: dal tocco su un'icona al primo quadro dell'app, disegnato sul quadro della home che è a schermo.
//!
//! Il disegno è [`rusty_ui::bolt`]; qui si decide dove e quando.
//! - Il terzo framebuffer è libero finché l'app non mostra il suo primo quadro: tiene la home pulita, copiata col DMA.
//! - Il lampo va nel buffer a schermo, a fasce di righe, ognuna appena il pannello l'ha letta: non si vede mai un quadro a
//!   metà, e non serve un buffer in più. Il pannello legge circa 40 righe al millisecondo, regolare, e un quadro dura 16,9 ms
//!   (sonda del 2026-12-19).
//! - Ogni quadro rimette a posto solo i tratti di riga che il quadro prima aveva acceso: la PSRAM è il collo di bottiglia, e
//!   rimettere tutto il rettangolo del lampo costava fino a 80 ms a quadro.
//! - Il compito gira sul secondo core, sopra all'archivio che carica l'app ma sotto all'aiuto che compone. Si ferma prima
//!   che l'app mostri il primo quadro ([`stop`]), che prende il posto del lampo al vsync dopo.

use core::{
    cell::{RefCell, UnsafeCell},
    sync::atomic::{AtomicU8, Ordering},
};

use critical_section::Mutex;
use esp_hal::{
    dma::{Mem2MemEngine, aligned::DmaAlignedRef},
    mipi_dsi::dpi::scan_address,
    system::Cpu,
};
use log::info;
use rusty_bsp::{
    cache,
    panel::{FB_BYTES, H, Panel, W},
};
use rusty_gfx::{Lane, MAX_COPY};
use rusty_rt::{self as rt, Stack, Task};
use rusty_ui::bolt::{Bolt, Row, SPANS, erase};
use static_cell::ConstStaticCell;

/// Sopra all'archivio (4) e alla rete (10), che aspettano quasi sempre la microSD o la radio; sotto all'aiuto (20).
const PRIO: u8 = 15;
/// Le righe di una fascia: il pannello le legge in mezzo millisecondo. La luce di una fascia sta in `GLOW`.
const ROWS: i32 = 20;
/// Quante righe deve avere davanti il pannello per lasciar disegnare una fascia senza raggiungerla: 3 ms.
const GUARD: i64 = 120;
const US_PER_ROW: u64 = 26;
const ROW_BYTES: usize = W * 2;
/// Ogni quanto si guarda dove legge il pannello, mentre si aspetta.
const LOOK_US: u64 = 150;
/// La PSRAM che vogliono le due tabelle dei tratti accesi, il quadro prima e questo.
pub const LIT_BYTES: usize = 2 * H * size_of::<Row>();
const DARK: Row = [[0; 2]; SPANS];

const IDLE: u8 = 0;
const RUN: u8 = 1;
/// Fermarsi e basta: l'app sta per mostrare il primo quadro, che copre tutto.
const STOP: u8 = 2;
/// Fermarsi e rimettere la home com'era: l'app non ha mostrato niente.
const STOP_CLEAN: u8 = 3;

static STATE: AtomicU8 = AtomicU8::new(IDLE);
static TASK: Mutex<RefCell<Option<Task>>> = Mutex::new(RefCell::new(None));
// Ne usa 1,7 KB (tools/stacks.py), più 1 per le interruzioni.
static STACK: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());
/// La luce di una fascia, un byte per pixel, nella RAM interna: qui si sommano le figure, e la PSRAM si tocca una volta.
static GLOW: ConstStaticCell<[u8; ROWS as usize * W]> = ConstStaticCell::new([0; ROWS as usize * W]);

/// Il lavoro in corso. Lo scrive solo [`start`], col compito fermo (`IDLE`); lo legge solo il compito, da quando vede `RUN`
/// finché non rimette `IDLE`. Così il disegno, 3 KB, non passa per la pila del compito.
struct Slot(UnsafeCell<Option<Job>>);
// SAFETY: l'accesso è a turni, regolati da `STATE` con Release/Acquire, come dice il commento di `Slot`.
unsafe impl Sync for Slot {}
static JOB: Slot = Slot(UnsafeCell::new(None));

struct Job {
    bolt: Bolt,
    /// Indirizzi del buffer a schermo e di quello con la home pulita.
    front: usize,
    clean: usize,
    start: u64,
}

/// `psram`: la memoria per le tabelle dei tratti accesi, [`LIT_BYTES`], data al lampo per sempre.
pub fn spawn(psram: &'static mut [u8]) {
    assert!(psram.len() >= LIT_BYTES && psram.as_ptr() as usize % align_of::<Row>() == 0);
    // SAFETY: memoria tutta del lampo, allineata e lunga abbastanza (sopra); un `Row` accetta qualsiasi contenuto.
    let rows = unsafe { core::slice::from_raw_parts_mut(psram.as_mut_ptr().cast::<Row>(), 2 * H) };
    let (before, now) = rows.split_at_mut(H);
    let glow = GLOW.take();
    let task = rt::spawn("lampo", PRIO, Cpu::AppCpu, STACK.take(), move || flashes(before, now, glow));
    critical_section::with(|cs| TASK.borrow_ref_mut(cs).replace(task));
}

fn task() -> Option<Task> {
    critical_section::with(|cs| *TASK.borrow_ref(cs))
}

/// Comincia il lampo dall'icona `icon` (centro e raggio, in pixel) verso il centro dello schermo. Il quadro della home
/// deve essere già a schermo, e l'app non deve aver ancora mostrato niente.
pub fn start<E: Mem2MemEngine>(panel: &mut Panel, lane: &mut Lane<E>, icon: (i32, i32, i32)) {
    let Some(task) = task() else { return };
    if STATE.load(Ordering::Acquire) != IDLE {
        return;
    }
    let begun = rt::now();
    let back = panel.back_index();
    let base = panel.frames();
    // A schermo c'è il quadro prima di quello in cui si disegna; il terzo aspetta.
    let (front, clean) = (base + (back + 2) % 3 * FB_BYTES, base + (back + 1) % 3 * FB_BYTES);
    let bolt = Bolt::new((icon.0, icon.1), icon.2, (W as i32 / 2, H as i32 / 2), begun as u32);
    let area = bolt.area().clip(W, H);
    if area.is_empty() {
        return;
    }
    let (from, len) = (area.y0 as usize * ROW_BYTES, (area.y1 - area.y0) as usize * ROW_BYTES);
    // La home pulita, solo nelle righe che il lampo può toccare. A pezzi di righe intere, che stanno in una copia.
    let piece = MAX_COPY / ROW_BYTES * ROW_BYTES;
    let mut blits = lane.blits();
    let mut at = 0;
    while at < len {
        let n = piece.min(len - at);
        // SAFETY: due framebuffer diversi, interi nella PSRAM del pannello; righe intere, multipli di 128 byte. Quello a
        // schermo il DMA del pannello lo legge soltanto, e quello pulito non lo usa nessuno finché l'app non mostra il
        // primo quadro, cioè dopo `stop`.
        unsafe { blits.copy((clean + from + at) as *mut u8, (front + from + at) as *const u8, n) }.expect("copia della home");
        at += n;
    }
    blits.wait();
    // SAFETY: le stesse righe dei due buffer, che nessun altro tocca adesso. La cache non deve ricordare niente di vecchio:
    // la verità è in PSRAM, dove la home l'ha scritta il DMA e il pannello la legge.
    unsafe {
        cache::discard(core::slice::from_raw_parts_mut((clean + from) as *mut u8, len));
        cache::discard(core::slice::from_raw_parts_mut((front + from) as *mut u8, len));
    }
    // SAFETY: il compito è fermo (`IDLE`, sopra) e non legge il posto finché non vede `RUN`, scritto dopo con Release.
    unsafe { *JOB.0.get() = Some(Job { bolt, front, clean, start: begun }) };
    STATE.store(RUN, Ordering::Release);
    task.unpark();
    info!("lampo: home copiata in {} us, righe {}..{}", rt::now() - begun, area.y0, area.y1);
}

/// Ferma il lampo, e aspetta che il compito abbia lasciato il buffer. `clean`: rimette la home com'era, perché l'app non ha
/// mostrato niente. Non fa niente se il lampo non c'è.
pub fn stop(clean: bool) {
    let to = if clean { STOP_CLEAN } else { STOP };
    if STATE.compare_exchange(RUN, to, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return;
    }
    if let Some(task) = task() {
        task.unpark();
    }
    while STATE.load(Ordering::Acquire) != IDLE {
        rt::park_until(rt::now() + LOOK_US);
    }
}

fn flashes(before: &mut [Row], now: &mut [Row], glow: &mut [u8]) {
    loop {
        rt::park();
        if STATE.load(Ordering::Acquire) == IDLE {
            continue;
        }
        // SAFETY: `STATE` non è `IDLE`, quindi `start` ha finito di scrivere e non riscrive finché non lo rimettiamo noi.
        if let Some(job) = unsafe { (*JOB.0.get()).as_ref() } {
            flash(job, before, now, glow);
        }
        STATE.store(IDLE, Ordering::Release);
    }
}

/// Dove legge il pannello, contato dall'inizio: giro per giro, `H` righe per giro. Si guarda l'indirizzo che il DMA del
/// pannello sta leggendo. Fra due quadri (circa 1 ms) quell'indirizzo è fuori dal buffer, oppure, se a schermo c'è il primo
/// dei tre, vicino al suo inizio (sonda del 2026-12-19): per questo un giro nuovo si conta solo quando si passa dalla metà
/// di sotto a quella di sopra, e mai due volte.
struct Scan {
    front: usize,
    turn: i64,
    last: i32,
}

impl Scan {
    fn new(front: usize) -> Self {
        let mut scan = Scan { front, turn: 0, last: 0 };
        scan.last = scan.row();
        scan
    }

    /// La riga che il pannello legge adesso nel buffer; fuori dal buffer conta come la fine.
    fn row(&self) -> i32 {
        match scan_address().map(|a| a as usize) {
            Some(a) if (self.front..self.front + FB_BYTES).contains(&a) => ((a - self.front) / ROW_BYTES) as i32,
            _ => H as i32,
        }
    }

    fn now(&mut self) -> i64 {
        let r = self.row();
        let half = H as i32 / 2;
        if self.last >= half && r < half {
            self.turn += 1;
        }
        self.last = r;
        self.turn * H as i64 + r as i64
    }
}

/// Scrive in PSRAM le righe `rows` del buffer, che la CPU ha appena cambiato: il pannello le legge da lì.
fn flush(out: &[u16], rows: core::ops::Range<i32>) {
    if rows.is_empty() {
        return;
    }
    let rows = &out[rows.start as usize * W..rows.end as usize * W];
    // SAFETY: righe intere del buffer, multipli di 128 byte; si legge soltanto.
    DmaAlignedRef::new(unsafe { core::slice::from_raw_parts(rows.as_ptr().cast::<u8>(), rows.len() * 2) })
        .expect("righe di cache intere")
        .writeback();
}

/// Le righe che hanno almeno un tratto acceso.
fn lit_rows(rows: &[Row]) -> core::ops::Range<i32> {
    let on = |r: &Row| r.iter().any(|s| s[0] < s[1]);
    match (rows.iter().position(on), rows.iter().rposition(on)) {
        (Some(a), Some(b)) => a as i32..b as i32 + 1,
        _ => 0..0,
    }
}

fn flash<'a>(job: &Job, mut before: &'a mut [Row], mut now: &'a mut [Row], glow: &mut [u8]) {
    // SAFETY: il buffer a schermo lo scrive solo questo compito, fino a `stop`, e il DMA del pannello lo legge soltanto: al
    // più legge una riga mentre cambia, ed è proprio ciò che l'attesa dietro al pannello evita. Quello pulito non lo tocca
    // nessuno. Sono interi, allineati e mappati per sempre.
    let (out, clean) = unsafe {
        (
            core::slice::from_raw_parts_mut(job.front as *mut u16, W * H),
            core::slice::from_raw_parts(job.clean as *const u16, W * H),
        )
    };
    let bolt = &job.bolt;
    before.fill(DARK);
    now.fill(DARK);
    let (mut frames, mut worst, mut waits) = (0u32, 0u64, 0u32);
    let mut scan = Scan::new(job.front);
    let h = H as i64;
    // Il giro del pannello in cui si mostra il quadro: uno solo per giro.
    let mut turn = scan.now().div_euclid(h);
    loop {
        let t0 = rt::now();
        let t = t0 - job.start;
        // Da rifare: le righe accese prima, e quelle che il quadro può accendere.
        let (old, reach) = (lit_rows(before), bolt.reach(t).clip(W, H));
        let (top, bottom) = match (old.is_empty(), reach.is_empty()) {
            (true, true) => (0, 0),
            (true, false) => (reach.y0, reach.y1),
            (false, true) => (old.start, old.end),
            (false, false) => (old.start.min(reach.y0), old.end.max(reach.y1)),
        };
        let mut y = top;
        while y < bottom {
            let end = (y + ROWS).min(bottom);
            // Una fascia si tocca dopo che il pannello l'ha letta nel giro del quadro, e se resta il tempo di finirla prima
            // che ci ripassi; se no, nel giro dopo.
            loop {
                if STATE.load(Ordering::Acquire) != RUN {
                    // A metà quadro: sopra `y` la luce è quella nuova, sotto ancora quella vecchia.
                    now[y as usize..].copy_from_slice(&before[y as usize..]);
                    return finish(job, out, clean, now, frames, worst, waits);
                }
                let at = scan.now();
                if at > (turn + 1) * h + y as i64 - GUARD {
                    turn += 1;
                }
                let ready = turn * h + end as i64;
                if at >= ready {
                    break;
                }
                waits += 1;
                // Il pannello fa circa 38 righe al millisecondo: si dorme quasi fino a lì.
                rt::park_until(rt::now() + ((ready - at) as u64 * US_PER_ROW).clamp(LOOK_US, 4_000));
            }
            bolt.paint(t, out, clean, W, y..end, before, now, glow);
            flush(out, y..end);
            y = end;
        }
        // Il quadro fatto diventa quello prima; la tabella vecchia si spegne, per le righe che il prossimo non tocca.
        core::mem::swap(&mut before, &mut now);
        now.fill(DARK);
        turn = (turn + 1).max(scan.now().div_euclid(h));
        frames += 1;
        worst = worst.max(rt::now() - t0);
    }
}

fn finish(job: &Job, out: &mut [u16], clean: &[u16], lit: &[Row], frames: u32, worst: u64, waits: u32) {
    if STATE.load(Ordering::Acquire) == STOP_CLEAN {
        let rows = lit_rows(lit);
        erase(out, clean, W, rows.clone(), lit);
        flush(out, rows);
    }
    let lived = rt::now() - job.start;
    info!("lampo: {frames} quadri in {} ms, il più caro {worst} us, {waits} attese dietro al pannello", lived / 1000);
}
