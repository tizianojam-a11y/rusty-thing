//! Il Bluetooth LE: comandi HCI, annunci dei dispositivi vicini, e quando cercarli.
//!
//! Il chip radio contiene solo il controller; tutto il resto tocca a noi. Comandi ed eventi sono
//! quelli della Bluetooth Core Specification 5.4, volume 4 parte E (sotto: "Core 7.x"); i dati degli
//! annunci e i codici dei dispositivi sono negli Assigned Numbers (1.11 e 2.6).
//!
//! Sul filo il tipo di pacchetto va in due posti diversi: verso il chip sta nell'ultimo byte
//! dell'intestazione, dal chip è il primo byte del contenuto (`sdio_drv.c` e `slave_bt.c` di
//! ESP-Hosted 2.13.1). Fino alla 2.5.1 il firmware accende il controller da solo all'avvio; dalla
//! 2.5.2 andrebbe acceso con un comando in più.

use crate::frame::{HEADER, MAX_FRAME, header, kind};

const COMMAND: u8 = 1;
const EVENT: u8 = 4;

/// I comandi usati: gruppo nei 6 bit alti, numero nei 10 bassi.
mod opcode {
    pub const SET_EVENT_MASK: u16 = 0x0C01; // Core 7.3.1
    pub const RESET: u16 = 0x0C03; // 7.3.2
    pub const LE_SET_EVENT_MASK: u16 = 0x2001; // 7.8.1
    pub const LE_SET_SCAN_PARAMETERS: u16 = 0x200B; // 7.8.10
    pub const LE_SET_SCAN_ENABLE: u16 = 0x200C; // 7.8.11
}

/// Ciò che serve prima della prima ricerca, in ordine.
const SETUP: [(u16, &[u8]); 4] = [
    (opcode::RESET, &[]),
    // I valori di partenza più il bit 61: senza, gli eventi del Bluetooth LE non arrivano.
    (opcode::SET_EVENT_MASK, &0x2000_1FFF_FFFF_FFFF_u64.to_le_bytes()),
    // Solo gli annunci (bit 1).
    (opcode::LE_SET_EVENT_MASK, &0x02_u64.to_le_bytes()),
    // Attiva: si chiede anche la risposta, dove di solito sta il nome. In unità da 0,625 ms: ogni 100
    // ms si ascolta per 50, il resto del tempo l'antenna è del Wi-Fi.
    (opcode::LE_SET_SCAN_PARAMETERS, &[1, 160, 0, 80, 0, 0, 0]),
];

/// Quanto si aspetta la risposta a un comando: di solito arriva in un millisecondo.
const ANSWER_TIME: u64 = 2_000_000;
/// Il chip segnala ogni dispositivo una volta sola per ricerca, così il filo resta libero. Ricominciare
/// ogni tanto aggiorna i segnali e dice chi se n'è andato.
const ROUND: u64 = 4_000_000;
/// Chi tace da tanto non è più vicino. Più di tre giri: un annuncio si può perdere.
const FORGET: u64 = 15_000_000;
/// L'elenco cambia di continuo: lo si mostra al più due volte al secondo.
const NEWS: u64 = 500_000;

pub const MAX_DEVICES: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Class {
    #[default]
    Unknown,
    Keyboard,
    Mouse,
    Gamepad,
    /// Si usa per comandare, ma non dice come.
    Input,
    Audio,
    Watch,
    Phone,
    Computer,
}

