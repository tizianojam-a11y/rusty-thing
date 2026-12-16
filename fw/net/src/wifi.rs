//! Il Wi-Fi: accendere la radio, cercare le reti, entrare in una. Dallo stesso filo passa il Bluetooth.

use crate::link::{Error, Link, Wire};
use esp_hal::gpio::Output;
use heapless::Deque;
use rusty_hosted::{
    frame::{self, Assembler, kind},
    hci::Host,
    pb::Writer,
    wifi::{self, ANSWER, Event, Network, command},
};
use rusty_rt as rt;

/// Attesa massima di una risposta: i tempi del driver di Espressif.
const ANSWER_TIME: u64 = 5_000_000;
const INIT_TIME: u64 = 10_000_000;

pub struct Wifi<'d> {
    pub link: Link<'d>,
    assembler: &'static mut Assembler,
    uid: u32,
    /// Eventi ancora da leggere.
    events: Deque<Event, 8>,
    /// I dispositivi Bluetooth. Sta qui perché le sue risposte arrivano anche in mezzo a
    /// quelle del Wi-Fi.
    pub bluetooth: &'static mut Host,
}

impl<'d> Wifi<'d> {
    pub fn new(link: Link<'d>, assembler: &'static mut Assembler, bluetooth: &'static mut Host) -> Self {
        Self { link, assembler, uid: 0, events: Deque::new(), bluetooth }
    }

