//! Il collegamento SDIO col chip radio: 4 linee a 40 MHz, cornici ESP-Hosted nei due versi.
//!
//! Registri della parte "slave" e passi da esp-hosted-mcu v2.13.1, `sdio_reg.h` e `sdio_drv.c`.
//! Il chip conta per sempre i byte che ha da dare e i buffer che ha liberi; noi teniamo lo stesso
//! conto da questa parte, e la differenza dice quanto leggere e se si può scrivere.

use aligned::{A4, Aligned};
use core::{
    future::poll_fn,
    pin::pin,
    task::Poll,
};
use esp_hal::{
    Async,
    gpio::Output,
    sdmmc::Slot,
};
use crate::turns::{self, calling};
use rusty_hosted::frame::{self, Chip, Frames, MAX_FRAME};
use rusty_rt as rt;
use sdio::{
    MmcError,
    sdio::{CCCR_IO_ABORT, SdioCard},
};

/// Posto per la lettura più lunga: 20 cornici, la coda di trasmissione del C6.
const READ_MAX: usize = 20 * MAX_FRAME;
const BLOCK: usize = 512;

const FUNCTION: u8 = 1;
/// I dati si leggono e scrivono in modo che finiscano a questo indirizzo.
const DATA_END: u32 = 0x1F800;
const TOKENS: u32 = 0x44;
/// Da qui, in 20 byte: interruzioni richieste (0x50) e lunghezza da leggere (0x60).
const STATUS: u32 = 0x50;
const INTERRUPT_CLEAR: u32 = 0xD4;
const TO_CHIP: u32 = 0x8C;
const OPEN_DATA_PATH: u8 = 1;

const SLOW_DOWN: u32 = 1 << 7;
const SPEED_UP: u32 = 1 << 6;

/// Gli avvisi che chiedono qualcosa: i messaggi del chip (bit 0-7) e un pacchetto nuovo (23). Gli altri
/// raccontano lo stato interno del chip, e qualcuno resta acceso anche dopo averlo cancellato.
const CALLS: u32 = 1 << 23 | 0xFF;

/// Quanto si dorme al massimo senza controllare, se anche la linea del chip mentisse.
/// Un controllo costa 40 us.
const PATIENCE: u64 = 200_000;
/// Leggere i registri del chip dura meno di così, se il controller è libero.
const QUEUE: u64 = 2_000;

const TOKEN_MASK: u32 = 0xFFF;
const LENGTH_MASK: u32 = 0xF_FFFF;

#[derive(Debug, Clone, Copy)]
pub enum Error {
    Bus(MmcError),
    /// Il chip non ha risposto in tempo.
    Timeout,
    /// Il chip non libera buffer: non accetta altri dati.
    Full,
    /// Il chip non è quello atteso, o parla un altro protocollo.
    Protocol,
    /// Il comando è stato rifiutato: numero del comando e codice `esp_err_t`.
    Refused { command: u32, code: i32 },
}

impl From<MmcError> for Error {
    fn from(e: MmcError) -> Self {
        Error::Bus(e)
    }
}

/// Le attese del driver SDIO fermano il task, non il core.
struct Pause;

impl embedded_hal_async::delay::DelayNs for Pause {
    async fn delay_ns(&mut self, ns: u32) {
        rt::sleep((ns as u64).div_ceil(1000));
    }
}

/// Memoria per le letture e le scritture. Va in RAM interna, allineata alle linee della cache.
#[repr(C, align(128))]
pub struct Buffers {
    read: Aligned<A4, [u8; READ_MAX]>,
    write: Packet,
}

/// Una cornice in partenza, pronta per il DMA.
pub type Packet = Aligned<A4, [u8; MAX_FRAME]>;

impl Buffers {
    pub const fn new() -> Self {
        Self { read: Aligned([0; READ_MAX]), write: Aligned([0; MAX_FRAME]) }
    }
}

impl Default for Buffers {
    fn default() -> Self {
        Self::new()
    }
}

