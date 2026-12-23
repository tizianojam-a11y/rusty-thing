//! Cuffie USB-C sulla seconda porta: la USB 2.0 ad alta velocità del P4 fa da host.
//!
//! Il task guarda la porta. Quando arriva un dispositivo lo enumera (indirizzo, descrittori, configurazione), sceglie
//! l'uscita audio con `rusty_uac` e manda il suono di sistema in pacchetti isocroni a 48 kHz. Mentre le cuffie suonano,
//! l'amplificatore della cassa resta spento (`sound.rs` guarda [`on`]).
//!
//! Il suono arriva dal task del suono a blocchi da 5 ms ([`give`]) in un tubo in PSRAM. Davanti all'USB si tengono
//! circa 15 ms: si comincia quando ci sono, e se il tubo si vuota si manda silenzio finché non si riempie di nuovo.
//! Suono e porta USB vanno col cristallo della scheda, quindi per le cuffie che seguono i pacchetti il conto torna da
//! solo; quelle con un orologio loro dicono quanti quadri vogliono (ritorno, `Pace::feedback`), e se il tubo si allontana
//! troppo dal suo livello si toglie o si ripete un quadro.
//!
//! Il microfono delle cuffie si accende solo quando un'app vuole ascoltare (`mic::wanted`): impostazione alternativa,
//! 48 kHz, e i pacchetti isocroni che arrivano diventano mono a 16 bit in un secondo tubo ([`heard`]). Li prende il task
//! del suono, che resta l'unico a scrivere nella coda del microfono; intanto il microfono del tablet tace ([`hearing`]).
//!
//! Il driver host di esp-hal (`embassy-usb-synopsys-otg`) conta il tempo con `embassy-time`: l'orologio è qui, sopra
//! `rusty_rt`, e lo usa solo questo task (vedi [`Clock`]).
//!
//! I buffer dei pacchetti e della configurazione stanno in PSRAM ([`Work`]): sulla pila la future del driver ne sarebbe
//! piena (21,7 KB nel calcolo di `tools/stacks.py`, contro 12 KB di pila).

use core::{
    cell::Cell,
    future::Future,
    pin::{Pin, pin},
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    task::{Context, Poll, Waker},
};
use embassy_futures::select::{Either, Either4, select, select4};
use critical_section::Mutex;
use embassy_usb_driver::{
    EndpointInfo, EndpointInterval, EndpointType, Speed,
    host::{DeviceEvent, HostError, PipeError, UsbHostAllocator, UsbHostController, UsbPipe, pipe},
};
use esp_hal::{
    peripherals::USB_HS,
    usb::otg::{Usb, embassy_usb_host::Driver},
};
use log::{info, warn};
use rusty_kernel::pipe::Pipe;
use rusty_rt as rt;
use rusty_uac::{Device, Pace, Stream, Sync, Version, setup};

/// Il tubo dal suono all'USB: 16 KB, 85 ms di stereo a 16 bit.
const OUT_MEMORY: usize = 16 * 1024;
/// Il tubo dal microfono al task del suono: 4 KB, 42 ms di mono a 16 bit (il suono passa ogni 5 ms).
const IN_MEMORY: usize = 4 * 1024;
/// La memoria dei due tubi e dei buffer del task.
pub const MEMORY: usize = core::mem::size_of::<Work>() + OUT_MEMORY + IN_MEMORY;
/// Quadri (un campione per canale) che si vogliono davanti all'USB, e la banda intorno.
const TARGET: usize = 720;
const HIGH: usize = TARGET + 480;
const LOW: usize = 240;
/// L'indirizzo che si dà al dispositivo: ce n'è uno solo.
const ADDRESS: u8 = 1;
/// Byte al più di un pacchetto isocrono che si manda, e quadri che si preparano.
const PACKET: usize = 1024;
const FRAMES: usize = 256;

/// I buffer grandi del task, in PSRAM: la configurazione letta e i pacchetti in uscita e in entrata.
struct Work {
    config: [u8; 1024],
    out: OutWork,
    inbound: InWork,
}

struct OutWork {
    raw: [u8; 4 * FRAMES],
    samples: [i16; 2 * FRAMES],
    packet: [u8; PACKET],
}

struct InWork {
    packet: [u8; PACKET],
    mono: [i16; PACKET / 2],
    bytes: [u8; PACKET],
}

static WORK: Mutex<Cell<Option<&'static mut Work>>> = Mutex::new(Cell::new(None));
static RING: Pipe = Pipe::new();
static ON: AtomicBool = AtomicBool::new(false);
static MIC: Pipe = Pipe::new();
static HEARING: AtomicBool = AtomicBool::new(false);
/// Quadri dati al tubo e quelli persi perché era pieno, per il registro.
static GIVEN: AtomicU32 = AtomicU32::new(0);
static SPILLED: AtomicU32 = AtomicU32::new(0);

/// La memoria dei tubi e dei buffer, lunga [`MEMORY`].
pub fn give_memory(memory: &'static mut [u8]) {
    let (work, memory) = memory[..MEMORY].split_at_mut(core::mem::size_of::<Work>());
    work.fill(0);
    assert_eq!(work.as_ptr().align_offset(core::mem::align_of::<Work>()), 0);
    // SAFETY: `Work` è fatto solo di interi, per cui ogni byte azzerato va bene; l'allineamento è controllato sopra, e la
    // memoria è `'static` e di nessun altro.
    let work = unsafe { &mut *work.as_mut_ptr().cast::<Work>() };
    critical_section::with(|cs| WORK.borrow(cs).set(Some(work)));
    let (out, inbound) = memory.split_at_mut(OUT_MEMORY);
    RING.give(out);
    MIC.give(inbound);
}

/// Il microfono delle cuffie sta ascoltando: quello del tablet si spegne.
pub fn hearing() -> bool {
    HEARING.load(Ordering::Acquire)
}

/// I campioni arrivati dal microfono delle cuffie (mono, 48 kHz): li copia in `out` e dice quanti.
pub fn heard(out: &mut [i16]) -> usize {
    let mut bytes = [0u8; 256];
    let mut n = 0;
    while n < out.len() {
        let want = (2 * (out.len() - n)).min(bytes.len());
        let got = MIC.read(&mut bytes[..want]) / 2;
        if got == 0 {
            break;
        }
        for (o, b) in out[n..].iter_mut().zip(bytes.as_chunks::<2>().0).take(got) {
            *o = i16::from_le_bytes(*b);
        }
        n += got;
    }
    n
}

