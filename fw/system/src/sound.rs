//! Il suono del sistema: un task che calcola blocchi da 5 ms con `rusty-audio` e li consegna a chi ascolta, la cassa
//! (codec ES8311 in I2S) e la trasmissione.
//!
//! Mentre suona, l'orologio è il DMA dell'I2S: un anello di 4 blocchi (`rusty_bsp::ring`) che gira da solo; si calcola
//! un blocco quando il DMA ne ha liberato uno, e la cassa non va mai né avanti né indietro rispetto al codec. Davanti al
//! DMA restano 2 blocchi scritti: 10–20 ms tra il calcolo e la cassa. Nel silenzio non si calcola e non si spedisce
//! niente (DTX): sigillare e spedire un blocco costa circa 140 us e un giro della rete (misurato), e il sistema sta zitto
//! quasi sempre. Dopo mezzo secondo di silenzio il DMA si ferma e l'amplificatore si spegne; al suono dopo ripartono,
//! con l'anello pieno di zeri davanti perché l'amplificatore si accenda senza schiocco.
//!
//! Gli altri chiedono un effetto con [`effect`]: entra in una coda corta e suona al blocco dopo. Mixer, blocco e
//! anello stanno in PSRAM (il DMA del P4 la legge; la cache si scrive dopo ogni blocco): la RAM interna è delle app,
//! tranne i 64 byte dei descrittori.

use core::cell::RefCell;
use critical_section::Mutex;
use esp_hal::{
    Blocking,
    dma::{
        DmaDescriptor,
        aligned::{DmaAlignedMut, InternalMemory},
    },
    gpio::Output,
    i2s::master::{I2sTx, I2sTxDmaTransfer},
};
use rusty_bsp::ring::{BLOCKS, Ring};
use static_cell::ConstStaticCell;
use log::{info, warn};
use rusty_audio::{Audio, BLOCK, seq::Sfx, sounds};
use rusty_bsp::{es8311, i2c::Bus};
use rusty_rt as rt;

/// Un blocco: 5 ms.
const PERIOD: u64 = BLOCK as u64 * 1_000_000 / rusty_audio::RATE as u64;
const SAMPLES: usize = 2 * BLOCK;
const BYTES: usize = SAMPLES * 2;
/// L'anello: un descrittore per blocco.
const DMA_BYTES: usize = BLOCKS * BYTES;
/// Blocchi scritti davanti a quello pre-letto dal DMA (BF0). Il blocco prima di BF0 può essere ancora in uscita: con 4
/// blocchi restano fuori BF0 e quello prima, si scrivono i 2 dopo. Dal calcolo alla cassa 10–20 ms.
const AHEAD: u64 = 2;
/// La PSRAM passa dalla cache L2, con righe da 128 byte per esp-hal: indirizzo e misura del buffer ne sono multipli.
const LINE: usize = 128;
/// Blocchi di silenzio prima di fermare il DMA e spegnere l'amplificatore: mezzo secondo.
const TAIL: u32 = 100;
const MIXER: usize = size_of::<Audio>().next_multiple_of(8);

/// La memoria in PSRAM: buffer del DMA (allineato alla riga della cache), mixer, blocco.
pub const MEMORY: usize = DMA_BYTES + MIXER + BYTES;
const _: () = assert!(DMA_BYTES % LINE == 0);

static LINKS: ConstStaticCell<InternalMemory<[DmaDescriptor; BLOCKS]>> =
    ConstStaticCell::new(InternalMemory::new([DmaDescriptor::EMPTY; BLOCKS]));

static ASKED: Mutex<RefCell<heapless::Deque<&'static Sfx, 8>>> = Mutex::new(RefCell::new(heapless::Deque::new()));

/// Suona un effetto (`rusty_audio::sounds`). Se ne arrivano troppi insieme, i più vecchi della coda cedono il posto.
pub fn effect(sfx: &'static Sfx) {
    critical_section::with(|cs| {
        let mut q = ASKED.borrow_ref_mut(cs);
        if q.is_full() {
            q.pop_front();
        }
        _ = q.push_back(sfx);
    });
}

/// I pezzi della cassa, costruiti in `main`: l'uscita I2S (MCLK 13, BCLK 12, WS 10, DOUT 9) col suo DMA,
/// l'amplificatore (GPIO11, acceso alto) e il bus I2C del codec.
pub struct Parts {
    pub tx: I2sTx<'static, Blocking>,
    pub amp: Output<'static>,
    pub bus: &'static Bus,
}