/// Quanto è passato sul filo, per le misure.
#[derive(Debug, Default, Clone, Copy)]
pub struct Traffic {
    pub reads: u32,
    pub bytes_in: u64,
    pub writes: u32,
    pub bytes_out: u64,
    /// Volte in cui si è aspettato un buffer libero del chip.
    pub waits: u32,
    /// Dati trovati allo scadere di [`PATIENCE`] senza che il chip avesse chiamato: deve restare 0.
    pub missed: u32,
    /// Volte in cui il chip ha chiesto di rallentare.
    pub slowdowns: u32,
}

/// Il filo: ciò che serve per spedire. Sta a parte perché si possa rispondere a una cornice mentre
/// la si sta ancora leggendo dal buffer.
pub struct Wire<'d> {
    card: SdioCard<Slot<'d, 1, Async>, Pause>,
    chip: Chip,
    /// Buffer del chip usati, dall'inizio.
    sent: u32,
    /// Buffer liberi che il chip ci ha già dichiarato.
    free: u32,
    /// Il chip chiede di non mandare altri dati di rete.
    pub slow: bool,
    pub traffic: Traffic,
}

pub struct Link<'d> {
    pub wire: Wire<'d>,
    buffers: &'static mut Buffers,
    /// Byte letti, dall'inizio.
    received: u32,
    /// L'ultima lettura non ha trovato né dati né avvisi: si può dormire.
    quiet: bool,
    /// L'ultima attesa è finita per [`PATIENCE`]: quando, e se il chip stava già chiamando.
    overslept: Option<(u64, bool)>,
    /// Si è già riletto tutto perché la linea era bassa, e non c'era niente.
    called: bool,
}

impl<'d> Link<'d> {
    /// Non tocca il chip: ci pensa [`Link::restart`].
    pub fn new(slot: Slot<'d, 1, Async>, buffers: &'static mut Buffers) -> Self {
        let card = SdioCard::new_uninit(slot, Pause);
        let wire = Wire { card, chip: Chip::default(), sent: 0, free: 0, slow: false, traffic: Traffic::default() };
        Self { wire, buffers, received: 0, quiet: false, overslept: None, called: false }
    }

    /// Riavvia il chip radio e apre il collegamento, anche dopo un guasto. `reset` alto = acceso.
    pub fn restart(&mut self, reset: &mut Output) -> Result<(), Error> {
        // I conti partono da zero da entrambe le parti solo se il chip riparte con noi.
        reset.set_low();
        rt::sleep(10_000);
        reset.set_high();
        // Fino al prossimo annuncio valgono le regole di base: niente somme di controllo.
        (self.wire.chip, self.wire.slow) = (Chip::default(), false);
        // All'inizio risponde il programma d'avvio del chip, che poi lascia il posto al firmware e
        // fa cadere il collegamento. Si riprova da capo finché non arriva l'annuncio del firmware:
        // Espressif aspetta invece un secondo e mezzo fisso.
        let deadline = rt::now() + 4_000_000;
        let chip = loop {
            match self.greet() {
                Ok(chip) => break chip,
                Err(e) if rt::now() > deadline => return Err(e),
                Err(_) => rt::sleep(5_000),
            }
        };
        self.wire.chip = chip;
        if chip.id != Chip::C6 {
            return Err(Error::Protocol);
        }
        let reply = chip.reply();
        self.send_with(|buf| {
            buf[..reply.len()].copy_from_slice(&reply);
            reply.len()
        })
    }