/// Le cuffie stanno suonando.
pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// Un blocco del suono (stereo, sinistro e destro alternati). Se nessuno ascolta non si mette niente.
pub fn give(block: &[i16]) {
    if !on() {
        return;
    }
    let mut bytes = [0u8; 4 * 64];
    for chunk in block.chunks(2 * 64) {
        let n = chunk.len() * 2;
        for (b, s) in bytes.chunks_exact_mut(2).zip(chunk) {
            b.copy_from_slice(&s.to_le_bytes());
        }
        let put = RING.write(&bytes[..n]);
        GIVEN.fetch_add((put / 4) as u32, Ordering::Relaxed);
        SPILLED.fetch_add(((n - put) / 4) as u32, Ordering::Relaxed);
    }
}

/// L'orologio di `embassy-time` per il driver USB: microsecondi di `rusty_rt` (`embassy-time` conta a 1 MHz se nessuno
/// dice altro). Delle sveglie chieste tiene la più vicina: la guarda [`run`], che ferma il task fino a lei. Il waker non
/// serve: chi aspetta è sempre questo task, che a ogni risveglio ripassa tutte le sue future.
struct Clock;

static NEXT: Mutex<Cell<u64>> = Mutex::new(Cell::new(u64::MAX));
/// Quante volte [`run`] ha ripassato le future, e i microsecondi che ci ha messo: il costo del task, per il registro.
static POLLS: AtomicU32 = AtomicU32::new(0);
static BUSY: AtomicU32 = AtomicU32::new(0);

impl embassy_time_driver::Driver for Clock {
    fn now(&self) -> u64 {
        rt::now()
    }

    fn schedule_wake(&self, at: u64, _waker: &Waker) {
        critical_section::with(|cs| {
            let next = NEXT.borrow(cs);
            next.set(next.get().min(at));
        });
    }
}

embassy_time_driver::time_driver_impl!(static CLOCK: Clock = Clock);

/// Porta avanti `f` in questo task: lo sveglia l'interruzione dell'USB (col waker del task) o la sveglia più vicina
/// chiesta all'orologio. La future arriva già fissata, così sulla pila non se ne fa una copia.
fn run<F: Future>(mut f: Pin<&mut F>) -> F::Output {
    let waker = rt::Task::current().waker();
    let mut cx = Context::from_waker(&waker);
    loop {
        critical_section::with(|cs| NEXT.borrow(cs).set(u64::MAX));
        let start = rt::now();
        let done = f.as_mut().poll(&mut cx);
        BUSY.fetch_add((rt::now() - start) as u32, Ordering::Relaxed);
        POLLS.fetch_add(1, Ordering::Relaxed);
        if let Poll::Ready(v) = done {
            return v;
        }
        let at = critical_section::with(|cs| NEXT.borrow(cs).get());
        if at > rt::now() {
            rt::park_until(at);
        }
    }
}

/// Il task: non torna.
pub fn serve(usb: USB_HS<'static>) -> ! {
    let work = critical_section::with(|cs| WORK.borrow(cs).take()).expect("cuffie: manca la memoria");
    run(pin!(watch(usb, work)))
}

async fn watch(usb: USB_HS<'static>, work: &'static mut Work) -> ! {
    let mut host = Driver::new(Usb::new_hs(usb));
    info!("cuffie: porta USB ad alta velocità accesa come host, in attesa");
    // Un dispositivo arrivato mentre se ne seguiva un altro: si comincia da lui senza aspettare.
    let mut next = None;
    loop {
        let speed = match next.take() {
            Some(speed) => speed,
            None => match host.wait_for_device_event().await {
                DeviceEvent::Connected(speed) => speed,
                DeviceEvent::Disconnected => {
                    info!("cuffie: staccato");
                    continue;
                }
                DeviceEvent::Overcurrent => {
                    warn!("cuffie: troppa corrente sulla porta");
                    continue;
                }
                _ => continue,
            },
        };
        info!("cuffie: collegato un dispositivo a {}", speed_name(speed));
        let alloc = host.allocator();
        // Mentre il dispositivo lavora si guarda anche la porta: il driver dice lo stacco ai canali solo da
        // `wait_for_device_event`. Senza, uno stacco a metà lasciava il task appeso e il riattacco non si vedeva.
        let port = async {
            loop {
                match host.wait_for_device_event().await {
                    DeviceEvent::Disconnected => break None,
                    DeviceEvent::Connected(speed) => break Some(speed),
                    DeviceEvent::Overcurrent => warn!("cuffie: troppa corrente sulla porta"),
                    _ => {}
                }
            }
        };
        match select(attach(&alloc, speed, work), port).await {
            Either::First(Ok(())) => info!("cuffie: flusso finito"),
            Either::First(Err(why)) => warn!("cuffie: {why}"),
            Either::Second(again) => {
                info!("cuffie: staccato");
                next = again;
            }
        }
        ON.store(false, Ordering::Release);
        HEARING.store(false, Ordering::Release);
        crate::volume::set_phones(None);
    }
}

fn speed_name(speed: Speed) -> &'static str {
    match speed {
        Speed::Low => "bassa velocità (1,5 Mbit/s)",
        Speed::Full => "piena velocità (12 Mbit/s)",
        Speed::High => "alta velocità (480 Mbit/s)",
        _ => "velocità sconosciuta",
    }
}

/// Un errore con la sua fase, per il registro.
struct Why(&'static str, Fault);

enum Fault {
    Pipe(PipeError),
    Host(HostError),
    Plain,
}

impl core::fmt::Display for Why {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match &self.1 {
            Fault::Pipe(e) => write!(f, "{} ({e:?})", self.0),
            Fault::Host(e) => write!(f, "{} ({e:?})", self.0),
            Fault::Plain => f.write_str(self.0),
        }
    }
}

