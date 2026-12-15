//! Il Wi-Fi: accendere la radio, cercare le reti, entrare in una.

use crate::link::{Error, Link};
use rusty_hosted::{
    frame::{self, Assembler, Chip, Frame, kind},
    pb::Writer,
    wifi::{self, ANSWER, Event, Network, command},
};
use rusty_rt as rt;

/// Attesa massima di una risposta: i tempi del driver di Espressif.
const ANSWER_TIME: u64 = 5_000_000;
const INIT_TIME: u64 = 10_000_000;

pub struct Wifi<'d> {
    link: Link<'d>,
    assembler: &'static mut Assembler,
    uid: u32,
    /// Eventi arrivati mentre si aspettava altro.
    seen: Seen,
}

#[derive(Default)]
struct Seen {
    started: bool,
    scanned: bool,
    /// L'ultimo cambio di stato del collegamento.
    station: Option<Event>,
}

impl Seen {
    fn note(&mut self, e: Event) {
        match e {
            Event::Started => self.started = true,
            Event::ScanDone => self.scanned = true,
            Event::Connected { .. } | Event::Disconnected { .. } => self.station = Some(e),
            Event::Booted => {}
            Event::Other(id) => log::debug!("wifi: evento {id}"),
        }
    }
}

impl<'d> Wifi<'d> {
    /// Accende la radio come stazione.
    pub fn start(link: Link<'d>, assembler: &'static mut Assembler) -> Result<Self, Error> {
        let mut s = Self { link, assembler, uid: 0, seen: Seen::default() };
        s.call(command::INIT, INIT_TIME, wifi::init, |_| ())?;
        // Reti e password le tiene il P4: il chip non deve consumare la sua flash.
        s.call(command::SET_STORAGE, ANSWER_TIME, |w| w.uint(1, 1), |_| ())?;
        s.call(command::SET_MODE, ANSWER_TIME, |w| w.uint(1, 1), |_| ())?;
        s.call(command::START, ANSWER_TIME, |_| (), |_| ())?;
        s.until(ANSWER_TIME, |seen| seen.started.then_some(()))?;
        Ok(s)
    }

    pub fn chip(&self) -> Chip {
        self.link.chip()
    }

    pub fn link(&self) -> &Link<'d> {
        &self.link
    }

    /// La versione del firmware del chip.
    pub fn version(&mut self) -> Result<[u32; 3], Error> {
        self.call(command::VERSION, ANSWER_TIME, |_| (), wifi::version)
    }

    pub fn mac(&mut self) -> Result<[u8; 6], Error> {
        self.call(command::GET_MAC, ANSWER_TIME, |_| (), wifi::mac)?.ok_or(Error::Protocol)
    }

    /// Cerca le reti attorno e passa ciascuna a `each`, dalla più forte. Dura un paio di secondi.
    pub fn scan(&mut self, mut each: impl FnMut(Network)) -> Result<u32, Error> {
        self.seen.scanned = false;
        self.call(command::SCAN_START, ANSWER_TIME, |_| (), |_| ())?;
        self.until(ANSWER_TIME * 2, |seen| seen.scanned.then_some(()))?;
        let n = self.call(command::SCAN_COUNT, ANSWER_TIME, |_| (), wifi::scan_count)?;
        if n > 0 {
            self.call(command::SCAN_RECORDS, ANSWER_TIME, |w| w.uint(1, n as u64), |b| wifi::networks(b).for_each(&mut each))?;
        }
        Ok(n)
    }

    /// Dà un comando e aspetta la risposta, che `read` interpreta.
    fn call<R>(&mut self, id: u32, time: u64, body: impl FnOnce(&mut Writer), read: impl FnOnce(&[u8]) -> R) -> Result<R, Error> {
        self.uid = self.uid.wrapping_add(1).max(1);
        let uid = self.uid;
        let mut full = false;
        self.link.send_with(|buf| frame::request(buf, id, uid, body).map(<[u8]>::len).unwrap_or_else(|_| {
            full = true;
            0
        }))?;
        if full {
            return Err(Error::Protocol);
        }
        let mut read = Some(read);
        let mut answer = None;
        let deadline = rt::now() + time;
        while answer.is_none() {
            self.pump(deadline, |m| {
                if m.uid == uid && (m.id == id + ANSWER || m.body.is_none()) {
                    answer = Some(match m.body {
                        Some(b) if wifi::outcome(m.id, b) == 0 => Ok(read.take().map(|r| r(b))),
                        b => Err(Error::Refused { command: id, code: b.map_or(-1, |b| wifi::outcome(m.id, b)) }),
                    });
                }
            })?;
        }
        answer.ok_or(Error::Timeout)??.ok_or(Error::Protocol)
    }

    /// Aspetta che gli eventi soddisfino `ready`.
    fn until<R>(&mut self, time: u64, ready: impl Fn(&Seen) -> Option<R>) -> Result<R, Error> {
        let deadline = rt::now() + time;
        loop {
            if let Some(r) = ready(&self.seen) {
                return Ok(r);
            }
            self.pump(deadline, |_| ())?;
        }
    }

    /// Legge ciò che c'è, o aspetta il prossimo arrivo. Le risposte vanno a `answer`.
    fn pump(&mut self, deadline: u64, mut answer: impl FnMut(frame::Message)) -> Result<(), Error> {
        let Self { link, assembler, seen, .. } = self;
        let n = link.receive(|f: Frame| {
            if f.kind == kind::COMMANDS
                && let Some(m) = assembler.push(&f)
            {
                match m.body {
                    Some(body) if m.id > 768 => seen.note(Event::parse(m.id, body)),
                    _ => answer(m),
                }
            }
        })?;
        if n == 0 {
            if rt::now() >= deadline {
                return Err(Error::Timeout);
            }
            link.wait(deadline);
        }
        Ok(())
    }
}
