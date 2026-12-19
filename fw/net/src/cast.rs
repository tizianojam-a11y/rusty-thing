//! La trasmissione dello schermo (piano T): i quadri H.264 che il codificatore consegna con [`send`] diventano
//! pacchetti RTP sigillati (`rusty-cast`) verso chi guarda.
//!
//! Il ricevitore manda `RCST` ogni secondo sulla porta [`PORT`]: da lì la scheda trasmette a lui, finché smette di
//! chiamare per 3 s. Sulla stessa porta arrivano i NACK (RTCP), e il pacchetto chiesto riparte dall'anello in PSRAM, e
//! `RCSI` quando il ricevitore ha perso un pezzo per sempre: il prossimo quadro sarà chiave.
//!
//! I pacchetti si sigillano tutti nell'anello appena il quadro arriva, poi partono man mano che la presa li accetta:
//! l'anello fa da coda, e un quadro nuovo si prende solo quando il precedente è partito tutto. Così è il Wi-Fi a dare
//! il passo al codificatore, e nessun pacchetto si perde perché la presa era piena.
//!
//! Prova: la chiave nasce a caso all'accensione e si legge nel log (seriale USB, solo chi ha il cavo). L'abbinamento
//! col codice di 4 cifre (piano T, passo T4) la sostituirà.

use core::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};

use critical_section::Mutex;
use rusty_cast::{PACKET, ROOM, clock, h264::units, history::History, kind, nack, send::Sender};
use rusty_rt as rt;
use smoltcp::{
    iface::{SocketHandle, SocketSet},
    socket::udp,
    wire::IpEndpoint,
};
use static_cell::ConstStaticCell;

use crate::service;

pub const PORT: u16 = 5004;
/// Posti dell'anello: un quadro I molto ricco (214 KB a QP 26) ne prende 160.
const SLOTS: usize = 512;
/// Pacchetti in attesa nella presa: in uscita e in entrata (saluti e NACK, piccoli).
const OUT: usize = 24;
const IN: usize = 8;
const IN_BYTES: usize = 2048;
const RING_BYTES: usize = size_of::<History<SLOTS>>();
/// La PSRAM per l'anello e per i dati della presa, da dare con [`give_memory`] prima che parta la rete. In RAM interna
/// restano solo le descrizioni dei pacchetti: il caricatore copia ogni byte di quella memoria.
pub const MEMORY: usize = RING_BYTES + OUT * PACKET + IN_BYTES;
/// Un quadro più grande di metà anello non si spedisce: non resterebbe niente da rimandare.
const LARGEST: usize = SLOTS / 2 * ROOM;
/// Senza `RCST` per tanto, nessuno guarda più.
const SILENCE: u64 = 3_000_000;
/// Un pacchetto ogni tanto, non a raffica: con un quadro I intero spedito di colpo (38 pacchetti) la radio ne perdeva
/// centinaia in 5 s (misurato). 450 us sono al più 25 Mbit/s: un quadro da 52 KB esce in 17 ms, metà del passo a 30.
const GAP: u64 = 450;

static RX: ConstStaticCell<[udp::PacketMetadata; IN]> = ConstStaticCell::new([udp::PacketMetadata::EMPTY; IN]);
static TX: ConstStaticCell<[udp::PacketMetadata; OUT]> = ConstStaticCell::new([udp::PacketMetadata::EMPTY; OUT]);

static RING: Mutex<Cell<Option<&'static mut [u8]>>> = Mutex::new(Cell::new(None));
/// Il quadro offerto: indirizzo, lunghezza, istante a 90 kHz.
static OFFER: Mutex<Cell<Option<(usize, usize, u32)>>> = Mutex::new(Cell::new(None));
static WATCHING: AtomicBool = AtomicBool::new(false);
static REFRESH: AtomicBool = AtomicBool::new(false);

/// La memoria dell'anello: [`MEMORY`] byte, allineati a 8.
pub fn give_memory(memory: &'static mut [u8]) {
    critical_section::with(|cs| RING.borrow(cs).set(Some(memory)));
}