trait Phase<T> {
    fn at(self, what: &'static str) -> Result<T, Why>;
}

impl<T> Phase<T> for Result<T, PipeError> {
    fn at(self, what: &'static str) -> Result<T, Why> {
        self.map_err(|e| Why(what, Fault::Pipe(e)))
    }
}

impl<T> Phase<T> for Result<T, HostError> {
    fn at(self, what: &'static str) -> Result<T, Why> {
        self.map_err(|e| Why(what, Fault::Host(e)))
    }
}

fn control<A: UsbHostAllocator<'static>>(alloc: &A, address: u8, max_packet: u16) -> Result<A::Pipe<pipe::Control, pipe::InOut>, Why> {
    let info = EndpointInfo::new(0u8.into(), EndpointType::Control, max_packet, EndpointInterval::NONE);
    alloc.alloc_pipe::<pipe::Control, pipe::InOut>(address, &info, None).at("nessun canale libero per l'endpoint 0")
}

/// Il periodo di un endpoint isocrono come lo vuole il driver. Lui confronta il periodo in quadri con il contatore dei
/// quadri del controllore (HFNUM.FRNUM), che ad alta velocità conta i microquadri: lì il periodo va dato in microquadri
/// come fossero quadri. Il registro dice quanti pacchetti al secondo partono, e lo conferma.
fn interval(speed: Speed, b_interval: u8) -> EndpointInterval {
    let real = EndpointInterval::from_b_interval(speed, EndpointType::Isochronous, b_interval);
    match speed {
        Speed::High => EndpointInterval::from_microframes(real.microframes() * 8),
        _ => real,
    }
}

/// Un periodo di `ms` millisecondi per un endpoint periodico, con la stessa correzione di [`interval`] ad alta velocità.
fn every_ms(speed: Speed, ms: u32) -> EndpointInterval {
    match speed {
        Speed::High => EndpointInterval::from_microframes(ms * 8 * 8),
        _ => EndpointInterval::from_microframes(ms * 8),
    }
}

/// Enumera, prepara e fa lavorare le cuffie: uscita, microfono e tasti, ognuno se c'è. Torna quando il dispositivo se
/// ne va o sbaglia.
async fn attach<A: UsbHostAllocator<'static>>(alloc: &A, speed: Speed, work: &mut Work) -> Result<(), Why> {
    let high = speed == Speed::High;
    let Work { config: buf, out, inbound } = work;
    // I primi 8 byte del descrittore dicono la misura dei pacchetti dell'endpoint 0 (USB 2.0 §9.6.1, §5.5.3).
    let first = if high { 64 } else { 8 };
    let max_packet0 = {
        let mut ep0 = control(alloc, 0, first)?;
        let n = ep0.control_in(&setup::descriptor(rusty_uac::DEVICE, 0, 8), &mut buf[..8]).await.at("il dispositivo non risponde")?;
        let dev = Device::parse(&buf[..n]).ok_or(Why("descrittore del dispositivo illeggibile", Fault::Plain))?;
        ep0.control_out(&setup::set_address(ADDRESS), &[]).await.at("SET_ADDRESS rifiutato")?;
        dev.max_packet0.max(8) as u16
    };
    // Due millisecondi perché il dispositivo prenda l'indirizzo (USB 2.0 §9.2.6.3).
    rt::sleep(2_000);
    let mut ep0 = control(alloc, ADDRESS, max_packet0)?;
    let n = ep0.control_in(&setup::descriptor(rusty_uac::DEVICE, 0, 18), &mut buf[..18]).await.at("descrittore del dispositivo")?;
    let dev = Device::parse(&buf[..n]).ok_or(Why("descrittore del dispositivo illeggibile", Fault::Plain))?;
    let mut name = [0u8; 48];
    let mut maker = [0u8; 48];
    let product = text(&mut ep0, dev.product_name, &mut buf[..], &mut name).await;
    let manufacturer = text(&mut ep0, dev.manufacturer_name, &mut buf[..], &mut maker).await;
    info!(
        "cuffie: {:04x}:{:04x} \"{manufacturer}\" \"{product}\", USB {:x}.{:02x}, classe {}, endpoint 0 da {max_packet0} byte, {} configurazioni",
        dev.vendor, dev.product, dev.usb >> 8, dev.usb & 0xff, dev.class, dev.configurations
    );
    let n = ep0.control_in(&setup::descriptor(rusty_uac::CONFIG, 0, 9), &mut buf[..9]).await.at("testa della configurazione")?;
    let (total, value) = rusty_uac::config_length(&buf[..n]).ok_or(Why("configurazione illeggibile", Fault::Plain))?;
    let want = (total as usize).min(buf.len());
    let n = ep0.control_in(&setup::descriptor(rusty_uac::CONFIG, 0, want as u16), &mut buf[..want]).await.at("configurazione")?;
    if (total as usize) > buf.len() {
        warn!("cuffie: configurazione di {total} byte, lette le prime {n}");
    }
    let config = &buf[..n];
    let speaker = match rusty_uac::speaker(config) {
        Ok(s) => {
            describe("uscita", &s, high);
            Some(s)
        }
        Err(why) => {
            info!("cuffie: nessuna uscita da usare ({why:?})");
            None
        }
    };
    let mic = match rusty_uac::microphone(config) {
        Ok(m) => {
            describe("microfono", &m, high);
            Some(m)
        }
        Err(why) => {
            info!("cuffie: nessun microfono da usare ({why:?})");
            None
        }
    };
    if speaker.is_none() && mic.is_none() {
        info!("cuffie: configurazione di {n} byte");
        dump("config", config);
        return Err(Why("niente audio che si sa usare", Fault::Plain));
    }
    let (hids, hid_count) = rusty_uac::hid::interfaces(config);
    ep0.control_out(&setup::set_configuration(value), &[]).await.at("SET_CONFIGURATION rifiutato")?;

    // I tasti: il primo descrittore dei rapporti che ne ha.
    let mut keys = None;
    for h in &hids[..hid_count] {
        let len = (h.report_length as usize).min(buf.len());
        match ep0.control_in(&setup::report_descriptor(h.number, len as u16), &mut buf[..len]).await {
            Ok(got) => {
                info!("cuffie: interfaccia HID {}, endpoint {:#04x}, rapporti in {got} byte", h.number, h.endpoint);
                dump("rapporti", &buf[..got]);
                match rusty_uac::hid::Keys::parse(&buf[..got]) {
                    Some(k) if keys.is_none() => {
                        let _ = ep0.control_out(&setup::set_idle(h.number), &[]).await;
                        keys = Some((*h, k));
                    }
                    Some(_) => {}
                    None => info!("cuffie: interfaccia HID {} senza tasti del volume", h.number),
                }
            }
            Err(e) => warn!("cuffie: descrittore dei rapporti dell'interfaccia {} illeggibile ({e:?})", h.number),
        }
    }

    let level = match &speaker {
        Some(s) => volume(&mut ep0, s).await,
        None => None,
    };
    let gain = match &mic {
        Some(m) => volume(&mut ep0, m).await,
        None => None,
    };
    crate::volume::set_phones(Some(announce(&dev, product, speaker.is_some(), level, mic.is_some(), gain)));

    // L'uscita: impostazione alternativa, frequenza, canali.
    let mut data = None;
    let mut back = None;
    let mut pace = Pace::new(rusty_uac::RATE, 1000, 1);
    if let Some(s) = &speaker {
        ep0.control_out(&setup::set_interface(s.interface, s.alt), &[]).await.at("SET_INTERFACE rifiutato")?;
        rate(&mut ep0, s).await;
        let info = EndpointInfo::new(s.data.address.into(), EndpointType::Isochronous, s.data.max_packet, interval(speed, s.data.interval));
        data = Some(alloc.alloc_pipe::<pipe::Isochronous, pipe::Out>(ADDRESS, &info, None).at("nessun canale per i dati")?);
        if let Some(fb) = s.feedback {
            let info = EndpointInfo::new(fb.address.into(), EndpointType::Isochronous, fb.max_packet, interval(speed, fb.interval));
            back = Some(alloc.alloc_pipe::<pipe::Isochronous, pipe::In>(ADDRESS, &info, None).at("nessun canale per il ritorno")?);
        }
        let frame = s.frame_bytes();
        let most = (s.data.max_packet as usize / frame).min(FRAMES).min(PACKET / frame);
        let period = s.data.period_us(high);
        pace = Pace::new(rusty_uac::RATE, period, most);
        info!("cuffie: {} quadri ogni {period} us, al più {most} in un pacchetto", rusty_uac::RATE as u64 * period as u64 / 1_000_000);
    }
    let mut ear = match &mic {
        Some(m) => {
            let info = EndpointInfo::new(m.data.address.into(), EndpointType::Isochronous, m.data.max_packet, interval(speed, m.data.interval));
            Some(alloc.alloc_pipe::<pipe::Isochronous, pipe::In>(ADDRESS, &info, None).at("nessun canale per il microfono")?)
        }
        None => None,
    };
    // I tasti si guardano ogni 16 ms invece che a ogni quadro: basta per un dito, e sono 16 volte meno interruzioni.
    let mut buttons = match keys {
        Some((h, k)) => {
            let info = EndpointInfo::new(h.endpoint.into(), EndpointType::Interrupt, h.max_packet, every_ms(speed, 16));
            Some((alloc.alloc_pipe::<pipe::Interrupt, pipe::In>(ADDRESS, &info, None).at("nessun canale per i tasti")?, k, h.max_packet))
        }
        None => None,
    };

    RING.clear();
    if speaker.is_some() {
        ON.store(true, Ordering::Release);
    }
    let pace = Cell::new(pace);
    let stats = Stats::default();
    let ask = Ask::default();
    let open = Cell::new(false);
    let play = async {
        match (data.as_mut(), &speaker) {
            (Some(d), Some(s)) => match select(send(d, s, &pace, &stats, out), listen(back.as_mut(), high, &pace, &stats)).await {
                Either::First(e) | Either::Second(e) => e,
            },
            _ => core::future::pending().await,
        }
    };
    let control = manage(&mut ep0, speaker.as_ref(), level, mic.as_ref(), gain, &ask, &open);
    let hear = hear(ear.as_mut(), mic.as_ref(), &open, inbound);
    let press = press(buttons.as_mut(), &ask);
    let e = match select4(play, control, hear, press).await {
        Either4::First(e) | Either4::Second(e) | Either4::Third(e) | Either4::Fourth(e) => e,
    };
    ON.store(false, Ordering::Release);
    HEARING.store(false, Ordering::Release);
    match e {
        PipeError::Disconnected => Ok(()),
        e => Err(Why("il flusso si è fermato", Fault::Pipe(e))),
    }
}

