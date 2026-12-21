//! Le prese di rete delle app: TCP verso un nome e una porta, e niente altro.
//!
//! L'app sta nel task dello schermo, TCP in quello della rete, sull'altro core. Tra i due ci sono due tubi di byte per presa e
//! un numero che dice a che punto è. Così la rete non tiene mai un indirizzo dell'app, che può sparire in ogni momento.

use crate::{ip::random, service};
use core::{cell::RefCell, sync::atomic::{AtomicBool, AtomicU8, Ordering::*}};
use critical_section::Mutex;
use rusty_kernel::pipe::Pipe;
use rusty_rt as rt;
use smoltcp::{
    iface::{Interface, SocketHandle, SocketSet},
    socket::{dns, tcp},
    time::Duration,
    wire::{DnsQueryType, IpAddress, Ipv4Address},
};

/// Prese aperte insieme.
pub const MOST: usize = 4;
/// Quanto può arrivare prima che qualcuno legga: decide la velocità. 56 KB sono il meglio misurato.
const WINDOW: usize = 56 * 1024;
const SENDING: usize = 16 * 1024;
const PIPE_IN: usize = 32 * 1024;
const PIPE_OUT: usize = 16 * 1024;
/// Memoria per tutte, in PSRAM.
pub const MEMORY: usize = MOST * (WINDOW + SENDING + PIPE_IN + PIPE_OUT);
/// Senza notizie dall'altra parte per tanto, la si dà per persa. Ogni [`ALIVE`] ci si fa sentire.
const PATIENCE: Duration = Duration::from_secs(30);
const ALIVE: Duration = Duration::from_secs(20);
/// Per salutare, quando l'app ha già chiuso.
const GOODBYE: u64 = 5_000_000;
/// Un nome di internet.
pub const NAME: usize = 253;

/// Com'è andata a finire.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum End {
    /// L'altra parte ha chiuso, e si è letto tutto.
    Over = 10,
    /// Il nome non esiste.
    NoName = 11,
    /// Nessuno risponde a quella porta.
    Refused = 12,
    /// La rete non c'è, o l'altra parte è sparita.
    Lost = 13,
}

const FREE: u8 = 0;
const ASKED: u8 = 1;
const OPENING: u8 = 2;
const OPEN: u8 = 3;

struct Wire {
    /// `FREE`, `ASKED`, `OPENING`, `OPEN` o una [`End`]. Da `FREE` ad `ASKED` la porta chi chiede, il resto la rete.
    state: AtomicU8,
    /// Chi l'aveva chiesta non la vuole più: la rete la saluta e la libera.
    left: AtomicBool,
    to: Mutex<RefCell<(heapless::String<NAME>, u16)>>,
    come: Pipe,
    go: Pipe,
}

static WIRES: [Wire; MOST] =
    [const { Wire { state: AtomicU8::new(FREE), left: AtomicBool::new(false), to: Mutex::new(RefCell::new((heapless::String::new(), 0))), come: Pipe::new(), go: Pipe::new() } }; MOST];
/// La rete sa già che c'è da fare.
static RUNG: AtomicBool = AtomicBool::new(false);

fn ring() {
    if !RUNG.swap(true, AcqRel) && !service::command(service::Command::Attend) {
        // Ha già altri comandi da eseguire, e dopo guarda anche qui.
        RUNG.store(false, Release);
    }
}

fn wire(n: u32) -> Option<&'static Wire> {
    WIRES.get(n as usize).filter(|w| w.state.load(Acquire) != FREE && !w.left.load(Acquire))
}

/// Comincia a collegarsi, e dà il numero della presa. `None` se sono tutte occupate, se il nome è troppo lungo o se non ce ne
/// sono.
pub fn connect(name: &str, port: u16) -> Option<u32> {
    // Senza memoria i tubi non hanno posto.
    let (n, w) = (0..).zip(&WIRES).find(|(_, w)| w.state.load(Acquire) == FREE && w.go.free() > 0)?;
    critical_section::with(|cs| {
        let to = &mut *w.to.borrow_ref_mut(cs);
        to.0.clear();
        to.1 = port;
        to.0.push_str(name).ok()
    })?;
    w.state.store(ASKED, Release);
    ring();
    Some(n)
}

