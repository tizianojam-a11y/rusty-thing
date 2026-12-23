//! Il suono del sistema: un task che calcola blocchi da 5 ms con `rusty-audio` e li consegna a chi ascolta, la cassa
//! (codec ES8311 in I2S) e la trasmissione.
//!
//! Mentre suona, l'orologio è il DMA dell'I2S: un anello di 4 blocchi (`rusty_bsp::ring`) che gira da solo; si calcola
//! un blocco quando il DMA ne ha liberato uno, e la cassa non va mai né avanti né indietro rispetto al codec. Davanti al
//! DMA restano 2 blocchi scritti: 12,7 ms tra il calcolo e il codec (misurati con `cassa-test`). Nel silenzio non si
//! calcola e non si spedisce niente (DTX): sigillare e spedire un blocco costa circa 140 us e un giro della rete (misurato), e il sistema sta zitto
//! quasi sempre. Dopo mezzo secondo di silenzio il DMA si ferma e l'amplificatore si spegne; al suono dopo ripartono,
//! con l'anello pieno di zeri davanti perché l'amplificatore si accenda senza schiocco.
//!
//! Gli altri chiedono un effetto con [`effect`]: entra in una coda corta e suona al blocco dopo. Le app hanno i loro
//! suoni in una banca (`rusty_audio::bank`), che consegnano una volta con [`load`] e poi chiamano per numero ([`ask`]):
//! il sintetizzatore è questo, e i suoni dell'app vanno alla cassa e alla trasmissione insieme a quelli del sistema.
//! Quando l'app si chiude, [`leave`] li lascia andare. Mixer, blocco, eco, banca e anello stanno in PSRAM (il DMA del
//! P4 la legge; la cache si scrive dopo ogni blocco): la RAM interna è delle app, tranne i 64 byte dei descrittori.

use core::{
    cell::RefCell,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
};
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
use rusty_audio::{Audio, BLOCK, ECHO, Play, bank::Bank, seq::Sfx, sounds};
use rusty_bsp::{es8311, i2c::Bus};

use crate::mic::Mic;
use rusty_rt as rt;

/// Un blocco: 5 ms.
const PERIOD: u64 = BLOCK as u64 * 1_000_000 / rusty_audio::RATE as u64;
const SAMPLES: usize = 2 * BLOCK;
const BYTES: usize = SAMPLES * 2;
/// L'anello: un descrittore per blocco.
const DMA_BYTES: usize = BLOCKS * BYTES;
/// Blocchi scritti davanti a quello pre-letto dal DMA (BF0). Il blocco prima di BF0 può essere ancora in uscita: con 4
/// blocchi restano fuori BF0 e quello prima, si scrivono i 2 dopo. Dal calcolo al codec 12,7 ms, misurati con `cassa-test`.
const AHEAD: u64 = 2;
/// La PSRAM passa dalla cache L2, con righe da 128 byte per esp-hal: indirizzo e misura del buffer ne sono multipli.
const LINE: usize = 128;
/// Blocchi di silenzio prima di fermare il DMA e spegnere l'amplificatore: mezzo secondo.
const TAIL: u32 = 100;
const MIXER: usize = size_of::<Audio>().next_multiple_of(8);

/// L'eco: mezzo secondo stereo a 16 bit.
const ECHO_BYTES: usize = ECHO * 4;
/// La memoria in PSRAM: buffer del DMA (allineato alla riga della cache), mixer, blocco, eco, banca delle app.
pub const MEMORY: usize = DMA_BYTES + crate::mic::MEMORY + crate::tape::MEMORY + MIXER + BYTES + ECHO_BYTES + Bank::BYTES.next_multiple_of(8);
const _: () = assert!(DMA_BYTES % LINE == 0);

static LINKS: ConstStaticCell<InternalMemory<[DmaDescriptor; BLOCKS]>> =
    ConstStaticCell::new(InternalMemory::new([DmaDescriptor::EMPTY; BLOCKS]));