/// Una stringa del dispositivo, in ASCII; vuota se non c'è.
async fn text<'a, P: UsbPipe<pipe::Control, pipe::InOut>>(ep0: &mut P, index: u8, buf: &mut [u8], out: &'a mut [u8]) -> &'a str {
    if index == 0 {
        return "";
    }
    match ep0.control_in(&setup::string(index, setup::ENGLISH, 255), &mut buf[..255]).await {
        Ok(n) => rusty_uac::ascii(&buf[..n], out),
        Err(_) => "",
    }
}

fn describe(what: &str, s: &Stream, high: bool) {
    let version = match s.version {
        Version::One => "UAC1",
        Version::Two => "UAC2",
    };
    let sync = match s.sync {
        Sync::None => "senza sincronia",
        Sync::Async => "asincrono (orologio delle cuffie)",
        Sync::Adaptive => "adattivo",
        Sync::Sync => "sincrono",
    };
    let terminal = match s.terminal {
        rusty_uac::TERMINAL_HEADPHONES => "cuffie",
        rusty_uac::TERMINAL_SPEAKER => "cassa",
        0x0201 => "microfono",
        0x0402 => "cuffie col microfono",
        0 => "uscita non capita",
        _ => "altra uscita",
    };
    info!(
        "cuffie: {what} {version}, {terminal} (tipo {:#06x}); interfaccia {} alternativa {}, {} canali da {} byte ({} bit); endpoint {:#04x} {sync}, {} byte ogni {} us; ritorno {:?}",
        s.terminal,
        s.interface,
        s.alt,
        s.channels,
        s.bytes,
        s.bits,
        s.data.address,
        s.data.max_packet,
        s.data.period_us(high),
        s.feedback.map(|f| (f.address, f.max_packet, f.period_us(high))),
    );
    info!("cuffie: {what}: frequenze {:?}, orologio {:?}, volume {:?}", s.rates, s.clock, s.volume);
}

/// Descrittori in esadecimale, per capire un dispositivo che non si sa usare: sono solo descrittori USB.
fn dump(what: &str, bytes: &[u8]) {
    for (i, line) in bytes.chunks(32).enumerate() {
        let mut hex = [0u8; 96];
        let mut n = 0;
        for b in line {
            const DIGITS: &[u8; 16] = b"0123456789abcdef";
            hex[n] = DIGITS[(b >> 4) as usize];
            hex[n + 1] = DIGITS[(b & 15) as usize];
            hex[n + 2] = b' ';
            n += 3;
        }
        info!("cuffie: {what} {:3}: {}", i * 32, core::str::from_utf8(&hex[..n]).unwrap_or(""));
    }
}