/// Qualcuno guarda: senza, il codificatore può dormire.
pub fn watching() -> bool {
    WATCHING.load(Ordering::Acquire)
}

/// Il ricevitore ha chiesto un quadro chiave (ha perso un pezzo, o è appena arrivato): lo si dà una volta.
pub fn take_refresh() -> bool {
    REFRESH.swap(false, Ordering::AcqRel)
}

/// Consegna un quadro (unità NAL con il codice d'inizio, come escono dal codificatore) e aspetta che sia sigillato
/// nell'anello: dopo, `frame` si può riscrivere. Se nessuno guarda, ritorna subito senza spedire.
pub fn send(frame: &[u8], micros: u64) {
    if !watching() {
        return;
    }
    let time = (micros * clock::VIDEO as u64 / 1_000_000) as u32;
    critical_section::with(|cs| OFFER.borrow(cs).set(Some((frame.as_ptr() as usize, frame.len(), time))));
    service::command(service::Command::Attend);
    // Il prestito di `frame` dura finché la rete non l'ha copiato.
    while critical_section::with(|cs| OFFER.borrow(cs).get().is_some()) {
        if !watching() {
            critical_section::with(|cs| OFFER.borrow(cs).set(None));
            return;
        }
        rt::sleep(1_000);
    }
}

pub struct Caster {
    socket: SocketHandle,
    sender: Sender<'static, SLOTS>,
    to: Option<IpEndpoint>,
    heard: u64,
    /// Il prossimo indice da mettere sulla presa, e quando.
    sent: u64,
    slot: u64,
    stats: Stats,
}

#[derive(Default)]
struct Stats {
    since: u64,
    frames: u32,
    skipped: u32,
    packets: u32,
    bytes: u64,
    resent: u32,
    asked: u32,
    /// Microsecondi spesi a sigillare.
    sealing: u64,
    /// Quadri chiave chiesti dal ricevitore.
    refresh: u32,
}

impl Caster {
    pub fn new(sockets: &mut SocketSet<'static>, random: impl Fn() -> u64) -> Self {
        let memory = critical_section::with(|cs| RING.borrow(cs).take()).expect("cast::give_memory prima della rete");
        let (ring, rest) = memory.split_at_mut(RING_BYTES);
        let (tx, rx) = rest.split_at_mut(OUT * PACKET);
        let ring = History::<SLOTS>::zeroed(ring).expect("memoria dell'anello corta o non allineata");
        let mut key = [0u8; 32];
        for c in key.chunks_mut(8) {
            c.copy_from_slice(&random().to_le_bytes());
        }
        log::info!("trasmissione: porta {PORT}, chiave di prova {}", Hex(&key));
        let first = random() as u16 & 0x7fff;
        let sender = Sender::new(random() as u32, kind::H264, &key, first, ring);
        let (rx, tx) = (udp::PacketBuffer::new(&mut RX.take()[..], &mut rx[..IN_BYTES]), udp::PacketBuffer::new(&mut TX.take()[..], tx));
        let mut socket = udp::Socket::new(rx, tx);
        socket.bind(PORT).expect("porta della trasmissione");
        let sent = sender.newest().wrapping_add(1);
        Caster { socket: sockets.add(socket), sender, to: None, heard: 0, sent, slot: 0, stats: Stats::default() }
    }

    /// Quando richiamare [`follow`](Self::follow) anche se non arriva niente.
    pub fn due(&self) -> u64 {
        match self.to {
            None => u64::MAX,
            Some(_) if self.sent <= self.sender.newest() => self.slot,
            Some(_) => (self.heard + SILENCE).min(self.stats.since + 5_000_000),
        }
    }

