//! Cuffie e casse USB (USB Audio Class 1.0 e 2.0): la parte che non tocca l'hardware.
//!
//! - [`setup`]: le richieste di controllo (gli 8 byte del pacchetto SETUP) per enumerare il dispositivo e preparare
//!   il suono: indirizzo, configurazione, impostazione alternativa, frequenza, muto e volume.
//! - [`Device`]: il descrittore del dispositivo.
//! - [`hid`]: i tasti delle cuffie (volume, muto, play), dalle interfacce HID.
//! - [`speaker`] e [`microphone`]: dal descrittore della configurazione, il flusso da usare ([`Stream`]), verso le
//!   cuffie o dal loro microfono: interfaccia e impostazione alternativa, endpoint dei dati e del ritorno (feedback),
//!   formato, frequenze, orologio (UAC2) e unità del volume.
//! - [`Pace`]: quanti quadri (un campione per canale) mettere in ogni pacchetto isocrono, anche secondo il ritorno
//!   delle cuffie che hanno un orologio loro.
//! - [`pack`] e [`unpack`]: dallo stereo a 16 bit del sistema al formato delle cuffie, e dal microfono al mono a 16 bit.
//!
//! Costanti e campi vengono da USB 2.0 (capitolo 9) e dalle due versioni della USB Audio Class, controllati sulle
//! intestazioni del kernel Linux: `include/uapi/linux/usb/ch9.h`, `include/uapi/linux/usb/audio.h` e
//! `include/linux/usb/audio-v2.h`.
#![no_std]

pub mod hid;
pub mod setup;

#[cfg(test)]
mod tests;

/// La frequenza del sistema (`rusty_audio::RATE`).
pub const RATE: u32 = 48_000;

// Tipi di descrittore (ch9.h: USB_DT_*). CS_* sono `USB_TYPE_CLASS | USB_DT_INTERFACE` ed `ENDPOINT`.
pub const DEVICE: u8 = 0x01;
pub const CONFIG: u8 = 0x02;
pub const STRING: u8 = 0x03;
const INTERFACE: u8 = 0x04;
const ENDPOINT: u8 = 0x05;
const CS_INTERFACE: u8 = 0x24;
const CS_ENDPOINT: u8 = 0x25;

/// `USB_CLASS_AUDIO`, e le due sottoclassi (audio.h).
const AUDIO: u8 = 1;
const CONTROL: u8 = 0x01;
const STREAMING: u8 = 0x02;
/// `bInterfaceProtocol` della UAC2 (`UAC_VERSION_2`); la UAC1 ha 0.
const PROTOCOL_V2: u8 = 0x20;

// Sottotipi dell'interfaccia di controllo (audio.h, audio-v2.h).
const INPUT_TERMINAL: u8 = 0x02;
const OUTPUT_TERMINAL: u8 = 0x03;
const MIXER_UNIT: u8 = 0x04;
const SELECTOR_UNIT: u8 = 0x05;
const FEATURE_UNIT: u8 = 0x06;
const CLOCK_SOURCE: u8 = 0x0a;
const CLOCK_SELECTOR: u8 = 0x0b;
const CLOCK_MULTIPLIER: u8 = 0x0c;

// Sottotipi dell'interfaccia di flusso e dell'endpoint (audio.h).
const AS_GENERAL: u8 = 0x01;
const FORMAT_TYPE: u8 = 0x02;
const FORMAT_TYPE_I: u8 = 0x01;
const PCM: u16 = 0x0001;
const EP_GENERAL: u8 = 0x01;
/// `UAC_EP_CS_ATTR_SAMPLE_RATE`: l'endpoint accetta la frequenza (UAC1).
const EP_SAMPLE_RATE: u8 = 0x01;

/// `UAC_TERMINAL_STREAMING`: il terminale che riceve il suono dall'USB.
const TERMINAL_STREAMING: u16 = 0x0101;

/// I tipi di uscita più comuni (audio.h e la tabella dei terminali della UAC).
pub const TERMINAL_SPEAKER: u16 = 0x0301;
pub const TERMINAL_HEADPHONES: u16 = 0x0302;

