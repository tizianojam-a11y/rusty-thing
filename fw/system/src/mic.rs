//! Il microfono. Il codec ES8311 manda il suo ADC su ASDOUT (registro 0x44 = 0x08: niente ritorno del DAC), che arriva
//! al P4 su DIN, GPIO 48. Il ricevitore I2S usa BCK e WS del trasmettitore (`I2S_SIG_LOOPBACK`): il microfono si sente
//! solo mentre l'uscita della cassa gira, e il task del suono la tiene accesa finché qualcuno ascolta.
//!
//! Il DMA riempie un anello di blocchi da 5 ms ([`InRing`]); il task del suono, a ogni passo, prende i blocchi nuovi e
//! ne mette un canale in una coda di due secondi in PSRAM. L'app che registra la legge con [`take`]: un solo scrittore e
//! un solo lettore, coi contatori atomici dei campioni scritti e letti da sempre. Si ascolta solo quando un'app lo chiede
//! ([`want`]), e quando l'app si chiude il microfono si spegne. Con le cuffie USB che ascoltano, la coda la riempie il
//! loro microfono ([`Mic::put`]) e questo tace.

use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

use esp_hal::{
    Blocking,
    dma::{
        DmaDescriptor,
        aligned::{DmaAlignedMut, InternalMemory},
    },
    i2s::master::{I2sRx, I2sRxDmaTransfer},
};
use log::warn;
use rusty_audio::{BLOCK, RATE};
use rusty_bsp::ring::{IN_BLOCKS, InRing};
use rusty_rt as rt;
use static_cell::ConstStaticCell;

/// Byte di un blocco: `BLOCK` coppie da due campioni a 16 bit.
const BLOCK_BYTES: usize = BLOCK * 4;
const RING_BYTES: usize = IN_BLOCKS * BLOCK_BYTES;
/// La coda per l'app: due secondi.
const HEARD: usize = 2 * RATE as usize;
/// La memoria in PSRAM: l'anello del DMA (multiplo della riga della cache) e la coda.
pub const MEMORY: usize = RING_BYTES + HEARD * 2;
const _: () = assert!(BLOCK_BYTES % 64 == 0 && RING_BYTES % 128 == 0);

static LINKS: ConstStaticCell<InternalMemory<[DmaDescriptor; IN_BLOCKS]>> = ConstStaticCell::new(InternalMemory::new([DmaDescriptor::EMPTY; IN_BLOCKS]));

static WANTED: AtomicBool = AtomicBool::new(false);
static STORE: AtomicPtr<i16> = AtomicPtr::new(core::ptr::null_mut());
/// Campioni messi nella coda e presi, da sempre (girano dopo 24 ore: conta solo la differenza).
static HEAD: AtomicU32 = AtomicU32::new(0);
static TAIL: AtomicU32 = AtomicU32::new(0);
/// Il picco dell'ultimo blocco, per l'indicatore del livello.
static LEVEL: AtomicU32 = AtomicU32::new(0);
/// Campioni persi perché l'app non li prendeva: le si danno altrettanti zeri prima dei veri, e il suono resta lungo quanto il
/// tempo passato. Altrimenti si accorcia, e un video va fuori tempo (misurato: 1 s su 11,6 sparito senza dirlo).
static OWED: AtomicU32 = AtomicU32::new(0);
/// Al più si recuperano dieci secondi di zeri.
const OWED_MOST: u32 = 10 * RATE;

/// Un'app chiede di ascoltare, o smette. Accendendo, la coda si svuota: si sente da adesso.
pub fn want(on: bool) {
    if on {
        TAIL.store(HEAD.load(Ordering::Acquire), Ordering::Release);
        OWED.store(0, Ordering::Release);
    }
    WANTED.store(on, Ordering::Release);
}

pub fn wanted() -> bool {
    WANTED.load(Ordering::Acquire)
}

/// Il picco dell'ultimo blocco, da 0 a 32767.
pub fn level() -> u32 {
    LEVEL.load(Ordering::Relaxed)
}

