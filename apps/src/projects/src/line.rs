//! Il filo verso l'officina: la presa di rete, e sopra il discorso cifrato.

use alloc::vec::Vec;
use rusty_link::{Ask, Broken, Code, Tell, Wire};
use rusty_sdk::net::{self, Error, Stream};

/// Se in tanto non ci si è riconosciuti, di là non c'è nessuno.
const HELLO_US: u64 = 8_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lost {
    /// Nessuno risponde a quell'indirizzo.
    Unreachable,
    /// Risponde, ma il codice non è il suo.
    Stranger,
    /// Si parlava, e non più.
    Dropped,
}

#[derive(Debug)]
pub enum News {
    /// Ci si è riconosciuti.
    Open,
    Tell(Tell),
    Lost(Lost),
}

pub struct Line {
    stream: Stream,
    wire: Wire,
    born: u64,
    open: bool,
    /// La presa non va più; prima si legge ciò che era arrivato.
    ended: Option<Error>,
}

fn dice(to: &mut [u8]) {
    rusty_sdk::random(to);
}

impl Line {
    pub fn call(host: &str, port: u16, code: &Code, now: u64) -> Result<Self, Lost> {
        let stream = net::connect(host, port).map_err(|_| Lost::Unreachable)?;
        Ok(Self { stream, wire: Wire::call(code, dice), born: now, open: false, ended: None })
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Prima che ci si riconosca non parte niente.
    pub fn send(&mut self, ask: &Ask) {
        self.wire.send(ask);
    }

    /// Porta avanti il filo, e dice una cosa per volta. Dopo [`News::Lost`] si butta.
    pub fn turn(&mut self, now: u64) -> Option<News> {
        while self.ended.is_none() && !self.wire.outbox.is_empty() {
            match self.stream.try_write(&self.wire.outbox) {
                Ok(0) => break,
                Ok(n) => drop(self.wire.outbox.drain(..n)),
                Err(e) => self.ended = Some(e),
            }
        }
        let mut room = [0; 2048];
        while self.ended.is_none() {
            match self.stream.try_read(&mut room) {
                Ok(0) => break,
                Ok(n) => self.wire.feed(&room[..n]),
                Err(e) => self.ended = Some(e),
            }
        }
        match self.wire.next::<Tell>() {
            Ok(Some(tell)) => return Some(News::Tell(tell)),
            Ok(None) => {}
            Err(Broken::Stranger) => return Some(News::Lost(Lost::Stranger)),
            Err(Broken::Garbled) => return Some(News::Lost(Lost::Dropped)),
        }
        if !self.open && self.wire.is_open() {
            self.open = true;
            return Some(News::Open);
        }
        match self.ended {
            // Chi non riconosce il codice saluta senza dire niente.
            Some(Error::Over) if !self.open => Some(News::Lost(Lost::Stranger)),
            Some(_) if !self.open => Some(News::Lost(Lost::Unreachable)),
            Some(_) => Some(News::Lost(Lost::Dropped)),
            None if !self.open && now > self.born + HELLO_US => Some(News::Lost(Lost::Unreachable)),
            None => None,
        }
    }

    /// C'è ancora qualcosa da spedire.
    pub fn sending(&self) -> bool {
        !self.wire.outbox.is_empty()
    }
}

/// I pixel di un'immagine arrivata, se sono quanti devono.
pub fn pixels((w, h, bytes): &(u16, u16, Vec<u8>)) -> Option<(usize, usize, Vec<u16>)> {
    let (w, h) = (*w as usize, *h as usize);
    (w > 0 && h > 0 && bytes.len() == w * h * 2).then(|| (w, h, bytes.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect()))
}