impl Class {
    /// Dal codice "Appearance" (Assigned Numbers 2.6): categoria nei 10 bit alti.
    fn from_appearance(code: u16) -> Self {
        match (code >> 6, code & 63) {
            (1, _) => Self::Phone,
            (2, _) => Self::Computer,
            (3, _) => Self::Watch,
            (15, 1) => Self::Keyboard,
            (15, 2) => Self::Mouse,
            (15, 3 | 4) => Self::Gamepad,
            (15, _) => Self::Input,
            (33 | 37, _) => Self::Audio,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    /// Dal byte meno importante, come viaggia.
    pub address: [u8; 6],
    /// Indirizzo inventato dal dispositivo, che può cambiare ogni tanto.
    pub random: bool,
    pub class: Class,
    /// In dBm.
    pub signal: i8,
    name: [u8; 29],
    len: u8,
    /// Il nome è intero, non un'abbreviazione.
    complete: bool,
    seen: u64,
}

impl Device {
    const EMPTY: Self =
        Self { address: [0; 6], random: false, class: Class::Unknown, signal: 0, name: [0; 29], len: 0, complete: false, seen: 0 };

    /// Vuoto se il dispositivo non si presenta.
    pub fn name(&self) -> &[u8] {
        &self.name[..self.len as usize]
    }

    /// Legge i dati di un annuncio: pezzi da lunghezza, tipo, valore (Core volume 3 parte C, 11).
    fn read(&mut self, mut data: &[u8]) {
        while let [len, rest @ ..] = data {
            let Some((field, rest)) = rest.split_at_checked(*len as usize) else { return };
            data = rest;
            match field {
                [0x08 | 0x09, name @ ..] if !name.is_empty() && (field[0] == 0x09 || !self.complete) => {
                    // Qualcuno riempie il nome di zeri.
                    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len()).min(self.name.len());
                    self.name[..end].copy_from_slice(&name[..end]);
                    (self.len, self.complete) = (end as u8, field[0] == 0x09);
                }
                [0x19, a, b] => self.class = Class::from_appearance(u16::from_le_bytes([*a, *b])),
                // Elenco di servizi, anche incompleto: 0x1812 è "Human Interface Device".
                [0x02 | 0x03, ids @ ..] if self.class == Class::Unknown && ids.chunks_exact(2).any(|c| c == [0x12, 0x18]) => {
                    self.class = Class::Input;
                }
                _ => {}
            }
        }
    }
}

/// I dispositivi sentiti da poco, nell'ordine in cui sono comparsi.
struct Devices {
    list: [Device; MAX_DEVICES],
    count: usize,
}

impl Devices {
    fn hear(&mut self, address: [u8; 6], random: bool, signal: i8, data: &[u8], now: u64) {
        let known = self.list[..self.count].iter().position(|d| d.address == address && d.random == random);
        let at = known.unwrap_or_else(|| {
            if self.count < MAX_DEVICES {
                self.count += 1;
                return self.count - 1;
            }
            // Pieno: lascia il posto chi non ha nome, poi chi è più lontano.
            (0..MAX_DEVICES).min_by_key(|&i| (self.list[i].len > 0, self.list[i].signal)).unwrap_or(0)
        });
        let d = &mut self.list[at];
        if known.is_none() {
            *d = Device { address, random, ..Device::EMPTY };
        }
        // 127 = il chip non ha misurato. Il segnale balla anche da fermi: si mostra una media.
        if signal != 127 {
            d.signal = if d.signal == 0 { signal } else { ((d.signal as i32 * 3 + signal as i32) / 4) as i8 };
        }
        d.seen = now;
        d.read(data);
    }

    /// Toglie chi non si sente più; dice se è cambiato qualcosa.
    fn forget(&mut self, now: u64) -> bool {
        let before = self.count;
        let mut kept = 0;
        for i in 0..before {
            if now.saturating_sub(self.list[i].seen) < FORGET {
                self.list[kept] = self.list[i];
                kept += 1;
            }
        }
        self.count = kept;
        kept != before
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Non si cerca: il controller dorme.
    Off,
    Searching,
    /// Il chip non risponde ai comandi Bluetooth, o li rifiuta.
    Broken,
}

/// Cerca i dispositivi vicini finché lo si vuole. Dice cosa spedire e legge ciò che arriva.
pub struct Scanner {
    wanted: bool,
    /// Comandi di [`SETUP`] già riusciti.
    ready: usize,
    /// Il comando a cui il chip non ha ancora risposto, e fino a quando aspettare.
    waiting: Option<(u16, u64)>,
    scanning: bool,
    /// Quando è cominciato il giro in corso.
    since: u64,
    broken: bool,
    devices: Devices,
    changed: bool,
    told: u64,
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

impl Scanner {
    pub const fn new() -> Self {
        Self {
            wanted: false,
            ready: 0,
            waiting: None,
            scanning: false,
            since: 0,
            broken: false,
            devices: Devices { list: [Device::EMPTY; MAX_DEVICES], count: 0 },
            changed: false,
            told: 0,
        }
    }

