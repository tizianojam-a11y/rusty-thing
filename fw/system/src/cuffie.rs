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
//! Il driver host di esp-hal (`embassy-usb-synopsys-otg`) conta il tempo con `embassy-time`: l'orologio è qui, sopra
//! `rusty_rt`, e lo usa solo questo task (vedi [`Clock`]).

use core::{
    cell::Cell,
    future::Future,
    pin::pin,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    task::{Context, Poll, Waker},
};
use critical_section::Mutex;
use embassy_futures::select::{Either, select};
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
use rusty_uac::{Device, Pace, Speaker, Sync, Version, setup};

/// Il tubo dal suono all'USB: 16 KB, 85 ms di stereo a 16 bit.
pub const MEMORY: usize = 16 * 1024;
/// Quadri (un campione per canale) che si vogliono davanti all'USB, e la banda intorno.
const TARGET: usize = 720;
const HIGH: usize = TARGET + 480;
const LOW: usize = 240;
/// L'indirizzo che si dà al dispositivo: ce n'è uno solo.
const ADDRESS: u8 = 1;
/// Byte al più di un pacchetto isocrono che si manda, e quadri che si preparano.
const PACKET: usize = 1024;
const FRAMES: usize = 256;

static RING: Pipe = Pipe::new();
static ON: AtomicBool = AtomicBool::new(false);
/// Quadri dati al tubo e quelli persi perché era pieno, per il registro.
static GIVEN: AtomicU32 = AtomicU32::new(0);
static SPILLED: AtomicU32 = AtomicU32::new(0);

