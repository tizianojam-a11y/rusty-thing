//! L'IP sopra il Wi-Fi: indirizzo automatico, nomi, ora esatta. Protocolli di `smoltcp`.
//!
//! Nessuna copia: un pacchetto in arrivo si legge dal buffer in cui l'ha messo il DMA, uno in
//! partenza si scrive in quello da cui partirà.

use crate::{
    link::{Error, Packet, Wire},
    sockets::{self, Sockets},
};
use aligned::Aligned;
use core::cell::Cell;
use critical_section::Mutex;
use rusty_hosted::frame::{self, HEADER, MAX_FRAME, kind};
use rusty_rt as rt;
use rusty_time::{UnixMicros, sntp};
use smoltcp::{
    iface::{Config, Interface, SocketHandle, SocketSet, SocketStorage},
    phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken},
    socket::{dhcpv4, dns, udp},
    time::{Duration, Instant},
    wire::{DnsQueryType, EthernetAddress, HardwareAddress, IpAddress, IpCidr, Ipv4Cidr},
};

/// Pacchetti in partenza in attesa del filo.
const OUTGOING: usize = 8;
/// Pausa fra due tentativi mentre il chip chiede di rallentare.
const SLOW_REST: u64 = 20_000;
/// Prese di rete: indirizzo, nomi, ora, due per la prova di velocità, e quelle delle app.
const SOCKETS: usize = 6 + sockets::MOST;

const TIME_SERVER: &str = "pool.ntp.org";
/// L'ora si ricontrolla ogni sei ore; se fallisce si riprova dopo un minuto abbondante.
const TIME_REFRESH: u64 = 6 * 3600 * 1_000_000;
const TIME_RETRY: u64 = 70 * 1_000_000;
/// Attesa di una risposta del server dell'ora.
const TIME_ANSWER: u64 = 5_000_000;

/// Ora universale all'accensione della scheda, se si conosce.
static BOOT: Mutex<Cell<Option<UnixMicros>>> = Mutex::new(Cell::new(None));

/// Quando internet ha dato l'ora l'ultima volta, in microsecondi dall'accensione.
static SYNCED: Mutex<Cell<Option<u64>>> = Mutex::new(Cell::new(None));
/// Qualcuno vuole l'ora subito, senza aspettare il prossimo controllo.
static AGAIN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// L'ora esatta, quando internet l'ha data.
pub fn clock() -> Option<UnixMicros> {
    critical_section::with(|cs| BOOT.borrow(cs).get()).map(|boot| boot + rt::now() as i64)
}

/// Quando internet ha dato l'ora l'ultima volta, in microsecondi dall'accensione.
pub fn synced() -> Option<u64> {
    critical_section::with(|cs| SYNCED.borrow(cs).get())
}

/// Chiede l'ora a internet adesso. Se una domanda è già in viaggio, vale quella.
pub fn ask_time() {
    AGAIN.store(true, core::sync::atomic::Ordering::Release);
    crate::service::command(crate::service::Command::Attend);
}