    /// Il chip è ripartito: non sa più niente. Ciò che si voleva resta.
    pub fn restarted(&mut self) {
        (self.ready, self.waiting, self.scanning, self.broken) = (0, None, false, false);
        self.changed = true;
    }

    /// Comincia o smette di cercare. Chiederlo di nuovo dopo un guasto riprova da capo.
    pub fn want(&mut self, wanted: bool) {
        if wanted && (!self.wanted || self.broken) {
            self.devices.count = 0;
            if self.broken {
                self.restarted();
            }
        }
        self.wanted = wanted;
        self.changed = true;
        self.told = 0;
    }

    pub fn state(&self) -> State {
        match (self.broken, self.wanted) {
            (true, _) => State::Broken,
            (_, true) => State::Searching,
            _ => State::Off,
        }
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices.list[..self.devices.count]
    }

    /// C'è qualcosa di nuovo da mostrare. Vale una volta sola.
    pub fn news(&mut self, now: u64) -> bool {
        let tell = self.changed && now >= self.told + NEWS;
        if tell {
            (self.changed, self.told) = (false, now);
        }
        tell
    }

    /// Quando chiamare di nuovo [`Scanner::next`] e [`Scanner::news`], se prima non arriva niente.
    pub fn due(&self) -> u64 {
        let news = if self.changed { self.told + NEWS } else { u64::MAX };
        let act = match self.waiting {
            _ if self.broken => u64::MAX,
            Some((_, until)) => until,
            None if self.scanning && self.wanted => self.since + ROUND,
            None if self.scanning || self.wanted => 0,
            None => u64::MAX,
        };
        news.min(act)
    }

    /// Scrive in `buf` la prossima cornice da spedire e ne dà la lunghezza; 0 = niente da dire.
    pub fn next(&mut self, buf: &mut [u8; MAX_FRAME], now: u64) -> usize {
        match self.waiting {
            Some((_, until)) if now >= until => {
                (self.broken, self.waiting, self.changed) = (true, None, true);
                return 0;
            }
            Some(_) => return 0,
            None if self.broken => return 0,
            None => {}
        }
        let (code, params): (u16, &[u8]) = if self.scanning {
            if self.wanted && now < self.since + ROUND {
                return 0;
            }
            self.changed |= self.devices.forget(now);
            (opcode::LE_SET_SCAN_ENABLE, &[0, 0])
        } else if !self.wanted {
            return 0;
        } else if let Some(&step) = SETUP.get(self.ready) {
            step
        } else {
            (opcode::LE_SET_SCAN_ENABLE, &[1, 1])
        };
        self.waiting = Some((code, now + ANSWER_TIME));
        let len = 3 + params.len();
        buf[..HEADER].copy_from_slice(&header(kind::BLUETOOTH, len));
        buf[HEADER - 1] = COMMAND;
        buf[HEADER..HEADER + 2].copy_from_slice(&code.to_le_bytes());
        buf[HEADER + 2] = params.len() as u8;
        buf[HEADER + 3..HEADER + len].copy_from_slice(params);
        HEADER + len
    }

    /// Legge un pacchetto del controller: il contenuto di una cornice [`kind::BLUETOOTH`].
    pub fn arrived(&mut self, packet: &[u8], now: u64) {
        let [EVENT, code, len, body @ ..] = packet else { return };
        let Some(body) = body.get(..*len as usize) else { return };
        match (code, body) {
            // Command Complete (Core 7.7.14) e Command Status (7.7.15).
            (0x0E, &[_, a, b, status, ..]) | (0x0F, &[status, _, a, b]) => self.answered(u16::from_le_bytes([a, b]), status, now),
            // Hardware Error (7.7.16): il controller va preparato da capo.
            (0x10, _) => self.restarted(),
            // LE Advertising Report (7.7.65.2).
            (0x3E, [0x02, count, reports @ ..]) if self.scanning => self.reports(*count, reports, now),
            _ => {}
        }
    }