/// Il volume dell'hardware di un flusso, in 1/256 dB.
#[derive(Clone, Copy, Debug)]
struct Level {
    unit: u8,
    /// 0: il canale generale; 1: dal primo a `channels`.
    first: u8,
    channels: u8,
    now: i16,
    least: i16,
    most: i16,
    /// Quanto sposta un tasto.
    step: i16,
}

impl Level {
    /// Il livello di adesso in percentuale della scala, come lo mostra la pagina Suono.
    fn percent(&self) -> u8 {
        rusty_uac::scale::percent(self.now, self.least, self.most)
    }

    /// Il livello di adesso in decimi di dB.
    fn tenths(&self) -> i16 {
        (self.now as i32 * 10 / 256) as i16
    }

    fn channels(&self) -> core::ops::RangeInclusive<u8> {
        if self.first == 0 { 0..=0 } else { 1..=self.channels.max(1) }
    }
}

/// Ciò che la pagina Suono mostra delle cuffie: nome, uscita e microfono, coi loro livelli in percentuale.
fn announce(dev: &Device, name: &str, output: bool, level: Option<Level>, mic: bool, gain: Option<Level>) -> crate::volume::Phones {
    let mut p = crate::volume::Phones {
        vendor: dev.vendor,
        product: dev.product,
        name: [0; 24],
        name_len: 0,
        output,
        volume: level.map(|l| l.percent()),
        mic,
        gain: gain.map(|g| (g.percent(), g.tenths())),
    };
    // Il nome è già ASCII (`text`): si taglia senza spezzare un carattere.
    let n = name.len().min(p.name.len());
    p.name[..n].copy_from_slice(&name.as_bytes()[..n]);
    p.name_len = n as u8;
    info!("cuffie: nella pagina Suono \"{}\", volume {:?} per cento, guadagno {:?} per cento", p.name(), p.volume, p.gain.map(|g| g.0));
    p
}

/// Toglie il muto e legge il volume. Il livello resta quello delle cuffie, tranne se è al minimo (non si sentirebbe
/// niente, e il sistema non ha un volume generale): allora va a metà. Torna il volume, se si legge.
async fn volume<P: UsbPipe<pipe::Control, pipe::InOut>>(ep0: &mut P, s: &Stream) -> Option<Level> {
    let Some(v) = s.volume else {
        info!("cuffie: niente muto né volume da regolare");
        return None;
    };
    let channels = |first: u8| if first == 0 { 0..=0 } else { 1..=s.channels.max(1) };
    if let Some(first) = v.mute {
        for channel in channels(first) {
            if let Err(e) = ep0.control_out(&setup::set_feature(setup::MUTE, channel, v.unit, s.control), &[0]).await {
                warn!("cuffie: il muto del canale {channel} non si toglie ({e:?})");
            }
        }
    }
    let first = v.level?;
    let mut b = [0u8; 8];
    let read = |ask| {
        let setup = setup::get_feature(s.version, setup::VOLUME, ask, first, v.unit, s.control);
        (setup, setup[6] as usize)
    };
    let word = |b: &[u8], i: usize| i16::from_le_bytes([b[i], b[i + 1]]);
    let (now, n) = read(setup::Ask::Now);
    let now = ep0.control_in(&now, &mut b[..n]).await.ok().map(|_| word(&b, 0));
    let (range, n) = read(setup::Ask::Most);
    // UAC2: quanti intervalli, poi minimo, massimo e passo. UAC1: il massimo, e il minimo a parte.
    let (least, most, res) = match ep0.control_in(&range, &mut b[..n]).await {
        Ok(_) if s.version == Version::Two => (Some(word(&b, 2)), Some(word(&b, 4)), word(&b, 6)),
        Ok(_) => {
            let most = word(&b, 0);
            let (min, n) = read(setup::Ask::Least);
            (ep0.control_in(&min, &mut b[..n]).await.ok().map(|_| word(&b, 0)), Some(most), 0)
        }
        Err(_) => (None, None, 0),
    };
    let db = |v: i16| v as i32 * 10 / 256;
    let (Some(now), Some(least), Some(most)) = (now, least, most) else {
        info!("cuffie: volume {now:?} (da {least:?} a {most:?}) in 1/256 di dB, unità {} canale {first}: non si regola", v.unit);
        return None;
    };
    // Un tasto: un sedicesimo della scala, non meno di un passo delle cuffie né di mezzo dB.
    let step = (((most as i32 - least as i32) / 16).max(res as i32).max(128)) as i16;
    let mut level = Level { unit: v.unit, first, channels: s.channels, now, least, most, step };
    info!("cuffie: volume {} decimi di dB (da {} a {}, un tasto {}), unità {} canale {first}", db(now), db(least), db(most), db(step), v.unit);
    if now <= least {
        let mid = ((least as i32 + most as i32) / 2) as i16;
        if set_level(ep0, s, &mut level, mid).await {
            info!("cuffie: era al minimo, ora a {} decimi di dB", db(level.now));
        }
    }
    Some(level)
}

/// Mette il volume su tutti i canali del livello; dice se le cuffie l'hanno preso.
async fn set_level<P: UsbPipe<pipe::Control, pipe::InOut>>(ep0: &mut P, s: &Stream, level: &mut Level, to: i16) -> bool {
    let to = to.clamp(level.least, level.most);
    let mut ok = true;
    for channel in level.channels() {
        if let Err(e) = ep0.control_out(&setup::set_feature(setup::VOLUME, channel, level.unit, s.control), &to.to_le_bytes()).await {
            warn!("cuffie: il volume del canale {channel} non si cambia ({e:?})");
            ok = false;
        }
    }
    if ok {
        level.now = to;
    }
    ok
}