    /// Una prova di apertura: prepara il bus, apre la via dei dati e aspetta l'annuncio.
    fn greet(&mut self) -> Result<Chip, Error> {
        (self.wire.sent, self.wire.free, self.received) = (0, 0, 0);
        let card = &mut self.wire.card;
        rt::block_on(async {
            // CMD0 non azzera un dispositivo SDIO già collegato: serve il bit RES del CCCR (specifica
            // SDIO, registro 0x06). Se non c'è nessuno ad ascoltare fallisce, e non importa.
            let _ = card.cmd52_write(0, CCCR_IO_ABORT, 1 << 3).await;
            card.reacquire(40_000_000).await?;
            card.enable_functions(1 << FUNCTION).await?;
            card.enable_interrupts(1 << FUNCTION).await?;
            card.set_block_size(0, BLOCK as u16).await?;
            card.set_block_size(FUNCTION, BLOCK as u16).await?;
            card.cmd52_write(FUNCTION, TO_CHIP, OPEN_DATA_PATH).await
        })?;
        // Il firmware appena partito può perdere la richiesta: meglio ripeterla presto.
        let deadline = rt::now() + 20_000;
        let mut chip = None;
        loop {
            self.receive(|_, f| chip = chip.or(Chip::announced(&f)))?;
            match chip {
                Some(chip) => return Ok(chip),
                None if !self.wait(deadline) => return Err(Error::Timeout),
                None => {}
            }
        }
    }

    pub fn chip(&self) -> Chip {
        self.wire.chip
    }

    /// Dorme finché il chip ha qualcosa da dire, al più fino a `deadline`. `false` se è scaduto.
    pub fn wait(&mut self, deadline: u64) -> bool {
        self.wait_or(deadline, core::future::pending::<()>()).is_some()
    }

    /// Dorme finché il chip chiama (`Some(None)`), finisce `other` o arriva `deadline` (`None`).
    pub fn wait_or<T>(&mut self, deadline: u64, other: impl Future<Output = T>) -> Option<Option<T>> {
        let (mut event, mut other) = (pin!(self.wire.card.wait_for_event()), pin!(other));
        let either = poll_fn(|cx| match other.as_mut().poll(cx) {
            Poll::Ready(t) => Poll::Ready(Some(t)),
            // Un avviso cancellato insieme a uno nuovo si perde: si rilegge finché non c'è più nulla.
            Poll::Pending if !self.quiet => Poll::Ready(None),
            // Mentre il controller serve la microSD non sente il chip: lo dice chi la sta leggendo.
            Poll::Pending if turns::called() => Poll::Ready(None),
            // L'avviso è la linea D1 che scende, e il controller vede solo il momento in cui scende: se
            // succede mentre guarda altrove, la linea resta bassa e nessuno chiama. Quindi prima di dormire
            // la si legge, ad ascolto già acceso, come fa `sdmmc_host_io_int_wait` di ESP-IDF 5.5. Se è
            // bassa ma l'ultima lettura non ha trovato niente, ci si fida della lettura e si dorme.
            Poll::Pending => match event.as_mut().poll(cx) {
                Poll::Pending if !self.called && calling() => {
                    self.called = true;
                    Poll::Ready(None)
                }
                Poll::Pending => {
                    turns::rest();
                    Poll::Pending
                }
                Poll::Ready(_) => Poll::Ready(None),
            },
        });
        let check = rt::now() + PATIENCE;
        let r = rt::block_on_until(either, deadline.min(check));
        turns::begin();
        self.overslept = (r.is_none() && check < deadline).then(|| (rt::now(), calling()));
        if r.is_none() && check < deadline { Some(None) } else { r }
    }