/// Ciò che si chiede al suono.
#[derive(Clone, Copy)]
pub enum Ask {
    /// Un effetto del sistema.
    System(&'static Sfx),
    /// Un effetto della banca dell'app, e come.
    Effect(u32, Play),
    /// Un suono del sistema chiesto da un'app, per numero (`rusty_audio::sounds::Cue`), e come.
    Cue(u32, Play),
    /// Un brano della banca, in giro; `None` ferma quello dell'app.
    Music(Option<u32>),
    /// Un brano della banca, una volta.
    Jingle(u32),
    Intensity(u8),
    /// L'app si è chiusa: i suoi suoni vanno col loro rilascio.
    Leave,
}

static ASKED: Mutex<RefCell<heapless::Deque<Ask, 16>>> = Mutex::new(RefCell::new(heapless::Deque::new()));

/// Suona un effetto (`rusty_audio::sounds`), se i suoni del sistema sono accesi (pagina Suono). Se ne arrivano troppi
/// insieme, i più vecchi della coda cedono il posto.
pub fn effect(sfx: &'static Sfx) {
    if crate::volume::clicks() {
        ask(Ask::System(sfx));
    }
}

/// Chiede qualcosa al suono, al prossimo blocco. Se la coda è piena il più vecchio cede il posto.
pub fn ask(what: Ask) {
    critical_section::with(|cs| {
        let mut q = ASKED.borrow_ref_mut(cs);
        if q.is_full() {
            q.pop_front();
        }
        _ = q.push_back(what);
    });
}

/// I suoni dell'interfaccia del sistema: i tocchi che rusty-ui ha contato ([`rusty_ui::clicks`]), e la rete o il gamepad
/// che si collegano o si staccano. Il primo sguardo, e quello dopo un'app, prende le misure e tace: suona solo un cambio
/// visto qui.
#[derive(Default)]
pub struct Ear {
    clicks: (u32, u32, u32),
    online: Option<bool>,
    pad: Option<bool>,
    failed: bool,
}

impl Ear {
    pub fn hear(&mut self, online: bool, failed: bool, pad: bool) {
        let now = rusty_ui::clicks::counts();
        let (taps, toggles, keys) = (now.0.wrapping_sub(self.clicks.0), now.1.wrapping_sub(self.clicks.1), now.2.wrapping_sub(self.clicks.2));
        self.clicks = now;
        if toggles > 0 {
            effect(&sounds::TOGGLE);
        } else if taps > 0 {
            effect(&sounds::TAP);
        }
        if keys > 0 {
            effect(&sounds::KEY);
        }
        for (was, is, on, off) in [(&mut self.online, online, &sounds::CONNECT, &sounds::DISCONNECT), (&mut self.pad, pad, &sounds::CONNECT, &sounds::DISCONNECT)] {
            match was.replace(is) {
                Some(false) if is => effect(on),
                Some(true) if !is => effect(off),
                _ => {}
            }
        }
        if failed && !core::mem::replace(&mut self.failed, failed) {
            effect(&sounds::ERROR);
        }
        self.failed = failed;
    }

