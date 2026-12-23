//! Le richieste di controllo: gli 8 byte del pacchetto SETUP (USB 2.0 §9.3): `bmRequestType`, `bRequest`, `wValue`,
//! `wIndex`, `wLength`, little endian.
//!
//! Codici: ch9.h (`USB_REQ_*`) e audio.h (`UAC_SET_CUR` 0x01, `UAC_GET_CUR` 0x81, `UAC_GET_MIN` 0x82, `UAC_GET_MAX` 0x83;
//! `UAC_FU_MUTE` 1, `UAC_FU_VOLUME` 2; `UAC_EP_CS_ATTR_SAMPLE_RATE` 1); audio-v2.h (`UAC2_CS_CUR` 1, `UAC2_CS_RANGE` 2,
//! `UAC2_CS_CONTROL_SAM_FREQ` 1). Nelle richieste audio `wValue` è controllo e canale, `wIndex` unità e interfaccia (o
//! l'endpoint, per la frequenza della UAC1).

use crate::Version;

pub type Setup = [u8; 8];

const fn make(kind: u8, request: u8, value: u16, index: u16, length: u16) -> Setup {
    let (v, i, l) = (value.to_le_bytes(), index.to_le_bytes(), length.to_le_bytes());
    [kind, request, v[0], v[1], i[0], i[1], l[0], l[1]]
}

// bmRequestType: direzione (bit 7), tipo (6..5: standard 0, classe 1), destinatario (4..0: dispositivo 0, interfaccia 1,
// endpoint 2).
const IN_DEVICE: u8 = 0x80;
const OUT_DEVICE: u8 = 0x00;
const OUT_INTERFACE: u8 = 0x01;
const CLASS_OUT_INTERFACE: u8 = 0x21;
const CLASS_IN_INTERFACE: u8 = 0xA1;
const CLASS_OUT_ENDPOINT: u8 = 0x22;
const CLASS_IN_ENDPOINT: u8 = 0xA2;

const GET_DESCRIPTOR: u8 = 0x06;
const SET_ADDRESS: u8 = 0x05;
const SET_CONFIGURATION: u8 = 0x09;
const SET_INTERFACE: u8 = 0x0B;

const SET_CUR: u8 = 0x01;
const GET_CUR: u8 = 0x81;
const GET_MIN: u8 = 0x82;
const GET_MAX: u8 = 0x83;
const CUR2: u8 = 0x01;
const RANGE2: u8 = 0x02;

/// Il selettore della frequenza: `UAC_EP_CS_ATTR_SAMPLE_RATE` (UAC1, sull'endpoint) e `UAC2_CS_CONTROL_SAM_FREQ`.
const SAMPLE_RATE: u16 = 0x01;
pub const MUTE: u8 = 0x01;
pub const VOLUME: u8 = 0x02;

/// La lingua delle stringhe: inglese degli Stati Uniti, quella che quasi tutti hanno.
pub const ENGLISH: u16 = 0x0409;

/// GET_DESCRIPTOR: `kind` (`DEVICE`, `CONFIG`, `STRING`), il numero, al più `length` byte.
pub const fn descriptor(kind: u8, index: u8, length: u16) -> Setup {
    make(IN_DEVICE, GET_DESCRIPTOR, (kind as u16) << 8 | index as u16, 0, length)
}

/// GET_DESCRIPTOR di una stringa nella lingua `language`.
pub const fn string(index: u8, language: u16, length: u16) -> Setup {
    make(IN_DEVICE, GET_DESCRIPTOR, (crate::STRING as u16) << 8 | index as u16, language, length)
}

pub const fn set_address(address: u8) -> Setup {
    make(OUT_DEVICE, SET_ADDRESS, address as u16, 0, 0)
}

pub const fn set_configuration(value: u8) -> Setup {
    make(OUT_DEVICE, SET_CONFIGURATION, value as u16, 0, 0)
}

pub const fn set_interface(interface: u8, alt: u8) -> Setup {
    make(OUT_INTERFACE, SET_INTERFACE, alt as u16, interface as u16, 0)
}

/// Mette la frequenza: la UAC1 la chiede all'endpoint (3 byte), la UAC2 all'orologio (4 byte). I dati sono
/// [`rate_bytes`].
pub const fn set_rate(version: Version, endpoint: u8, control: u8, clock: u8) -> Setup {
    match version {
        Version::One => make(CLASS_OUT_ENDPOINT, SET_CUR, SAMPLE_RATE << 8, endpoint as u16, 3),
        Version::Two => make(CLASS_OUT_INTERFACE, CUR2, SAMPLE_RATE << 8, (clock as u16) << 8 | control as u16, 4),
    }
}

