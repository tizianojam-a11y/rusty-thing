//! Prova di velocità: il PC si collega alla porta 5001 e manda una lettera. `D`: la scheda spedisce
//! finché il PC non chiude. `U`: la scheda riceve e butta via. Dall'altra parte c'è `tools/netspeed.py`.
//!
//! Sulla stessa porta UDP si contano le perdite: `G`, pausa in us e quantità: la scheda spedisce tanti
//! pacchetti numerati a quel passo. `X`: un pacchetto da contare. `Q`: quanti ne sono arrivati?
//! `B` e 1 o 0: comincia o smette di cercare dispositivi Bluetooth, per vedere quanto costa al Wi-Fi.

use crate::{
    link::{Traffic, Wire},
    service,
};
use rusty_rt as rt;
use smoltcp::{
    iface::{SocketHandle, SocketSet},
    socket::{tcp, udp},
    wire::IpEndpoint,
};
use static_cell::ConstStaticCell;

const PORT: u16 = 5001;
const WINDOW: usize = 56 * 1024;

const PAYLOAD: usize = 1400;
type Datagrams = ([udp::PacketMetadata; 16], [u8; 16 * 1472]);
static UDP: ConstStaticCell<[Datagrams; 2]> = ConstStaticCell::new([const { ([udp::PacketMetadata::EMPTY; 16], [0; 16 * 1472]) }; 2]);
static MEMORY: ConstStaticCell<[[u8; WINDOW]; 2]> = ConstStaticCell::new([[0; WINDOW]; 2]);

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Idle,
    Down,
    Up,
}

/// Una serie di pacchetti numerati da spedire.
struct Burst {
    to: IpEndpoint,
    gap: u64,
    due: u64,
    next: u32,
    count: u32,
}

pub struct Server {
    udp: SocketHandle,
    burst: Option<Burst>,
    counted: u32,
    socket: SocketHandle,
    mode: Mode,
    bytes: u64,
    start: u64,
    before: Traffic,
}

impl Server {
    pub fn new(sockets: &mut SocketSet<'static>) -> Self {
        let [rx, tx] = MEMORY.take();
        let mut socket = tcp::Socket::new(tcp::SocketBuffer::new(&mut rx[..]), tcp::SocketBuffer::new(&mut tx[..]));
        socket.set_nagle_enabled(false);
        socket.set_congestion_control(tcp::CongestionControl::Reno);
        let [(rx_meta, rx), (tx_meta, tx)] = UDP.take();
        let mut udp = udp::Socket::new(udp::PacketBuffer::new(&mut rx_meta[..], &mut rx[..]), udp::PacketBuffer::new(&mut tx_meta[..], &mut tx[..]));
        udp.bind(PORT).expect("porta UDP");
        Self { udp: sockets.add(udp), burst: None, counted: 0, socket: sockets.add(socket), mode: Mode::Idle, bytes: 0, start: 0, before: Traffic::default() }
    }

    /// Quando spedire il prossimo pacchetto numerato.
    pub fn due(&self) -> u64 {
        self.burst.as_ref().map_or(u64::MAX, |b| b.due)
    }

    fn follow_udp(&mut self, sockets: &mut SocketSet<'static>) {
        let s = sockets.get_mut::<udp::Socket>(self.udp);
        while let Ok((data, from)) = s.recv() {
            let word = |at: usize| data.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            match data.first() {
                Some(b'G') => self.burst = Some(Burst { to: from.endpoint, gap: word(1) as u64, due: rt::now(), next: 0, count: word(5) }),
                Some(b'B') => {
                    service::command(service::Command::SearchBluetooth(data.get(1) == Some(&1)));
                }
                Some(b'X') => self.counted += 1,
                Some(b'Q') => {
                    let n = core::mem::take(&mut self.counted);
                    let _ = s.send_slice(&n.to_le_bytes(), from.endpoint);
                }
                _ => {}
            }
        }
        while let Some(b) = &mut self.burst
            && rt::now() >= b.due
            && let Ok(buf) = s.send(PAYLOAD, b.to)
        {
            buf.fill(0);
            buf[..4].copy_from_slice(&b.next.to_le_bytes());
            (b.next, b.due) = (b.next + 1, b.due + b.gap);
            if b.next == b.count {
                self.burst = None;
            }
        }
    }

    pub fn follow(&mut self, sockets: &mut SocketSet<'static>, wire: &Wire) {
        self.follow_udp(sockets);
        let s = sockets.get_mut::<tcp::Socket>(self.socket);
        if !s.is_open() {
            let _ = s.listen(PORT);
        }
        if self.mode == Mode::Idle && s.can_recv() {
            let mut letter = [0];
            let _ = s.recv_slice(&mut letter);
            self.mode = if letter[0] == b'D' { Mode::Down } else { Mode::Up };
            (self.bytes, self.start, self.before) = (0, rt::now(), wire.traffic);
        }
        match self.mode {
            Mode::Idle => {}
            Mode::Down => {
                while let Ok(n @ 1..) = s.send(|b| (b.len(), b.len())) {
                    self.bytes += n as u64;
                }
            }
            Mode::Up => {
                while let Ok(n @ 1..) = s.recv(|b| (b.len(), b.len())) {
                    self.bytes += n as u64;
                }
            }
        }
        if self.mode != Mode::Idle && !s.may_recv() {
            s.close();
            let (t, b, time) = (wire.traffic, self.before, rt::now() - self.start);
            log::info!(
                "velocità: {} {} byte in {} ms, {} kbit/s; letture {}, scritture {}, attese di un buffer {}, avvisi persi {}, rallenta {}",
                if self.mode == Mode::Down { "spediti" } else { "ricevuti" },
                self.bytes, time / 1000, self.bytes * 8000 / time.max(1),
                t.reads - b.reads, t.writes - b.writes, t.waits - b.waits, t.missed - b.missed, t.slowdowns - b.slowdowns
            );
            self.mode = Mode::Idle;
        }
    }
}