    /// Torna da un'app: ciò che è cambiato intanto non suona adesso.
    pub fn forget(&mut self) {
        (self.online, self.pad) = (None, None);
        self.clicks = rusty_ui::clicks::counts();
    }
}

/// L'app si è chiusa.
pub fn leave() {
    ask(Ask::Leave);
}

/// La banca delle app, preparata dal task del suono.
static BANK: critical_section::Mutex<core::cell::Cell<Option<&'static Bank>>> = critical_section::Mutex::new(core::cell::Cell::new(None));
/// Il passaggio della banca fra chi la carica e il task del suono: [`FREE`], poi [`WANTED`] (chi carica aspetta), poi
/// [`HANDED`] (il task ha dimenticato tutto ciò che ne veniva, e non la tocca finché non torna [`FREE`]).
static LOADING: AtomicU8 = AtomicU8::new(FREE);
const FREE: u8 = 0;
const WANTED: u8 = 1;
const HANDED: u8 = 2;

/// La banca dei suoni dell'app, al posto di quella di prima: quanti effetti e brani ha. Aspetta che il task del suono
/// abbia lasciato quella vecchia, al più un blocco o due.
pub fn load(bytes: &[u8]) -> Result<(usize, usize), rusty_audio::bank::Bad> {
    let bank = critical_section::with(|cs| BANK.borrow(cs).get()).ok_or(rusty_audio::bank::Bad::Full)?;
    if LOADING.compare_exchange(FREE, WANTED, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err(rusty_audio::bank::Bad::Full);
    }
    let until = rt::now() + 100_000;
    while LOADING.load(Ordering::Acquire) != HANDED {
        if rt::now() > until {
            // Il task del suono non risponde: si lascia com'era.
            if LOADING.compare_exchange(WANTED, FREE, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                return Err(rusty_audio::bank::Bad::Full);
            }
        }
        rt::sleep(500);
    }
    // SAFETY: il task del suono ha dimenticato tutto ciò che veniva dalla banca (`Audio::forget`) e non la tocca finché
    // `LOADING` non torna libero; nessun altro carica, per il passaggio qui sopra.
    let got = unsafe { bank.load(bytes) };
    LOADING.store(FREE, Ordering::Release);
    got
}

/// I pezzi della cassa, costruiti in `main`: l'uscita I2S (MCLK 13, BCLK 12, WS 10, DOUT 9) col suo DMA,
/// l'amplificatore (GPIO11, acceso alto) e il bus I2C del codec.
pub struct Parts {
    pub tx: I2sTx<'static, Blocking>,
    pub amp: Output<'static>,
    pub bus: &'static Bus,
    /// L'ingresso dal codec (DIN, GPIO48): il microfono ([`crate::mic`]).
    pub rx: esp_hal::i2s::master::I2sRx<'static, Blocking>,
    /// Con `cassa-test` l'ingresso serve prima alla prova della cassa senza cassa: questa è la sua memoria.
    #[cfg(feature = "cassa-test")]
    pub loop_memory: &'static mut [u8],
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
        if !phones() {
            self.amp.set_high();
        }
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