/// Legge la frequenza in uso.
pub const fn get_rate(version: Version, endpoint: u8, control: u8, clock: u8) -> Setup {
    match version {
        Version::One => make(CLASS_IN_ENDPOINT, GET_CUR, SAMPLE_RATE << 8, endpoint as u16, 3),
        Version::Two => make(CLASS_IN_INTERFACE, CUR2, SAMPLE_RATE << 8, (clock as u16) << 8 | control as u16, 4),
    }
}

/// Le frequenze che l'orologio della UAC2 sa fare (RANGE): 2 byte di quanti intervalli, poi per ognuno minimo, massimo e
/// passo da 4 byte. Si leggono con [`rate_ranges`].
pub const fn rate_range(control: u8, clock: u8, length: u16) -> Setup {
    make(CLASS_IN_INTERFACE, RANGE2, SAMPLE_RATE << 8, (clock as u16) << 8 | control as u16, length)
}

/// Gli intervalli della risposta a [`rate_range`]: (minimo, massimo, passo), quelli arrivati interi.
pub fn rate_ranges(bytes: &[u8]) -> impl Iterator<Item = (u32, u32, u32)> + '_ {
    let n = bytes.get(..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize);
    bytes.get(2..).unwrap_or(&[]).chunks_exact(12).take(n).map(|c| {
        let w = |i: usize| u32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
        (w(0), w(4), w(8))
    })
}

/// I byte della frequenza per [`set_rate`], e quanti sono.
pub const fn rate_bytes(version: Version, rate: u32) -> ([u8; 4], usize) {
    (rate.to_le_bytes(), if matches!(version, Version::One) { 3 } else { 4 })
}

/// La frequenza dai byte di [`get_rate`].
pub fn rate_from(bytes: &[u8]) -> u32 {
    let mut b = [0; 4];
    let n = bytes.len().min(4);
    b[..n].copy_from_slice(&bytes[..n]);
    u32::from_le_bytes(b)
}

/// Cosa chiedere a un controllo dell'unità del volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Now,
    Least,
    Most,
}

/// Legge muto (1 byte) o volume (2 byte, in 1/256 dB con segno) di un canale. Nella UAC2 minimo e massimo arrivano
/// insieme da RANGE: 2 byte di quanti intervalli, poi minimo, massimo e passo (2 byte l'uno per il volume).
pub const fn get_feature(version: Version, what: u8, ask: Ask, channel: u8, unit: u8, control: u8) -> Setup {
    let length = if what == MUTE { 1 } else { 2 };
    let (request, length) = match (version, ask) {
        (Version::One, Ask::Now) => (GET_CUR, length),
        (Version::One, Ask::Least) => (GET_MIN, length),
        (Version::One, Ask::Most) => (GET_MAX, length),
        (Version::Two, Ask::Now) => (CUR2, length),
        (Version::Two, _) => (RANGE2, 2 + 3 * length),
    };
    make(CLASS_IN_INTERFACE, request, (what as u16) << 8 | channel as u16, (unit as u16) << 8 | control as u16, length)
}

/// Cambia muto (dati: 1 byte, 0 o 1) o volume (dati: 2 byte) di un canale.
pub const fn set_feature(what: u8, channel: u8, unit: u8, control: u8) -> Setup {
    let length = if what == MUTE { 1 } else { 2 };
    // SET_CUR della UAC1 e CUR della UAC2 hanno lo stesso numero, 1.
    make(CLASS_OUT_INTERFACE, SET_CUR, (what as u16) << 8 | channel as u16, (unit as u16) << 8 | control as u16, length)
}

/// GET_DESCRIPTOR del descrittore dei rapporti di un'interfaccia HID (HID 1.11 §7.1.1: all'interfaccia, tipo 0x22).
pub const fn report_descriptor(interface: u8, length: u16) -> Setup {
    make(IN_DEVICE | OUT_INTERFACE, GET_DESCRIPTOR, (crate::hid::REPORT as u16) << 8, interface as u16, length)
}

/// SET_IDLE a 0 (HID 1.11 §7.2.4): un rapporto solo quando qualcosa cambia.
pub const fn set_idle(interface: u8) -> Setup {
    make(CLASS_OUT_INTERFACE, 0x0A, 0, interface as u16, 0)
}