/// Il descrittore del dispositivo (ch9.h, `struct usb_device_descriptor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    /// `bcdUSB`.
    pub usb: u16,
    pub class: u8,
    /// `bMaxPacketSize0`: la misura dei pacchetti dell'endpoint 0.
    pub max_packet0: u8,
    pub vendor: u16,
    pub product: u16,
    /// Gli indici delle stringhe: 0 se non c'è.
    pub manufacturer_name: u8,
    pub product_name: u8,
    pub configurations: u8,
}

impl Device {
    /// Legge un descrittore del dispositivo. Bastano i primi 8 byte per `max_packet0`: il resto vale 0 se manca.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 8 || bytes[1] != DEVICE {
            return None;
        }
        let byte = |i: usize| bytes.get(i).copied().unwrap_or(0);
        let word = |i: usize| u16::from_le_bytes([byte(i), byte(i + 1)]);
        Some(Self {
            usb: word(2),
            class: byte(4),
            max_packet0: byte(7),
            vendor: word(8),
            product: word(10),
            manufacturer_name: byte(14),
            product_name: byte(15),
            configurations: byte(17),
        })
    }
}

/// La lunghezza totale di una configurazione, dai suoi primi 4 byte (`wTotalLength`), e il valore da dare a
/// SET_CONFIGURATION (`bConfigurationValue`, a 5).
pub fn config_length(bytes: &[u8]) -> Option<(u16, u8)> {
    if bytes.len() < 6 || bytes[1] != CONFIG {
        return None;
    }
    Some((u16::from_le_bytes([bytes[2], bytes[3]]), bytes[5]))
}

/// Il testo di una stringa USB (UTF-16LE) in ASCII: i caratteri fuori dall'ASCII stampabile diventano `?`.
pub fn ascii<'a>(bytes: &[u8], out: &'a mut [u8]) -> &'a str {
    let mut n = 0;
    if bytes.len() >= 2 && bytes[1] == STRING {
        let end = (bytes[0] as usize).min(bytes.len());
        for pair in bytes[2..end].as_chunks::<2>().0 {
            if n == out.len() {
                break;
            }
            let c = u16::from_le_bytes([pair[0], pair[1]]);
            out[n] = if (0x20..0x7f).contains(&c) { c as u8 } else { b'?' };
            n += 1;
        }
    }
    // Solo byte ASCII: si legge sempre.
    core::str::from_utf8(&out[..n]).unwrap_or("")
}

/// La versione della classe audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    One,
    Two,
}

/// Come l'endpoint dei dati segue l'orologio (USB 2.0 §5.12.4.1, bit 3..2 di `bmAttributes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sync {
    None,
    /// Le cuffie hanno un orologio loro e dicono quanti quadri vogliono sull'endpoint del ritorno.
    Async,
    /// Le cuffie seguono quanti quadri arrivano.
    Adaptive,
    /// Le cuffie seguono il ritmo dei pacchetti (SOF).
    Sync,
}

/// Un endpoint isocrono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// `bEndpointAddress`: il numero, e il bit 7 per IN.
    pub address: u8,
    /// Byte al più in un pacchetto (bit 10..0 di `wMaxPacketSize`).
    pub max_packet: u16,
    /// Pacchetti in più per microquadro ad alta velocità (bit 12..11): il driver host ne vuole 0.
    pub extra: u8,
    /// `bInterval`: un pacchetto ogni `2^(bInterval-1)` quadri (1 ms) o microquadri (125 us) ad alta velocità.
    pub interval: u8,
}

impl Endpoint {
    /// Microsecondi tra due pacchetti, a piena (`high` falso) o ad alta velocità.
    pub fn period_us(&self, high: bool) -> u32 {
        let exp = self.interval.clamp(1, 16) - 1;
        (if high { 125 } else { 1000 }) << exp
    }
}

/// Le frequenze che le cuffie dichiarano.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rates {
    /// UAC2: le frequenze si chiedono all'orologio; si prova.
    Ask,
    /// Un elenco (UAC1, al più 8 qui).
    List([u32; 8], u8),
    /// Un intervallo continuo (UAC1).
    Range(u32, u32),
}

impl Rates {
    pub fn has(&self, rate: u32) -> bool {
        match *self {
            Rates::Ask => true,
            Rates::List(list, n) => list[..n as usize].contains(&rate),
            Rates::Range(low, high) => (low..=high).contains(&rate),
        }
    }
}

