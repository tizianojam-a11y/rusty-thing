//! Sul PC: una microSD finta, che si può anche sfilare, e un filo che la serve come fa il sistema sulla scheda.
#![allow(unsafe_code)]

use crate::{Ask, Card, Client, Data, Shelf, Signal, Stop, error, serve};
use rusty_abi::{Error, file::Answer};
use rusty_fs::{BLOCK, Blank, Desk, Disk, DiskMut, Stamp, Time, renew};
use std::{
    boxed::Box,
    string::{String, ToString},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
    vec,
    vec::Vec,
};

/// La scheda nel lettore, se c'è. Chi ne ha una copia può guardarla, cambiarla, sfilarla.
#[derive(Clone, Default)]
pub struct Reader(Arc<Mutex<(Option<Vec<u8>>, u32)>>);

impl Reader {
    /// Infila questa scheda, o sfila quella che c'è, che torna a chi chiama.
    pub fn insert(&self, card: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let mut inside = self.lock();
        inside.1 += 1;
        core::mem::replace(&mut inside.0, card)
    }

    /// Infila una scheda nuova da `mb` MB, vuota, in exFAT.
    pub fn blank(mb: usize) -> Self {
        let reader = Self::default();
        reader.insert(Some(vec![0; mb << 20]));
        let id = reader.lock().1;
        renew(&mut Ram { reader: reader.clone(), id }, Blank { label: "RUSTY", serial: 1, cluster: 0 }, &mut [0; 8192]).expect("formattare");
        reader
    }

    fn lock(&self) -> MutexGuard<'_, (Option<Vec<u8>>, u32)> {
        self.0.lock().unwrap()
    }
}

/// La scheda che c'era quando la si è riconosciuta: cambiata quella, non risponde più.
struct Ram {
    reader: Reader,
    id: u32,
}

impl Ram {
    fn with<T>(&self, at: u64, len: usize, f: impl FnOnce(&mut [u8]) -> T) -> Result<T, ()> {
        let mut inside = self.reader.lock();
        let (card, id) = &mut *inside;
        let at = at as usize * BLOCK;
        card.as_mut().filter(|_| *id == self.id).and_then(|c| c.get_mut(at..at + len)).map(f).ok_or(())
    }
}

impl Disk for Ram {
    type Error = ();
    fn blocks(&self) -> u64 {
        self.reader.lock().0.as_ref().map_or(0, |c| c.len() / BLOCK) as u64
    }
    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), ()> {
        self.with(at, to.len(), |c| to.copy_from_slice(c))
    }
}

impl DiskMut for Ram {
    fn write(&mut self, at: u64, from: &[u8]) -> Result<(), ()> {
        self.with(at, from.len(), |c| c.copy_from_slice(from))
    }
}

impl Card for Ram {
    fn is_there(&mut self) -> bool {
        self.with(0, BLOCK, |_| ()).is_ok()
    }
}

/// La memoria di chi chiede, da leggere o da riempire.
#[derive(Clone, Copy)]
pub enum Place {
    None,
    To(*mut u8, usize),
    From(*const u8, usize),
}

/// Una richiesta in viaggio.
pub struct Parcel {
    pub op: u32,
    pub file: u32,
    pub path: String,
    pub to: String,
    pub data: Place,
    pub at: u64,
}

// SAFETY: i puntatori li usa solo chi serve, finché non risponde: lo promette chi chiama `Service::begin`.
unsafe impl Send for Parcel {}

/// Dove il filo lascia la risposta.
type Tray = Arc<(Mutex<Option<Answer>>, Condvar)>;

struct Post {
    inbox: Receiver<Parcel>,
    now: Option<Parcel>,
    tray: Tray,
    ring: fn(),
}

impl Client for Post {
    fn wait(&mut self, untidy: bool) -> Signal {
        if self.now.is_some() {
            return Signal::Ask;
        }
        let patience = if untidy { Duration::from_millis(200) } else { Duration::from_secs(3600) };
        match self.inbox.recv_timeout(patience) {
            Ok(p) => (self.now = Some(p), Signal::Ask).1,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Signal::Rest,
            Err(_) => Signal::Over,
        }
    }

    fn ask(&mut self) -> Ask<'_> {
        let p = self.now.as_ref().expect("nessuna richiesta");
        // SAFETY: la memoria è di chi serve finché non risponde, e `Ask` non vive più a lungo.
        let data = unsafe {
            match p.data {
                Place::None => Data::None,
                Place::To(at, len) => Data::To(core::slice::from_raw_parts_mut(at, len)),
                Place::From(at, len) => Data::From(core::slice::from_raw_parts(at, len)),
            }
        };
        Ask { op: p.op, file: p.file, path: &p.path, to: &p.to, data, at: p.at }
    }

    fn reply(&mut self, answer: Answer) {
        self.now = None;
        *self.tray.0.lock().unwrap() = Some(answer);
        self.tray.1.notify_all();
        (self.ring)();
    }

    fn now(&self) -> Stamp {
        Stamp { time: Time { year: 2026, month: 12, day: 16, hour: 9, minute: 30, second: 0 }, zone: Some(4) }
    }
}

/// Il filo che risponde.
pub struct Service {
    outbox: Sender<Parcel>,
    tray: Tray,
}

impl Service {
    /// `ring` suona a ogni risposta.
    pub fn start(reader: Reader, ring: fn()) -> Self {
        let (outbox, inbox) = channel();
        let tray = Tray::default();
        let mut post = Post { inbox, now: None, tray: tray.clone(), ring };
        thread::spawn(move || {
            let (mut desk, mut shelf) = (Box::new(Desk::new()), Box::new(Shelf::new()));
            loop {
                let id = reader.lock().1;
                let mut card = Ram { reader: reader.clone(), id };
                if card.is_there() {
                    if let Stop::Over { .. } = serve(&mut card, id, &mut desk, &mut shelf, &mut [0; 65536], &mut post) {
                        return;
                    }
                    continue;
                }
                match post.wait(false) {
                    Signal::Over => return,
                    Signal::Rest => {}
                    // Nel frattempo possono averla infilata.
                    Signal::Ask if reader.lock().0.is_some() => {}
                    Signal::Ask => post.reply(error(Error::Gone)),
                }
            }
        });
        Self { outbox, tray }
    }

    /// Comincia una richiesta, se non ce n'è un'altra.
    ///
    /// # Safety
    /// La memoria indicata è di chi serve finché [`Service::answer`] non dà la risposta.
    pub unsafe fn begin(&self, parcel: Parcel) {
        self.outbox.send(parcel).expect("il filo della microSD è finito");
    }

    /// La risposta, se è pronta. La si prende una volta sola.
    pub fn answer(&self) -> Option<Answer> {
        self.tray.0.lock().unwrap().take()
    }

    /// Una richiesta, aspettando la risposta.
    pub fn ask(&self, ask: Ask) -> Answer {
        let data = match ask.data {
            Data::None => Place::None,
            Data::To(to) => Place::To(to.as_mut_ptr(), to.len()),
            Data::From(from) => Place::From(from.as_ptr(), from.len()),
        };
        // SAFETY: `ask` tiene in prestito la memoria, e di qui non si esce senza la risposta.
        unsafe { self.begin(Parcel { op: ask.op, file: ask.file, path: ask.path.to_string(), to: ask.to.to_string(), data, at: ask.at }) };
        let mut tray = self.tray.0.lock().unwrap();
        loop {
            match tray.take() {
                Some(answer) => return answer,
                None => tray = self.tray.1.wait(tray).unwrap(),
            }
        }
    }
}