/// Chiede 48 kHz e rilegge.
async fn rate<P: UsbPipe<pipe::Control, pipe::InOut>>(ep0: &mut P, s: &Stream) {
    let clock = s.clock.unwrap_or(0);
    let can = match s.version {
        Version::One => s.rate_control,
        Version::Two => s.clock.is_some(),
    };
    if !can {
        info!("cuffie: la frequenza non si sceglie");
        return;
    }
    if s.version == Version::Two {
        // Le frequenze che l'orologio dice di sapere fare: il microfono delle EarPods ne manda 44 100 al secondo anche
        // dopo aver accettato 48 000 (misurato: 44 075 campioni al secondo).
        let mut b = [0u8; 2 + 12 * 8];
        match ep0.control_in(&setup::rate_range(s.control, clock, b.len() as u16), &mut b).await {
            Ok(got) => {
                for (low, high, step) in setup::rate_ranges(&b[..got]) {
                    info!("cuffie: l'orologio {clock} sa da {low} a {high} Hz, a passi di {step}");
                }
            }
            Err(e) => info!("cuffie: le frequenze dell'orologio {clock} non si leggono ({e:?})"),
        }
    }
    let (bytes, n) = setup::rate_bytes(s.version, rusty_uac::RATE);
    if let Err(e) = ep0.control_out(&setup::set_rate(s.version, s.data.address, s.control, clock), &bytes[..n]).await {
        warn!("cuffie: 48 kHz rifiutati ({e:?})");
    }
    let mut b = [0u8; 4];
    match ep0.control_in(&setup::get_rate(s.version, s.data.address, s.control, clock), &mut b[..n]).await {
        Ok(got) => info!("cuffie: frequenza {} Hz", setup::rate_from(&b[..got])),
        Err(e) => info!("cuffie: la frequenza non si rilegge ({e:?})"),
    }
}

#[derive(Default)]
struct Stats {
    packets: Cell<u32>,
    frames: Cell<u32>,
    silent: Cell<u32>,
    dropped: Cell<u32>,
    doubled: Cell<u32>,
    backs: Cell<u32>,
    odd: Cell<u32>,
}

/// Manda i pacchetti, uno per periodo: il driver aspetta il quadro giusto.
async fn send<P: UsbPipe<pipe::Isochronous, pipe::Out>>(data: &mut P, s: &Stream, pace: &Cell<Pace>, st: &Stats, w: &mut OutWork) -> PipeError {
    let frame = s.frame_bytes();
    let OutWork { raw, samples, packet } = w;
    let mut starved = true;
    let mut since = rt::now();
    loop {
        let mut p = pace.get();
        let n = p.frames();
        pace.set(p);
        let level = RING.len() / 4;
        if starved && level >= TARGET {
            starved = false;
        }
        let mut have = 0;
        if !starved {
            // Troppo pieno: un quadro in più dal tubo, buttato. Troppo vuoto: uno in meno, e l'ultimo si ripete.
            let take = if level > HIGH {
                st.dropped.set(st.dropped.get() + 1);
                n + 1
            } else if level < LOW && n > 1 {
                st.doubled.set(st.doubled.get() + 1);
                n - 1
            } else {
                n
            };
            let got = RING.read(&mut raw[..4 * take.min(FRAMES)]) / 4;
            for (pair, b) in samples.chunks_exact_mut(2).zip(raw.chunks_exact(4)).take(got) {
                pair[0] = i16::from_le_bytes([b[0], b[1]]);
                pair[1] = i16::from_le_bytes([b[2], b[3]]);
            }
            have = got.min(n);
            if got < take {
                starved = true;
            } else if have > 0 && have < n {
                // Il quadro ripetuto.
                let last = [samples[2 * have - 2], samples[2 * have - 1]];
                for k in have..n {
                    samples[2 * k] = last[0];
                    samples[2 * k + 1] = last[1];
                }
                have = n;
            }
        }
        samples[2 * have..2 * n].fill(0);
        if have == 0 {
            st.silent.set(st.silent.get() + 1);
        }
        let len = rusty_uac::pack(&samples[..2 * n], s.channels, s.bytes, packet);
        debug_assert_eq!(len, n * frame);
        if let Err(e) = data.request_out(&packet[..len], false).await {
            return e;
        }
        st.packets.set(st.packets.get() + 1);
        st.frames.set(st.frames.get() + n as u32);
        let now = rt::now();
        if now >= since + 10_000_000 {
            let secs = (now - since) as f32 / 1e6;
            let per = pace.get().per_packet();
            info!(
                "cuffie: {:.0} pacchetti e {:.0} quadri al secondo ({}.{:03} a pacchetto); {} di silenzio, {} quadri tolti e {} ripetuti; ritorni {} ({} scartati); nel tubo {} quadri, dati {} e persi {}",
                st.packets.get() as f32 / secs,
                st.frames.get() as f32 / secs,
                per >> 16,
                (per & 0xffff) * 1000 >> 16,
                st.silent.get(),
                st.dropped.get(),
                st.doubled.get(),
                st.backs.get(),
                st.odd.get(),
                RING.len() / 4,
                GIVEN.swap(0, Ordering::Relaxed),
                SPILLED.swap(0, Ordering::Relaxed),
            );
            for c in [&st.packets, &st.frames, &st.silent, &st.dropped, &st.doubled, &st.backs, &st.odd] {
                c.set(0);
            }
            since = now;
        }
    }
}

/// Legge il ritorno delle cuffie asincrone. Senza ritorno non torna mai.
async fn listen<P: UsbPipe<pipe::Isochronous, pipe::In>>(back: Option<&mut P>, high: bool, pace: &Cell<Pace>, st: &Stats) -> PipeError {
    let Some(back) = back else {
        return core::future::pending().await;
    };
    let mut raw = [0u8; 8];
    loop {
        match back.request_in(&mut raw).await {
            Ok(n) => {
                let mut p = pace.get();
                if p.feedback(&raw[..n], high) {
                    st.backs.set(st.backs.get() + 1);
                } else {
                    st.odd.set(st.odd.get() + 1);
                }
                pace.set(p);
            }
            // Un pacchetto di ritorno perso non ferma il suono.
            Err(PipeError::Disconnected) => return PipeError::Disconnected,
            Err(_) => st.odd.set(st.odd.get() + 1),
        }
    }
}

/// Una pausa di `us` microsecondi nella future, con l'orologio di `embassy-time` (vedi [`run`]).
async fn pause(us: u64) {
    let at = rt::now() + us;
    core::future::poll_fn(|cx| {
        if rt::now() >= at {
            Poll::Ready(())
        } else {
            embassy_time_driver::schedule_wake(at, cx.waker());
            Poll::Pending
        }
    })
    .await
}