    /// Il DAC dell'ES8311 è mono e prende solo il canale sinistro (foglio dati, registro 0x09; User Guide 11.1): alla
    /// cassa va la media dei due, in tutti e due i canali. Un suono spostato a destra non si perde, uno al centro resta
    /// a 0,707 (il panorama è a potenza costante). La trasmissione riceve lo stereo, prima di qui.
    fn push(&mut self, samples: &[i16]) {
        if let State::Playing(t) = &mut self.state {
            let block = t.block(self.written as usize % BLOCKS);
            for (o, s) in block.as_chunks_mut::<4>().0.iter_mut().zip(samples.as_chunks::<2>().0) {
                let m = mono(s[0], s[1]).to_le_bytes();
                *o = [m[0], m[1], m[0], m[1]];
            }
            t.done();
            self.written += 1;
        }
    }
}

/// La media di sinistro e destro, senza mai saturare.
/// Le cuffie USB suonano: la cassa tace.
fn phones() -> bool {
    #[cfg(feature = "cuffie")]
    return crate::cuffie::on();
    #[cfg(not(feature = "cuffie"))]
    false
}

/// Il microfono delle cuffie USB sta ascoltando al posto di quello del tablet.
fn phones_hearing() -> bool {
    #[cfg(feature = "cuffie")]
    return crate::cuffie::hearing();
    #[cfg(not(feature = "cuffie"))]
    false
}

fn mono(left: i16, right: i16) -> i16 {
    ((left as i32 + right as i32) >> 1) as i16
}

/// Divide la memoria e prepara la cassa. A parte, perché il suo spazio sulla pila non si sommi a quello del ciclo.
#[inline(never)]
fn prepare(memory: &'static mut [u8], tx: I2sTx<'static, Blocking>, amp: Output<'static>) -> (Speaker, &'static mut Audio, &'static mut [i16], &'static Bank, &'static mut [u8]) {
    assert!(memory.len() >= MEMORY && memory.as_ptr().align_offset(LINE) == 0);
    let (dma, rest) = memory.split_at_mut(DMA_BYTES);
    // Dopo il DMA dell'uscita, multiplo della riga: anche l'anello del microfono comincia su una riga.
    let (mic, rest) = rest.split_at_mut(crate::mic::MEMORY);
    let (tape, rest) = rest.split_at_mut(crate::tape::MEMORY);
    crate::tape::give(tape);
    let (audio, rest) = rest.split_at_mut(MIXER);
    let (block, rest) = rest.split_at_mut(BYTES);
    let (echo, bank) = rest.split_at_mut(ECHO_BYTES);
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
    // SAFETY: allineata a 8 (dopo il blocco, multiplo di 8) e lunga `ECHO` coppie; i byte qualunque sono campioni validi.
    audio.give_echo(unsafe { core::slice::from_raw_parts_mut(echo.as_mut_ptr().cast::<[i16; 2]>(), ECHO) });
    static HOME: static_cell::StaticCell<Bank> = static_cell::StaticCell::new();
    let bank: &'static Bank = HOME.init(Bank::new(bank).expect("memoria della banca dei suoni"));
    critical_section::with(|cs| BANK.borrow(cs).set(Some(bank)));

    let speaker = Speaker { state: State::Idle(tx, ring), amp, tail: 0, dma: 0, written: 0, last: 0, moved: 0, looked: 0, fresh: false, starts: 0, underruns: 0, late: 0 };
    (speaker, audio, block, bank, mic)
}

#[inline(never)]
fn codec(bus: &'static Bus) -> bool {
    match rt::block_on(es8311::init(bus, || rt::sleep(1000))) {
        Ok(id) => {
            info!("cassa: codec ES8311 pronto (identità {:02x} {:02x}), 48 kHz, DMA in PSRAM", id[0], id[1]);
            true
        }
        Err(e) => {
            warn!("cassa: il codec non risponde ({e:?}), il suono va solo nella trasmissione");
            false
        }
    }
}

/// Rilegge i registri del codec dopo l'avvio. A parte da [`codec`]: le due pile non si sommano.
#[inline(never)]
fn check(bus: &'static Bus) {
    match rt::block_on(es8311::check(bus)) {
        Ok((good, None)) => info!("cassa: {good} registri riletti, tutti giusti"),
        Ok((good, Some((reg, got)))) => {
            warn!("cassa: {good} registri su {} giusti; {reg:#04x} vale {got:#04x}", es8311::CHECK.len())
        }
        Err(e) => warn!("cassa: rilettura dei registri fallita ({e:?})"),
    }
}

/// Prova della cassa senza cassa: il codec rimanda su ASDOUT quello che riceve (User Guide 10.4), il P4 lo registra da
/// DIN in un colpo solo (128 KB in PSRAM, 0,68 s: il flusso di esp-hal in ricezione ha la stessa corsa sulle righe dei
/// descrittori trovata in trasmissione, e consegnava fuori ordine) e lo confronta campione per campione col mix atteso.
/// La posizione del primo campione nella registrazione dà il ritardo vero dall'anello al codec. I campioni sono fatti
/// perché il mix `m` sia dispari e mai zero, e sinistro e destro valgano `m + d` e `m - d` con `d` mai zero: senza il
/// mix il codec riceverebbe `m + d`, e la prova lo direbbe.
#[cfg(feature = "cassa-test")]
#[inline(never)]
fn loopback(speaker: &mut Speaker, block: &mut [i16], rx: esp_hal::i2s::master::I2sRx<'static, Blocking>, memory: &'static mut [u8]) -> esp_hal::i2s::master::I2sRx<'static, Blocking> {
    use esp_hal::dma::{BurstSize, DmaRxBuf};
    // 64 blocchi (0,32 s): stanno tutti nella registrazione anche coi descrittori riempiti a metà.
    const SENT: usize = 64;
    static RX_LINKS: ConstStaticCell<InternalMemory<[DmaDescriptor; 48]>> = ConstStaticCell::new(InternalMemory::new([DmaDescriptor::EMPTY; 48]));
    fn mixed(k: usize) -> (i16, i16) {
        let h = (k as u32).wrapping_mul(2_654_435_761);
        let m = ((h >> 16) as i32 % 16_000) | 1;
        let d = (((h >> 3) & 0x1fff) as i32 - 4096) | 1;
        ((m + d) as i16, m as i16)
    }
    let memory = DmaAlignedMut::new(memory).expect("memoria della prova non allineata");
    let buf = match DmaRxBuf::new_with_min_burst(RX_LINKS.take().get_mut().unsize(), memory, BurstSize::Size64) {
        Ok(b) => b,
        Err(e) => {
            warn!("cassa: prova, buffer di ricezione: {e:?}");
            return rx;
        }
    };
    let transfer = match rx.read(buf) {
        Ok(t) => t,
        Err((_, rx, _)) => {
            warn!("cassa: prova, il DMA in ricezione non parte");
            return rx;
        }
    };
    let began = rt::now();
    let mut sent_at = 0;
    let mut b = 0;
    while !transfer.is_done() {
        speaker.wait();
        for (i, pair) in block.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (plus, m) = mixed(b * BLOCK + i);
            *pair = if b < SENT { [plus, (2 * m as i32 - plus as i32) as i16] } else { [0, 0] };
        }
        if b == 0 {
            sent_at = rt::now();
        }
        speaker.push(block);
        b += 1;
    }
    let (result, rx, buf) = transfer.wait();
    let (links, memory) = buf.split();
    memory.invalidate();
    links.invalidate();
    // L'I2S non riempie sempre un descrittore (lo dice esp-hal per `read`; misurato: il secondo ne aveva 62 byte su
    // 4032): il flusso si ricompone dalla parte scritta di ognuno.
    let memory = memory.into_inner();
    let base = memory.as_ptr() as usize;
    let mut end = 0;
    for d in links.iter().take_while(|d| d.size() > 0 && !d.buffer.is_null()) {
        let start = d.buffer as usize - base;
        memory.copy_within(start..start + d.len(), end);
        end += d.len();
    }
    let frames = memory[..end].as_chunks::<4>().0;
    let at = |i: usize| (i16::from_le_bytes([frames[i][0], frames[i][1]]), i16::from_le_bytes([frames[i][2], frames[i][3]]));
    let first = (0..frames.len() - 1).find(|&i| at(i) == (mixed(0).1, mixed(0).1) && at(i + 1) == (mixed(1).1, mixed(1).1));
    let Some(first) = first else {
        let raw: [(i16, i16); 6] = core::array::from_fn(|i| at(frames.iter().position(|f| *f != [0; 4]).unwrap_or(0) + i));
        warn!("cassa: prova ad anello, il primo campione non torna ({result:?}); i primi non nulli {raw:?}");
        return rx;
    };
    let (mut good, mut bad) = (0, [(0usize, (0i16, 0i16), 0i16); 10]);
    let mut bads = 0;
    for k in 0..(SENT * BLOCK).min(frames.len() - first) {
        let want = mixed(k).1;
        if at(first + k) == (want, want) {
            good += 1;
        } else {
            if bads < bad.len() {
                bad[bads] = (k, at(first + k), want);
            }
            bads += 1;
        }
    }
    let first_bad = &bad[..bads.min(bad.len())];
    info!("cassa: prova, esito {result:?}, primo campione al quadro {first} (byte {})", first * 4);
    let back = began + first as u64 * 1_000_000 / rusty_audio::RATE as u64;
    info!(
        "cassa: prova ad anello, {good} campioni giusti su {}; dal calcolo al codec {} us; {bads} sbagliati, i primi {first_bad:?}",
        SENT * BLOCK,
        back.saturating_sub(sent_at)
    );
    rx
}

