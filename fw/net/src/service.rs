//! Il task della rete: riceve comandi, tiene il Wi-Fi collegato, pubblica lo stato.
//!
//! L'interfaccia non aspetta mai la rete: manda un [`Command`] e guarda [`view`].

use crate::{
    ip::{Ip, Memory},
    link::{Buffers, Error, Link},
    wifi::Wifi,
};
use core::{cell::RefCell, ptr, sync::atomic};
use critical_section::Mutex;
use esp_hal::{Async, gpio::Output, sdmmc::Slot};
use rusty_hosted::{
    frame::Assembler,
    wifi::{Event, Network},
};
use rusty_kernel::channel::Channel;
use rusty_rt as rt;

/// Motivo 802.11 "me ne vado io": la disconnessione l'abbiamo chiesta noi.
const LEFT: u32 = 8;
pub const MAX_NETWORKS: usize = 32;
/// Tentativi prima di dire che non si riesce a entrare: il primo fallisce spesso per caso.
const ATTEMPTS: u32 = 3;
/// Quanto si aspetta che il chip dica com'è andato un ingresso: lui ci mette al massimo pochi secondi.
const JOIN_TIME: u64 = 12_000_000;
/// Quanto si aspetta un indirizzo prima di segnalarlo.
const ADDRESS_TIME: u64 = 15_000_000;

/// Testo corto senza allocare: il nome di una rete, o la sua password.
#[derive(Clone)]
struct Text<const N: usize> {
    bytes: [u8; N],
    len: u8,
}

impl<const N: usize> Text<N> {
    fn new(text: &[u8]) -> Option<Self> {
        let mut bytes = [0; N];
        bytes.get_mut(..text.len())?.copy_from_slice(text);
        Some(Self { bytes, len: text.len() as u8 })
    }