/// La memoria del tubo, lunga [`MEMORY`].
pub fn give_memory(memory: &'static mut [u8]) {
    RING.give(&mut memory[..MEMORY]);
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
/// chiesta all'orologio.
fn run<F: Future>(f: F) -> F::Output {
    let waker = rt::Task::current().waker();
    let mut cx = Context::from_waker(&waker);
    let mut f = pin!(f);
    loop {
        critical_section::with(|cs| NEXT.borrow(cs).set(u64::MAX));
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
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
    run(watch(usb))
}

async fn watch(usb: USB_HS<'static>) -> ! {
    let mut host = Driver::new(Usb::new_hs(usb));
    info!("cuffie: porta USB ad alta velocità accesa come host, in attesa");
    loop {
        match host.wait_for_device_event().await {
            DeviceEvent::Connected(speed) => {
                info!("cuffie: collegato un dispositivo a {}", speed_name(speed));
                let alloc = host.allocator();
                match attach(&alloc, speed).await {
                    Ok(()) => info!("cuffie: flusso finito"),
                    Err(why) => warn!("cuffie: {why}"),
                }
                ON.store(false, Ordering::Release);
            }
            DeviceEvent::Disconnected => info!("cuffie: staccato"),
            DeviceEvent::Overcurrent => warn!("cuffie: troppa corrente sulla porta"),
            _ => {}
        }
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

/// Enumera, prepara e fa suonare. Torna quando il dispositivo se ne va o sbaglia.
async fn attach<A: UsbHostAllocator<'static>>(alloc: &A, speed: Speed) -> Result<(), Why> {
    let high = speed == Speed::High;
    let mut buf = [0u8; 1024];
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
    let product = text(&mut ep0, dev.product_name, &mut buf, &mut name).await;
    let manufacturer = text(&mut ep0, dev.manufacturer_name, &mut buf, &mut maker).await;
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
    let speaker = match rusty_uac::speaker(&buf[..n]) {
        Ok(s) => s,
        Err(why) => {
            info!("cuffie: nessuna uscita audio da usare ({why:?}); configurazione di {n} byte");
            dump(&buf[..n]);
            return Err(Why("non sono cuffie che si sanno usare", Fault::Plain));
        }
    };
    describe(&speaker, high);
    ep0.control_out(&setup::set_configuration(value), &[]).await.at("SET_CONFIGURATION rifiutato")?;
    volume(&mut ep0, &speaker).await;
    ep0.control_out(&setup::set_interface(speaker.interface, speaker.alt), &[]).await.at("SET_INTERFACE rifiutato")?;
    rate(&mut ep0, &speaker).await;
    drop(ep0);

    let data_info = EndpointInfo::new(speaker.data.address.into(), EndpointType::Isochronous, speaker.data.max_packet, interval(speed, speaker.data.interval));
    let mut data = alloc.alloc_pipe::<pipe::Isochronous, pipe::Out>(ADDRESS, &data_info, None).at("nessun canale per i dati")?;
    let mut back = match speaker.feedback {
        Some(fb) => {
            let info = EndpointInfo::new(fb.address.into(), EndpointType::Isochronous, fb.max_packet, interval(speed, fb.interval));
            Some(alloc.alloc_pipe::<pipe::Isochronous, pipe::In>(ADDRESS, &info, None).at("nessun canale per il ritorno")?)
        }
        None => None,
    };
    let frame = speaker.frame_bytes();
    let most = (speaker.data.max_packet as usize / frame).min(FRAMES).min(PACKET / frame);
    let period = speaker.data.period_us(high);
    let pace = Cell::new(Pace::new(rusty_uac::RATE, period, most));
    info!("cuffie: {} quadri ogni {period} us, al più {most} in un pacchetto", rusty_uac::RATE as u64 * period as u64 / 1_000_000);

    RING.clear();
    ON.store(true, Ordering::Release);
    let stats = Stats::default();
    let out = send(&mut data, &speaker, &pace, &stats);
    let fb = listen(back.as_mut(), high, &pace, &stats);
    let e = match select(out, fb).await {
        Either::First(e) | Either::Second(e) => e,
    };
    ON.store(false, Ordering::Release);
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

fn describe(s: &Speaker, high: bool) {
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
        0 => "uscita non capita",
        _ => "altra uscita",
    };
    info!(
        "cuffie: {version}, {terminal} (tipo {:#06x}); interfaccia {} alternativa {}, {} canali da {} byte ({} bit); endpoint {:#04x} {sync}, {} byte ogni {} us; ritorno {:?}",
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
    info!("cuffie: frequenze {:?}, orologio {:?}, volume {:?}", s.rates, s.clock, s.volume);
}

/// La configurazione in esadecimale, per capire un dispositivo che non si sa usare: sono solo descrittori USB.
fn dump(bytes: &[u8]) {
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
        info!("cuffie: config {:3}: {}", i * 32, core::str::from_utf8(&hex[..n]).unwrap_or(""));
    }
}

/// Toglie il muto e scrive nel registro il volume: il livello non si cambia, quello delle cuffie resta.
async fn volume<P: UsbPipe<pipe::Control, pipe::InOut>>(ep0: &mut P, s: &Speaker) {
    let Some(v) = s.volume else {
        info!("cuffie: niente muto né volume da regolare");
        return;
    };
    let channels = |first: u8| if first == 0 { 0..=0 } else { 1..=s.channels.max(1) };
    if let Some(level) = v.level {
        let mut b = [0u8; 8];
        let read = |ask| {
            let setup = setup::get_feature(s.version, setup::VOLUME, ask, level, v.unit, s.control);
            (setup, setup[6] as usize)
        };
        let (now, n) = read(setup::Ask::Now);
        let cur = ep0.control_in(&now, &mut b[..n]).await.ok().map(|_| i16::from_le_bytes([b[0], b[1]]));
        let (range, n) = read(setup::Ask::Most);
        let (least, most) = match ep0.control_in(&range, &mut b[..n]).await {
            // UAC2: quanti intervalli, poi minimo, massimo e passo.
            Ok(_) if s.version == Version::Two => (Some(i16::from_le_bytes([b[2], b[3]])), Some(i16::from_le_bytes([b[4], b[5]]))),
            Ok(_) => {
                let most = i16::from_le_bytes([b[0], b[1]]);
                let (min, n) = read(setup::Ask::Least);
                let least = ep0.control_in(&min, &mut b[..n]).await.ok().map(|_| i16::from_le_bytes([b[0], b[1]]));
                (least, Some(most))
            }
            Err(_) => (None, None),
        };
        // In 1/256 di dB: si scrive in decimi.
        let db = |v: Option<i16>| v.map(|v| v as i32 * 10 / 256);
        info!("cuffie: volume {:?} decimi di dB (da {:?} a {:?}), canale {level}", db(cur), db(least), db(most));
    }
    if let Some(first) = v.mute {
        for channel in channels(first) {
            if let Err(e) = ep0.control_out(&setup::set_feature(setup::MUTE, channel, v.unit, s.control), &[0]).await {
                warn!("cuffie: il muto del canale {channel} non si toglie ({e:?})");
            }
        }
    }
}

/// Chiede 48 kHz e rilegge.
async fn rate<P: UsbPipe<pipe::Control, pipe::InOut>>(ep0: &mut P, s: &Speaker) {
    let clock = s.clock.unwrap_or(0);
    let can = match s.version {
        Version::One => s.rate_control,
        Version::Two => s.clock.is_some(),
    };
    if !can {
        info!("cuffie: la frequenza non si sceglie");
        return;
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
async fn send<P: UsbPipe<pipe::Isochronous, pipe::Out>>(data: &mut P, s: &Speaker, pace: &Cell<Pace>, st: &Stats) -> PipeError {
    let frame = s.frame_bytes();
    let mut raw = [0u8; 4 * FRAMES];
    let mut samples = [0i16; 2 * FRAMES];
    let mut packet = [0u8; PACKET];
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
        let len = rusty_uac::pack(&samples[..2 * n], s.channels, s.bytes, &mut packet);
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