/// Le richieste dei tasti a chi tiene l'endpoint 0.
#[derive(Default)]
struct Ask {
    /// Passi di volume da fare (su positivi, giù negativi).
    steps: Cell<i32>,
    /// Il muto da invertire.
    mute: Cell<bool>,
}

/// Le volte che si prova ad accendere il microfono delle cuffie, un secondo l'una dall'altra, prima di lasciarlo.
const MIC_TRIES: u32 = 3;

/// Lo stato grezzo del controllore USB (DWC2, a 0x5000_0000): le code delle richieste periodiche e non, il quadro, la
/// porta, e i canali accesi con le loro interruzioni. Leggerli non cambia niente.
fn registers() {
    const BASE: usize = 0x5000_0000;
    // SAFETY: registri del controllore, letti soltanto; nessuno di questi si azzera leggendo.
    let read = |at: usize| unsafe { core::ptr::read_volatile((BASE + at) as *const u32) };
    info!(
        "cuffie: GINTSTS {:08x} GNPTXSTS {:08x} HPTXSTS {:08x} HFNUM {:08x} HAINT {:08x} HAINTMSK {:08x} HPRT {:08x}",
        read(0x014), read(0x02C), read(0x410), read(0x408), read(0x414), read(0x418), read(0x440)
    );
    for ch in 0..16 {
        let at = 0x500 + 0x20 * ch;
        let (hcchar, hcint, mask, size) = (read(at), read(at + 0x08), read(at + 0x0C), read(at + 0x10));
        if hcchar != 0 || hcint != 0 {
            info!("cuffie: canale {ch}: HCCHAR {hcchar:08x} HCINT {hcint:08x} HCINTMSK {mask:08x} HCTSIZ {size:08x}");
        }
    }
}

/// La prova `cuffie-test`: dopo 5 s il microfono si accende per 2 s e si spegne per 2 s, 30 volte. Ogni sessione
/// scrive i suoi pacchetti ([`hear`]); alla fine il riassunto.
#[cfg(feature = "cuffie-test")]
struct Test {
    start: u64,
    was: bool,
    opened: u32,
    done: bool,
}

#[cfg(feature = "cuffie-test")]
impl Test {
    const ROUNDS: u32 = 30;

    fn new() -> Self {
        info!("cuffie: prova, il microfono si accende e si spegne {} volte", Self::ROUNDS);
        Self { start: rt::now() + 5_000_000, was: false, opened: 0, done: false }
    }

    fn wants(&mut self, open: bool, failed: u32) -> bool {
        let now = rt::now();
        if open && !self.was {
            self.opened += 1;
        }
        self.was = open;
        let round = now.saturating_sub(self.start) / 4_000_000;
        if now < self.start || self.done {
            return false;
        }
        if round >= Self::ROUNDS as u64 || failed >= MIC_TRIES {
            self.done = true;
            info!("cuffie: prova finita, microfono acceso {} volte su {}, {failed} errori in fila alla fine", self.opened, round.min(Self::ROUNDS as u64));
            return false;
        }
        (now - self.start) % 4_000_000 < 2_000_000
    }
}

/// Chi parla con l'endpoint 0 dopo l'avvio: è uno solo, così due richieste non si incrociano. Ogni 10 ms guarda i tasti
/// (volume, muto), ciò che chiede la pagina Suono (volume, guadagno, muto) e se un'app vuole il microfono (lo accende
/// e lo spegne: [`hear`] legge i pacchetti). Ogni 10 s scrive nel registro quanto costa il task. Torna solo se le cuffie
/// se ne vanno.
async fn manage<P: UsbPipe<pipe::Control, pipe::InOut>>(ep0: &mut P, speaker: Option<&Stream>, mut level: Option<Level>, mic: Option<&Stream>, mut gain: Option<Level>, ask: &Ask, open: &Cell<bool>) -> PipeError {
    // Il muto messo sulle cuffie: all'arrivo `volume` l'ha tolto. Quello voluto è uno solo, per la pagina e per il tasto.
    let mut muted = false;
    let mut since = rt::now();
    let (polls0, busy0) = (POLLS.load(Ordering::Relaxed), BUSY.load(Ordering::Relaxed));
    let (mut polls_at, mut busy_at) = (polls0, busy0);
    // Il microfono che non si accende: quante volte di fila, e quando si riprova.
    let (mut failed, mut retry_at) = (0u32, 0u64);
    #[cfg(feature = "cuffie-test")]
    let mut test = Test::new();
    loop {
        pause(10_000).await;
        let steps = ask.steps.replace(0);
        if let (Some(s), Some(l)) = (speaker, level.as_mut()) {
            let was = l.now;
            if steps != 0 {
                let to = l.now as i32 + steps * l.step as i32;
                let to = to.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                set_level(ep0, s, l, to).await;
            }
            if let Some(percent) = crate::volume::take_phones_volume() {
                set_level(ep0, s, l, rusty_uac::scale::level(percent, l.least, l.most)).await;
            }
            if l.now != was {
                let percent = l.percent();
                crate::volume::update_phones(|p| p.volume = Some(percent));
                info!("cuffie: volume {} decimi di dB ({percent} per cento)", l.tenths());
            }
        }
        if let (Some(m), Some(g)) = (mic, gain.as_mut())
            && let Some(percent) = crate::volume::take_phones_gain()
            && set_level(ep0, m, g, rusty_uac::scale::level(percent, g.least, g.most)).await
        {
            let (percent, tenths) = (g.percent(), g.tenths());
            crate::volume::update_phones(|p| p.gain = Some((percent, tenths)));
            info!("cuffie: guadagno del microfono {tenths} decimi di dB ({percent} per cento)");
        }
        // Il tasto del muto cambia quello del sistema, che si salva e che la pagina mostra.
        if ask.mute.replace(false) {
            crate::volume::set_muted(!crate::volume::muted());
        }
        if crate::volume::muted() != muted
            && let Some(s) = speaker
            && let Some(v) = s.volume
            && let Some(first) = v.mute
        {
            muted = !muted;
            let channels = if first == 0 { 0..=0 } else { 1..=s.channels.max(1) };
            for channel in channels {
                if let Err(e) = ep0.control_out(&setup::set_feature(setup::MUTE, channel, v.unit, s.control), &[muted as u8]).await {
                    warn!("cuffie: il muto non cambia ({e:?})");
                }
            }
            info!("cuffie: muto {}", if muted { "acceso" } else { "spento" });
        }
        if let Some(m) = mic {
            let want = crate::mic::wanted();
            #[cfg(feature = "cuffie-test")]
            let want = want || test.wants(open.get(), failed);
            if want && !open.get() && failed < MIC_TRIES && rt::now() >= retry_at {
                let start = rt::now();
                match ep0.control_out(&setup::set_interface(m.interface, m.alt), &[]).await {
                    Ok(()) => {
                        rate(ep0, m).await;
                        MIC.clear();
                        open.set(true);
                        HEARING.store(true, Ordering::Release);
                        info!("cuffie: microfono acceso in {} us", rt::now() - start);
                        failed = 0;
                    }
                    Err(PipeError::Disconnected) => return PipeError::Disconnected,
                    Err(e) => {
                        failed += 1;
                        warn!("cuffie: il microfono non si accende ({e:?}) dopo {} us, volta {failed} di {MIC_TRIES}", rt::now() - start);
                        registers();
                        retry_at = rt::now() + 1_000_000;
                        if failed == MIC_TRIES {
                            warn!("cuffie: il loro microfono resta spento; ascolta quello del tablet");
                        }
                    }
                }
            } else if !want && open.get() {
                open.set(false);
                HEARING.store(false, Ordering::Release);
                info!("cuffie: microfono spento");
                match ep0.control_out(&setup::set_interface(m.interface, 0), &[]).await {
                    Ok(()) => {}
                    Err(PipeError::Disconnected) => return PipeError::Disconnected,
                    Err(e) => warn!("cuffie: il microfono non si spegne ({e:?})"),
                }
            }
        }
        let now = rt::now();
        if now >= since + 10_000_000 {
            let (polls, busy) = (POLLS.load(Ordering::Relaxed), BUSY.load(Ordering::Relaxed));
            let secs = (now - since) as f32 / 1e6;
            let busy_us = busy.wrapping_sub(busy_at);
            info!(
                "cuffie: il task si è svegliato {:.0} volte al secondo, {:.0} us al secondo ({:.1} per mille di un core)",
                polls.wrapping_sub(polls_at) as f32 / secs,
                busy_us as f32 / secs,
                busy_us as f32 / secs / 1000.0
            );
            (polls_at, busy_at, since) = (polls, busy, now);
        }
    }
}