/// Memoria della rete, una volta sola.
pub struct Memory {
    outgoing: [Packet; OUTGOING],
    sockets: [SocketStorage<'static>; SOCKETS],
    queries: [Option<dns::DnsQuery>; 1 + sockets::MOST],
    udp: [[u8; 2 * sntp::PACKET]; 2],
    meta: [[udp::PacketMetadata; 2]; 2],
}

impl Memory {
    pub const fn new() -> Self {
        Self {
            outgoing: [const { Aligned([0; MAX_FRAME]) }; OUTGOING],
            sockets: [SocketStorage::EMPTY; SOCKETS],
            queries: [const { None }; 1 + sockets::MOST],
            udp: [[0; 2 * sntp::PACKET]; 2],
            meta: [[udp::PacketMetadata::EMPTY; 2]; 2],
        }
    }
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

/// I pacchetti in partenza, in un anello.
struct Outgoing {
    packets: &'static mut [Packet; OUTGOING],
    lengths: [u16; OUTGOING],
    head: usize,
    len: usize,
}

impl Outgoing {
    /// Spedisce finché il chip accetta. Se chiede di rallentare il resto aspetta qui: a buttarlo via
    /// TCP lo prenderebbe per una perdita e si fermerebbe.
    fn flush(&mut self, wire: &mut Wire) -> Result<(), Error> {
        while self.len > 0 && !wire.slow {
            let (packet, len) = (&mut self.packets[self.head], self.lengths[self.head] as usize);
            self.head = (self.head + 1) % OUTGOING;
            self.len -= 1;
            wire.send(packet, len)?;
        }
        Ok(())
    }
}

/// La scheda di rete come la vede `smoltcp`, per un pacchetto in arrivo alla volta.
struct Port<'a> {
    arrived: Option<&'a [u8]>,
    outgoing: &'a mut Outgoing,
}

struct Arrived<'a>(&'a [u8]);
struct Slot<'a>(&'a mut Outgoing);

impl Device for Port<'_> {
    type RxToken<'a>
        = Arrived<'a>
    where
        Self: 'a;
    type TxToken<'a>
        = Slot<'a>
    where
        Self: 'a;

    fn receive(&mut self, _: Instant) -> Option<(Arrived<'_>, Slot<'_>)> {
        let packet = self.arrived.take()?;
        (self.outgoing.len < OUTGOING).then_some((Arrived(packet), Slot(self.outgoing)))
    }

    fn transmit(&mut self, _: Instant) -> Option<Slot<'_>> {
        (self.outgoing.len < OUTGOING).then_some(Slot(self.outgoing))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = 1514;
        c.max_burst_size = Some(OUTGOING);
        c
    }
}

impl RxToken for Arrived<'_> {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(self.0)
    }
}

impl TxToken for Slot<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let o = self.0;
        let at = (o.head + o.len) % OUTGOING;
        let packet = &mut o.packets[at];
        packet[..HEADER].copy_from_slice(&frame::header(kind::STATION, len));
        let r = f(&mut packet[HEADER..HEADER + len]);
        o.lengths[at] = (HEADER + len) as u16;
        o.len += 1;
        r
    }
}

enum TimeStep {
    /// Si aspetta questo istante per chiedere di nuovo.
    Rest(u64),
    Name(dns::QueryHandle),
    Answer { nonce: u64, asked: u64 },
}

pub struct Ip {
    iface: Interface,
    sockets: SocketSet<'static>,
    outgoing: Outgoing,
    dhcp: SocketHandle,
    dns: SocketHandle,
    time: SocketHandle,
    step: TimeStep,
    apps: Sockets,
    #[cfg(feature = "speed-test")]
    speed: crate::speed::Server,
    #[cfg(feature = "cast")]
    cast: crate::cast::Caster,
    /// Entrati in una rete: senza, non si spedisce niente.
    up: bool,
}

fn instant() -> Instant {
    Instant::from_micros(rt::now() as i64)
}