/// Dove stanno muto e volume: l'unità e il canale (0 è quello generale; se è 1 si fanno anche gli altri).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub unit: u8,
    pub mute: Option<u8>,
    pub level: Option<u8>,
}

impl Volume {
    /// Da un'unità: muto e volume generali (`master`) o del primo canale (`first`); `None` se non ha né l'uno né l'altro.
    fn from(unit: u8, master: (bool, bool), first: (bool, bool)) -> Option<Self> {
        let pick = |general: bool, one: bool| if general { Some(0) } else if one { Some(1) } else { None };
        let (mute, level) = (pick(master.0, first.0), pick(master.1, first.1));
        (mute.is_some() || level.is_some()).then_some(Volume { unit, mute, level })
    }
}

/// Il flusso scelto: verso le cuffie ([`speaker`]) o dal microfono ([`microphone`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    pub version: Version,
    /// L'interfaccia di controllo: muto, volume e (UAC2) orologio passano da lei.
    pub control: u8,
    /// L'interfaccia di flusso, e l'impostazione alternativa che la accende (la 0 la spegne).
    pub interface: u8,
    pub alt: u8,
    pub data: Endpoint,
    pub sync: Sync,
    pub feedback: Option<Endpoint>,
    pub channels: u8,
    /// Byte per campione (`bSubframeSize` o `bSubslotSize`), e bit usati.
    pub bytes: u8,
    pub bits: u8,
    pub rates: Rates,
    /// UAC1: l'endpoint accetta la frequenza.
    pub rate_control: bool,
    /// UAC2: l'orologio che dà la frequenza.
    pub clock: Option<u8>,
    pub volume: Option<Volume>,
    /// Il tipo dell'uscita (`TERMINAL_*`) o, per il microfono, dell'ingresso; 0 se la catena non si capisce.
    pub terminal: u16,
}

impl Stream {
    /// Byte di un quadro.
    pub fn frame_bytes(&self) -> usize {
        self.channels as usize * self.bytes as usize
    }
}

/// Perché non c'è un'uscita da usare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Nessuna interfaccia audio.
    NotAudio,
    /// Interfacce audio, ma nessun flusso nella direzione chiesta (solo microfono, o niente microfono).
    NoOutput,
    /// Il flusso c'è, ma in un formato che qui non si sa fare (non PCM, o non a 48 kHz).
    NoFormat,
}

/// I descrittori uno dopo l'altro: si ferma a uno rotto.
fn each(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let len = *bytes.get(at)? as usize;
        if len < 2 || at + len > bytes.len() {
            return None;
        }
        let d = &bytes[at..at + len];
        at += len;
        Some(d)
    })
}

fn byte(d: &[u8], i: usize) -> u8 {
    d.get(i).copied().unwrap_or(0)
}

fn word(d: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([byte(d, i), byte(d, i + 1)])
}

fn long(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([byte(d, i), byte(d, i + 1), byte(d, i + 2), byte(d, i + 3)])
}

fn triple(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([byte(d, i), byte(d, i + 1), byte(d, i + 2), 0])
}

/// Un pezzo dell'interfaccia di controllo.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Input { terminal: u16, clock: u8 },
    Output { terminal: u16, source: u8, clock: u8 },
    Feature { source: u8, master: (bool, bool), first: (bool, bool) },
    Clock,
    ClockFrom(u8),
    /// Mixer e selettori: la catena si segue dal primo ingresso.
    Other(u8),
}

const ENTITIES: usize = 24;

/// L'interfaccia di controllo: versione, numero e i suoi pezzi.
struct Control {
    version: Version,
    number: u8,
    entities: [(u8, Option<Kind>); ENTITIES],
    count: usize,
}

impl Control {
    fn get(&self, id: u8) -> Option<Kind> {
        self.entities[..self.count].iter().find(|e| e.0 == id).and_then(|e| e.1)
    }

    fn add(&mut self, id: u8, kind: Kind) {
        if self.count < ENTITIES {
            self.entities[self.count] = (id, Some(kind));
            self.count += 1;
        }
    }