/// Quanti byte si sono presi: meno di quelli dati quando la rete non sta dietro, zero finché non è collegata.
pub fn send(n: u32, data: &[u8]) -> Result<usize, End> {
    let w = wire(n).ok_or(End::Lost)?;
    match w.state.load(Acquire) {
        ASKED | OPENING => Ok(0),
        OPEN => {
            let n = w.go.write(data);
            if n > 0 {
                ring();
            }
            Ok(n)
        }
        end => Err(told(end)),
    }
}

/// Quanti byte sono arrivati: zero se per ora non ce ne sono.
pub fn recv(n: u32, to: &mut [u8]) -> Result<usize, End> {
    let w = wire(n).ok_or(End::Lost)?;
    // Lo stato prima dei byte: se è finita, quelli che ci sono adesso sono gli ultimi.
    let state = w.state.load(Acquire);
    let tight = w.come.free() < PIPE_IN / 2;
    let n = w.come.read(to);
    if tight && n > 0 {
        ring();
    }
    match state {
        _ if n > 0 || to.is_empty() => Ok(n),
        ASKED | OPENING | OPEN => Ok(0),
        end => Err(told(end)),
    }
}

fn told(state: u8) -> End {
    match state {
        10 => End::Over,
        11 => End::NoName,
        12 => End::Refused,
        _ => End::Lost,
    }
}

/// Spedisce ciò che resta, saluta e libera la presa.
pub fn close(n: u32) {
    if let Some(w) = wire(n) {
        w.left.store(true, Release);
        ring();
    }
}

/// Tutte: l'app non c'è più.
pub fn close_all() {
    (0..MOST as u32).for_each(close);
}

/// A che punto è TCP con una presa.
enum Step {
    Rest,
    Name(dns::QueryHandle),
    Dial,
    Talk,
    /// Si saluta, fino a quest'ora.
    Leave(u64),
}

/// Il lato della rete.
pub struct Sockets {
    wires: Option<[(SocketHandle, Step); MOST]>,
}

impl Sockets {
    /// Con meno di [`MEMORY`] byte non ci sono prese, e [`connect`] dice di no.
    pub fn new(sockets: &mut SocketSet<'static>, mut memory: &'static mut [u8]) -> Self {
        if memory.len() < MEMORY {
            return Self { wires: None };
        }
        let mut piece = |n: usize| memory.split_off_mut(..n).expect("memoria delle prese");
        Self {
            wires: Some(core::array::from_fn(|i| {
                WIRES[i].come.give(piece(PIPE_IN));
                WIRES[i].go.give(piece(PIPE_OUT));
                let mut s = tcp::Socket::new(tcp::SocketBuffer::new(piece(WINDOW)), tcp::SocketBuffer::new(piece(SENDING)));
                s.set_nagle_enabled(false);
                s.set_congestion_control(tcp::CongestionControl::Reno);
                s.set_timeout(Some(PATIENCE));
                s.set_keep_alive(Some(ALIVE));
                (sockets.add(s), Step::Rest)
            })),
        }
    }

    /// Quando richiamarla anche se non succede niente.
    pub fn due(&self) -> u64 {
        self.wires.iter().flatten().map(|(_, s)| if let Step::Leave(at) = s { *at } else { u64::MAX }).min().unwrap_or(u64::MAX)
    }

