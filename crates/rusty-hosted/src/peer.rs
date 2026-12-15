//! Un gamepad Bluetooth LE: collegarsi, abbinarsi, cifrare, trovare i tasti e leggerli.
//!
//! Tre protocolli sullo stesso collegamento, ognuno col suo canale L2CAP (Core volume 3 parte A, 2.1):
//! ATT (4), che dà accesso ai dati del dispositivo; i segnali di L2CAP (5); la sicurezza, SMP (6).
//!
//! L'abbinamento è quello "legacy, just works" (Core volume 3 parte H, 2.3.5): chi ascoltasse proprio
//! in quel momento potrebbe ricavare le chiavi. Per un gamepad va bene; prima di accettare tastiere,
//! da cui passano le password, serve quello nuovo con le curve ellittiche.

use aes::{
    Aes128,
    cipher::{BlockEncrypt, KeyInit},
};
use rusty_hal::{Pad, button};

const ATT: u16 = 4;
const SIGNALS: u16 = 5;
const SECURITY: u16 = 6;

mod opcode {
    pub const DISCONNECT: u16 = 0x0406; // Core volume 4 parte E, 7.1.6
    pub const LE_CREATE_CONNECTION: u16 = 0x200D; // 7.8.12
    pub const LE_CREATE_CONNECTION_CANCEL: u16 = 0x200E; // 7.8.13
    pub const LE_CONNECTION_UPDATE: u16 = 0x2013; // 7.8.18
    pub const LE_ENABLE_ENCRYPTION: u16 = 0x2019; // 7.8.24
}

/// Quanto può durare ogni fase: trovare il dispositivo, poi abbinarsi e leggere com'è fatto.
const CONNECT_TIME: u64 = 20_000_000;
const PREPARE_TIME: u64 = 15_000_000;
const CLOSE_TIME: u64 = 3_000_000;
/// Dopo quanto si torna ad aspettare un gamepad abbinato che non si è riusciti a collegare.
const RETRY_TIME: u64 = 5_000_000;
const NEVER: u64 = u64::MAX;

type Key = [u8; 16];

/// AES-128 coi byte nell'ordine del filo, il contrario di quello di AES.
fn e(key: &Key, data: &Key) -> Key {
    let (mut key, mut block) = (*key, *data);
    key.reverse();
    block.reverse();
    let mut block = block.into();
    Aes128::new(&key.into()).encrypt_block(&mut block);
    let mut out: Key = block.into();
    out.reverse();
    out
}

fn xor(mut a: Key, b: Key) -> Key {
    a.iter_mut().zip(b).for_each(|(a, b)| *a ^= b);
    a
}

/// Il tipo di un attributo in 16 bit; 0 se è di quelli inventati dal costruttore. I tipi standard hanno
/// anche una forma lunga, con attorno sempre gli stessi byte (volume 3 parte B, 2.5.1). Il controller
/// Xbox al loro posto mette zeri: letto sul filo il 2026-12-15.
fn short(uuid: &[u8]) -> u16 {
    match uuid {
        [a, b] | [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, a, b, 0, 0] | [0xFB, 0x34, 0x9B, 0x5F, 0x80, 0, 0, 0x80, 0, 0x10, 0, 0, a, b, 0, 0] => u16::from_le_bytes([*a, *b]),
        _ => 0,
    }
}

/// Un indirizzo e il suo tipo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Address {
    pub bytes: [u8; 6],
    pub random: bool,
}

/// La prova di conoscere la chiave temporanea (zero): funzione `c1`, parte H 2.2.3.
fn confirm(random: Key, request: [u8; 7], response: [u8; 7], us: Address, them: Address) -> Key {
    let (mut p1, mut p2) = ([0; 16], [0; 16]);
    (p1[0], p1[1]) = (us.random as u8, them.random as u8);
    p1[2..9].copy_from_slice(&request);
    p1[9..].copy_from_slice(&response);
    p2[..6].copy_from_slice(&them.bytes);
    p2[6..12].copy_from_slice(&us.bytes);
    let key = [0; 16];
    e(&key, &xor(e(&key, &xor(random, p1)), p2))
}

/// La chiave che cifra l'abbinamento: funzione `s1`, parte H 2.2.4.
fn short_term_key(theirs: Key, ours: Key) -> Key {
    let mut r = [0; 16];
    r[..8].copy_from_slice(&ours[..8]);
    r[8..].copy_from_slice(&theirs[..8]);
    e(&[0; 16], &r)
}

