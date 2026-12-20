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
//! Si trasmette solo a chi si è abbinato ([`rusty_cast::pair`]): `RCSC`, `RCSY`, `RCSR`, poi la persona confronta il
//! codice di 4 cifre e il sistema risponde con [`answer`]. La chiave dell'abbinamento la tiene il sistema nella sua
//! cassaforte e la dà a ogni accensione con [`use_key`]; i sigilli usano una chiave di sessione ricavata da quella e
//! da un sale a caso, che il saluto porta al ricevitore. Prima di un abbinamento non si risponde ai saluti.

use core::{
    cell::Cell,
    sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering},
};

use critical_section::Mutex;
use rusty_cast::{PACKET, ROOM, clock, h264::units, history::History, kind, nack, pair, send::Sender};
use rusty_rt as rt;
use smoltcp::{
    iface::{SocketHandle, SocketSet},
    socket::udp,
    wire::IpEndpoint,
};
use static_cell::ConstStaticCell;

use crate::seal::Hard;
use crate::service;

pub const PORT: u16 = 5004;
/// Posti dell'anello: un quadro I molto ricco (214 KB a QP 26) ne prende 160.
const SLOTS: usize = 512;
/// Pacchetti in attesa nella presa: in uscita e in entrata (saluti e NACK, piccoli).
const OUT: usize = 24;
const IN: usize = 8;
const IN_BYTES: usize = 2048;
const RING_BYTES: usize = size_of::<History<SLOTS>>();
/// Posti dell'anello del suono: 64 blocchi da 5 ms, 320 ms da rimandare.
const VOICE_SLOTS: usize = 64;
const VOICE_BYTES: usize = size_of::<History<VOICE_SLOTS>>();
/// Blocchi di suono in attesa di essere spediti: 40 ms.
const QUEUE: usize = 8;
/// Campioni in un blocco: coppie stereo.
const SAMPLES: usize = 2 * rusty_cast::audio::BLOCK;
const QUEUE_BYTES: usize = QUEUE * SAMPLES * 2;
/// La PSRAM per i due anelli, la coda del suono e i dati della presa, da dare con [`give_memory`] prima che parta la
/// rete. In RAM interna restano solo le descrizioni dei pacchetti: il caricatore copia ogni byte di quella memoria.
pub const MEMORY: usize = RING_BYTES + VOICE_BYTES + QUEUE_BYTES + OUT * PACKET + IN_BYTES;
/// La coda del suono sta in fondo, e i suoi campioni vogliono indirizzi pari.
const _: () = assert!(RING_BYTES % 8 == 0 && VOICE_BYTES % 8 == 0 && (MEMORY - QUEUE_BYTES) % 2 == 0);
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
/// Che cosa si trasmette, come scelto nelle impostazioni: [`VIDEO`] e [`AUDIO`]. Nessuno dei due: il tablet non risponde
/// al ricevitore, come se non ci fosse.
static ALLOWED: AtomicU8 = AtomicU8::new(VIDEO | AUDIO);
pub const VIDEO: u8 = 1;
pub const AUDIO: u8 = 2;

/// Che cosa si può trasmettere, da adesso: [`VIDEO`], [`AUDIO`], tutti e due, o zero.
pub fn allow(what: u8) {
    ALLOWED.store(what & (VIDEO | AUDIO), Ordering::Release);
    if what & (VIDEO | AUDIO) == 0 {
        WATCHING.store(false, Ordering::Release);
    }
}

fn allowed(what: u8) -> bool {
    ALLOWED.load(Ordering::Acquire) & what != 0
}

/// Qualcuno guarda e il video è permesso.
pub fn video() -> bool {
    watching() && allowed(VIDEO)
}
static REFRESH: AtomicBool = AtomicBool::new(false);
/// La chiave dell'abbinamento, dal sistema alla rete ([`use_key`]).
static KEY: Mutex<Cell<Option<[u8; 32]>>> = Mutex::new(Cell::new(None));
/// Un abbinamento appena accettato: la chiave, dalla rete al sistema che la conserva ([`take_paired`]).
static PAIRED: Mutex<Cell<Option<[u8; 32]>>> = Mutex::new(Cell::new(None));
/// Il codice da mostrare più uno; zero: nessuno chiede di abbinarsi.
static ASKING: AtomicU32 = AtomicU32::new(0);
/// La risposta della persona: 0 nessuna, 1 sì, 2 no.
static VERDICT: AtomicU8 = AtomicU8::new(0);

