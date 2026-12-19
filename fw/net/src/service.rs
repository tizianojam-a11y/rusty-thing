//! Il task della rete: riceve comandi, tiene il Wi-Fi collegato, pubblica lo stato.
//!
//! L'interfaccia non aspetta mai la rete: manda un [`Command`] e guarda [`view`].

use crate::{
    ip::{Ip, Memory, random},
    link::{Buffers, Error, Link},
    wifi::Wifi,
};
use core::{cell::{Cell, RefCell}, mem, ptr, sync::atomic};
use critical_section::Mutex;
use esp_hal::{Async, gpio::Output, sdmmc::Slot};
use rusty_hosted::{
    frame::Assembler,
    hci::{Device, Host, MAX_DEVICES, State},
    peer::{Address, Bond, Link as Pairing},
    wifi::{Event, Network},
};
use rusty_hal::Pad;
use rusty_kernel::channel::Channel;
use rusty_rt as rt;

pub const MAX_NETWORKS: usize = 32;
/// Tentativi prima di dire che non si riesce a entrare: il primo fallisce spesso per caso.
const ATTEMPTS: u32 = 3;
/// Rifiuti di una password che funzionava, prima di dire che potrebbe essere cambiata: circa un minuto.
const DOUBT: u32 = 7;
/// Quanto si aspetta che il chip dica com'è andato un ingresso: lui ci mette al massimo pochi secondi.
const JOIN_TIME: u64 = 12_000_000;
/// Una ricerca dura 2,4 s, un'uscita pochi millisecondi.
const SCAN_TIME: u64 = 10_000_000;
const LEAVE_TIME: u64 = 2_000_000;
/// Quanto si aspetta un indirizzo prima di uscire e rientrare: di solito arriva in meno di un secondo.
const ADDRESS_TIME: u64 = 10_000_000;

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
    /// Un'app ha qualcosa per la rete: vedi [`crate::sockets`].
    Attend,
    /// Torna in una rete in cui si è già stati: riprova finché non ci riesce.
    Rejoin(Credentials),
    Leave,
    /// Comincia o smette di cercare i dispositivi Bluetooth vicini: vedi [`nearby`].
    SearchBluetooth(bool),
    ConnectGamepad(Address),
    /// Aspetta un gamepad già abbinato.
    AwaitGamepad(Bond),
    /// Scollega il gamepad e dimentica l'abbinamento.
    ForgetGamepad,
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
    /// La radio sta entrando in una rete adesso, o aspetta l'indirizzo: chiede più corrente. Fra un tentativo e l'altro no,
    /// anche se la fase resta [`Phase::Joining`].
    pub straining: bool,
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
    Mutex::new(RefCell::new(View { revision: 0, phase: Phase::Starting, scanning: false, straining: false, networks: heapless::Vec::new(), name: Text { bytes: [0; 32], len: 0 } }));
static COMMANDS: Channel<Command, 4> = Channel::new();

/// Guarda lo stato. `f` deve essere breve: gira a interruzioni spente.
pub fn view<R>(f: impl FnOnce(&View) -> R) -> R {
    critical_section::with(|cs| f(&VIEW.borrow_ref(cs)))
}

/// I dispositivi Bluetooth vicini. Cambiano di continuo, quindi stanno a parte da [`View`].
#[derive(Clone)]
pub struct Nearby {
    pub state: State,
    pub devices: heapless::Vec<Device, MAX_DEVICES>,
    /// Il gamepad: a che punto è e qual è.
    pub gamepad: (Pairing, Address),
}

static NEARBY: Mutex<RefCell<Nearby>> = Mutex::new(RefCell::new(Nearby { state: State::Off, devices: heapless::Vec::new(), gamepad: (Pairing::Off, Address { bytes: [0; 6], random: false }) }));
static NEARBY_REVISION: atomic::AtomicU32 = atomic::AtomicU32::new(0);

static GAMEPAD: Mutex<Cell<Pad>> = Mutex::new(Cell::new(Pad::IDLE));

/// Tasti e levette del gamepad in questo istante; fermo se non ce n'è uno.
pub fn gamepad() -> Pad {
    critical_section::with(|cs| GAMEPAD.borrow(cs).get())
}

/// Cambia a ogni novità di [`nearby`].
pub fn nearby_revision() -> u32 {
    NEARBY_REVISION.load(atomic::Ordering::Acquire)
}

/// Una copia: così a interruzioni spente si sta solo il tempo di farla.
pub fn nearby() -> Nearby {
    critical_section::with(|cs| NEARBY.borrow_ref(cs).clone())
}

/// Il task da svegliare a ogni novità di [`view`] o [`nearby`]: chi disegna.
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
    wake();
}

pub(crate) fn wake() {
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
    pub bluetooth: Host,
    pub memory: Memory,
}