    /// Dall'ingresso `input` (il terminale che riceve dall'USB): l'uscita a cui arriva e la prima unità con muto o volume.
    fn path(&self, input: u8) -> (u16, Option<Volume>) {
        for &(_, kind) in &self.entities[..self.count] {
            let Some(Kind::Output { terminal, source, .. }) = kind else { continue };
            let mut at = source;
            let mut volume = None;
            for _ in 0..ENTITIES {
                if at == input {
                    return (terminal, volume);
                }
                match self.get(at) {
                    Some(Kind::Feature { source, master, first }) => {
                        if volume.is_none() {
                            volume = Volume::from(at, master, first);
                        }
                        at = source;
                    }
                    Some(Kind::Other(source)) => at = source,
                    _ => break,
                }
            }
        }
        (0, None)
    }

    /// Dal terminale di uscita verso l'USB, all'indietro da `source`: l'ingresso da cui viene (il microfono) e la prima
    /// unità con muto o volume.
    fn back(&self, mut at: u8) -> (u16, Option<Volume>) {
        let mut volume = None;
        for _ in 0..ENTITIES {
            match self.get(at) {
                Some(Kind::Input { terminal, .. }) => return (terminal, volume),
                Some(Kind::Feature { source, master, first }) => {
                    if volume.is_none() {
                        volume = Volume::from(at, master, first);
                    }
                    at = source;
                }
                Some(Kind::Other(source)) => at = source,
                _ => break,
            }
        }
        (0, volume)
    }

    /// L'orologio vero dietro `id`: selettori e moltiplicatori si seguono (dal primo ingresso).
    fn clock(&self, mut id: u8) -> Option<u8> {
        for _ in 0..ENTITIES {
            match self.get(id)? {
                Kind::Clock => return Some(id),
                Kind::ClockFrom(from) => id = from,
                _ => return None,
            }
        }
        None
    }
}

/// Un'impostazione alternativa di un'interfaccia di flusso, mentre la si legge.
#[derive(Clone, Copy)]
struct Alt {
    interface: u8,
    alt: u8,
    link: u8,
    pcm: bool,
    format: bool,
    channels: u8,
    bytes: u8,
    bits: u8,
    rates: Rates,
    rate_control: bool,
    data: Option<(Endpoint, Sync)>,
    feedback: Option<Endpoint>,
    /// UAC1: `bSynchAddress` dell'endpoint dei dati, l'indirizzo del ritorno (i descrittori USB 1.1 non hanno i bit d'uso).
    synch: u8,
}