    /// Legge tutto ciò che il chip ha pronto e passa le cornici a `each`, col filo per rispondere.
    /// Restituisce i byte letti.
    pub fn receive(&mut self, mut each: impl FnMut(&mut Wire<'d>, frame::Frame)) -> Result<usize, Error> {
        let wire = &mut self.wire;
        let mut status = Aligned::<A4, _>([0u8; 20]);
        rt::block_on(wire.card.cmd53_read_bytes(FUNCTION, true, STATUS, &mut status))?;
        let word = |at: usize| u32::from_le_bytes([status[at], status[at + 1], status[at + 2], status[at + 3]]);
        let (pending, length) = (word(0), word(16));
        if length == u32::MAX {
            return Err(Error::Bus(MmcError::Io));
        }
        let len = (length.wrapping_sub(self.received) & LENGTH_MASK) as usize;
        self.quiet = pending & CALLS == 0 && len == 0;
        self.called &= self.quiet;
        // Se il chip taceva, e il motore era occupato con la microSD, i dati sono arrivati mentre si faceva la
        // fila (7-12 ms, misurati): nessun avviso si è perso.
        if let Some((at, calling)) = self.overslept.take()
            && !self.quiet
            && (calling || rt::now() - at < QUEUE)
        {
            wire.traffic.missed += 1;
            log::warn!("chip radio: avviso perso, {} finora", wire.traffic.missed);
        }
        if pending != 0 {
            // Prima di leggere i dati: un pacchetto che arriva nel mezzo richiede di nuovo.
            let clear = Aligned::<A4, _>(pending.to_le_bytes());
            rt::block_on(wire.card.cmd53_write_bytes(FUNCTION, true, INTERRUPT_CLEAR, &clear))?;
        }
        if pending & SLOW_DOWN != 0 {
            wire.slow = true;
            wire.traffic.slowdowns += 1;
        }
        if pending & SPEED_UP != 0 {
            wire.slow = false;
        }
        // Quanto leggere lo dice il conteggio, non il bit "pacchetto nuovo" (il 23).
        if len == 0 {
            return Ok(0);
        }
        if len > READ_MAX {
            return Err(Error::Protocol);
        }
        let whole = len.next_multiple_of(BLOCK);
        let read: &mut Aligned<A4, [u8]> = &mut self.buffers.read;
        rt::block_on(wire.card.cmd53_read::<BLOCK>(FUNCTION, DATA_END - len as u32, &mut read[..whole]))?;
        self.received = self.received.wrapping_add(len as u32) & LENGTH_MASK;
        wire.traffic.reads += 1;
        wire.traffic.bytes_in += len as u64;
        for f in Frames::new(&self.buffers.read[..len], wire.chip.aligned) {
            each(wire, f);
        }
        Ok(len)
    }

    /// Spedisce una cornice. `fill` la scrive, intestazione compresa, e ne restituisce la lunghezza;
    /// 0 = non spedire.
    pub fn send_with(&mut self, fill: impl FnOnce(&mut [u8; MAX_FRAME]) -> usize) -> Result<(), Error> {
        match fill(&mut self.buffers.write) {
            0 => Ok(()),
            len => self.wire.send(&mut self.buffers.write, len),
        }
    }
}

impl Wire<'_> {
    /// Spedisce i primi `len` byte di `packet`: una cornice intera, intestazione compresa.
    pub fn send(&mut self, packet: &mut Packet, len: usize) -> Result<(), Error> {
        // Si chiede al chip quanti buffer ha solo quando quelli già dichiarati sono finiti.
        let mut pause = 50;
        while self.free == 0 {
            let mut tokens = Aligned::<A4, _>([0u8; 4]);
            rt::block_on(self.card.cmd53_read_bytes(FUNCTION, true, TOKENS, &mut tokens))?;
            self.free = (u32::from_le_bytes(*tokens) >> 16).wrapping_sub(self.sent) & TOKEN_MASK;
            if self.free == 0 {
                if pause > 20_000 {
                    return Err(Error::Full);
                }
                self.traffic.waits += 1;
                rt::sleep(pause);
                pause = pause * 3 / 2;
            }
        }
        if self.chip.checksum() {
            frame::seal(&mut packet[..len]);
        }
        let whole = len.next_multiple_of(BLOCK);
        let bytes: &Aligned<A4, [u8]> = packet;
        // L'indirizzo porta la lunghezza vera: il chip scarta il riempimento.
        rt::block_on(self.card.cmd53_write::<BLOCK>(FUNCTION, DATA_END - len as u32, &bytes[..whole]))?;
        self.sent = self.sent.wrapping_add(1) & TOKEN_MASK;
        self.free -= 1;
        self.traffic.writes += 1;
        self.traffic.bytes_out += len as u64;
        Ok(())
    }
}