impl Storage {
    pub const fn new() -> Self {
        Self { buffers: Buffers::new(), assembler: Assembler::new(), bluetooth: Host::new(), memory: Memory::new() }
    }
}

impl Default for Storage {
    fn default() -> Self {
        Self::new()
    }
}

/// Una scadenza che non c'è.
const NEVER: u64 = u64::MAX;

struct Service<'d> {
    wifi: Wifi<'d>,
    ip: Ip,
    /// Riceve nome e password di una rete appena si è ottenuto un indirizzo: ora si sa che sono giusti.
    proven: fn(&[u8], &[u8]),
    paired: fn(Option<Bond>),
    wanted: Option<Credentials>,
    /// Tentativi falliti di fila.
    failures: u32,
    /// Si è già stati in questa rete: da qui in poi si riprova per sempre.
    trusted: bool,
    /// Il chip è dentro una rete.
    associated: bool,
    /// Dall'ultimo avvio del chip si è già usciti con ordine dalla rete. Se la scheda si era spenta di
    /// colpo, il router la crede ancora collegata, e il primo ingresso passa pochissimi dati (quasi
    /// sempre 0 Mbit/s: docs/bench/bench.md). Uscire e rientrare rimette a posto i conti.
    settled: bool,
    /// È stata chiesta una ricerca: parte appena il chip è libero.
    scan: bool,
    /// Quando entrare di nuovo.
    retry: u64,
    /// Entro quando il chip deve finire ciò che sta facendo. Fa una cosa alla volta: una ricerca durante
    /// un ingresso la rifiuta, e un ingresso chiesto mentre esce da una rete o cerca può fallire.
    searching: u64,
    answer: u64,
    leaving: u64,
    /// Entro quando deve arrivare un indirizzo.
    address: u64,
    /// Quando richiedere al chip segnale e canale.
    #[cfg(feature = "speed-test")]
    radio_due: u64,
}