    /// Porta avanti ogni presa. Da chiamare prima e dopo `poll`.
    pub fn follow(&mut self, iface: &mut Interface, sockets: &mut SocketSet<'static>, names: SocketHandle, online: bool) {
        RUNG.store(false, Release);
        let mut news = false;
        for ((handle, step), w) in self.wires.iter_mut().flatten().zip(&WIRES) {
            let state = w.state.load(Acquire);
            if state == FREE {
                continue;
            }
            let mut tell = |state: u8| {
                w.state.store(state, Release);
                news = true;
            };
            let left = w.left.load(Acquire);
            if !online && !matches!(step, Step::Rest) || left && !matches!(step, Step::Talk | Step::Leave(_)) {
                if let Step::Name(q) = step {
                    sockets.get_mut::<dns::Socket>(names).cancel_query(*q);
                }
                sockets.get_mut::<tcp::Socket>(*handle).abort();
                *step = Step::Rest;
                if !left {
                    tell(End::Lost as u8);
                }
            }
            match step {
                Step::Rest if left => {
                    w.come.clear();
                    w.go.clear();
                    w.left.store(false, Release);
                    w.state.store(FREE, Release);
                }
                Step::Rest if state == ASKED && !online => tell(End::Lost as u8),
                Step::Rest if state == ASKED => {
                    w.state.store(OPENING, Release);
                    let (name, port) = critical_section::with(|cs| w.to.borrow_ref(cs).clone());
                    if let Ok(address) = name.parse::<Ipv4Address>() {
                        *step = dial(iface, sockets, *handle, address.into(), port);
                    } else {
                        *step = sockets.get_mut::<dns::Socket>(names).start_query(iface.context(), &name, DnsQueryType::A).map_or(Step::Rest, Step::Name);
                    }
                    if let Step::Rest = step {
                        tell(End::NoName as u8);
                    }
                }
                Step::Rest => {}
                Step::Name(q) => match sockets.get_mut::<dns::Socket>(names).get_query_result(*q) {
                    Err(dns::GetQueryResultError::Pending) => {}
                    found => {
                        let port = critical_section::with(|cs| w.to.borrow_ref(cs).1);
                        *step = found.ok().and_then(|a| a.first().copied()).map_or(Step::Rest, |a| dial(iface, sockets, *handle, a, port));
                        if let Step::Rest = step {
                            tell(End::NoName as u8);
                        }
                    }
                },
                Step::Dial => {
                    let s = sockets.get_mut::<tcp::Socket>(*handle);
                    if s.may_send() {
                        *step = Step::Talk;
                        tell(OPEN);
                    } else if !s.is_open() {
                        *step = Step::Rest;
                        tell(End::Refused as u8);
                    }
                }
                Step::Talk => {
                    let s = sockets.get_mut::<tcp::Socket>(*handle);
                    let moved = pump(s, w);
                    if left && (w.go.is_empty() || !s.may_send()) {
                        s.close();
                        *step = Step::Leave(rt::now() + GOODBYE);
                    } else if !s.may_recv() && !s.can_recv() && state == OPEN {
                        // Se è già chiusa del tutto senza che abbia salutato, si è persa.
                        tell(if s.is_active() { End::Over } else { End::Lost } as u8);
                    }
                    news |= moved;
                }
                Step::Leave(until) => {
                    let s = sockets.get_mut::<tcp::Socket>(*handle);
                    // Ciò che arriva adesso non lo vuole più nessuno.
                    while s.recv(|b| (b.len(), b.len())).is_ok_and(|n| n > 0) {}
                    if !s.is_active() || s.state() == tcp::State::TimeWait || rt::now() >= *until {
                        s.abort();
                        *step = Step::Rest;
                        // Al prossimo giro si libera.
                        ring();
                    }
                }
            }
        }
        if news {
            service::wake();
        }
    }
}

fn dial(iface: &mut Interface, sockets: &mut SocketSet<'static>, handle: SocketHandle, to: IpAddress, port: u16) -> Step {
    let from = 49_152 + (random() % 16_384) as u16;
    // La casa finta di `tools/fakehouse.py`: è il PC che chiama, perché di solito non accetta chi chiama lui.
    #[cfg(feature = "house-test")]
    if port == 8123 {
        return sockets.get_mut::<tcp::Socket>(handle).listen(port).map_or(Step::Rest, |()| Step::Dial);
    }
    sockets.get_mut::<tcp::Socket>(handle).connect(iface.context(), (to, port), from).map_or(Step::Rest, |()| Step::Dial)
}

/// Sposta i byte tra TCP e i tubi. Dice se l'app ha qualcosa di nuovo: da leggere, o posto per scrivere.
fn pump(s: &mut tcp::Socket, w: &Wire) -> bool {
    let mut moved = false;
    while s.can_recv() {
        let n = w.come.put(|to| {
            s.recv(|from| {
                let n = from.len().min(to.len());
                to[..n].copy_from_slice(&from[..n]);
                (n, n)
            })
            .unwrap_or(0)
        });
        if n == 0 {
            break;
        }
        moved = true;
    }
    let tight = w.go.free() < PIPE_OUT / 2;
    while s.can_send() {
        let n = w.go.take(|from| s.send_slice(from).unwrap_or(0));
        if n == 0 {
            break;
        }
        moved |= tight;
    }
    moved
}