/// Legge i pacchetti del microfono mentre è acceso ([`manage`] lo accende e lo spegne) e li mette nel tubo, mono a 16
/// bit. Senza microfono non torna mai; torna solo se le cuffie se ne vanno.
async fn hear<P: UsbPipe<pipe::Isochronous, pipe::In>>(stream: Option<&mut P>, mic: Option<&Stream>, open: &Cell<bool>, w: &mut InWork) -> PipeError {
    let (Some(stream), Some(m)) = (stream, mic) else {
        return core::future::pending().await;
    };
    let size = (m.data.max_packet as usize).min(PACKET);
    let InWork { packet, mono, bytes } = w;
    loop {
        while !open.get() {
            pause(10_000).await;
        }
        let (mut packets, mut samples, mut empty, mut errors, mut spilled, mut peak) = (0u32, 0u32, 0u32, 0u32, 0u32, 0i32);
        let mut since = rt::now();
        let (opened, mut all, mut wrong, mut count) = (rt::now(), 0u32, 0u32, 0u64);
        while open.get() {
            match stream.request_in(&mut packet[..size]).await {
                Ok(n) => {
                    let got = rusty_uac::unpack(&packet[..n], m.channels, m.bytes, mono);
                    for (b, s) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(&mono[..got]) {
                        *b = s.to_le_bytes();
                        peak = peak.max((*s as i32).abs());
                    }
                    let put = MIC.write(&bytes[..2 * got]);
                    spilled += ((2 * got - put) / 2) as u32;
                    packets += 1;
                    samples += got as u32;
                    empty += (got == 0) as u32;
                    all += 1;
                    count += got as u64;
                }
                Err(PipeError::Disconnected) => return PipeError::Disconnected,
                // Un pacchetto perso non ferma il microfono (e quando si spegne, i pacchetti smettono di arrivare).
                Err(_) => {
                    errors += 1;
                    wrong += 1;
                }
            }
            let now = rt::now();
            if now >= since + 10_000_000 {
                let secs = (now - since) as f32 / 1e6;
                info!(
                    "cuffie: microfono, {:.0} pacchetti e {:.0} campioni al secondo, {empty} vuoti, {errors} errori, {spilled} persi; picco {peak}",
                    packets as f32 / secs,
                    samples as f32 / secs
                );
                (packets, samples, empty, errors, spilled, peak) = (0, 0, 0, 0, 0, 0);
                since = now;
            }
        }
        let ms = (rt::now() - opened) / 1000;
        info!("cuffie: microfono, sessione di {ms} ms: {all} pacchetti, {wrong} errori, {count} campioni ({} al secondo)", count * 1000 / ms.max(1));
    }
}

/// I tasti: un rapporto ogni volta che cambiano. Volume su e giù e muto diventano richieste per [`manage`]; play si
/// scrive solo nel registro, per ora. Senza tasti non torna mai.
async fn press<P: UsbPipe<pipe::Interrupt, pipe::In>>(buttons: Option<&mut (P, rusty_uac::hid::Keys, u16)>, ask: &Ask) -> PipeError {
    let Some((pipe, keys, size)) = buttons else {
        return core::future::pending().await;
    };
    let mut report = [0u8; 64];
    let size = (*size as usize).min(report.len());
    let mut before = rusty_uac::hid::Pressed::default();
    loop {
        match pipe.request_in(&mut report[..size]).await {
            Ok(n) => {
                let now = keys.read(&report[..n]);
                if now != before {
                    info!("cuffie: tasti {now:?} (rapporto {:02x?})", &report[..n.min(8)]);
                }
                if now.up && !before.up {
                    ask.steps.set(ask.steps.get() + 1);
                }
                if now.down && !before.down {
                    ask.steps.set(ask.steps.get() - 1);
                }
                if now.mute && !before.mute {
                    ask.mute.set(true);
                }
                before = now;
            }
            Err(PipeError::Disconnected) => return PipeError::Disconnected,
            Err(e) => {
                warn!("cuffie: tasti illeggibili ({e:?})");
                pause(100_000).await;
            }
        }
    }
}