/// Copia in `out` i campioni arrivati (mono, 48 kHz) e dice quanti, e quanti se ne sono persi perché nessuno li prendeva
/// da più di due secondi. Al posto dei persi arrivano zeri, tanti quanti: il tempo del suono resta quello vero.
pub fn take(out: &mut [i16]) -> (usize, u32) {
    let store = STORE.load(Ordering::Acquire);
    if store.is_null() {
        return (0, 0);
    }
    let head = HEAD.load(Ordering::Acquire);
    let mut tail = TAIL.load(Ordering::Acquire);
    let mut lost = 0;
    if head.wrapping_sub(tail) as usize > HEARD {
        lost = head.wrapping_sub(tail) - HEARD as u32;
        tail = head.wrapping_sub(HEARD as u32);
        TAIL.store(tail, Ordering::Release);
        let owed = OWED.load(Ordering::Acquire);
        OWED.store(owed.saturating_add(lost).min(OWED_MOST), Ordering::Release);
    }
    let owed = OWED.load(Ordering::Acquire);
    if owed > 0 {
        let z = (owed as usize).min(out.len());
        out[..z].fill(0);
        OWED.store(owed - z as u32, Ordering::Release);
        return (z, lost);
    }
    let n = (head.wrapping_sub(tail) as usize).min(out.len());
    for (k, o) in out[..n].iter_mut().enumerate() {
        // SAFETY: `STORE` punta a `HEARD` campioni che vivono per sempre; l'indice è preso modulo `HEARD`. Lo scrittore
        // scrive solo oltre `head`, che qui non si legge (la coda tiene al più `HEARD` campioni).
        *o = unsafe { store.add(tail.wrapping_add(k as u32) as usize % HEARD).read_volatile() };
    }
    TAIL.store(tail.wrapping_add(n as u32), Ordering::Release);
    (n, lost)
}