impl Ip {
    pub fn new(memory: &'static mut Memory, mac: [u8; 6], space: &'static mut [u8]) -> Self {
        let Memory { outgoing, sockets, queries, udp: [rx, tx], meta: [rx_meta, tx_meta] } = memory;
        let mut outgoing = Outgoing { packets: outgoing, lengths: [0; OUTGOING], head: 0, len: 0 };
        let mut config = Config::new(HardwareAddress::Ethernet(EthernetAddress(mac)));
        config.random_seed = random();
        let iface = Interface::new(config, &mut Port { arrived: None, outgoing: &mut outgoing }, instant());
        let mut sockets = SocketSet::new(&mut sockets[..]);
        let buffer = |meta, data| udp::PacketBuffer::new(meta, data);
        let time = udp::Socket::new(buffer(&mut rx_meta[..], &mut rx[..]), buffer(&mut tx_meta[..], &mut tx[..]));
        let mut dhcp = dhcpv4::Socket::new();
        // Il primo pacchetto dopo l'ingresso si perde spesso: smoltcp riproverebbe dopo 10 s.
        let mut retry = dhcpv4::RetryConfig::default();
        (retry.discover_timeout, retry.initial_request_timeout) = (Duration::from_secs(1), Duration::from_secs(1));
        dhcp.set_retry_config(retry);
        #[cfg(feature = "speed-test")]
        let speed = crate::speed::Server::new(&mut sockets);
        #[cfg(feature = "cast")]
        let cast = crate::cast::Caster::new(&mut sockets, random);
        let apps = Sockets::new(&mut sockets, space);
        Self {
            #[cfg(feature = "cast")]
            cast,
            #[cfg(feature = "speed-test")]
            speed,
            apps,
            iface,
            outgoing,
            dhcp: sockets.add(dhcp),
            dns: sockets.add(dns::Socket::new(&[], &mut queries[..])),
            time: sockets.add(time),
            sockets,
            step: TimeStep::Rest(0),
            up: false,
        }
    }

    /// Entrati nella rete (`true`) o usciti: si riparte a chiedere un indirizzo, o lo si lascia.
    pub fn set_up(&mut self, up: bool) {
        self.up = up;
        (self.outgoing.head, self.outgoing.len) = (0, 0);
        self.sockets.get_mut::<dhcpv4::Socket>(self.dhcp).reset();
        self.lose_address();
    }

    pub fn address(&self) -> Option<Ipv4Cidr> {
        self.iface.ip_addrs().iter().map(|IpCidr::Ipv4(a)| *a).next()
    }

    /// Un pacchetto appena arrivato.
    pub fn arrived(&mut self, wire: &mut Wire, packet: &[u8]) -> Result<(), Error> {
        if !self.up {
            return Ok(());
        }
        // Serve posto per la risposta, altrimenti il pacchetto andrebbe perso.
        if self.outgoing.len == OUTGOING {
            self.outgoing.flush(wire)?;
        }
        let mut port = Port { arrived: Some(packet), outgoing: &mut self.outgoing };
        self.iface.poll_ingress_single(instant(), &mut port, &mut self.sockets);
        Ok(())
    }

    /// Fa avanzare i protocolli e spedisce. Restituisce quando richiamarla, se non arriva niente.
    pub fn advance(&mut self, wire: &mut Wire) -> Result<u64, Error> {
        if !self.up {
            self.follow_apps();
            return Ok(u64::MAX);
        }
        #[cfg(feature = "cast")]
        let began = rt::now();
        loop {
            self.follow_dhcp();
            self.follow_time();
            self.follow_apps();
            #[cfg(feature = "speed-test")]
            self.speed.follow(&mut self.sockets, wire);
            #[cfg(feature = "cast")]
            self.cast.follow(&mut self.sockets);
            let mut port = Port { arrived: None, outgoing: &mut self.outgoing };
            self.iface.poll(instant(), &mut port, &mut self.sockets);
            self.follow_apps();
            if self.outgoing.len == 0 || wire.slow {
                break;
            }
            self.outgoing.flush(wire)?;
        }
        let protocols = self.iface.poll_at(instant(), &self.sockets).map_or(u64::MAX, |t| t.total_micros() as u64);
        let apps = self.apps.due();
        let time = match self.step {
            _ if self.address().is_none() => u64::MAX,
            TimeStep::Rest(at) => at,
            TimeStep::Name(_) => u64::MAX,
            TimeStep::Answer { asked, .. } => asked + TIME_ANSWER,
        };
        #[cfg(feature = "speed-test")]
        let time = time.min(self.speed.due());
        #[cfg(feature = "cast")]
        let time = time.min(self.cast.due());
        #[cfg(feature = "cast")]
        self.cast.turn(rt::now() - began);
        // Con l'anello fermo i protocolli chiedono di essere richiamati subito: si girerebbe a vuoto.
        // Quando il chip si libera chiama lui.
        let soonest = if wire.slow { rt::now() + SLOW_REST } else { 0 };
        Ok(protocols.min(time).min(apps).max(soonest))
    }