    /// Riavvia il chip e accende la radio come stazione.
    pub fn restart(&mut self, reset: &mut Output) -> Result<(), Error> {
        self.assembler.clear();
        self.events.clear();
        self.bluetooth.restarted();
        self.link.restart(reset)?;
        self.call(command::INIT, INIT_TIME, wifi::init, |_| ())?;
        // Reti e password le tiene il P4: il chip non deve consumare la sua flash.
        self.call(command::SET_STORAGE, ANSWER_TIME, |w| w.uint(1, 1), |_| ())?;
        self.call(command::SET_MODE, ANSWER_TIME, |w| w.uint(1, 1), |_| ())?;
        self.call(command::START, ANSWER_TIME, |_| (), |_| ())?;
        let deadline = rt::now() + ANSWER_TIME;
        while self.event() != Some(Event::Started) {
            if self.poll(|_, _| ())? == 0 && !self.link.wait(deadline) {
                return Err(Error::Timeout);
            }
        }
        // 11 dBm invece di 20, in quarti di dBm (`esp_wifi_set_max_tx_power` in `esp_wifi.h`): a tutta potenza, entrando in
        // una rete, la scheda si spegneva. Si può dire solo a radio accesa. Se il chip rifiuta si va avanti lo stesso.
        rusty_bsp::pc::feeds_us();
        rt::sleep(5_000);
        if rusty_bsp::pc::feeds_us() {
            match self.call(command::SET_MAX_POWER, ANSWER_TIME, |w| w.uint(1, 44), |_| ()) {
                Ok(()) => log::info!("wifi: corrente da un PC, radio a 11 dBm"),
                Err(Error::Refused { code, .. }) => log::warn!("wifi: la potenza non cambia, codice {code:#x}"),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Il prossimo evento arrivato dal chip.
    pub fn event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Ci sono eventi da leggere: possono arrivare anche insieme alla risposta a un comando.
    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    /// La versione del firmware del chip.
    pub fn version(&mut self) -> Result<[u32; 3], Error> {
        self.call(command::VERSION, ANSWER_TIME, |_| (), wifi::version)
    }

    pub fn mac(&mut self) -> Result<[u8; 6], Error> {
        self.call(command::GET_MAC, ANSWER_TIME, |_| (), wifi::mac)?.ok_or(Error::Protocol)
    }

    /// Comincia a cercare le reti. Dopo un paio di secondi arriva [`Event::ScanDone`].
    pub fn begin_scan(&mut self) -> Result<(), Error> {
        self.call(command::SCAN_START, ANSWER_TIME, |_| (), |_| ())
    }

    /// Le reti dell'ultima ricerca, dalla più forte.
    pub fn networks(&mut self, mut each: impl FnMut(Network)) -> Result<(), Error> {
        match self.call(command::SCAN_COUNT, ANSWER_TIME, |_| (), wifi::scan_count)? {
            0 => Ok(()),
            n => self.call(command::SCAN_RECORDS, ANSWER_TIME, |w| w.uint(1, n as u64), |b| wifi::networks(b).for_each(&mut each)),
        }
    }

    /// Segnale, canale e modo radio della rete in cui si è.
    pub fn radio(&mut self) -> Result<(i8, u8, u32), Error> {
        let n = self.call(command::JOINED, ANSWER_TIME, |_| (), wifi::joined)?.ok_or(Error::Protocol)?;
        let mode = self.call(command::PHY_MODE, ANSWER_TIME, |_| (), wifi::phy_mode)?;
        Ok((n.signal, n.channel, mode))
    }

    /// Comincia a entrare in una rete; password vuota = rete aperta. Poi arriva
    /// [`Event::Connected`] o [`Event::Disconnected`].
    pub fn join(&mut self, name: &[u8], password: &[u8]) -> Result<(), Error> {
        // Due volte: se la prima non entra subito in vigore il firmware del chip la mette da parte, e
        // quando il collegamento riesce lo disfa da solo col motivo 8 (`new_config_recvd` in
        // `slave_wifi_std.c` di ESP-Hosted). Succede sempre al primo ingresso dopo l'accensione.
        for _ in 0..2 {
            self.call(command::SET_CONFIG, ANSWER_TIME, |w| wifi::station(w, name, password), |_| ())?;
        }
        // Risparmio minimo (1): il chip si sveglia a ogni annuncio del router e chiede i pacchetti in
        // attesa. Con la radio sempre accesa (0) il ritardo medio scende da 65 a 3 ms, ma ogni tanto
        // la scheda diventa sorda per 5-14 s: misurato, vedi docs/bench/bench.md.
        self.call(command::SET_POWER_SAVE, ANSWER_TIME, |w| w.uint(1, 1), |_| ())?;
        self.call(command::CONNECT, ANSWER_TIME, |_| (), |_| ())
    }

    pub fn leave(&mut self) -> Result<(), Error> {
        self.call(command::DISCONNECT, ANSWER_TIME, |_| (), |_| ())
    }

    /// Spedisce tutto ciò che il Bluetooth ha da dire adesso.
    pub fn advance_bluetooth(&mut self) -> Result<(), Error> {
        let Self { link, bluetooth, .. } = self;
        let mut len = 1;
        while len > 0 {
            link.send_with(|buf| {
                len = bluetooth.next(buf, rt::now());
                len
            })?;
        }
        Ok(())
    }

    /// Dà un comando e aspetta la risposta, che `read` interpreta. I pacchetti di rete che arrivano
    /// intanto si perdono: sono pochi millisecondi, e chi li ha spediti li ripete.
    fn call<R>(&mut self, id: u32, time: u64, body: impl FnOnce(&mut Writer), read: impl FnOnce(&[u8]) -> R) -> Result<R, Error> {
        self.uid = self.uid.wrapping_add(1).max(1);
        let uid = self.uid;
        let mut fits = true;
        self.link.send_with(|buf| {
            frame::request(buf, id, uid, body).map(<[u8]>::len).unwrap_or_else(|_| {
                fits = false;
                0
            })
        })?;
        if !fits {
            return Err(Error::Protocol);
        }
        let mut read = Some(read);
        let mut answer = None;
        let deadline = rt::now() + time;
        loop {
            let n = self.dispatch(
                |_, _| (),
                |m| {
                    if m.uid == uid && (m.id == id + ANSWER || m.body.is_none()) {
                        let code = m.body.map_or(-1, |b| wifi::outcome(m.id, b));
                        answer = Some(match (m.body, read.take()) {
                            (Some(b), Some(read)) if code == 0 => Ok(read(b)),
                            _ => Err(Error::Refused { command: id, code }),
                        });
                    }
                },
            )?;
            match answer {
                Some(answer) => return answer,
                None if n == 0 && !self.link.wait(deadline) => return Err(Error::Timeout),
                None => {}
            }
        }
    }

    /// Legge ciò che il chip ha pronto. I pacchetti di rete vanno a `packet`, gli eventi in coda.
    /// Restituisce i byte letti.
    pub fn poll(&mut self, packet: impl FnMut(&mut Wire<'d>, &[u8])) -> Result<usize, Error> {
        self.dispatch(packet, |_| ())
    }

    fn dispatch(&mut self, mut packet: impl FnMut(&mut Wire<'d>, &[u8]), mut answer: impl FnMut(frame::Message)) -> Result<usize, Error> {
        let Self { link, assembler, events, bluetooth, .. } = self;
        link.receive(|wire, f| match f.kind {
            kind::STATION => packet(wire, f.payload),
            kind::BLUETOOTH => bluetooth.arrived(f.payload, rt::now()),
            kind::COMMANDS => match assembler.push(&f) {
                Some(frame::Message { id, body: Some(body), .. }) if id > 768 => {
                    // In coda restano i più recenti: il vecchio stato non interessa.
                    if events.is_full() {
                        events.pop_front();
                    }
                    let _ = events.push_back(Event::parse(id, body));
                }
                Some(m) => answer(m),
                None => {}
            },
            _ => {}
        })
    }
}
