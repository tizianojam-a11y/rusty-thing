//! I tasti delle cuffie: le interfacce HID (Human Interface Device) accanto all'audio. Si trovano nella configurazione
//! ([`interfaces`]); il loro descrittore dei rapporti ("report descriptor", HID 1.11 §6.2.2) dice dove stanno nei
//! pacchetti i tasti della pagina Consumer; [`Keys::read`] li legge da un rapporto.
//!
//! Codici da HID 1.11 (§6.2.2.4-7: oggetti principali, globali e locali) e da `include/linux/hid.h`
//! (`HID_DT_HID` 0x21, `HID_DT_REPORT` 0x22, `HID_UP_CONSUMER`); i tasti come li legge `drivers/hid/hid-input.c`:
//! 0xcd play/pausa, 0xe2 muto, 0xe9 volume su, 0xea volume giù.

/// `USB_INTERFACE_CLASS_HID`.
pub const CLASS: u8 = 3;
/// I descrittori della classe: quello HID (nella configurazione) e quello dei rapporti (si chiede a parte).
pub const HID: u8 = 0x21;
pub const REPORT: u8 = 0x22;

/// La pagina Consumer, e i suoi tasti che interessano.
const CONSUMER: u16 = 0x0c;
const PLAY: u16 = 0xcd;
const MUTE: u16 = 0xe2;
const UP: u16 = 0xe9;
const DOWN: u16 = 0xea;

/// Un'interfaccia HID: il numero, l'endpoint interrupt IN, la lunghezza del descrittore dei rapporti.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub endpoint: u8,
    pub max_packet: u16,
    pub interval: u8,
    pub report_length: u16,
}

/// Le interfacce HID della configurazione, al più 4.
pub fn interfaces(config: &[u8]) -> ([Interface; 4], usize) {
    let mut out = [Interface { number: 0, endpoint: 0, max_packet: 0, interval: 0, report_length: 0 }; 4];
    let mut n = 0;
    let mut current: Option<Interface> = None;
    let mut push = |i: Option<Interface>, out: &mut [Interface; 4]| {
        if let Some(i) = i
            && i.endpoint != 0
            && i.report_length != 0
            && n < out.len()
        {
            out[n] = i;
            n += 1;
        }
    };
    for d in crate::each(config) {
        match d[1] {
            crate::INTERFACE => {
                push(current.take(), &mut out);
                if crate::byte(d, 5) == CLASS {
                    current = Some(Interface { number: crate::byte(d, 2), endpoint: 0, max_packet: 0, interval: 0, report_length: 0 });
                }
            }
            // HID 1.11 §6.2.1: bNumDescriptors a 5, poi tipo (6) e lunghezza (7) di ognuno; il primo è quello dei rapporti.
            HID => {
                if let Some(i) = current.as_mut()
                    && crate::byte(d, 6) == REPORT
                {
                    i.report_length = crate::word(d, 7);
                }
            }
            crate::ENDPOINT => {
                if let Some(i) = current.as_mut()
                    && crate::byte(d, 2) & 0x80 != 0
                    && crate::byte(d, 3) & 3 == 3
                    && i.endpoint == 0
                {
                    i.endpoint = crate::byte(d, 2);
                    i.max_packet = crate::word(d, 4) & 0x7ff;
                    i.interval = crate::byte(d, 6);
                }
            }
            _ => {}
        }
    }
    push(current.take(), &mut out);
    (out, n)
}

/// I tasti premuti in un rapporto.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pressed {
    pub up: bool,
    pub down: bool,
    pub mute: bool,
    pub play: bool,
}

impl Pressed {
    fn set(&mut self, usage: u16) {
        match usage {
            UP => self.up = true,
            DOWN => self.down = true,
            MUTE => self.mute = true,
            PLAY => self.play = true,
            _ => {}
        }
    }

    pub fn any(&self) -> bool {
        self.up || self.down || self.mute || self.play
    }
}

/// Un campo di ingresso della pagina Consumer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    /// Un bit (o più) per un tasto: acceso se diverso da 0.
    Variable { report: u8, offset: u16, size: u8, usage: u16 },
    /// `count` posti da `size` bit, ognuno col numero di un tasto premuto: `usage = first + valore - logical_min`.
    Array { report: u8, offset: u16, size: u8, count: u8, first: u16, logical_min: i32 },
}

const FIELDS: usize = 8;

/// Dove stanno i tasti, dal descrittore dei rapporti.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    fields: [Option<Field>; FIELDS],
    /// I rapporti hanno un numero nel primo byte.
    numbered: bool,
}