    fn get(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

/// Nome e password di una rete. Non si può stampare, e si cancella dalla memoria quando finisce.
pub struct Credentials {
    name: Text<32>,
    password: Text<64>,
}

impl Credentials {
    /// `None` se nome o password sono troppo lunghi, o se la password è troppo corta per WPA2.
    pub fn new(name: &[u8], password: &[u8]) -> Option<Self> {
        if name.is_empty() || (1..8).contains(&password.len()) {
            return None;
        }
        Some(Self { name: Text::new(name)?, password: Text::new(password)? })
    }
}

impl Drop for Credentials {
    fn drop(&mut self) {
        for b in &mut self.password.bytes {
            // SAFETY: riferimento valido. Volatile perché il compilatore non la tolga come inutile.
            unsafe { ptr::write_volatile(b, 0) };
        }
        atomic::compiler_fence(atomic::Ordering::SeqCst);
    }
}

pub enum Command {
    Scan,
    Join(Credentials),
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    WrongPassword,
    NotFound,
    /// La rete non ci vuole, o usa una protezione che non accettiamo.
    Refused,
    /// Nessuna risposta, né buona né cattiva.
    NoAnswer,
    /// Entrati, ma nessuno assegna un indirizzo.
    NoAddress,
}

impl Failure {
    /// Motivi 802.11 e di ESP-IDF (`wifi_err_reason_t`, `esp_wifi_types_generic.h`).
    fn from_reason(reason: u32) -> Self {
        match reason {
            2 | 14 | 15 | 202 | 204 => Failure::WrongPassword,
            201 => Failure::NotFound,
            _ => Failure::Refused,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Il chip radio si sta accendendo, o si riaccende dopo un errore.
    Starting,
    Idle,
    Joining,
    Online { address: [u8; 4] },
    Failed(Failure),
}

/// Ciò che l'interfaccia mostra.
pub struct View {
    /// Cambia a ogni novità: se è uguale a prima non c'è niente da ridisegnare.
    pub revision: u32,
    pub phase: Phase,
    pub scanning: bool,
    pub networks: heapless::Vec<Network, MAX_NETWORKS>,
    name: Text<32>,
}

impl View {
    /// La rete in cui si è, o in cui si vuole entrare. Vuoto = nessuna.
    pub fn joined(&self) -> &[u8] {
        self.name.get()
    }
}

static VIEW: Mutex<RefCell<View>> =
    Mutex::new(RefCell::new(View { revision: 0, phase: Phase::Starting, scanning: false, networks: heapless::Vec::new(), name: Text { bytes: [0; 32], len: 0 } }));
static COMMANDS: Channel<Command, 4> = Channel::new();

/// Guarda lo stato. `f` deve essere breve: gira a interruzioni spente.
pub fn view<R>(f: impl FnOnce(&View) -> R) -> R {
    critical_section::with(|cs| f(&VIEW.borrow_ref(cs)))
}

/// Il task da svegliare a ogni novità di [`view`]: chi disegna.
pub fn notify(task: rt::Task) {
    WATCHER.store(task.id() as u32, atomic::Ordering::Release);
}

static WATCHER: atomic::AtomicU32 = atomic::AtomicU32::new(u32::MAX);

/// `false` se la rete ha ancora troppi comandi da eseguire.
pub fn command(c: Command) -> bool {
    COMMANDS.try_send(c).is_ok()
}

fn publish(f: impl FnOnce(&mut View)) {
    critical_section::with(|cs| {
        let v = &mut *VIEW.borrow_ref_mut(cs);
        f(v);
        v.revision = v.revision.wrapping_add(1);
    });
    if let Ok(id) = WATCHER.load(atomic::Ordering::Acquire).try_into()
        && (id as usize) < rt::MAX_TASKS
    {
        rt::Task::from_id(id).unpark();
    }
}

/// Memoria del task della rete.
pub struct Storage {
    pub buffers: Buffers,
    pub assembler: Assembler,
    pub memory: Memory,
}

impl Storage {
    pub const fn new() -> Self {
        Self { buffers: Buffers::new(), assembler: Assembler::new(), memory: Memory::new() }
    }
}

impl Default for Storage {
    fn default() -> Self {
        Self::new()
    }
}

struct Service<'d> {
    wifi: Wifi<'d>,
    ip: Ip,
    wanted: Option<Credentials>,
    /// Tentativi falliti di fila.
    failures: u32,
    /// Si è già stati in questa rete: da qui in poi si riprova per sempre.
    trusted: bool,
    retry: u64,
    /// Entro quando il chip deve dire com'è andato l'ingresso in corso.
    answer: u64,
    /// Entro quando deve arrivare un indirizzo.
    address: u64,
}

/// Esegue la rete, per sempre. Se il chip radio smette di rispondere lo riavvia e rientra nella rete.
pub fn run(slot: Slot<'_, 1, Async>, mut reset: Output, storage: &'static mut Storage) -> ! {
    let Storage { buffers, assembler, memory } = storage;
    let mut wifi = Wifi::new(Link::new(slot, buffers), assembler);
    let mac = loop {
        match wifi.restart(&mut reset).and_then(|()| wifi.mac()) {
            Ok(mac) => break mac,
            Err(e) => rest(e),
        }
    };
    let mut service = Service { wifi, ip: Ip::new(memory, mac), wanted: None, failures: 0, trusted: false, retry: u64::MAX, answer: u64::MAX, address: u64::MAX };
    publish(|v| v.phase = Phase::Idle);
    loop {
        let Err(mut e) = service.step() else { continue };
        service.ip.set_up(false);
        (service.address, service.answer) = (u64::MAX, u64::MAX);
        publish(|v| (v.phase, v.scanning) = (Phase::Starting, false));
        loop {
            rest(e);
            match service.wifi.restart(&mut reset) {
                Ok(()) => break,
                Err(again) => e = again,
            }
        }
        let joining = service.wanted.is_some();
        service.retry = if joining { 0 } else { u64::MAX };
        publish(|v| v.phase = if joining { Phase::Joining } else { Phase::Idle });
    }
}

/// Un guasto del chip radio: lo si annota e si lascia passare un attimo prima di riavviarlo.
fn rest(e: Error) {
    log::error!("chip radio: {e:?}, si riavvia");
    rt::sleep(1_000_000);
}

impl Service<'_> {
    fn step(&mut self) -> Result<(), Error> {
        let Self { wifi, ip, .. } = self;
        let mut trouble = Ok(());
        let read = wifi.poll(|wire, packet| {
            if trouble.is_ok() {
                trouble = ip.arrived(wire, packet);
            }
        })?;
        trouble?;
        while let Some(event) = self.wifi.event() {
            self.react(event)?;
        }
        let next = self.ip.advance(&mut self.wifi.link.wire)?;
        self.watch_address();
        if rt::now() >= self.retry {
            self.join()?;
        }
        if rt::now() >= self.answer {
            log::warn!("wifi: il chip non dice com'è andato l'ingresso");
            self.answer = u64::MAX;
            tolerate(self.wifi.leave())?;
            self.fail(Failure::NoAnswer);
        }
        // Con un evento in coda non si dorme: nessun avviso del chip verrebbe a ricordarlo.
        if read > 0 || self.wifi.has_events() {
            return Ok(());
        }
        let deadline = next.min(self.retry).min(self.answer).min(self.address);
        match self.wifi.link.wait_or(deadline, COMMANDS.recv()) {
            Some(Some(command)) => self.obey(command),
            _ => Ok(()),
        }
    }

    fn obey(&mut self, command: Command) -> Result<(), Error> {
        match command {
            Command::Scan => {
                // Durante l'ingresso in una rete il chip rifiuta la ricerca: non è un guasto.
                let scanning = tolerate(self.wifi.begin_scan())?;
                publish(|v| v.scanning = scanning);
            }
            Command::Join(wanted) => {
                publish(|v| {
                    v.phase = Phase::Joining;
                    v.name = wanted.name.clone();
                });
                (self.wanted, self.failures, self.trusted) = (Some(wanted), 0, false);
                self.ip.set_up(false);
                self.join()?;
            }
            Command::Leave => {
                (self.wanted, self.retry, self.answer, self.address) = (None, u64::MAX, u64::MAX, u64::MAX);
                self.ip.set_up(false);
                tolerate(self.wifi.leave())?;
                publish(|v| {
                    v.phase = Phase::Idle;
                    v.name.len = 0;
                });
            }
        }
        Ok(())
    }

    fn join(&mut self) -> Result<(), Error> {
        self.retry = u64::MAX;
        if let Some(c) = &self.wanted {
            log::info!("wifi: ingresso, tentativo {}", self.failures + 1);
            if tolerate(self.wifi.join(c.name.get(), c.password.get()))? {
                self.answer = rt::now() + JOIN_TIME;
            } else {
                self.fail(Failure::Refused);
            }
        }
        Ok(())
    }

    fn react(&mut self, event: Event) -> Result<(), Error> {
        if event != Event::ScanDone {
            log::info!("wifi: {event:?}");
        }
        match event {
            Event::ScanDone => {
                let mut found = heapless::Vec::<_, MAX_NETWORKS>::new();
                self.wifi.networks(|n| {
                    // Una rete con più antenne compare una volta, con la più forte: arriva per prima.
                    if !n.name().is_empty() && found.iter().all(|f: &Network| f.name() != n.name()) {
                        let _ = found.push(n);
                    }
                })?;
                publish(|v| (v.networks, v.scanning) = (found, false));
            }
            Event::Connected { .. } => {
                (self.failures, self.answer) = (0, u64::MAX);
                self.address = rt::now() + ADDRESS_TIME;
                self.ip.set_up(true);
            }
            Event::Disconnected { reason } => {
                self.ip.set_up(false);
                self.address = u64::MAX;
                // Se un tentativo è in corso o in programma, siamo noi ad aver lasciato la rete di prima:
                // la risposta a quel tentativo deve ancora arrivare, e la sua scadenza resta.
                let ours = reason == LEFT && (self.answer != u64::MAX || self.retry != u64::MAX);
                if self.wanted.is_some() && !ours {
                    self.answer = u64::MAX;
                    self.fail(Failure::from_reason(reason));
                }
            }
            Event::Booted => return Err(Error::Protocol), // il chip si è riavviato da solo
            Event::Started | Event::Other(_) => {}
        }
        Ok(())
    }

    /// Un ingresso fallito: si riprova, o si rinuncia e lo si dice.
    fn fail(&mut self, why: Failure) {
        self.failures += 1;
        if self.trusted || self.failures < ATTEMPTS {
            // Pause di 0,5, 1, 2... secondi, fino a mezzo minuto.
            self.retry = rt::now() + (500_000 << self.failures.min(7) >> 1).min(30_000_000);
            publish(|v| v.phase = Phase::Joining);
        } else {
            (self.wanted, self.retry) = (None, u64::MAX);
            publish(|v| v.phase = Phase::Failed(why));
        }
    }

    fn watch_address(&mut self) {
        let phase = match self.ip.address() {
            Some(a) => {
                (self.trusted, self.address) = (true, u64::MAX);
                Phase::Online { address: a.address().octets() }
            }
            None if rt::now() >= self.address => {
                self.address = u64::MAX;
                Phase::Failed(Failure::NoAddress)
            }
            None => return,
        };
        if view(|v| v.phase != phase) {
            log::info!("wifi: {}", if matches!(phase, Phase::Online { .. }) { "indirizzo ricevuto" } else { "nessun indirizzo" });
            publish(|v| v.phase = phase);
        }
    }
}

/// Un comando rifiutato dal chip non è un guasto del collegamento: `Ok(false)`.
fn tolerate(r: Result<(), Error>) -> Result<bool, Error> {
    match r {
        Ok(()) => Ok(true),
        Err(Error::Refused { command, code }) => {
            log::warn!("wifi: comando {command} rifiutato, codice {code:#x}");
            Ok(false)
        }
        Err(e) => Err(e),
    }
}