/// Il ritorno dei dati su ASDOUT, acceso o spento. A parte da [`loopback`]: le due pile non si sommano.
#[cfg(feature = "cassa-test")]
#[inline(never)]
fn feedback(bus: &'static Bus, on: bool) -> bool {
    rt::block_on(es8311::feedback(bus, on)).inspect_err(|e| warn!("cassa: prova, il codec non risponde ({e:?})")).is_ok()
}

/// Fa ciò che è stato chiesto. La banca si guarda solo quando nessuno la sta caricando. A parte da `run`, che ha la
/// pila stretta.
#[inline(never)]
fn hear(audio: &mut Audio, bank: &Bank, what: Ask) {
    let free = LOADING.load(Ordering::Acquire) == FREE;
    match what {
        Ask::System(sfx) => audio.effect(sfx),
        Ask::Cue(i, play) => {
            if let Some((_, sfx)) = sounds::ALL.get(i as usize) {
                audio.effect_with(sfx, play);
            }
        }
        Ask::Effect(i, play) if free => {
            if let Some(sfx) = bank.effect(i as usize) {
                audio.effect_with(sfx, play);
            }
        }
        Ask::Music(Some(i)) if free => {
            if let Some(song) = bank.song(i as usize) {
                audio.play(song);
            }
        }
        Ask::Jingle(i) if free => {
            if let Some(song) = bank.song(i as usize) {
                audio.jingle(song);
            }
        }
        Ask::Music(None) => {
            if audio.song().is_some_and(|s| bank.span().contains(&(s as *const _ as usize))) {
                audio.stop();
            }
        }
        Ask::Intensity(level) => audio.intensity(level),
        Ask::Leave => {
            audio.quiet(&bank.span());
            audio.intensity(0);
            crate::mic::want(false);
            crate::tape::stop();
        }
        _ => {}
    }
}