    pub fn follow(&mut self, sockets: &mut SocketSet<'static>) {
        let now = rt::now();
        let s = sockets.get_mut::<udp::Socket>(self.socket);
        let mut asked = heapless::Vec::<u16, 64>::new();
        let mut greet = None;
        while let Ok((data, meta)) = s.recv() {
            if data.starts_with(b"RCST") {
                if self.to != Some(meta.endpoint) {
                    log::info!("trasmissione: guarda {}", meta.endpoint);
                    REFRESH.store(true, Ordering::Release);
                    self.stats = Stats { since: now, ..Stats::default() };
                }
                (self.to, self.heard, greet) = (Some(meta.endpoint), now, Some(meta.endpoint));
                WATCHING.store(true, Ordering::Release);
            } else if Some(meta.endpoint) == self.to && data.starts_with(b"RCSI") {
                self.stats.refresh += 1;
                REFRESH.store(true, Ordering::Release);
            } else if Some(meta.endpoint) == self.to {
                nack::read(data, |seq| _ = asked.push(seq));
            }
        }
        // Al saluto si risponde col prossimo indice: il ricevitore ne ricava i 48 bit che il numero a 16 non porta.
        if let Some(to) = greet {
            let mut hello = *b"RCST\0\0\0\0\0\0\0\0";
            hello[4..].copy_from_slice(&self.sender.newest().wrapping_add(1).to_le_bytes());
            _ = s.send_slice(&hello, to);
        }
        if let Some(to) = self.to {
            for seq in asked {
                self.stats.asked += 1;
                let mut placed = false;
                self.sender.resend(seq, &mut |p| placed = s.send_slice(p, to).is_ok());
                self.stats.resent += placed as u32;
            }
        }
        if self.to.is_some() && now > self.heard + SILENCE {
            log::info!("trasmissione: nessuno guarda più");
            self.to = None;
            WATCHING.store(false, Ordering::Release);
        }
        let Some(to) = self.to else {
            critical_section::with(|cs| OFFER.borrow(cs).set(None));
            return;
        };
        // Prima si finisce il quadro in corso, poi se ne prende un altro.
        if self.sent > self.sender.newest()
            && let Some((at, len, time)) = critical_section::with(|cs| OFFER.borrow(cs).get())
        {
            // SAFETY: `send` tiene in prestito il quadro finché OFFER non torna vuoto, qui sotto.
            let frame = unsafe { core::slice::from_raw_parts(at as *const u8, len) };
            if len > LARGEST {
                self.stats.skipped += 1;
            } else {
                let start = rt::now();
                let mut all = units(frame).peekable();
                while let Some(unit) = all.next() {
                    self.sender.unit(unit, time, all.peek().is_none(), &mut |_| {});
                }
                self.stats.frames += 1;
                self.stats.bytes += len as u64;
                self.stats.sealing += rt::now() - start;
            }
            critical_section::with(|cs| OFFER.borrow(cs).set(None));
        }
        // Se si è indietro (la presa era piena) non si recupera a raffica: al più un passo di ritardo.
        self.slot = self.slot.max(now.saturating_sub(GAP));
        while self.sent <= self.sender.newest() && now >= self.slot {
            let mut placed = true;
            let kept = self.sender.resend(self.sent as u16, &mut |p| placed = s.send_slice(p, to).is_ok());
            if kept && !placed {
                break;
            }
            self.sent += 1;
            self.stats.packets += kept as u32;
            self.slot += GAP;
        }
        if now >= self.stats.since + 5_000_000 {
            let t = (now - self.stats.since).max(1);
            let s = &self.stats;
            log::info!(
                "trasmissione: {} quadri/s, {} byte l'uno, {} kbit/s, sigillo {} us a quadro, {} pacchetti, {} chiesti di nuovo ({} rimandati), {} quadri chiave chiesti, {} quadri troppo grandi",
                s.frames as u64 * 1_000_000 / t,
                s.bytes / s.frames.max(1) as u64,
                s.bytes * 8_000 / t,
                s.sealing / s.frames.max(1) as u64,
                s.packets,
                s.asked,
                s.resent,
                s.refresh,
                s.skipped
            );
            self.stats = Stats { since: now, ..Stats::default() };
        }
    }
}

struct Hex<'a>(&'a [u8]);

impl core::fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}