    fn follow_apps(&mut self) {
        let online = self.up && self.address().is_some();
        self.apps.follow(&mut self.iface, &mut self.sockets, self.dns, online);
    }

    fn lose_address(&mut self) {
        self.iface.update_ip_addrs(|a| a.clear());
        self.iface.routes_mut().remove_default_ipv4_route();
        if let TimeStep::Name(q) = self.step {
            self.sockets.get_mut::<dns::Socket>(self.dns).cancel_query(q);
        }
        self.step = TimeStep::Rest(0);
    }

    fn follow_dhcp(&mut self) {
        match self.sockets.get_mut::<dhcpv4::Socket>(self.dhcp).poll() {
            None => {}
            Some(dhcpv4::Event::Deconfigured) => self.lose_address(),
            Some(dhcpv4::Event::Configured(c)) => {
                let (address, router) = (c.address, c.router);
                let servers: heapless::Vec<IpAddress, 2> = c.dns_servers.iter().take(2).map(|&a| a.into()).collect();
                self.iface.update_ip_addrs(|a| {
                    a.clear();
                    let _ = a.push(IpCidr::Ipv4(address));
                });
                if let Some(router) = router {
                    let _ = self.iface.routes_mut().add_default_ipv4_route(router);
                }
                self.sockets.get_mut::<dns::Socket>(self.dns).update_servers(&servers);
            }
        }
    }

    /// Chiede l'ora a internet: prima il nome del server, poi un pacchetto di andata e ritorno.
    fn follow_time(&mut self) {
        if self.address().is_none() {
            return;
        }
        let now = rt::now();
        let retry = TimeStep::Rest(now + TIME_RETRY);
        if AGAIN.swap(false, core::sync::atomic::Ordering::AcqRel)
            && let TimeStep::Rest(_) = self.step
        {
            self.step = TimeStep::Rest(now);
        }
        match self.step {
            TimeStep::Rest(at) if now >= at => {
                let dns = self.sockets.get_mut::<dns::Socket>(self.dns);
                self.step = dns.start_query(self.iface.context(), TIME_SERVER, DnsQueryType::A).map_or(retry, TimeStep::Name);
            }
            TimeStep::Rest(_) => {}
            TimeStep::Name(query) => {
                let server = match self.sockets.get_mut::<dns::Socket>(self.dns).get_query_result(query) {
                    Err(dns::GetQueryResultError::Pending) => return,
                    Err(_) => None,
                    Ok(found) => found.first().copied(),
                };
                let socket = self.sockets.get_mut::<udp::Socket>(self.time);
                socket.close();
                let nonce = random();
                // Porta a caso: chi non ha visto la domanda non può rispondere al posto del server.
                let port = 49_152 + (random() % 16_384) as u16;
                let sent = server.is_some_and(|server| socket.bind(port).is_ok() && socket.send_slice(&sntp::request(nonce), (server, sntp::PORT)).is_ok());
                self.step = if sent { TimeStep::Answer { nonce, asked: now } } else { retry };
            }
            TimeStep::Answer { nonce, asked } => {
                let reply = self.sockets.get_mut::<udp::Socket>(self.time).recv().ok().and_then(|(data, _)| sntp::parse(data, nonce));
                if let Some(time) = reply {
                    // La risposta è stata scritta circa a metà del viaggio.
                    let boot = time - (asked + (now - asked) / 2) as i64;
                    critical_section::with(|cs| {
                        BOOT.borrow(cs).set(Some(boot));
                        SYNCED.borrow(cs).set(Some(now));
                    });
                    self.step = TimeStep::Rest(now + TIME_REFRESH);
                } else if now >= asked + TIME_ANSWER {
                    self.step = retry;
                }
            }
        }
    }
}

/// Numeri imprevedibili dal generatore del chip.
pub(crate) fn random() -> u64 {
    rusty_bsp::dice::number()
}