/// La chiave dell'abbinamento conservata: da ora si trasmette con quella.
pub fn use_key(key: [u8; 32]) {
    critical_section::with(|cs| KEY.borrow(cs).set(Some(key)));
    service::command(service::Command::Attend);
}

/// Un ricevitore chiede di abbinarsi: il codice da mostrare, finché la persona non risponde o il tempo non scade.
pub fn asking() -> Option<u16> {
    ASKING.load(Ordering::Acquire).checked_sub(1).map(|c| c as u16)
}

/// La persona ha confrontato i codici: sì o no.
pub fn answer(yes: bool) {
    if asking().is_some() {
        VERDICT.store(if yes { 1 } else { 2 }, Ordering::Release);
        ASKING.store(0, Ordering::Release);
        service::command(service::Command::Attend);
    }
}

/// La chiave di un abbinamento appena accettato, da conservare: una volta sola.
pub fn take_paired() -> Option<[u8; 32]> {
    critical_section::with(|cs| PAIRED.borrow(cs).take())
}
/// La coda del suono, in PSRAM: un blocco per posto. Chi suona scrive e avanza `WRITTEN`, la rete legge e avanza `READ`.
static QUEUED: AtomicUsize = AtomicUsize::new(0);
static WRITTEN: AtomicU32 = AtomicU32::new(0);
static READ: AtomicU32 = AtomicU32::new(0);
/// L'istante di ogni blocco, a 48 kHz, e se riparte dopo un silenzio.
static TIMES: [AtomicU32; QUEUE] = [const { AtomicU32::new(0) }; QUEUE];
static STARTS: [AtomicBool; QUEUE] = [const { AtomicBool::new(false) }; QUEUE];

/// La memoria dell'anello: [`MEMORY`] byte, allineati a 8.
pub fn give_memory(memory: &'static mut [u8]) {
    let (memory, queue) = memory.split_at_mut(MEMORY - QUEUE_BYTES);
    QUEUED.store(queue.as_mut_ptr() as usize, Ordering::Release);
    critical_section::with(|cs| RING.borrow(cs).set(Some(memory)));
}