/// Legge l'interfaccia di controllo audio: la prima trovata.
fn control(config: &[u8]) -> Option<Control> {
    let mut found: Option<Control> = None;
    let mut inside = false;
    for d in each(config) {
        match d[1] {
            INTERFACE => {
                if found.is_some() && inside {
                    break;
                }
                inside = byte(d, 5) == AUDIO && byte(d, 6) == CONTROL;
                if inside {
                    let version = if byte(d, 7) == PROTOCOL_V2 { Version::Two } else { Version::One };
                    found = Some(Control { version, number: byte(d, 2), entities: [(0, None); ENTITIES], count: 0 });
                }
            }
            CS_INTERFACE if inside => {
                let Some(c) = found.as_mut() else { continue };
                let two = c.version == Version::Two;
                let id = byte(d, 3);
                match byte(d, 2) {
                    INPUT_TERMINAL => c.add(id, Kind::Input { terminal: word(d, 4), clock: if two { byte(d, 7) } else { 0 } }),
                    OUTPUT_TERMINAL => c.add(id, Kind::Output { terminal: word(d, 4), source: byte(d, 7), clock: if two { byte(d, 8) } else { 0 } }),
                    FEATURE_UNIT => {
                        let source = byte(d, 4);
                        // UAC1: bControlSize a 5, i controlli da 6 (bit 0 muto, bit 1 volume). UAC2: 4 byte per canale da
                        // 5, due bit per controllo (D1..0 muto, D3..2 volume); 0b11 vuol dire che si possono cambiare.
                        let (master, first) = if two {
                            let can = |c: u32, shift: u32| (c >> shift) & 3 == 3;
                            let (m, f) = (long(d, 5), long(d, 9));
                            ((can(m, 0), can(m, 2)), (can(f, 0), can(f, 2)))
                        } else {
                            let size = byte(d, 5).max(1) as usize;
                            let (m, f) = (byte(d, 6), byte(d, 6 + size));
                            ((m & 1 != 0, m & 2 != 0), (f & 1 != 0, f & 2 != 0))
                        };
                        c.add(id, Kind::Feature { source, master, first });
                    }
                    MIXER_UNIT | SELECTOR_UNIT => {
                        // Il primo ingresso: dopo bNrInPins (a 4), a 5.
                        c.add(id, Kind::Other(byte(d, 5)));
                    }
                    CLOCK_SOURCE if two => c.add(id, Kind::Clock),
                    CLOCK_SELECTOR if two => c.add(id, Kind::ClockFrom(byte(d, 5))),
                    CLOCK_MULTIPLIER if two => c.add(id, Kind::ClockFrom(byte(d, 4))),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    found
}

/// Sceglie l'uscita da una configurazione (`GET_DESCRIPTOR(CONFIGURATION)` intera): stereo e 16 bit se c'è, a 48 kHz.
pub fn speaker(config: &[u8]) -> Result<Stream, Why> {
    stream(config, false)
}

/// Sceglie il microfono da una configurazione: mono e 16 bit se c'è, a 48 kHz.
pub fn microphone(config: &[u8]) -> Result<Stream, Why> {
    stream(config, true)
}

/// Il flusso verso le cuffie (`inbound` falso: il terminale legato è un ingresso dall'USB) o dal microfono (vero: è
/// un'uscita verso l'USB).
fn stream(config: &[u8], inbound: bool) -> Result<Stream, Why> {
    let control = control(config).ok_or(Why::NotAudio)?;
    let two = control.version == Version::Two;
    let mut best: Option<(u32, Stream)> = None;
    let mut any_output = false;
    let mut current: Option<Alt> = None;
    let finish = |alt: Option<Alt>, best: &mut Option<(u32, Stream)>, any_output: &mut bool| {
        let Some(a) = alt else { return };
        let Some((data, sync)) = a.data else { return };
        let (clock, (terminal, volume)) = match (control.get(a.link), inbound) {
            (Some(Kind::Input { terminal: TERMINAL_STREAMING, clock }), false) => (clock, control.path(a.link)),
            (Some(Kind::Output { terminal: TERMINAL_STREAMING, source, clock }), true) => (clock, control.back(source)),
            _ => return,
        };
        *any_output = true;
        if !a.pcm || !a.format || !(2..=4).contains(&a.bytes) || a.channels == 0 || !a.rates.has(RATE) || data.extra != 0 {
            return;
        }
        let speaker = Stream {
            version: control.version,
            control: control.number,
            interface: a.interface,
            alt: a.alt,
            data,
            sync,
            feedback: if sync == Sync::Async { a.feedback } else { None },
            channels: a.channels,
            bytes: a.bytes,
            bits: a.bits,
            rates: a.rates,
            rate_control: a.rate_control,
            clock: if two { control.clock(clock) } else { None },
            volume,
            terminal,
        };
        // Prima lo stereo per le cuffie e il mono per il microfono, poi i 16 bit (niente da convertire), poi meno byte.
        let channels = if inbound { 1 } else { 2 };
        let score = (if a.channels == channels { 100 } else { 0 }) + (if a.bytes == 2 { 10 } else { 0 }) + (5 - a.bytes as u32);
        if best.as_ref().is_none_or(|b| score > b.0) {
            *best = Some((score, speaker));
        }
    };
    for d in each(config) {
        match d[1] {
            INTERFACE => {
                finish(current.take(), &mut best, &mut any_output);
                if byte(d, 5) == AUDIO && byte(d, 6) == STREAMING && byte(d, 3) > 0 {
                    current = Some(Alt {
                        interface: byte(d, 2),
                        alt: byte(d, 3),
                        link: 0,
                        pcm: false,
                        format: false,
                        channels: 0,
                        bytes: 0,
                        bits: 0,
                        rates: Rates::Ask,
                        rate_control: false,
                        data: None,
                        feedback: None,
                        synch: 0,
                    });
                }
            }
            CS_INTERFACE => {
                let Some(a) = current.as_mut() else { continue };
                match byte(d, 2) {
                    AS_GENERAL => {
                        a.link = byte(d, 3);
                        if two {
                            a.pcm = byte(d, 5) == FORMAT_TYPE_I && long(d, 6) & 1 != 0;
                            a.channels = byte(d, 10);
                        } else {
                            a.pcm = word(d, 5) == PCM;
                        }
                    }
                    FORMAT_TYPE => {
                        a.format = byte(d, 3) == FORMAT_TYPE_I;
                        if two {
                            a.bytes = byte(d, 4);
                            a.bits = byte(d, 5);
                        } else {
                            a.channels = byte(d, 4);
                            a.bytes = byte(d, 5);
                            a.bits = byte(d, 6);
                            let n = byte(d, 7) as usize;
                            a.rates = if n == 0 {
                                Rates::Range(triple(d, 8), triple(d, 11))
                            } else {
                                let mut list = [0; 8];
                                let n = n.min(8).min((d.len().saturating_sub(8)) / 3);
                                for (i, r) in list.iter_mut().enumerate().take(n) {
                                    *r = triple(d, 8 + 3 * i);
                                }
                                Rates::List(list, n as u8)
                            };
                        }
                    }
                    _ => {}
                }
            }
            ENDPOINT => {
                let Some(a) = current.as_mut() else { continue };
                let attributes = byte(d, 3);
                if attributes & 3 != 1 {
                    continue; // non isocrono
                }
                let size = word(d, 4);
                let ep = Endpoint { address: byte(d, 2), max_packet: size & 0x7ff, extra: ((size >> 11) & 3) as u8, interval: byte(d, 6) };
                let usage = attributes & 0x30;
                if (ep.address & 0x80 != 0) == inbound && usage == 0x00 && a.data.is_none() {
                    let sync = match attributes & 0x0c {
                        0x04 => Sync::Async,
                        0x08 => Sync::Adaptive,
                        0x0c => Sync::Sync,
                        _ => Sync::None,
                    };
                    a.data = Some((ep, sync));
                    a.synch = byte(d, 8);
                } else if !inbound && ep.address & 0x80 != 0 && (usage == 0x10 || (a.synch != 0 && ep.address == a.synch)) {
                    a.feedback = Some(ep);
                }
            }
            CS_ENDPOINT => {
                let Some(a) = current.as_mut() else { continue };
                // Segue l'endpoint dei dati, prima di quello del ritorno.
                if byte(d, 2) == EP_GENERAL && !two && a.data.is_some() && a.feedback.is_none() {
                    a.rate_control = byte(d, 3) & EP_SAMPLE_RATE != 0;
                }
            }
            _ => {}
        }
    }
    finish(current.take(), &mut best, &mut any_output);
    match best {
        Some((_, s)) => Ok(s),
        None if any_output => Err(Why::NoFormat),
        None => Err(Why::NoOutput),
    }
}

/// Quanti quadri in ogni pacchetto. I conti sono in 16.16: quadri per pacchetto, con la parte frazionaria che si accumula.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    nominal: u32,
    per: u32,
    acc: u32,
    most: u32,
    period_us: u32,
}

impl Pace {
    /// `rate` quadri al secondo, un pacchetto ogni `period_us`, al più `most` quadri in un pacchetto.
    pub fn new(rate: u32, period_us: u32, most: usize) -> Self {
        let nominal = ((rate as u64 * period_us as u64) << 16).div_ceil(1_000_000) as u32;
        Self { nominal, per: nominal, acc: 0, most: most as u32, period_us }
    }

    /// I quadri del prossimo pacchetto.
    pub fn frames(&mut self) -> usize {
        self.acc += self.per;
        let n = (self.acc >> 16).min(self.most);
        self.acc -= n << 16;
        // Se `most` taglia, non si accumula un debito che poi esplode.
        self.acc = self.acc.min(2 << 16);
        n as usize
    }

    /// Quadri per pacchetto in 16.16, quelli seguiti ora.
    pub fn per_packet(&self) -> u32 {
        self.per
    }

    /// Il valore dell'endpoint del ritorno (USB 2.0 §5.12.4.2): a piena velocità 3 byte in 10.14, quadri per quadro
    /// USB (1 ms); ad alta velocità 4 byte in 16.16, quadri per microquadro (125 us). Alcune cuffie a piena velocità
    /// mandano 16.16 (lo prevede anche Linux): vale la lettura vicina al valore atteso, entro un ottavo. Dice se l'ha preso.
    pub fn feedback(&mut self, raw: &[u8], high: bool) -> bool {
        if raw.len() < 3 {
            return false;
        }
        let v = if raw.len() >= 4 { u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) } else { triple(raw, 0) };
        // Quanti periodi del valore (1 ms o 125 us) stanno in un pacchetto.
        let unit = if high { 125 } else { 1000 };
        let periods = (self.period_us / unit).max(1);
        let candidates = if high { [v, v] } else { [(v & 0xff_ffff) << 2, v] };
        for c in candidates {
            let per = c.saturating_mul(periods);
            let (low, high) = (self.nominal - self.nominal / 8, self.nominal + self.nominal / 8);
            if (low..=high).contains(&per) {
                self.per = per;
                return true;
            }
        }
        false
    }
}

/// Mette `frames` (stereo a 16 bit, sinistro e destro alternati) nel formato delle cuffie: `channels` canali da `bytes`
/// byte, little endian, allineati in alto. Con un canale va la media; dal terzo in poi, silenzio. Dice i byte scritti.
pub fn pack(frames: &[i16], channels: u8, bytes: u8, out: &mut [u8]) -> usize {
    let (channels, bytes) = (channels as usize, bytes as usize);
    let size = channels * bytes;
    let mut n = 0;
    for (pair, room) in frames.as_chunks::<2>().0.iter().zip(out.chunks_exact_mut(size)) {
        for c in 0..channels {
            let s = match (channels, c) {
                (1, _) => ((pair[0] as i32 + pair[1] as i32) / 2) as i16,
                (_, 0) => pair[0],
                (_, 1) => pair[1],
                _ => 0,
            };
            let slot = &mut room[c * bytes..(c + 1) * bytes];
            slot.fill(0);
            slot[bytes - 2..].copy_from_slice(&s.to_le_bytes());
        }
        n += size;
    }
    n
}

/// Dal formato del microfono al mono a 16 bit: `channels` canali da `bytes` byte, little endian; dei campioni si
/// prendono i 16 bit alti, e con più canali la media dei primi due. Dice i campioni scritti in `out`.
pub fn unpack(packet: &[u8], channels: u8, bytes: u8, out: &mut [i16]) -> usize {
    let (channels, bytes) = (channels.max(1) as usize, bytes.clamp(2, 4) as usize);
    let sample = |slot: &[u8]| i16::from_le_bytes([slot[bytes - 2], slot[bytes - 1]]);
    let mut n = 0;
    for (frame, o) in packet.chunks_exact(channels * bytes).zip(out.iter_mut()) {
        *o = if channels == 1 { sample(frame) } else { ((sample(frame) as i32 + sample(&frame[bytes..]) as i32) / 2) as i16 };
        n += 1;
    }
    n
}

/// Il volume dell'hardware (in 1/256 di dB, come lo dà l'UAC) e la percentuale della sua scala che si mostra.
pub mod scale {
    /// Il valore per una percentuale della scala da `least` a `most`.
    pub fn level(percent: u8, least: i16, most: i16) -> i16 {
        let span = most as i32 - least as i32;
        (least as i32 + span * percent.min(100) as i32 / 100) as i16
    }

    /// La percentuale per un valore, arrotondata: [`level`] e ritorno danno la stessa.
    pub fn percent(value: i16, least: i16, most: i16) -> u8 {
        let span = (most as i32 - least as i32).max(1);
        (((value as i32 - least as i32).clamp(0, span) * 100 + span / 2) / span) as u8
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn percent_and_level_round_trip() {
            // EarPods: uscita da −60 a 0 dB, microfono da −3 a +32 dB; e una scala di un solo passo.
            for (least, most) in [(-60 * 256, 0), (-3 * 256, 32 * 256), (0, 1)] {
                for p in 0..=100u8 {
                    if most - least < 100 && p % 100 != 0 {
                        continue;
                    }
                    assert_eq!(percent(level(p, least, most), least, most), p, "{p} {least} {most}");
                }
            }
            assert_eq!(level(50, -60 * 256, 0), -30 * 256);
            assert_eq!(level(0, -3 * 256, 32 * 256), -3 * 256);
            assert_eq!(percent(-8 * 256 - 16, -60 * 256, 0), 87);
            assert_eq!(percent(i16::MIN, -60 * 256, 0), 0);
        }
    }
}