enum State {
    Idle(I2sTx<'static, Blocking>, Ring),
    Playing(I2sTxDmaTransfer<'static, Blocking, Ring>),
    Broken,
}

struct Speaker {
    state: State,
    amp: Output<'static>,
    /// Blocchi zitti scritti dall'ultimo suono.
    tail: u32,
    /// Il blocco del DMA e quelli scritti, contati da quando è partito; dove era all'ultima occhiata, e quando è
    /// cambiato o lo si è guardato.
    dma: u64,
    written: u64,
    last: usize,
    moved: u64,
    looked: u64,
    /// Appena partito, `OUT_DSCR_BF0` dice ancora il descrittore della volta prima: si aspetta di vederlo sul blocco 0 o
    /// 1 (i primi 10 ms li suona di sicuro).
    fresh: bool,
    starts: u32,
    /// Volte in cui il DMA è arrivato a un blocco non scritto (il task in ritardo), e il ritardo peggiore.
    underruns: u32,
    late: u64,
}

impl Speaker {
    fn playing(&self) -> bool {
        matches!(self.state, State::Playing(_))
    }

    /// Fa partire il DMA con l'anello pieno di zeri, e accende l'amplificatore.
    fn start(&mut self) {
        let State::Idle(tx, mut ring) = core::mem::replace(&mut self.state, State::Broken) else { return };
        for i in 0..BLOCKS {
            ring.block(i).fill(0);
        }
        self.state = match tx.write(ring) {
            Ok(t) => State::Playing(t),
            Err((e, tx, ring)) => {
                warn!("cassa: il DMA non parte ({e:?})");
                State::Idle(tx, ring)
            }
        };
        self.amp.set_high();
        let now = rt::now();
        (self.tail, self.starts, self.dma, self.written, self.last, self.moved, self.looked) = (0, self.starts + 1, 0, AHEAD, 0, now, now);
        self.fresh = true;
    }

    fn stop(&mut self) {
        self.amp.set_low();
        if let State::Playing(t) = core::mem::replace(&mut self.state, State::Broken) {
            let (tx, ring) = t.stop();
            self.state = State::Idle(tx, ring);
        }
    }

    /// Guarda dove è il DMA e lo conta. Se il task è arrivato tardi (il DMA ha passato i blocchi scritti, o non lo si
    /// guardava da più di un giro meno uno), riparte dal blocco dopo quello del DMA, e l'anello si azzera: meglio un
    /// attimo di silenzio che un pezzo ripetuto.
    fn look(&mut self) {
        let State::Playing(t) = &mut self.state else { return };
        let now = rt::now();
        if let Some(at) = t.at().filter(|&at| !self.fresh || at <= 1) {
            self.fresh = false;
            let step = ((at + BLOCKS - self.last) % BLOCKS) as u64;
            if step > 0 {
                (self.dma, self.last, self.moved) = (self.dma + step, at, now);
            }
        }
        let away = now - self.looked;
        self.looked = now;
        if self.written <= self.dma || away > (BLOCKS as u64 - 1) * PERIOD {
            self.underruns += 1;
            self.late = self.late.max(away);
            // Si azzerano i blocchi dopo BF0, non quello prima (BF1): può essere ancora in uscita.
            for i in (1..BLOCKS - 1).map(|k| (self.last + k) % BLOCKS) {
                t.block(i).fill(0);
            }
            t.done();
            self.written = self.dma + 1;
        }
    }

    /// Aspetta che ci sia un blocco da scrivere: il DMA è l'orologio.
    fn wait(&mut self) {
        loop {
            self.look();
            if !self.playing() || self.written <= self.dma + AHEAD {
                return;
            }
            // Il DMA passa al blocco dopo un blocco dopo l'ultimo passo; un po' di margine, poi si riguarda spesso.
            let due = self.moved + PERIOD + 100;
            let now = rt::now();
            rt::sleep(if due > now { due - now } else { 300 });
        }
    }

    fn push(&mut self, samples: &[i16]) {
        if let State::Playing(t) = &mut self.state {
            let block = t.block(self.written as usize % BLOCKS);
            for (o, s) in block.as_chunks_mut::<2>().0.iter_mut().zip(samples) {
                *o = s.to_le_bytes();
            }
            t.done();
            self.written += 1;
        }
    }
}

/// Divide la memoria e prepara la cassa. A parte, perché il suo spazio sulla pila non si sommi a quello del ciclo.
#[inline(never)]
fn prepare(memory: &'static mut [u8], parts: Parts) -> (Speaker, &'static mut Audio, &'static mut [i16]) {
    assert!(memory.len() >= MEMORY && memory.as_ptr().align_offset(LINE) == 0);
    let (dma, rest) = memory.split_at_mut(DMA_BYTES);
    let (audio, block) = rest.split_at_mut(MIXER);
    let ring = Ring::new(LINKS.take().get_mut().unsize(), DmaAlignedMut::new(dma).expect("memoria del DMA del suono non allineata"));
    // SAFETY: memoria tutta di questo task; comincia dopo il DMA, su un multiplo di 128, ed è lunga `MIXER`, un
    // multiplo di 8 che contiene un `Audio`; si scrive prima di leggerla.
    let audio = unsafe {
        let audio = audio.as_mut_ptr().cast::<Audio>();
        audio.write(Audio::new());
        &mut *audio
    };
    // SAFETY: allineata a 8 e lunga `SAMPLES` campioni; i byte qualunque sono campioni validi.
    let block = unsafe { core::slice::from_raw_parts_mut(block.as_mut_ptr().cast::<i16>(), SAMPLES) };

    let speaker = Speaker { state: State::Idle(parts.tx, ring), amp: parts.amp, tail: 0, dma: 0, written: 0, last: 0, moved: 0, looked: 0, fresh: false, starts: 0, underruns: 0, late: 0 };
    (speaker, audio, block)
}

#[inline(never)]
fn codec(bus: &'static Bus) {
    match rt::block_on(es8311::init(bus, || rt::sleep(1000))) {
        Ok(id) => info!("cassa: codec ES8311 pronto (identità {:02x} {:02x}), 48 kHz, DMA in PSRAM", id[0], id[1]),
        Err(e) => warn!("cassa: il codec non risponde ({e:?}), il suono va solo nella trasmissione"),
    }
}

pub fn run(memory: &'static mut [u8], parts: Parts) -> ! {
    let bus = parts.bus;
    let (mut speaker, audio, block) = prepare(memory, parts);
    // Il codec vuole MCLK acceso mentre lo si configura: il DMA gira con zeri, l'amplificatore resta spento.
    speaker.start();
    speaker.amp.set_low();
    codec(bus);
    speaker.stop();
    speaker.starts = 0;

    audio.effect(&sounds::BOOT);
    let mut next = rt::now();
    #[cfg(feature = "cast")]
    let mut casting = false;
    let (mut busy, mut worst, mut blocks, mut since) = (0u64, 0u64, 0u32, rt::now());
    // L'ultimo blocco era tutto zero e niente suona: si dorme fino al prossimo effetto.
    let mut quiet = true;
    loop {
        while let Some(sfx) = critical_section::with(|cs| ASKED.borrow_ref_mut(cs).pop_front()) {
            audio.effect(sfx);
        }
        #[cfg(feature = "cast")]
        {
            let now = rusty_net::cast::watching();
            if now && !casting {
                audio.effect(&sounds::CAST);
            }
            casting = now;
        }
        let sounding = !quiet || audio.busy();
        if sounding && !speaker.playing() {
            speaker.start();
        }
        // Il passo: il DMA mentre la cassa suona, l'orologio di sistema quando è ferma. Chi resta indietro più di
        // 50 ms riparte da adesso, invece di correre per recuperare.
        if speaker.playing() {
            speaker.wait();
            next = rt::now();
        } else {
            next += PERIOD;
            let now = rt::now();
            if now > next + 50_000 {
                next = now;
            } else if now < next {
                rt::sleep(next - now);
            }
        }
        if sounding {
            let start = rt::now();
            audio.render(block);
            let took = rt::now() - start;
            (busy, worst, blocks) = (busy + took, worst.max(took), blocks + 1);
            #[cfg(feature = "cast")]
            let was = quiet;
            // La coda del filtro che toglie la continua si spegne in circa 170 ms: poi i campioni sono zero.
            quiet = !audio.busy() && block.iter().all(|&s| s == 0);
            #[cfg(feature = "cast")]
            if !quiet {
                rusty_net::cast::send_sound(block, next, was);
            }
            speaker.push(block);
            speaker.tail = 0;
        } else if speaker.playing() {
            block.fill(0);
            speaker.push(block);
            speaker.tail += 1;
            if speaker.tail >= TAIL {
                speaker.stop();
            }
        }
        if blocks > 0 && rt::now() >= since + 10_000_000 {
            let mean = busy / blocks as u64;
            info!(
                "suono: {mean} us a blocco da 5 ms ({} per mille di un core), il più caro {worst} us; cassa partita {} volte, {} volte in ritardo (il peggiore {} us)",
                mean * 1000 / PERIOD,
                speaker.starts,
                speaker.underruns,
                speaker.late
            );
            (busy, worst, blocks, since) = (0, 0, 0, rt::now());
        }
    }
}