    fn answered(&mut self, code: u16, status: u8, now: u64) {
        if self.waiting.is_none_or(|w| w.0 != code) {
            return;
        }
        self.waiting = None;
        if code != opcode::LE_SET_SCAN_ENABLE {
            self.ready += 1;
        } else {
            // Spegnere una ricerca già spenta può dare errore, e va bene lo stesso.
            let off = core::mem::take(&mut self.scanning);
            if off {
                return;
            }
            (self.scanning, self.since) = (status == 0, now);
        }
        if status != 0 {
            (self.broken, self.changed) = (true, true);
        }
    }

    /// Uno o più annunci: tipo, tipo di indirizzo, indirizzo, lunghezza, dati, segnale.
    fn reports(&mut self, count: u8, mut data: &[u8], now: u64) {
        for _ in 0..count {
            let [_, kind, a0, a1, a2, a3, a4, a5, len, rest @ ..] = data else { return };
            let Some((content, [signal, rest @ ..])) = rest.split_at_checked(*len as usize) else { return };
            data = rest;
            self.devices.hear([*a0, *a1, *a2, *a3, *a4, *a5], kind & 1 != 0, *signal as i8, content, now);
            self.changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Frames;
    use std::{vec, vec::Vec};

    /// Ciò che lo scanner spedisce, come lo vede il chip: codice e parametri.
    fn sent(s: &mut Scanner, now: u64) -> Option<(u16, Vec<u8>)> {
        let mut buf = [0; MAX_FRAME];
        let n = s.next(&mut buf, now);
        let f = Frames::new(&buf[..n], false).next()?;
        assert_eq!((f.kind, buf[HEADER - 1]), (4, 1));
        assert_eq!(f.payload[2] as usize, f.payload.len() - 3);
        Some((u16::from_le_bytes([f.payload[0], f.payload[1]]), f.payload[3..].to_vec()))
    }

    fn complete(s: &mut Scanner, code: u16, status: u8, now: u64) {
        let [a, b] = code.to_le_bytes();
        s.arrived(&[4, 0x0E, 4, 1, a, b, status], now);
    }

    fn report(address: u8, data: &[u8], signal: i8) -> Vec<u8> {
        let mut v = vec![4, 0x3E, 12 + data.len() as u8, 2, 1, 0, 1, address, 0, 0, 0, 0, 0xC0, data.len() as u8];
        v.extend(data);
        v.push(signal as u8);
        v
    }

    fn searching() -> Scanner {
        let mut s = Scanner::new();
        s.want(true);
        while !s.scanning {
            let (code, _) = sent(&mut s, 0).unwrap();
            complete(&mut s, code, 0, 0);
        }
        s
    }

    #[test]
    fn says_nothing_until_asked() {
        let mut s = Scanner::new();
        assert_eq!((sent(&mut s, 0), s.due(), s.state()), (None, u64::MAX, State::Off));
    }

    #[test]
    fn one_command_at_a_time() {
        let mut s = Scanner::new();
        s.want(true);
        let want = [(0x0C03, 0), (0x0C01, 8), (0x2001, 8), (0x200B, 7), (0x200C, 2)];
        for (code, len) in want {
            let (got, params) = sent(&mut s, 5).unwrap();
            assert_eq!((got, params.len()), (code, len));
            assert_eq!(sent(&mut s, 6), None, "aspetta la risposta");
            complete(&mut s, 0x1234, 0, 6);
            assert_eq!(sent(&mut s, 6), None, "la risposta a un altro comando non conta");
            complete(&mut s, code, 0, 7);
        }
        assert!(s.scanning);
        // Finito il giro ci si ferma e si ricomincia.
        assert_eq!(sent(&mut s, 8), None);
        assert_eq!(sent(&mut s, 7 + ROUND), Some((0x200C, vec![0, 0])));
        complete(&mut s, 0x200C, 0, 8 + ROUND);
        assert_eq!(sent(&mut s, 8 + ROUND), Some((0x200C, vec![1, 1])));
        complete(&mut s, 0x200C, 0, 9 + ROUND);
        // E quando non serve più si spegne subito.
        s.want(false);
        assert_eq!(s.due(), 0);
        assert_eq!(sent(&mut s, 10 + ROUND), Some((0x200C, vec![0, 0])));
        complete(&mut s, 0x200C, 0x0C, 11 + ROUND);
        assert_eq!((sent(&mut s, 12 + ROUND), s.state()), (None, State::Off));
    }

    #[test]
    fn silence_and_refusals_are_told_and_can_be_retried() {
        for silent in [true, false] {
            let mut s = Scanner::new();
            s.want(true);
            let (code, _) = sent(&mut s, 0).unwrap();
            if silent {
                assert_eq!(s.due().max(ANSWER_TIME), ANSWER_TIME);
                assert_eq!(sent(&mut s, ANSWER_TIME), None);
            } else {
                complete(&mut s, code, 1, 0);
            }
            assert_eq!((s.state(), sent(&mut s, ANSWER_TIME + 1)), (State::Broken, None));
            s.want(false);
            s.want(true);
            assert_eq!(sent(&mut s, ANSWER_TIME + 2).unwrap().0, 0x0C03);
        }
    }

    #[test]
    fn announcement_and_its_answer_make_one_device() {
        let mut s = searching();
        // Servizio tastiera/mouse e nome abbreviato; poi, nella risposta, nome intero e tipo.
        s.arrived(&report(7, &[2, 1, 6, 3, 3, 0x12, 0x18, 3, 8, b'K', b'7'], -60), 10);
        assert_eq!((s.devices()[0].name(), s.devices()[0].class), (&b"K7"[..], Class::Input));
        s.arrived(&report(7, &[6, 9, b'K', b'7', b'8', b'0', 0, 3, 0x19, 0xC1, 0x03], -50), 20);
        s.arrived(&report(7, &[3, 8, b'K', b'7'], 127), 30);
        let [d] = s.devices() else { panic!() };
        assert_eq!((d.name(), d.class, d.signal, d.random), (&b"K780"[..], Class::Keyboard, -57, true));
        assert_eq!(d.address, [7, 0, 0, 0, 0, 0xC0]);
    }

    #[test]
    fn who_goes_silent_disappears() {
        let mut s = searching();
        s.arrived(&report(1, &[], -60), 0);
        s.arrived(&report(2, &[], -60), FORGET);
        sent(&mut s, FORGET + 1);
        assert_eq!(s.devices().iter().map(|d| d.address[0]).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_crowd_keeps_the_named_and_the_near() {
        let mut s = searching();
        s.arrived(&report(200, &[2, 9, b'A'], -99), 0);
        for i in 0..100 {
            s.arrived(&report(i, &[], -90 + i as i8 / 2), 0);
        }
        assert_eq!(s.devices().len(), MAX_DEVICES);
        assert!(s.devices().iter().any(|d| d.name() == b"A"));
        assert!(s.devices().iter().any(|d| d.address[0] == 99));
    }

    #[test]
    fn news_come_at_a_human_pace() {
        let mut s = searching();
        let now = 10_000_000;
        s.since = now;
        s.arrived(&report(1, &[], -60), now);
        assert!(s.news(now) && !s.news(now));
        s.arrived(&report(2, &[], -60), now + 1);
        assert!(!s.news(now + 1));
        assert_eq!(s.due(), now + NEWS);
        assert!(s.news(now + NEWS));
    }

    /// Dall'aria arriva di tutto: nessun pacchetto deve far cadere il sistema.
    #[test]
    fn garbage_is_harmless() {
        let mut s = searching();
        let mut x = 1u32;
        for _ in 0..200_000 {
            let mut p = [0u8; 48];
            for b in &mut p {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                *b = x as u8;
            }
            let len = p[47] as usize % 48;
            (p[0], p[1], p[3]) = (4, 0x3E, 2);
            p[2] %= 48;
            p[4] %= 4;
            s.arrived(&p[..len], 0);
        }
        for d in s.devices() {
            assert!(d.name().len() <= 29);
        }
    }
}