/// Ciò che serve per ritrovare un dispositivo già abbinato. Non si può stampare: contiene la chiave.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Bond {
    pub address: Address,
    pub key: Key,
    pub rand: [u8; 8],
    pub ediv: u16,
}

impl Bond {
    /// La forma in cui si salva.
    pub fn to_bytes(&self) -> [u8; 33] {
        let mut b = [0; 33];
        b[..6].copy_from_slice(&self.address.bytes);
        b[6] = self.address.random as u8;
        b[7..23].copy_from_slice(&self.key);
        b[23..31].copy_from_slice(&self.rand);
        b[31..].copy_from_slice(&self.ediv.to_le_bytes());
        b
    }

    pub fn from_bytes(b: &[u8; 33]) -> Self {
        let mut bond = Self { address: Address { bytes: [0; 6], random: b[6] != 0 }, key: [0; 16], rand: [0; 8], ediv: u16::from_le_bytes([b[31], b[32]]) };
        bond.address.bytes.copy_from_slice(&b[..6]);
        bond.key.copy_from_slice(&b[7..23]);
        bond.rand.copy_from_slice(&b[23..31]);
        bond
    }
}

/// Il rapporto dei tasti dei controller Xbox via Bluetooth LE: 16 byte. I bit sono quelli della libreria
/// XboxControllerNotificationParser di asukiaaa, riscontrati il 2026-12-15 su un controller vero premendo
/// ogni tasto, tranne i due clic delle levette.
fn xbox(d: &[u8; 16]) -> Pad {
    use button::*;
    let word = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
    let axis = |i: usize| (word(i) ^ 0x8000) as i16;
    #[rustfmt::skip]
    const KEYS: [(usize, u8, u32); 12] = [
        (13, 0x01, A), (13, 0x02, B), (13, 0x08, X), (13, 0x10, Y), (13, 0x40, LB), (13, 0x80, RB),
        (14, 0x04, VIEW), (14, 0x08, MENU), (14, 0x10, HOME), (14, 0x20, LEFT_STICK), (14, 0x40, RIGHT_STICK),
        (15, 0x01, SHARE),
    ];
    // La croce: 0 ferma, poi da 1 a 8 in senso orario partendo dall'alto.
    const HAT: [u32; 9] = [0, UP, UP | RIGHT, RIGHT, RIGHT | DOWN, DOWN, DOWN | LEFT, LEFT, LEFT | UP];
    let keys = KEYS.iter().filter(|k| d[k.0] & k.1 != 0).fold(0, |sum, k| sum | k.2);
    Pad {
        left: (axis(0), axis(2)),
        right: (axis(4), axis(6)),
        triggers: (word(8).min(1023), word(10).min(1023)),
        buttons: keys | HAT.get(d[12] as usize).copied().unwrap_or(0),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Non si è fatto trovare, o ha smesso di rispondere a metà.
    NoAnswer,
    /// L'abbinamento non è riuscito: il codice SMP (parte H, 3.5.5), o 0 se la prova non torna.
    Pairing(u8),
    /// Non ha tasti da leggere.
    NotAPad,
    /// Il collegamento è caduto mentre lo si preparava: il codice HCI.
    Lost(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Off,
    /// Abbinato ma spento o lontano: si ricollega da solo appena si fa sentire.
    Waiting,
    Connecting,
    Connected,
    Failed(Fault),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Idle,
    /// Il chip cerca il dispositivo. `patient`: senza fretta e senza scadenza, perché è già abbinato.
    Connecting { patient: bool },
    Cancelling,
    Pairing,
    Encrypting,
    /// Si cercano i dati del gamepad, poi si chiede di riceverli.
    FindingService,
    FindingReports,
    Subscribing(usize),
    Ready,
    Closing,
}

/// Un comando per il controller: numero e parametri.
pub(crate) struct Command {
    pub code: u16,
    pub params: [u8; 28],
    pub len: usize,
}

impl Command {
    fn new(code: u16, parts: &[&[u8]]) -> Self {
        let (mut params, mut len) = ([0; 28], 0);
        for p in parts {
            params[len..len + p.len()].copy_from_slice(p);
            len += p.len();
        }
        Self { code, params, len }
    }
}

/// Il messaggio più lungo che si spedisce: 17 byte di SMP, più 4 di L2CAP e 4 di HCI.
const OUT: usize = 28;
/// Il più lungo che si accetta: ATT ne fa al massimo 23, perché non si contratta di più.
const IN: usize = 64;
const MAX_REPORTS: usize = 8;

pub struct Peer {
    step: Step,
    until: u64,
    target: Address,
    bond: Option<Bond>,
    /// L'abbinamento è appena cambiato: va salvato.
    bond_changed: bool,
    fault: Option<Fault>,
    us: [u8; 6],
    handle: u16,
    command: Option<Command>,
    out: [([u8; OUT], usize); 4],
    queued: usize,
    /// Il messaggio che sta arrivando a pezzi.
    inbox: [u8; IN],
    filled: usize,
    /// Il nostro numero a caso per l'abbinamento.
    ours: Key,
    request: [u8; 7],
    response: [u8; 7],
    promise: Key,
    /// La chiave arrivata, in attesa del suo numero.
    key: Option<Key>,
    service: (u16, u16),
    /// Dove si accendono le notifiche di ogni rapporto.
    switches: [u16; MAX_REPORTS],
    reports: usize,
    in_report: bool,
    /// Lunghezza dell'ultimo rapporto.
    heard: u8,
    pub(crate) pad: Pad,
    pub(crate) pad_changed: bool,
    pub(crate) changed: bool,
}

impl Peer {
    pub(crate) const fn new() -> Self {
        Self {
            step: Step::Idle,
            until: NEVER,
            target: Address { bytes: [0; 6], random: false },
            bond: None,
            bond_changed: false,
            fault: None,
            us: [0; 6],
            handle: 0,
            command: None,
            out: [([0; OUT], 0); 4],
            queued: 0,
            inbox: [0; IN],
            filled: 0,
            ours: [0; 16],
            request: [0; 7],
            response: [0; 7],
            promise: [0; 16],
            key: None,
            service: (0, 0),
            switches: [0; MAX_REPORTS],
            reports: 0,
            in_report: false,
            heard: 0,
            pad: Pad::IDLE,
            pad_changed: false,
            changed: false,
        }
    }

    pub(crate) fn set_us(&mut self, address: [u8; 6]) {
        self.us = address;
    }

    pub(crate) fn link(&self) -> (Link, Address) {
        let link = match self.step {
            Step::Idle | Step::Connecting { patient: true } | Step::Cancelling | Step::Closing => match (self.fault, self.bond) {
                (Some(f), _) => Link::Failed(f),
                (None, Some(_)) => Link::Waiting,
                (None, None) => Link::Off,
            },
            Step::Ready => Link::Connected,
            _ => Link::Connecting,
        };
        (link, self.target)
    }

    /// Il chip è ripartito: il collegamento non c'è più, l'abbinamento sì.
    pub(crate) fn restarted(&mut self) {
        self.command = None;
        self.rest(None);
    }

    /// Si torna a riposo, col gamepad fermo.
    fn rest(&mut self, fault: Option<Fault>) {
        if let Some(f) = fault {
            log::warn!("bluetooth: collegamento non riuscito in {:?}: {f:?}", self.step);
        }
        (self.step, self.until, self.fault, self.queued, self.filled) = (Step::Idle, NEVER, fault, 0, 0);
        self.pad_changed |= core::mem::take(&mut self.pad) != Pad::default();
        self.changed = true;
    }

    /// `ours`: 16 byte a caso, se servisse abbinarsi di nuovo.
    pub(crate) fn remember(&mut self, bond: Bond, ours: Key) {
        if self.step == Step::Idle {
            (self.bond, self.target, self.ours) = (Some(bond), bond.address, ours);
            self.changed = true;
        }
    }

    /// L'abbinamento da salvare, o da cancellare (`Some(None)`). Vale una volta sola.
    pub(crate) fn take_bond(&mut self) -> Option<Option<Bond>> {
        core::mem::take(&mut self.bond_changed).then_some(self.bond)
    }

    /// Serve il controller acceso e pronto.
    pub(crate) fn needs_radio(&self) -> bool {
        self.step != Step::Idle || self.bond.is_some()
    }

    /// Si sta collegando o è collegato: non è il momento di cercare altri dispositivi.
    pub(crate) fn busy(&self) -> bool {
        !matches!(self.step, Step::Idle | Step::Connecting { patient: true })
    }

    /// `ours`: 16 byte a caso, diversi ogni volta.
    pub(crate) fn connect(&mut self, to: Address, ours: Key, now: u64) {
        if self.busy() {
            return;
        }
        // Se lo si aspettava già con calma, prima va disdetto: poi si riparte di fretta.
        let waiting = self.step != Step::Idle;
        (self.target, self.ours, self.fault, self.changed) = (to, ours, None, true);
        if self.bond.is_some_and(|b| b.address != to) {
            self.bond = None; // un gamepad alla volta
        }
        (self.step, self.until) = (Step::Connecting { patient: false }, now + CONNECT_TIME);
        if waiting {
            self.command = Some(Command::new(opcode::LE_CREATE_CONNECTION_CANCEL, &[]));
        } else {
            self.create(false);
        }
    }

    /// Chiude e dimentica.
    pub(crate) fn forget(&mut self, now: u64) {
        self.bond_changed |= self.bond.take().is_some();
        (self.fault, self.changed) = (None, true);
        self.stop(None, now);
    }

    /// Chi si aspetta con calma si mette da parte mentre si cerca, e si riprende dopo.
    pub(crate) fn pause(&mut self, searching: bool, now: u64) {
        match (self.step, self.bond) {
            (Step::Connecting { patient: true }, _) if searching => self.stop(None, now),
            (Step::Idle, Some(b)) if !searching && self.fault.is_none() => {
                (self.target, self.step) = (b.address, Step::Connecting { patient: true });
                self.create(true);
            }
            _ => {}
        }
    }

    /// Qualcuno si è fatto sentire mentre si cercava: se è quello abbinato ci si collega.
    pub(crate) fn heard(&mut self, from: Address, now: u64) {
        if self.step == Step::Idle && self.fault.is_none() && self.bond.is_some_and(|b| b.address == from) {
            self.connect(from, self.ours, now);
        }
    }

    /// Interrompe ciò che c'è, e si ferma quando il chip lo conferma.
    fn stop(&mut self, fault: Option<Fault>, now: u64) {
        match self.step {
            Step::Idle => return,
            Step::Cancelling | Step::Closing => {}
            Step::Connecting { .. } => {
                self.step = Step::Cancelling;
                self.command = Some(Command::new(opcode::LE_CREATE_CONNECTION_CANCEL, &[]));
            }
            _ => {
                if let Some(f) = fault {
                    log::warn!("bluetooth: si chiude in {:?}: {f:?}", self.step);
                }
                self.step = Step::Closing;
                // 0x13: "chi sta da questa parte ha chiuso".
                self.command = Some(Command::new(opcode::DISCONNECT, &[&self.handle.to_le_bytes(), &[0x13]]));
            }
        }
        (self.fault, self.until, self.changed) = (fault, now + CLOSE_TIME, true);
    }

    fn create(&mut self, patient: bool) {
        // In unità da 0,625 ms: di fretta si ascolta metà del tempo; con calma 30 ms ogni 640.
        let scan: [u8; 4] = if patient { [0x00, 0x04, 0x30, 0x00] } else { [0x60, 0, 0x30, 0] };
        let Address { bytes, random } = self.target;
        self.command = Some(Command::new(
            opcode::LE_CREATE_CONNECTION,
            // Un giro ogni 7,5-15 ms (unità da 1,25), nessun giro saltato, e dopo 3 s di silenzio è perso.
            &[&scan, &[0, random as u8], &bytes, &[0], &[6, 0, 12, 0], &[0, 0], &[0x2C, 1], &[0; 4]],
        ));
    }

    /// Quando c'è da fare qualcosa, se prima non arriva niente.
    pub(crate) fn due(&self) -> u64 {
        if self.command.is_some() || self.queued > 0 { 0 } else { self.until }
    }

    pub(crate) fn tick(&mut self, now: u64) {
        if self.step == Step::Idle {
            if self.fault.is_some() && self.bond.is_some() {
                if self.until == NEVER {
                    self.until = now + RETRY_TIME;
                } else if now >= self.until {
                    (self.fault, self.until, self.changed) = (None, NEVER, true);
                }
            }
            return;
        }
        if now >= self.until {
            match self.step {
                // Nemmeno il chip risponde più: si riparte puliti.
                Step::Cancelling | Step::Closing => self.rest(self.fault),
                _ => self.stop(Some(Fault::NoAnswer), now),
            }
        }
    }

    pub(crate) fn take_command(&mut self) -> Option<Command> {
        self.command.take()
    }

    /// Il prossimo pacchetto di dati da spedire, con le intestazioni HCI e L2CAP.
    pub(crate) fn take_packet(&mut self, to: &mut [u8]) -> usize {
        if self.queued == 0 {
            return 0;
        }
        let (data, len) = self.out[0];
        self.out.rotate_left(1);
        self.queued -= 1;
        to[..len].copy_from_slice(&data[..len]);
        len
    }

    fn send(&mut self, channel: u16, parts: &[&[u8]]) {
        let Some((buf, len)) = self.out.get_mut(self.queued) else { return };
        let mut n = 8;
        for p in parts {
            buf[n..n + p.len()].copy_from_slice(p);
            n += p.len();
        }
        let size = n as u16;
        for (i, v) in [self.handle, size - 4, size - 8, channel].into_iter().enumerate() {
            buf[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        *len = n;
        self.queued += 1;
    }

    /// Il chip ha risposto a uno dei nostri comandi.
    pub(crate) fn answered(&mut self, code: u16, status: u8, now: u64) {
        match (code, status) {
            // Disdire può fallire perché il collegamento è appena riuscito: lo dirà il suo evento.
            (opcode::LE_CREATE_CONNECTION_CANCEL, _) | (_, 0) => {}
            (opcode::LE_CREATE_CONNECTION | opcode::DISCONNECT, _) => self.rest(Some(Fault::Lost(status))),
            (opcode::LE_ENABLE_ENCRYPTION, _) => self.stop(Some(Fault::Lost(status)), now),
            _ => {}
        }
    }

    /// Un evento del controller che non riguarda la ricerca.
    pub(crate) fn event(&mut self, code: u8, body: &[u8], now: u64) {
        let ours = |a: u8, b: u8| u16::from_le_bytes([a, b]) & 0xFFF == self.handle;
        match (code, body) {
            // LE Connection Complete (7.7.65.1).
            (0x3E, [0x01, status, a, b, ..]) => self.connected(*status, u16::from_le_bytes([*a, *b]), now),
            // Disconnection Complete (7.7.5).
            (0x05, &[0, a, b, reason]) if ours(a, b) => {
                log::info!("bluetooth: collegamento chiuso, motivo {reason:#x}");
                match self.step {
                    Step::Idle | Step::Connecting { .. } | Step::Cancelling => {}
                    Step::Closing => self.rest(self.fault),
                    // Spento o lontano: resta abbinato, e lo si aspetta.
                    Step::Ready => self.rest(None),
                    _ => self.rest(Some(Fault::Lost(reason))),
                }
            }
            // Encryption Change (7.7.8).
            (0x08, &[status, a, b, on]) if ours(a, b) && self.step == Step::Encrypting => match (status, on) {
                (0, 1..) => {
                    log::info!("bluetooth: cifrato");
                    self.step = Step::FindingService;
                    // Find By Type Value: i servizi primari (0x2800) di tipo HID (0x1812).
                    self.send(ATT, &[&[0x06, 1, 0, 0xFF, 0xFF, 0x00, 0x28, 0x12, 0x18]]);
                }
                // Ha dimenticato la nostra chiave, per esempio perché l'hanno abbinato ad altro: si rifà.
                (0x06, _) if self.bond.is_some() => {
                    (self.bond, self.bond_changed) = (None, true);
                    self.pair();
                }
                _ => self.stop(Some(Fault::Lost(status)), now),
            },
            _ => {}
        }
    }

    fn connected(&mut self, status: u8, handle: u16, now: u64) {
        match (self.step, status) {
            (Step::Connecting { .. } | Step::Cancelling, 0) => {
                log::info!("bluetooth: collegato, {}", if self.bond.is_some() { "chiave già nota" } else { "ci si abbina" });
                (self.handle, self.filled, self.queued, self.command) = (handle & 0xFFF, 0, 0, None);
                if self.step == Step::Cancelling {
                    self.step = Step::Ready; // arrivato mentre lo si disdiceva: si chiude
                    return self.stop(self.fault, now);
                }
                (self.until, self.changed) = (now + PREPARE_TIME, true);
                match self.bond {
                    Some(b) => self.encrypt(b.rand, b.ediv, b.key),
                    None => self.pair(),
                }
            }
            (Step::Cancelling, _) => self.rest(self.fault),
            // Disdetta l'attesa calma, si riparte di fretta.
            (Step::Connecting { patient: false }, 0x02) => self.create(false),
            (Step::Connecting { .. }, _) => self.rest(Some(Fault::Lost(status))),
            _ => {}
        }
    }

    fn encrypt(&mut self, rand: [u8; 8], ediv: u16, key: Key) {
        self.step = Step::Encrypting;
        self.command = Some(Command::new(opcode::LE_ENABLE_ENCRYPTION, &[&self.handle.to_le_bytes(), &rand, &ediv.to_le_bytes(), &key]));
    }

    fn pair(&mut self) {
        self.step = Step::Pairing;
        // Pairing Request: non abbiamo né tasti né schermo da usare qui (3), nessun dato per altre vie,
        // abbinamento che resta (1), chiavi da 16 byte; noi diciamo chi siamo (2), lui anche la sua
        // chiave (3). Un controller Xbox che non sa chi siamo resta collegato ma non manda i tasti:
        // xpadneo, docs/TROUBLESHOOTING.md, "Controller Keeps Blinking After Pairing".
        let request = [1, 3, 0, 1, 16, 2, 3];
        self.request = request;
        self.send(SECURITY, &[&request]);
    }

    /// Un pacchetto di dati (volume 4 parte E, 5.4.2): pezzi di messaggi L2CAP.
    pub(crate) fn data(&mut self, packet: &[u8], now: u64) {
        let [a, b, _, _, data @ ..] = packet else { return };
        let word = u16::from_le_bytes([*a, *b]);
        if word & 0xFFF != self.handle || matches!(self.step, Step::Idle | Step::Connecting { .. } | Step::Cancelling | Step::Closing) {
            return;
        }
        // Bit 12-13: 1 = continua il messaggio di prima.
        if word >> 12 & 3 != 1 {
            self.filled = 0;
        } else if self.filled == 0 {
            return;
        }
        let Some(room) = self.inbox.get_mut(self.filled..self.filled + data.len()) else {
            self.filled = 0;
            return;
        };
        room.copy_from_slice(data);
        self.filled += data.len();
        let inbox = self.inbox;
        let len = u16::from_le_bytes([inbox[0], inbox[1]]) as usize;
        if self.filled < 4 + len {
            return;
        }
        self.filled = 0;
        let message = &inbox[4..4 + len];
        match u16::from_le_bytes([inbox[2], inbox[3]]) {
            ATT => self.attribute(message, now),
            SIGNALS => self.signal(message),
            SECURITY => self.security(message, now),
            _ => {}
        }
    }

    fn security(&mut self, message: &[u8], now: u64) {
        let Some((&code, body)) = message.split_first() else { return };
        let them = self.target;
        let us = Address { bytes: self.us, random: false };
        match (code, self.step) {
            // Pairing Response. Le chiavi corte si rifiutano (codice 6).
            (2, Step::Pairing) if message.len() == 7 && message[4] < 16 => {
                self.send(SECURITY, &[&[5, 6]]);
                self.stop(Some(Fault::Pairing(6)), now);
            }
            (2, Step::Pairing) if message.len() == 7 => {
                self.response.copy_from_slice(message);
                let proof = confirm(self.ours, self.request, self.response, us, them);
                self.send(SECURITY, &[&[3], &proof]);
            }
            // La sua prova: si tiene da parte, e si scopre il nostro numero.
            (3, Step::Pairing) if body.len() == 16 => {
                self.promise.copy_from_slice(body);
                let ours = self.ours;
                self.send(SECURITY, &[&[4], &ours]);
            }
            (4, Step::Pairing) => {
                let Ok(theirs) = Key::try_from(body) else { return };
                if confirm(theirs, self.request, self.response, us, them) != self.promise {
                    self.send(SECURITY, &[&[5, 4]]);
                    return self.stop(Some(Fault::Pairing(0)), now);
                }
                self.encrypt([0; 8], 0, short_term_key(theirs, self.ours));
            }
            (5, _) => self.stop(Some(Fault::Pairing(body.first().copied().unwrap_or(0))), now),
            // A collegamento cifrato arrivano la chiave per le prossime volte e il suo numero.
            (6, Step::FindingService | Step::FindingReports | Step::Subscribing(_) | Step::Ready) => self.key = body.try_into().ok(),
            (7, _) if body.len() == 10 => {
                if let Some(key) = self.key.take() {
                    let mut rand = [0; 8];
                    rand.copy_from_slice(&body[2..]);
                    self.bond = Some(Bond { address: them, key, rand, ediv: u16::from_le_bytes([body[0], body[1]]) });
                    self.bond_changed = true;
                    log::info!("bluetooth: abbinato");
                }
                if self.response[6] & 2 == 0 {
                    self.introduce();
                }
            }
            // Chi è lui: lo si ritrova dal suo indirizzo, che i gamepad non cambiano. Era l'ultima delle
            // sue chiavi, e ora tocca alle nostre (parte H, 3.6.1).
            (9, _) if body.len() == 7 => self.introduce(),
            _ => {}
        }
    }

    /// Dice chi siamo, se l'altro lo ha accettato: Identity Information e Identity Address Information.
    fn introduce(&mut self) {
        if core::mem::take(&mut self.response[5]) & 2 == 0 {
            return;
        }
        // La chiave serve a riconoscere chi cambia indirizzo. Noi teniamo sempre lo stesso, quindi non
        // protegge niente: basta che sia diversa da zero.
        let irk = e(&self.ours, &[1; 16]);
        let us = self.us;
        self.send(SECURITY, &[&[8], &irk]);
        self.send(SECURITY, &[&[9, 0], &us]);
        log::info!("bluetooth: detto chi siamo");
    }

    /// I segnali di L2CAP (parte A, 4).
    fn signal(&mut self, message: &[u8]) {
        match message {
            // Chiede un altro ritmo: se ha senso si accetta e si passa al controller.
            [0x12, id, 8, 0, times @ ..] if times.len() == 8 => {
                let word = |i: usize| u16::from_le_bytes([times[i], times[i + 1]]);
                let (min, max, skip, timeout) = (word(0), word(2), word(4), word(6));
                let good = (6..=3200).contains(&max) && (6..=max).contains(&min) && skip < 500 && (10..=3200).contains(&timeout) && self.command.is_none();
                self.send(SIGNALS, &[&[0x13, *id, 2, 0, !good as u8, 0]]);
                if good {
                    self.command = Some(Command::new(opcode::LE_CONNECTION_UPDATE, &[&self.handle.to_le_bytes(), times, &[0; 4]]));
                }
            }
            // Risposte: non se ne aspettano. Alle domande sconosciute si dice di no.
            [0x01 | 0x03 | 0x13 | 0x15, ..] | [] | [_] => {}
            [_, id, ..] => self.send(SIGNALS, &[&[0x01, *id, 2, 0, 0, 0]]),
        }
    }

    /// ATT (parte F): le risposte alle nostre domande, e i tasti che arrivano da soli.
    fn attribute(&mut self, message: &[u8], now: u64) {
        match (message, self.step) {
            // Handle Value Notification: un rapporto.
            ([0x1B, _, _, report @ ..], Step::Subscribing(_) | Step::Ready) => {
                if self.heard != report.len() as u8 {
                    self.heard = report.len() as u8;
                    log::info!("bluetooth: rapporti da {} byte", report.len());
                }
                // I modelli senza il tasto Condividi potrebbero fermarsi prima; gli altri rapporti, come
                // quello della batteria, sono molto più corti.
                if (15..=16).contains(&report.len()) {
                    let mut whole = [0; 16];
                    whole[..report.len()].copy_from_slice(report);
                    let pad = xbox(&whole);
                    self.pad_changed |= pad != self.pad;
                    self.pad = pad;
                }
            }
            ([0x07, a, b, c, d, ..], Step::FindingService) => {
                self.service = (u16::from_le_bytes([*a, *b]), u16::from_le_bytes([*c, *d]));
                (self.step, self.reports, self.in_report) = (Step::FindingReports, 0, false);
                self.find_information(self.service.0);
            }
            ([0x01, 0x06, ..], Step::FindingService) => self.stop(Some(Fault::NotAPad), now),
            // Find Information: numero e tipo di ogni attributo del servizio. Formato 1: tipi corti, da
            // 16 bit; formato 2: lunghi, da 128. Il controller Xbox dichiara lunghi anche quelli standard.
            ([0x05, format, list @ ..], Step::FindingReports) => {
                let mut last = self.service.1;
                for item in list.chunks_exact(if *format == 1 { 4 } else { 18 }) {
                    last = u16::from_le_bytes([item[0], item[1]]);
                    match short(&item[2..]) {
                        0x2A4D => self.in_report = true,  // un rapporto
                        0x2803 => self.in_report = false, // comincia un'altra caratteristica
                        // L'interruttore delle notifiche: ce l'hanno solo i rapporti che arrivano da soli.
                        0x2902 if self.in_report && self.reports < MAX_REPORTS => {
                            self.switches[self.reports] = last;
                            self.reports += 1;
                        }
                        _ => {}
                    }
                }
                if last >= self.service.1 { self.subscribe(0, now) } else { self.find_information(last + 1) }
            }
            // Niente altro da elencare.
            ([0x01, 0x04, ..], Step::FindingReports) => self.subscribe(0, now),
            ([0x13, ..] | [0x01, 0x12, ..], Step::Subscribing(i)) => self.subscribe(i + 1, now),
            // Anche lui può chiedere: la lunghezza massima resta 23, il resto non ce l'abbiamo.
            ([0x02, ..], _) => self.send(ATT, &[&[0x03, 23, 0]]),
            // Handle Value Indication: vuole una ricevuta.
            ([0x1D, ..], _) => self.send(ATT, &[&[0x1E]]),
            (&[code @ (0x04..=0x18 | 0x20), ..], _) if code & 1 == 0 => self.send(ATT, &[&[0x01, code, 0, 0, 0x06]]),
            _ => {}
        }
    }

    fn find_information(&mut self, from: u16) {
        let end = self.service.1;
        self.send(ATT, &[&[0x04], &from.to_le_bytes(), &end.to_le_bytes()]);
    }

    fn subscribe(&mut self, i: usize, now: u64) {
        if i < self.reports {
            self.step = Step::Subscribing(i);
            let at = self.switches[i].to_le_bytes();
            self.send(ATT, &[&[0x12], &at, &[1, 0]]);
        } else if self.reports == 0 {
            self.stop(Some(Fault::NotAPad), now);
        } else {
            log::info!("bluetooth: gamepad pronto, rapporti {}", self.reports);
            (self.step, self.until, self.changed) = (Step::Ready, NEVER, true);
        }
    }
}

/// La prova di un gamepad finto che ha ricevuto la nostra richiesta e risposto come in `hci::tests`.
#[cfg(test)]
pub(crate) fn proof_for_tests(theirs: Key, us: Address, them: Address) -> Key {
    confirm(theirs, [1, 3, 0, 1, 16, 2, 3], [2, 3, 0, 1, 16, 2, 3], us, them)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(hex: u128) -> Key {
        hex.to_le_bytes()
    }

    /// L'esempio di FIPS 197, appendice B, coi byte girati.
    #[test]
    fn aes_matches_the_standard() {
        let got = e(&key(0x2b7e151628aed2a6abf7158809cf4f3c), &key(0x3243f6a8885a308d313198a2e0370734));
        assert_eq!(got, key(0x3925841d02dc09fbdc118597196a0b32));
    }

    /// Gli esempi della specifica: volume 3 parte H, 2.2.3 e 2.2.4.
    #[test]
    fn pairing_functions_match_the_specification() {
        let wire = |hex: u64| <[u8; 7]>::try_from(&hex.to_le_bytes()[..7]).unwrap();
        let address = |hex: u64, random| Address { bytes: hex.to_le_bytes()[..6].try_into().unwrap(), random };
        let got = confirm(
            key(0x5783D52156AD6F0E6388274EC6702EE0),
            wire(0x07071000000101),
            wire(0x05000800000302),
            address(0xA1A2A3A4A5A6, true),
            address(0xB1B2B3B4B5B6, false),
        );
        assert_eq!(got, key(0x1e1e3fef878988ead2a74dc5bef13b86));
        let got = short_term_key(key(0x000F0E0D0C0B0A091122334455667788), key(0x010203040506070899AABBCCDDEEFF00));
        assert_eq!(got, key(0x9a1fe1f0e8b0f49b5b4216ae796da062));
    }

    #[test]
    fn reads_an_xbox_report() {
        let mut d = [0u8; 16];
        for i in [1, 3, 5, 7] {
            d[i] = 0x80;
        }
        assert_eq!(xbox(&d), Pad::default());
        d[0..2].copy_from_slice(&0u16.to_le_bytes());
        d[2..4].copy_from_slice(&0xFFFFu16.to_le_bytes());
        d[10..12].copy_from_slice(&1023u16.to_le_bytes());
        (d[12], d[13], d[14], d[15]) = (2, 0x11, 0x08, 1);
        let p = xbox(&d);
        assert_eq!((p.left, p.right, p.triggers), ((i16::MIN, i16::MAX), (0, 0), (0, 1023)));
        assert_eq!(p.buttons, button::UP | button::RIGHT | button::A | button::Y | button::MENU | button::SHARE);
    }
}