/// Esegue la rete, per sempre. Se il chip radio smette di rispondere lo riavvia e rientra nella rete.
/// `space` è la memoria delle prese delle app, [`crate::sockets::MEMORY`] byte. `proven` riceve nome e password di ogni rete nuova in cui si è entrati davvero, per salvarli.
pub fn run(slot: Slot<'_, 1, Async>, mut reset: Output, storage: &'static mut Storage, space: &'static mut [u8], proven: fn(&[u8], &[u8]), paired: fn(Option<Bond>)) -> ! {
    let Storage { buffers, assembler, bluetooth, memory } = storage;
    let mut wifi = Wifi::new(Link::new(slot, buffers), assembler, bluetooth);
    let mac = loop {
        match wifi.restart(&mut reset).and_then(|()| wifi.mac()) {
            Ok(mac) => break mac,
            Err(e) => rest(e),
        }
    };
    let mut service = Service {
        wifi,
        ip: Ip::new(memory, mac, space),
        proven,
        paired,
        wanted: None,
        failures: 0,
        trusted: false,
        associated: false,
        settled: false,
        scan: false,
        retry: NEVER,
        searching: NEVER,
        answer: NEVER,
        leaving: NEVER,
        address: NEVER,
        #[cfg(feature = "speed-test")]
        radio_due: 0,
    };
    publish(|v| v.phase = Phase::Idle);
    loop {
        let Err(mut e) = service.step() else { continue };
        service.down();
        service.settled = false;
        (service.searching, service.answer, service.leaving) = (NEVER, NEVER, NEVER);
        publish(|v| (v.phase, v.scanning, v.straining) = (Phase::Starting, false, false));
        loop {
            rest(e);
            match service.wifi.restart(&mut reset) {
                Ok(()) => break,
                Err(again) => e = again,
            }
        }
        let joining = service.wanted.is_some();
        service.retry = if joining { 0 } else { NEVER };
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
        self.watch_address()?;
        self.check_answers()?;
        if self.free() {
            if rt::now() >= self.retry {
                self.join()?;
            } else if self.scan && self.address == NEVER && (self.retry == NEVER || self.failures >= ATTEMPTS - 1) {
                // Cercando la radio cambia canale: finché si aspetta l'indirizzo non la si distrae. E i
                // primi tentativi falliti si ripetono subito, senza una ricerca di mezzo.
                self.scan = false;
                // Prima di cominciare: dal PC la luce deve scendere prima del picco della radio.
                publish(|v| v.scanning = true);
                if tolerate(self.wifi.begin_scan())? {
                    self.searching = rt::now() + SCAN_TIME;
                }
                publish(|v| v.scanning = self.searching != NEVER);
            }
        }
        #[cfg(feature = "speed-test")]
        if self.address == NEVER && self.associated && rt::now() > self.radio_due {
            self.radio_due = rt::now() + 5_000_000;
            if let Some((signal, channel, mode)) = match self.wifi.radio() { Err(Error::Refused { .. }) => None, r => Some(r?) } {
                log::info!("velocità: segnale {signal} dBm, canale {channel}, modo {mode}");
            }
        }
        // Per ultimo: le risposte arrivano anche mentre si danno comandi al Wi-Fi.
        self.wifi.advance_bluetooth()?;
        let bluetooth = &mut self.wifi.bluetooth;
        if bluetooth.news(rt::now()) {
            critical_section::with(|cs| {
                let n = &mut *NEARBY.borrow_ref_mut(cs);
                (n.state, n.gamepad) = (bluetooth.state(), bluetooth.link());
                n.devices.clear();
                let _ = n.devices.extend_from_slice(bluetooth.devices());
            });
            NEARBY_REVISION.fetch_add(1, atomic::Ordering::Release);
            wake();
        }
        if let Some(bond) = bluetooth.take_bond() {
            (self.paired)(bond);
        }
        if let Some(pad) = bluetooth.take_pad() {
            critical_section::with(|cs| GAMEPAD.borrow(cs).set(pad));
            wake();
        }
        let bluetooth = bluetooth.due();
        let straining = self.answer != NEVER || self.address != NEVER;
        if critical_section::with(|cs| VIEW.borrow_ref(cs).straining) != straining {
            publish(|v| v.straining = straining);
        }
        // Con un evento in coda non si dorme: nessun avviso del chip verrebbe a ricordarlo.
        if read > 0 || self.wifi.has_events() {
            return Ok(());
        }
        // Finché il chip è occupato un nuovo tentativo aspetta: lo sblocca una di queste scadenze.
        let retry = if self.free() { self.retry } else { NEVER };
        let deadline = [next, retry, self.searching, self.answer, self.leaving, self.address, bluetooth].into_iter().min().unwrap_or(next);
        match self.wifi.link.wait_or(deadline, COMMANDS.recv()) {
            Some(Some(command)) => self.obey(command),
            _ => Ok(()),
        }
    }

    /// Il chip non sta cercando, entrando o uscendo.
    fn free(&self) -> bool {
        self.searching == NEVER && self.answer == NEVER && self.leaving == NEVER
    }

    /// Il chip non ha detto com'è andata: si va avanti lo stesso.
    fn check_answers(&mut self) -> Result<(), Error> {
        let now = rt::now();
        if now >= self.searching {
            log::warn!("wifi: la ricerca non finisce");
            self.searching = NEVER;
            publish(|v| v.scanning = false);
        }
        if now >= self.leaving {
            log::warn!("wifi: il chip non conferma l'uscita");
            (self.leaving, self.associated) = (NEVER, false);
        }
        if now >= self.answer {
            log::warn!("wifi: il chip non dice com'è andato l'ingresso");
            self.answer = NEVER;
            tolerate(self.wifi.leave())?;
            self.fail(Failure::NoAnswer);
        }
        Ok(())
    }

    fn obey(&mut self, command: Command) -> Result<(), Error> {
        match command {
            // `advance` guarda le prese a ogni giro.
            Command::Attend => {}
            Command::Scan => {
                self.scan = true;
                publish(|v| v.scanning = true);
            }
            Command::Join(wanted) => self.want(wanted, false)?,
            Command::Rejoin(wanted) => self.want(wanted, true)?,
            Command::SearchBluetooth(on) => self.wifi.bluetooth.want(on),
            Command::ConnectGamepad(to) => self.wifi.bluetooth.connect(to, seed(), rt::now()),
            Command::AwaitGamepad(bond) => self.wifi.bluetooth.remember(bond, seed()),
            Command::ForgetGamepad => self.wifi.bluetooth.forget(rt::now()),
            Command::Leave => {
                (self.wanted, self.retry) = (None, NEVER);
                self.abandon()?;
                publish(|v| {
                    v.phase = Phase::Idle;
                    v.name.len = 0;
                });
            }
        }
        Ok(())
    }

    fn want(&mut self, wanted: Credentials, trusted: bool) -> Result<(), Error> {
        publish(|v| {
            v.phase = Phase::Joining;
            v.name = wanted.name.clone();
        });
        (self.wanted, self.failures, self.trusted, self.retry) = (Some(wanted), 0, trusted, 0);
        self.abandon()
    }

    /// Lascia la rete in cui si è, o l'ingresso in corso.
    fn abandon(&mut self) -> Result<(), Error> {
        self.down();
        if self.associated || self.answer != NEVER {
            self.answer = NEVER;
            if tolerate(self.wifi.leave())? {
                self.leaving = rt::now() + LEAVE_TIME;
            }
        }
        Ok(())
    }

    fn down(&mut self) {
        self.ip.set_up(false);
        self.address = NEVER;
    }

    fn join(&mut self) -> Result<(), Error> {
        self.retry = NEVER;
        if let Some(c) = &self.wanted {
            log::info!("wifi: ingresso, tentativo {}", self.failures + 1);
            // Prima del comando: dal PC la luce deve scendere prima del picco della radio.
            publish(|v| v.straining = true);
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
                    #[cfg(feature = "speed-test")]
                    log::info!("velocità: una rete sul canale {}, {} dBm", n.channel, n.signal);
                    // Una rete con più antenne compare una volta, con la più forte: arriva per prima.
                    if !n.name().is_empty() && found.iter().all(|f: &Network| f.name() != n.name()) {
                        let _ = found.push(n);
                    }
                })?;
                self.searching = NEVER;
                publish(|v| (v.networks, v.scanning) = (found, false));
            }
            Event::Connected { .. } => {
                self.associated = true;
                // Se intanto si è chiesto di uscire, l'uscita è già stata comandata.
                if self.leaving == NEVER && self.wanted.is_some() {
                    if !mem::replace(&mut self.settled, true) {
                        self.abandon()?;
                        self.retry = 0;
                        return Ok(());
                    }
                    self.answer = NEVER;
                    self.address = rt::now() + ADDRESS_TIME;
                    self.ip.set_up(true);
                }
            }
            Event::Disconnected { reason } => {
                let inside = mem::take(&mut self.associated);
                let joining = self.answer != NEVER;
                self.down();
                if self.leaving != NEVER {
                    self.leaving = NEVER; // l'abbiamo chiesto noi
                } else if (joining || inside) && self.wanted.is_some() {
                    // Vale anche per il motivo 8, "me ne vado io": il chip lo manda pure di sua
                    // iniziativa (vedi `Wifi::join`), e poi non riprova.
                    self.answer = NEVER;
                    self.fail(Failure::from_reason(reason));
                }
            }
            Event::Booted => return Err(Error::Protocol), // il chip si è riavviato da solo
            Event::Started | Event::Other(..) => {}
        }
        Ok(())
    }

    /// Un ingresso fallito: si riprova, o si rinuncia e lo si dice.
    fn fail(&mut self, why: Failure) {
        self.failures += 1;
        // In una rete dove si è già entrati si riprova sempre. Il router può rifiutare la password giusta
        // per un po', per esempio se non si è accorto che la scheda si è spenta: dopo qualche rifiuto lo
        // si dice, perché la password potrebbe essere davvero cambiata, ma intanto non ci si arrende.
        if self.failures < ATTEMPTS || self.trusted {
            // Pause di 0,5, 1, 2... secondi, fino a mezzo minuto.
            self.retry = rt::now() + (500_000 << self.failures.min(7) >> 1).min(30_000_000);
            let doubt = why == Failure::WrongPassword && self.failures >= DOUBT;
            publish(|v| v.phase = if doubt { Phase::Failed(why) } else { Phase::Joining });
        } else {
            (self.wanted, self.retry) = (None, NEVER);
            publish(|v| v.phase = Phase::Failed(why));
        }
    }

    fn watch_address(&mut self) -> Result<(), Error> {
        let phase = match self.ip.address() {
            Some(a) => {
                // Solo adesso si può dire riuscito: entrare senza ricevere un indirizzo non basta.
                (self.failures, self.address) = (0, NEVER);
                if let Some(c) = &self.wanted
                    && !mem::replace(&mut self.trusted, true)
                {
                    (self.proven)(c.name.get(), c.password.get());
                }
                Phase::Online { address: a.address().octets() }
            }
            // Ogni tanto si entra e poi non arriva più niente dal router, per tutto il collegamento:
            // aspettare non serve, rientrare di solito sì (docs/log.md, 15 dicembre 2026).
            None if rt::now() >= self.address => {
                log::warn!("wifi: nessun indirizzo, si esce e si rientra");
                self.abandon()?;
                self.fail(Failure::NoAddress);
                return Ok(());
            }
            None => return Ok(()),
        };
        if view(|v| v.phase != phase) {
            #[cfg(feature = "speed-test")]
            log::info!("velocità: pronta su {phase:?}");
            log::info!("wifi: indirizzo ricevuto");
            #[cfg(feature = "speed-test")]
            log::info!("wifi: per tools/netspeed.py: {:?}", self.ip.address());
            #[cfg(feature = "cast")]
            log::info!("trasmissione: il ricevitore saluta {:?} porta {}", self.ip.address(), crate::cast::PORT);
            publish(|v| v.phase = phase);
        }
        Ok(())
    }
}

/// Numeri a caso per un abbinamento.
fn seed() -> [u8; 16] {
    (((random() as u128) << 64) | random() as u128).to_le_bytes()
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