enum State {
    Idle(I2sRx<'static, Blocking>, InRing),
    On(I2sRxDmaTransfer<'static, Blocking, InRing>),
    Broken,
}

pub struct Mic {
    state: State,
    /// Il prossimo blocco da prendere; `None` appena acceso, finché il DMA non ne chiude uno.
    next: Option<usize>,
    looked: u64,
    store: *mut i16,
    /// Per il registro: blocchi presi e persi, picco e somma dei quadrati per canale.
    pub blocks: u32,
    pub lost: u32,
    pub peak: [i32; 2],
    pub energy: [u64; 2],
}

// SAFETY: `store` è memoria di questo modulo, scritta solo dal task del suono che possiede il `Mic`.
unsafe impl Send for Mic {}

/// Il canale del microfono nelle coppie che arrivano: il sinistro (lo slot che il codec riempie col suo ADC mono).
const CHANNEL: usize = 0;

impl Mic {
    /// `memory` lunga [`MEMORY`] e allineata alla riga della cache.
    pub fn new(rx: I2sRx<'static, Blocking>, memory: &'static mut [u8]) -> Self {
        let (ring, store) = memory.split_at_mut(RING_BYTES);
        let ring = InRing::new(LINKS.take().get_mut().unsize(), DmaAlignedMut::new(ring).expect("anello del microfono non allineato"));
        let store = store.as_mut_ptr().cast::<i16>();
        STORE.store(store, Ordering::Release);
        Mic { state: State::Idle(rx, ring), next: None, looked: 0, store, blocks: 0, lost: 0, peak: [0; 2], energy: [0; 2] }
    }

    pub fn on(&self) -> bool {
        matches!(self.state, State::On(_))
    }

    /// Fa partire il DMA. Va chiamata con l'uscita della cassa accesa: i clock sono suoi.
    pub fn start(&mut self) {
        let State::Idle(rx, ring) = core::mem::replace(&mut self.state, State::Broken) else { return };
        // Una fine ogni blocco. Per il manuale `RX_EOF_NUM` conta parole di `RX_BITS_MOD + 1` = 16 bit, e un blocco
        // sarebbe `2 * BLOCK`; misurato sulla scheda, con quel numero arrivavano 400 fini al secondo, e mezzo blocco di
        // memoria vecchia in ognuno: il registro conta il doppio. Con `4 * BLOCK`, 200 al secondo e blocchi pieni.
        self.state = match rx.read_with_eof(ring, 4 * BLOCK) {
            Ok(t) => State::On(t),
            Err((e, rx, ring)) => {
                warn!("microfono: il DMA non parte ({e:?})");
                State::Idle(rx, ring)
            }
        };
        (self.next, self.looked) = (None, rt::now());
    }

    pub fn stop(&mut self) {
        if let State::On(t) = core::mem::replace(&mut self.state, State::Broken) {
            let (rx, ring) = t.stop();
            self.state = State::Idle(rx, ring);
        }
        LEVEL.store(0, Ordering::Relaxed);
    }

    /// Prende i blocchi chiusi dal DMA dall'ultima volta. Se non lo si guardava da quasi un giro dell'anello, i blocchi
    /// di mezzo sono già sovrascritti: si contano persi e si riparte dall'ultimo.
    pub fn hear(&mut self) {
        let State::On(t) = &mut self.state else { return };
        let Some(last) = t.last() else { return };
        let now = rt::now();
        let away = now - core::mem::replace(&mut self.looked, now);
        let after = (last + 1) % IN_BLOCKS;
        let mut next = match self.next {
            Some(n) if away < (IN_BLOCKS as u64 - 2) * 5_000 => n,
            Some(n) => {
                // I blocchi già sovrascritti diventano silenzio: chi registra non deve trovarsi il suono più corto.
                let gone = ((after + IN_BLOCKS - n) % IN_BLOCKS) as u32;
                self.lost += gone;
                let mut head = HEAD.load(Ordering::Relaxed);
                for _ in 0..(gone as usize * BLOCK).min(HEARD) {
                    // SAFETY: come sotto: `store` punta a `HEARD` campioni di questo modulo, indice modulo `HEARD`.
                    unsafe { self.store.add(head as usize % HEARD).write_volatile(0) };
                    head = head.wrapping_add(1);
                }
                HEAD.store(head, Ordering::Release);
                after
            }
            None => after,
        };
        while next != after {
            let block = t.block(next);
            let mut head = HEAD.load(Ordering::Relaxed);
            let mut peak = 0;
            for pair in block.as_chunks::<4>().0 {
                let s = [i16::from_le_bytes([pair[0], pair[1]]), i16::from_le_bytes([pair[2], pair[3]])];
                for c in 0..2 {
                    let a = (s[c] as i32).abs();
                    self.peak[c] = self.peak[c].max(a);
                    self.energy[c] += (a * a) as u64;
                }
                peak = peak.max((s[CHANNEL] as i32).unsigned_abs());
                // SAFETY: `store` punta a `HEARD` campioni di questo modulo; l'indice è preso modulo `HEARD`.
                unsafe { self.store.add(head as usize % HEARD).write_volatile(s[CHANNEL]) };
                head = head.wrapping_add(1);
            }
            HEAD.store(head, Ordering::Release);
            LEVEL.store(peak, Ordering::Relaxed);
            self.blocks += 1;
            next = (next + 1) % IN_BLOCKS;
        }
        self.next = Some(next);
    }

    /// Campioni già mono (il microfono delle cuffie, passato dal task del suono) nella coda per l'app.
    #[cfg(feature = "cuffie")]
    pub fn put(&mut self, samples: &[i16]) {
        let mut head = HEAD.load(Ordering::Relaxed);
        let mut peak = 0;
        for &s in samples {
            peak = peak.max((s as i32).unsigned_abs());
            // SAFETY: come in `hear`: `store` punta a `HEARD` campioni di questo modulo, indice modulo `HEARD`.
            unsafe { self.store.add(head as usize % HEARD).write_volatile(s) };
            head = head.wrapping_add(1);
        }
        HEAD.store(head, Ordering::Release);
        if !samples.is_empty() {
            LEVEL.store(peak, Ordering::Relaxed);
        }
    }

    /// I numeri per il registro, poi da capo.
    pub fn report(&mut self) -> (u32, u32, [i32; 2], [u32; 2]) {
        let frames = (self.blocks as u64 * BLOCK as u64).max(1);
        let rms = self.energy.map(|e| isqrt(e / frames));
        let out = (self.blocks, self.lost, self.peak, rms);
        (self.blocks, self.lost, self.peak, self.energy) = (0, 0, [0; 2], [0; 2]);
        out
    }

    /// I primi campioni dell'ultimo blocco preso, grezzi: per guardarli nel registro.
    pub fn raw(&mut self) -> [[i16; 2]; 6] {
        let State::On(t) = &mut self.state else { return [[0; 2]; 6] };
        let i = (self.next.unwrap_or(0) + IN_BLOCKS - 1) % IN_BLOCKS;
        let block = t.block(i);
        core::array::from_fn(|k| [i16::from_le_bytes([block[4 * k], block[4 * k + 1]]), i16::from_le_bytes([block[4 * k + 2], block[4 * k + 3]])])
    }
}

/// La radice intera, per il livello medio.
fn isqrt(x: u64) -> u32 {
    if x < 2 {
        return x as u32;
    }
    // Newton sugli interi: parte da sopra e scende finché non si ferma.
    let mut r = x;
    let mut next = (r + x / r) / 2;
    while next < r {
        r = next;
        next = (r + x / r) / 2;
    }
    r as u32
}