impl Keys {
    /// Legge il descrittore dei rapporti; `None` se non c'è nessun tasto della pagina Consumer che interessa.
    pub fn parse(descriptor: &[u8]) -> Option<Self> {
        let mut keys = Keys { fields: [None; FIELDS], numbered: false };
        let mut count = 0;
        // Globali (§6.2.2.7).
        let (mut page, mut size, mut number, mut report, mut logical_min) = (0u16, 0u32, 0u32, 0u8, 0i32);
        // Locali (§6.2.2.8): si azzerano dopo ogni oggetto principale.
        let mut usages = [0u16; 16];
        let mut n_usages = 0;
        let (mut min, mut max): (Option<u32>, Option<u32>) = (None, None);
        // Bit già usati in ogni rapporto (per numero).
        let mut offsets = [0u16; 256];
        let mut i = 0;
        while i < descriptor.len() {
            let prefix = descriptor[i];
            if prefix == 0xfe {
                // Oggetto lungo (§6.2.2.3): bDataSize nel byte dopo.
                let len = *descriptor.get(i + 1)? as usize;
                i += 3 + len;
                continue;
            }
            let len = [0, 1, 2, 4][(prefix & 3) as usize];
            let data = descriptor.get(i + 1..i + 1 + len)?;
            i += 1 + len;
            let mut raw = [0u8; 4];
            raw[..len].copy_from_slice(data);
            let unsigned = u32::from_le_bytes(raw);
            let signed = match len {
                1 => data[0] as i8 as i32,
                2 => i16::from_le_bytes([data[0], data[1]]) as i32,
                _ => unsigned as i32,
            };
            let (kind, tag) = ((prefix >> 2) & 3, prefix >> 4);
            match (kind, tag) {
                // Principali: Input (8). Output, Feature, Collection ed End Collection non spostano i bit d'ingresso.
                (0, 8) => {
                    let flags = unsigned;
                    let bits = (size * number) as u16;
                    let at = offsets[report as usize];
                    let constant = flags & 1 != 0;
                    let variable = flags & 2 != 0;
                    if !constant && page == CONSUMER && size > 0 && size <= 16 {
                        if variable {
                            for k in 0..number {
                                let usage = if n_usages > 0 {
                                    Some(usages[(k as usize).min(n_usages - 1)] as u32)
                                } else {
                                    min.map(|m| m + k).filter(|u| max.is_none_or(|x| *u <= x))
                                };
                                if let Some(u) = usage
                                    && matches!(u as u16, UP | DOWN | MUTE | PLAY)
                                    && count < FIELDS
                                {
                                    keys.fields[count] = Some(Field::Variable { report, offset: at + (k * size) as u16, size: size as u8, usage: u as u16 });
                                    count += 1;
                                }
                            }
                        } else if count < FIELDS {
                            let first = min.or(if n_usages > 0 { Some(usages[0] as u32) } else { None }).unwrap_or(0) as u16;
                            keys.fields[count] = Some(Field::Array { report, offset: at, size: size as u8, count: number.min(255) as u8, first, logical_min });
                            count += 1;
                        }
                    }
                    offsets[report as usize] = at.wrapping_add(bits);
                    (n_usages, min, max) = (0, None, None);
                }
                (0, _) => (n_usages, min, max) = (0, None, None),
                // Globali: Usage Page (0), Logical Minimum (1), Report Size (7), Report ID (8), Report Count (9).
                (1, 0) => page = unsigned as u16,
                (1, 1) => logical_min = signed,
                (1, 7) => size = unsigned,
                (1, 8) => {
                    report = unsigned as u8;
                    keys.numbered = true;
                }
                (1, 9) => number = unsigned,
                // Locali: Usage (0), Usage Minimum (1), Usage Maximum (2). Un Usage di 4 byte porta anche la pagina.
                (2, 0) => {
                    if n_usages < usages.len() && (len < 4 || unsigned >> 16 == CONSUMER as u32) {
                        usages[n_usages] = unsigned as u16;
                        n_usages += 1;
                    }
                }
                (2, 1) => min = Some(unsigned & 0xffff),
                (2, 2) => max = Some(unsigned & 0xffff),
                _ => {}
            }
        }
        (count > 0).then_some(keys)
    }

    /// I tasti premuti in un rapporto arrivato dall'endpoint.
    pub fn read(&self, packet: &[u8]) -> Pressed {
        let mut pressed = Pressed::default();
        let (id, body) = if self.numbered {
            match packet.split_first() {
                Some((&id, body)) => (id, body),
                None => return pressed,
            }
        } else {
            (0, packet)
        };
        let bits = |offset: u16, size: u8| -> Option<u32> {
            let mut v = 0u32;
            for b in 0..size as usize {
                let at = offset as usize + b;
                let byte = *body.get(at / 8)?;
                v |= (((byte >> (at % 8)) & 1) as u32) << b;
            }
            Some(v)
        };
        for f in self.fields.iter().flatten() {
            match *f {
                Field::Variable { report, offset, size, usage } if report == id => {
                    if bits(offset, size).is_some_and(|v| v != 0) {
                        pressed.set(usage);
                    }
                }
                Field::Array { report, offset, size, count, first, logical_min } if report == id => {
                    for k in 0..count as u16 {
                        let Some(v) = bits(offset + k * size as u16, size) else { break };
                        // Il valore è firmato se lo è il minimo; 0 sotto il minimo vuol dire nessun tasto.
                        let v = if logical_min < 0 && size < 32 && v >> (size - 1) & 1 != 0 { v as i32 - (1 << size) } else { v as i32 };
                        if v != 0 || logical_min != 0 {
                            let usage = first as i32 + v - logical_min;
                            if usage > 0 {
                                pressed.set(usage as u16);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        pressed
    }
}