/// Consegna un blocco di suono ([`rusty_cast::audio::BLOCK`] coppie, sinistra e destra) suonato all'istante `micros`;
/// `start` se arriva dopo un silenzio, in cui non si è spedito niente (DTX: il bit `marker` di RTP, RFC 3551).
/// Non aspetta: se la coda è piena (la rete è indietro di 40 ms) il blocco si perde, e il ricevitore mette silenzio.
pub fn send_sound(samples: &[i16], micros: u64, start: bool) -> bool {
    let at = QUEUED.load(Ordering::Acquire);
    if !watching() || !allowed(AUDIO) || at == 0 || samples.len() != SAMPLES {
        return false;
    }
    let (written, read) = (WRITTEN.load(Ordering::Relaxed), READ.load(Ordering::Acquire));
    if written.wrapping_sub(read) as usize >= QUEUE {
        return false;
    }
    let slot = written as usize % QUEUE;
    // SAFETY: il posto `slot` è di chi scrive finché `WRITTEN` non lo passa avanti: la rete legge solo i posti prima.
    let to = unsafe { core::slice::from_raw_parts_mut((at as *mut i16).add(slot * SAMPLES), SAMPLES) };
    to.copy_from_slice(samples);
    TIMES[slot].store((micros * clock::AUDIO as u64 / 1_000_000) as u32, Ordering::Relaxed);
    STARTS[slot].store(start, Ordering::Relaxed);
    WRITTEN.store(written.wrapping_add(1), Ordering::Release);
    service::command(service::Command::Attend);
    true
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
    if !video() {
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
    sender: Sender<'static, SLOTS, Hard>,
    /// Il suono: un altro flusso, con la sua sorgente e il suo anello.
    voice: Sender<'static, VOICE_SLOTS, Hard>,
    sources: (u32, u32),
    /// Il prossimo blocco è il primo dopo un silenzio (il bit `marker` di RTP).
    voice_starts: bool,
    to: Option<IpEndpoint>,
    heard: u64,
    /// Il sale di questa accensione, e se c'è una chiave d'abbinamento: senza, ai saluti non si risponde.
    salt: [u8; 16],
    paired: bool,
    /// L'abbinamento in corso: con chi, da quando, e la risposta da rimandare se il ricevitore non l'ha avuta.
    pairing: Option<(IpEndpoint, pair::Answer, u64)>,
    verdict: Option<([u8; pair::LONGEST], usize)>,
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
    /// Blocchi di suono spediti, e chiesti di nuovo.
    sound: u32,
    sound_asked: u32,
    /// Microsecondi a sigillare e consegnare il suono.
    sound_us: u64,
    /// Giri della rete, e microsecondi spesi in tutto (misura `ip`).
    turns: u32,
    turns_us: u64,
}

impl Caster {
    /// Quanto è durato un giro della rete: per sapere quanto costa ogni risveglio.
    pub fn turn(&mut self, micros: u64) {
        self.stats.turns += 1;
        self.stats.turns_us += micros;
    }

    pub fn new(sockets: &mut SocketSet<'static>, random: impl Fn() -> u64) -> Self {
        let memory = critical_section::with(|cs| RING.borrow(cs).take()).expect("cast::give_memory prima della rete");
        let (ring, rest) = memory.split_at_mut(RING_BYTES);
        let (voice, rest) = rest.split_at_mut(VOICE_BYTES);
        let (tx, rx) = rest.split_at_mut(OUT * PACKET);
        let ring = History::<SLOTS>::zeroed(ring).expect("memoria dell'anello corta o non allineata");
        let voice = History::<VOICE_SLOTS>::zeroed(voice).expect("memoria dell'anello del suono corta o non allineata");
        // Finché non arriva la chiave dell'abbinamento, una a caso che nessuno conosce.
        let mut key = [0u8; 32];
        for c in key.chunks_mut(8) {
            c.copy_from_slice(&random().to_le_bytes());
        }
        let mut salt = [0u8; 16];
        for c in salt.chunks_mut(8) {
            c.copy_from_slice(&random().to_le_bytes());
        }
        log::info!("trasmissione: porta {PORT}");
        let first = random() as u16 & 0x7fff;
        let mut sources = (random() as u32, random() as u32);
        // I due flussi non devono avere lo stesso numero: è metà del numero usato una volta del sigillo.
        if sources.1 == sources.0 {
            sources.1 ^= 1;
        }
        let sender = Sender::new(sources.0, kind::H264, Hard::new(&key), first, ring);
        let voice = Sender::new(sources.1, kind::L16, Hard::new(&key), random() as u16 & 0x7fff, voice);
        let (rx, tx) = (udp::PacketBuffer::new(&mut RX.take()[..], &mut rx[..IN_BYTES]), udp::PacketBuffer::new(&mut TX.take()[..], tx));
        let mut socket = udp::Socket::new(rx, tx);
        socket.bind(PORT).expect("porta della trasmissione");
        let sent = sender.newest().wrapping_add(1);
        Caster {
            socket: sockets.add(socket),
            sender,
            voice,
            sources,
            voice_starts: true,
            to: None,
            heard: 0,
            salt,
            paired: false,
            pairing: None,
            verdict: None,
            sent,
            slot: 0,
            stats: Stats::default(),
        }
    }

    /// Da ora i sigilli usano la chiave di sessione di `key`. I pacchetti già nell'anello restano col sigillo di prima:
    /// chi li chiedesse di nuovo li butterebbe, e chiederebbe un quadro chiave.
    fn rekey(&mut self, key: &[u8; 32]) {
        let session = pair::session(key, &self.salt);
        *self.sender.seal_mut() = Hard::new(&session);
        *self.voice.seal_mut() = Hard::new(&session);
        self.paired = true;
        REFRESH.store(true, Ordering::Release);
    }

    /// Quando richiamare [`follow`](Self::follow) anche se non arriva niente.
    pub fn due(&self) -> u64 {
        if let Some((_, _, since)) = &self.pairing {
            return since + pair::PATIENCE_US;
        }
        if self.to.is_some() && WRITTEN.load(Ordering::Acquire) != READ.load(Ordering::Relaxed) {
            return 0;
        }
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
        let mut voice_asked = heapless::Vec::<u16, 32>::new();
        let mut greet = None;
        let open = ALLOWED.load(Ordering::Acquire) != 0;
        if let Some(key) = critical_section::with(|cs| KEY.borrow(cs).take()) {
            self.rekey(&key);
        }
        // La persona ha risposto: si dice al ricevitore, e col sì la chiave nuova vale da subito.
        let verdict = VERDICT.swap(0, Ordering::AcqRel);
        if verdict != 0
            && let Some((to, answer, _)) = self.pairing.take()
        {
            let mut out = [0u8; pair::LONGEST];
            let n = answer.verdict(verdict == 1, &mut out);
            _ = s.send_slice(&out[..n], to);
            self.verdict = Some((out, n));
            if let (1, Some((_, key))) = (verdict, answer.agreed) {
                log::info!("trasmissione: abbinato un ricevitore");
                critical_section::with(|cs| PAIRED.borrow(cs).set(Some(key)));
                // Chi guardava con la chiave di prima non capirebbe più niente.
                self.to = None;
                WATCHING.store(false, Ordering::Release);
                self.rekey(&key);
            } else {
                log::info!("trasmissione: abbinamento rifiutato");
            }
        }
        if self.pairing.as_ref().is_some_and(|p| now > p.2 + pair::PATIENCE_US) || (!open && self.pairing.is_some()) {
            log::info!("trasmissione: abbinamento lasciato a metà");
            self.pairing = None;
            ASKING.store(0, Ordering::Release);
        }
        while let Ok((data, meta)) = s.recv() {
            if !open {
                // Trasmissione spenta nelle impostazioni: si legge e si butta, senza rispondere.
                continue;
            }
            let mut out = [0u8; pair::LONGEST];
            if data.starts_with(pair::COMMIT) {
                // Un ricevitore alla volta: un altro aspetta che il primo finisca o che scada il tempo.
                match &self.pairing {
                    Some((to, answer, _)) if *to == meta.endpoint && answer.same(data) => {
                        let n = answer.offer(&mut out);
                        _ = s.send_slice(&out[..n], meta.endpoint);
                    }
                    Some(_) => {}
                    None => {
                        let mut secret = [0u8; 32];
                        secret.chunks_mut(8).for_each(|c| c.copy_from_slice(&crate::ip::random().to_le_bytes()));
                        if let Some(answer) = pair::Answer::new(data, secret) {
                            log::info!("trasmissione: un ricevitore chiede di abbinarsi");
                            let n = answer.offer(&mut out);
                            _ = s.send_slice(&out[..n], meta.endpoint);
                            self.pairing = Some((meta.endpoint, answer, now));
                            self.verdict = None;
                        }
                    }
                }
                continue;
            }
            if data.starts_with(pair::REVEAL) {
                match &mut self.pairing {
                    Some((to, answer, _)) if *to == meta.endpoint => {
                        if let Some(code) = answer.hear(data) {
                            ASKING.store(code as u32 + 1, Ordering::Release);
                        }
                    }
                    // La risposta si era persa: la si rimanda.
                    None => {
                        if let Some((out, n)) = &self.verdict {
                            _ = s.send_slice(&out[..*n], meta.endpoint);
                        }
                    }
                    Some(_) => {}
                }
                continue;
            }
            if data.starts_with(b"RCST") && !self.paired {
                continue;
            }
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
                // La richiesta dice di quale flusso: il suono ha i suoi numeri.
                let mut seqs = heapless::Vec::<u16, 64>::new();
                if nack::read(data, |seq| _ = seqs.push(seq)) == Some(self.sources.1) {
                    seqs.iter().for_each(|&s| _ = voice_asked.push(s));
                } else {
                    seqs.iter().for_each(|&s| _ = asked.push(s));
                }
            }
        }
        // Al saluto si risponde coi prossimi indici, del video e del suono: il ricevitore ne ricava i 48 bit che il numero
        // a 16 non porta.
        // E il sale di questa accensione, da cui il ricevitore ricava la chiave di sessione.
        if let Some(to) = greet {
            let mut hello = [0u8; 36];
            hello[..4].copy_from_slice(b"RCST");
            hello[4..12].copy_from_slice(&self.sender.newest().wrapping_add(1).to_le_bytes());
            hello[12..20].copy_from_slice(&self.voice.newest().wrapping_add(1).to_le_bytes());
            hello[20..].copy_from_slice(&self.salt);
            _ = s.send_slice(&hello, to);
        }
        if let Some(to) = self.to {
            for seq in voice_asked {
                self.stats.sound_asked += 1;
                self.voice.resend(seq, &mut |p| _ = s.send_slice(p, to));
            }
            for seq in asked {
                self.stats.asked += 1;
                let mut placed = false;
                self.sender.resend(seq, &mut |p| placed = s.send_slice(p, to).is_ok());
                self.stats.resent += placed as u32;
            }
        }
        if self.to.is_some() && (now > self.heard + SILENCE || !open) {
            log::info!("trasmissione: nessuno guarda più");
            self.to = None;
            WATCHING.store(false, Ordering::Release);
        }
        let Some(to) = self.to else {
            critical_section::with(|cs| OFFER.borrow(cs).set(None));
            READ.store(WRITTEN.load(Ordering::Acquire), Ordering::Release);
            self.voice_starts = true;
            return;
        };
        // Il suono prima del video, e subito: un blocco da 5 ms è un pacchetto, e non deve aspettare il passo dei quadri.
        let (written, queue) = (WRITTEN.load(Ordering::Acquire), QUEUED.load(Ordering::Relaxed));
        let mut read = READ.load(Ordering::Relaxed);
        let began = (read != written).then(rt::now);
        while read != written {
            let slot = read as usize % QUEUE;
            // SAFETY: i posti prima di `WRITTEN` sono scritti e fermi finché `READ` non li passa.
            let samples = unsafe { core::slice::from_raw_parts((queue as *const i16).add(slot * SAMPLES), SAMPLES) };
            let start = core::mem::replace(&mut self.voice_starts, false) | STARTS[slot].load(Ordering::Relaxed);
            self.voice.sound(samples, TIMES[slot].load(Ordering::Relaxed), start, &mut |p| _ = s.send_slice(p, to));
            self.stats.sound += 1;
            read = read.wrapping_add(1);
        }
        READ.store(read, Ordering::Release);
        if let Some(began) = began {
            self.stats.sound_us += rt::now() - began;
        }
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
            let (video, voice) = (self.sender.seal_mut().take(), self.voice.seal_mut().take());
            let (chip, chip_us) = (video.0 + voice.0, video.1 + voice.1);
            let s = &self.stats;
            log::info!(
                "trasmissione: {} quadri/s, {} byte l'uno, {} kbit/s, sigillo {} us a quadro ({} pacchetti nell'AES del chip, {} us l'uno), {} pacchetti, {} chiesti di nuovo ({} rimandati), {} quadri chiave chiesti, {} quadri troppo grandi; suono {} blocchi, {} chiesti di nuovo, {} us a blocco; rete {} giri, {} us a giro",
                s.frames as u64 * 1_000_000 / t,
                s.bytes / s.frames.max(1) as u64,
                s.bytes * 8_000 / t,
                s.sealing / s.frames.max(1) as u64,
                chip,
                chip_us / chip.max(1) as u64,
                s.packets,
                s.asked,
                s.resent,
                s.refresh,
                s.skipped,
                s.sound,
                s.sound_asked,
                s.sound_us / s.sound.max(1) as u64,
                s.turns,
                s.turns_us / s.turns.max(1) as u64
            );
            self.stats = Stats { since: now, ..Stats::default() };
        }
    }
}