pub fn run(memory: &'static mut [u8], parts: Parts) -> ! {
    let (speaker, audio, block, bank, mic) = boot(memory, parts);
    serve(speaker, audio, block, bank, mic)
}

/// Il codec è configurato: da adesso le regolazioni della pagina Suono si possono scrivere ([`crate::volume::apply`]).
static READY: AtomicBool = AtomicBool::new(false);

pub fn codec_ready() -> bool {
    READY.load(Ordering::Acquire)
}

/// Prepara memoria e codec. A parte dal giro, così le loro cornici non si sommano.
#[inline(never)]
fn boot(memory: &'static mut [u8], parts: Parts) -> (Speaker, &'static mut Audio, &'static mut [i16], &'static Bank, Mic) {
    #[cfg(feature = "cassa-test")]
    let Parts { tx, amp, bus, rx, loop_memory } = parts;
    #[cfg(not(feature = "cassa-test"))]
    let Parts { tx, amp, bus, rx } = parts;
    let (mut speaker, audio, block, bank, mic_memory) = prepare(memory, tx, amp);
    // Il codec vuole MCLK acceso mentre lo si configura: il DMA gira con zeri, l'amplificatore resta spento.
    speaker.start();
    speaker.amp.set_low();
    if codec(bus) {
        check(bus);
        READY.store(true, Ordering::Release);
    }
    #[cfg(feature = "cassa-test")]
    let rx = if feedback(bus, true) {
        let rx = loopback(&mut speaker, block, rx, loop_memory);
        feedback(bus, false);
        rx
    } else {
        rx
    };
    speaker.stop();
    speaker.starts = 0;
    (speaker, audio, block, bank, Mic::new(rx, mic_memory))
}

#[inline(never)]
fn serve(mut speaker: Speaker, audio: &'static mut Audio, block: &'static mut [i16], bank: &'static Bank, mut mic: Mic) -> ! {
    audio.effect(&sounds::BOOT);
    #[cfg(feature = "mic-test")]
    let test_until = {
        crate::mic::want(true);
        rt::now() + 12_000_000
    };
    let mut heard_at = rt::now();
    let mut next = rt::now();
    #[cfg(feature = "cast")]
    let mut casting = false;
    let (mut busy, mut worst, mut blocks, mut since) = (0u64, 0u64, 0u32, rt::now());
    // L'ultimo blocco era tutto zero e niente suona: si dorme fino al prossimo effetto.
    let mut quiet = true;
    let mut phoned = false;
    loop {
        if LOADING.load(Ordering::Acquire) == WANTED {
            // Chi carica una banca nuova: niente di quella vecchia resta nel mixer, e le richieste per lei si buttano.
            audio.forget(&bank.span());
            critical_section::with(|cs| ASKED.borrow_ref_mut(cs).retain(|a| matches!(a, Ask::System(_) | Ask::Cue(..))));
            LOADING.store(HANDED, Ordering::Release);
        }
        while let Some(what) = critical_section::with(|cs| ASKED.borrow_ref_mut(cs).pop_front()) {
            hear(audio, bank, what);
        }
        #[cfg(feature = "cast")]
        {
            let now = rusty_net::cast::watching();
            if now && !casting && crate::volume::clicks() {
                audio.effect(&sounds::CAST);
            }
            casting = now;
        }
        #[cfg(feature = "mic-test")]
        if test_until <= rt::now() && crate::mic::wanted() {
            crate::mic::want(false);
        }
        // Il microfono ha i clock dell'uscita: mentre qualcuno ascolta, la cassa gira (coi suoi zeri, se tace). Se
        // ascoltano le cuffie, il microfono del tablet resta spento.
        let listening = crate::mic::wanted() && !phones_hearing();
        let sounding = !quiet || audio.busy() || crate::tape::left() > 0;
        if (sounding || listening) && !speaker.playing() {
            speaker.start();
            if !sounding {
                speaker.amp.set_low();
            }
        }
        // Le cuffie arrivano o se ne vanno mentre la cassa gira: l'amplificatore le segue.
        if phones() != phoned {
            phoned = !phoned;
            if speaker.playing() {
                if phoned {
                    speaker.amp.set_low();
                } else if sounding {
                    speaker.amp.set_high();
                }
            }
        }
        if listening && !mic.on() && speaker.playing() {
            mic.start();
        } else if !listening && mic.on() {
            mic.stop();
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
            crate::tape::mix(block);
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
            #[cfg(feature = "cuffie")]
            crate::cuffie::give(block);
            speaker.push(block);
            speaker.tail = 0;
        } else if speaker.playing() {
            block.fill(0);
            speaker.push(block);
            speaker.tail = if listening { 0 } else { speaker.tail + 1 };
            if speaker.tail >= TAIL {
                speaker.stop();
            }
        }
        mic.hear();
        #[cfg(feature = "cuffie")]
        if crate::cuffie::hearing() {
            let mut heard = [0i16; 256];
            loop {
                let n = crate::cuffie::heard(&mut heard);
                if n == 0 {
                    break;
                }
                mic.put(&heard[..n]);
            }
        }
        if mic.on() && rt::now() >= heard_at + 1_000_000 {
            let (blocks, lost, peak, rms) = mic.report();
            info!("microfono: {blocks} blocchi, {lost} persi; picco {peak:?}, medio {rms:?} (sinistro, destro); i primi {:?}", mic.raw());
            heard_at = rt::now();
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
