//! I file della microSD, per le app che nella loro scheda hanno `card = yes`.
//!
//! Ogni operazione è una funzione `async`: mentre la scheda lavora l'app continua a disegnare e a sentire le dita. Non serve
//! un esecutore: si tiene il lavoro in un [`Task`] e a ogni giro lo si porta avanti con [`poll`]. Quando una risposta
//! arriva, [`wait_until`](crate::wait_until) torna.
//!
//! ```ignore
//! let mut task: Option<Task<_>> = Some(Box::pin(files::folder("1/foto")));
//! loop {
//!     if let Some(result) = files::poll(&mut task) { ... }
//!     rusty_sdk::wait_until(u64::MAX);
//! }
//! ```
//!
//! Un lavoro si abbandona lasciandolo cadere: la richiesta in corso finisce da sola, la sua memoria aspetta lei, e un file a
//! metà non compare mai. Più lavori insieme vanno bene: le loro richieste si mettono in fila.
//!
//! I percorsi sono quelli di [`rusty_abi::file`]: `1/foto/mare.jpg`, dove 1 è il volume.

use crate::{abi, sys};
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::{
    cell::UnsafeCell,
    ops::{Deref, DerefMut},
    pin::Pin,
    sync::atomic::{AtomicBool, Ordering},
    task::{Context, Poll, Waker},
};
pub use rusty_abi::Error;
use rusty_abi::file::{self, Answer};

/// Un lavoro in corso.
pub type Task<T> = Pin<Box<dyn Future<Output = T>>>;

/// Porta avanti un lavoro. Quando è finito restituisce il risultato, e lo toglie.
pub fn poll<T>(task: &mut Option<Task<T>>) -> Option<T> {
    let done = task.as_mut()?.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    match done {
        Poll::Ready(it) => (*task = None, Some(it)).1,
        Poll::Pending => None,
    }
}

/// Aspetta un lavoro, fermando l'app. Per chi non ha niente da disegnare intanto.
pub fn wait<T>(work: impl Future<Output = T>) -> T {
    let mut work = core::pin::pin!(work);
    loop {
        if let Poll::Ready(it) = work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return it;
        }
        crate::wait_until(u64::MAX);
    }
}

/// Lascia fare un giro a chi sta portando avanti questo lavoro, che poi riprende subito. Per i conti lunghi: senza, l'app
/// non sentirebbe le dita finché non sono finiti.
pub async fn breathe() {
    let mut first = true;
    core::future::poll_fn(|_| {
        if core::mem::take(&mut first) {
            // Chi si ferma ad aspettare una risposta torna subito: qui non ne arriva nessuna.
            sys::unpark(0);
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await
}

#[derive(Clone, Copy)]
#[repr(C, align(128))]
struct Line([u8; LINE]);
/// Una riga della cache che sta davanti alla PSRAM: così il DMA scrive tutto da sé, senza copiare i bordi.
const LINE: usize = 128;

/// Memoria per leggere e scrivere, allineata come la vuole il DMA.
pub struct Buffer(Vec<Line>);

impl Buffer {
    /// Il più che si può chiedere in una volta: 256 KB.
    pub const MOST: usize = file::MOST as usize;

    /// Almeno `bytes`, a zero, fino al prossimo multiplo di 128 e al massimo [`Buffer::MOST`].
    pub fn new(bytes: usize) -> Self {
        Self(vec![Line([0; LINE]); bytes.clamp(1, Self::MOST).div_ceil(LINE)])
    }
}

impl Deref for Buffer {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: `Line` sono 128 byte senza buchi, uno dietro l'altro.
        unsafe { core::slice::from_raw_parts(self.0.as_ptr().cast(), self.0.len() * LINE) }
    }
}

impl DerefMut for Buffer {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: come sopra, e ogni byte va bene.
        unsafe { core::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), self.0.len() * LINE) }
    }
}

/// Una richiesta con tutto ciò che le serve.
#[derive(Default)]
struct Parcel {
    op: u32,
    file: u32,
    at: u64,
    path: String,
    to: String,
    /// La memoria, quanta se ne usa, e se è il sistema a riempirla.
    data: Option<(Buffer, usize, bool)>,
}

enum Slot {
    Empty,
    /// Al sistema. `orphan`: chi l'aveva chiesta non c'è più.
    Out { ticket: u32, parcel: Parcel, orphan: bool },
    Back { ticket: u32, parcel: Parcel, answer: Result<Answer, Error> },
}

/// La coda verso il sistema, che prende una richiesta per volta.
struct Counter {
    slot: Slot,
    ticket: u32,
    /// File lasciati andare, ancora da chiudere.
    closing: Vec<u32>,
}

impl Counter {
    /// Ritira la risposta, se è arrivata.
    fn collect(&mut self) {
        if !matches!(self.slot, Slot::Out { .. }) {
            return;
        }
        let Some(a) = sys::filed() else { return };
        if let Slot::Out { ticket, parcel, orphan } = core::mem::replace(&mut self.slot, Slot::Empty) {
            if orphan {
                // Un file aperto per chi non c'è più si richiude.
                if matches!(parcel.op, file::OPEN | file::CREATE) && a.error == 0 {
                    self.closing.push(a.value);
                }
            } else {
                self.slot = Slot::Back { ticket, parcel, answer: Error::check(a.error).map(|_| a) };
            }
        }
    }

    fn send(&mut self, mut parcel: Parcel, orphan: bool) -> u32 {
        self.ticket = self.ticket.wrapping_add(1);
        let ticket = self.ticket;
        let (data, fill) = parcel.data.as_mut().map_or(((core::ptr::null_mut(), 0), false), |(b, n, fill)| ((b.as_mut_ptr(), *n), *fill));
        // SAFETY: la memoria è in `parcel`, che resta in `self.slot` finché non c'è la risposta: spostarlo non la muove.
        let sent = unsafe { sys::file(parcel.op, parcel.file, parcel.at, &parcel.path, &parcel.to, data, fill) };
        self.slot = match sent {
            Ok(()) => Slot::Out { ticket, parcel, orphan },
            Err(_) if orphan => Slot::Empty,
            Err(e) => Slot::Back { ticket, parcel, answer: Err(e) },
        };
        ticket
    }
}

/// Di tutta l'app, e un filo per volta.
struct Shared {
    taken: AtomicBool,
    counter: UnsafeCell<Counter>,
}

// SAFETY: ci si arriva solo da `with`, che lascia entrare uno per volta.
unsafe impl Sync for Shared {}

static COUNTER: Shared = Shared { taken: AtomicBool::new(false), counter: UnsafeCell::new(Counter { slot: Slot::Empty, ticket: 0, closing: Vec::new() }) };

fn with<T>(f: impl FnOnce(&mut Counter) -> T) -> T {
    assert!(!COUNTER.taken.swap(true, Ordering::Acquire), "i file si usano da un filo solo");
    // SAFETY: il segno qui sopra era libero, e `f` non richiama `with`.
    let out = f(unsafe { &mut *COUNTER.counter.get() });
    COUNTER.taken.store(false, Ordering::Release);
    out
}

/// Una richiesta che aspetta il suo turno, e poi la risposta.
struct Exchange {
    parcel: Option<Parcel>,
    ticket: u32,
}

impl Future for Exchange {
    type Output = (Parcel, Result<Answer, Error>);

    fn poll(mut self: Pin<&mut Self>, _: &mut Context) -> Poll<Self::Output> {
        with(|c| {
            c.collect();
            if self.parcel.is_some() && matches!(c.slot, Slot::Empty) {
                if let Some(file) = c.closing.pop() {
                    c.send(Parcel { op: file::CLOSE, file, ..Parcel::default() }, true);
                } else if let Some(parcel) = self.parcel.take() {
                    self.ticket = c.send(parcel, false);
                }
            }
            if self.parcel.is_none() && matches!(c.slot, Slot::Back { ticket, .. } if ticket == self.ticket) {
                if let Slot::Back { parcel, answer, .. } = core::mem::replace(&mut c.slot, Slot::Empty) {
                    // Il posto è libero: chi aspettava il suo turno deve riprovare, e nessun altro lo sveglierebbe.
                    sys::unpark(0);
                    self.ticket = 0;
                    return Poll::Ready((parcel, answer));
                }
            }
            Poll::Pending
        })
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        if self.ticket == 0 {
            return;
        }
        with(|c| match &mut c.slot {
            Slot::Out { ticket, orphan, .. } if *ticket == self.ticket => *orphan = true,
            Slot::Back { ticket, parcel, answer } if *ticket == self.ticket => {
                if let (file::OPEN | file::CREATE, Ok(a)) = (parcel.op, answer) {
                    c.closing.push(a.value);
                }
                c.slot = Slot::Empty;
                sys::unpark(0);
            }
            _ => {}
        });
    }
}

async fn exchange(parcel: Parcel) -> (Parcel, Result<Answer, Error>) {
    Exchange { parcel: Some(parcel), ticket: 0 }.await
}

async fn simple(op: u32, path: &str, to: &str) -> Result<Answer, Error> {
    exchange(Parcel { op, path: path.into(), to: to.into(), ..Parcel::default() }).await.1
}

/// Un file aperto: quando non serve più si chiude da solo.
struct Held(u32);

impl Drop for Held {
    fn drop(&mut self) {
        with(|c| c.closing.push(self.0));
    }
}

/// La microSD che c'è.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Card {
    /// Cambia quando la tolgono, o ne mettono un'altra: ciò che si era letto non vale più.
    pub id: u32,
    /// Si numerano da 1.
    pub volumes: u32,
    pub size: u64,
}

pub async fn card() -> Result<Card, Error> {
    let a = simple(file::CARD, "", "").await?;
    Ok(Card { id: a.value, volumes: a.flags, size: a.size })
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Volume {
    pub label: String,
    pub size: u64,
    pub writable: bool,
}

pub async fn volume(n: u32) -> Result<Volume, Error> {
    let (p, a) = exchange(Parcel { op: file::VOLUME, file: n, data: Some((Buffer::new(64), 64, true)), ..Parcel::default() }).await;
    let a = a?;
    let label = p.data.and_then(|(b, ..)| b.get(..a.value as usize).map(|b| String::from_utf8_lossy(b).into_owned())).unwrap_or_default();
    Ok(Volume { label, size: a.size, writable: a.flags & file::WRITABLE != 0 })
}

/// Byte liberi. Si contano uno per uno: può volerci mezzo secondo.
pub async fn free(n: u32) -> Result<u64, Error> {
    Ok(exchange(Parcel { op: file::FREE, file: n, ..Parcel::default() }).await.1?.size)
}

/// Una data, come la scrive la scheda. Si confronta: la più recente è la più grande.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct When(pub u32);

impl When {
    const fn part(self, at: u32, bits: u32) -> u32 {
        self.0 >> at & ((1 << bits) - 1)
    }
    pub const fn year(self) -> u32 {
        1980 + self.part(25, 7)
    }
    pub const fn month(self) -> u32 {
        self.part(21, 4)
    }
    pub const fn day(self) -> u32 {
        self.part(16, 5)
    }
    pub const fn hour(self) -> u32 {
        self.part(11, 5)
    }
    pub const fn minute(self) -> u32 {
        self.part(5, 6)
    }
}

/// Un file o una cartella.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub changed: When,
    pub folder: bool,
    /// Nascosto, o del sistema.
    pub hidden: bool,
}

/// Una cartella che si sta leggendo.
pub struct Folder {
    held: Held,
    room: Option<Buffer>,
    /// Voci rovinate, saltate finora.
    pub broken: u32,
}

pub async fn folder(path: &str) -> Result<Folder, Error> {
    let a = simple(file::OPEN, path, "").await?;
    let held = Held(a.value);
    if a.flags & file::IS_FOLDER == 0 {
        return Err(Error::Value);
    }
    Ok(Folder { held, room: None, broken: 0 })
}

impl Folder {
    /// Altre voci, nell'ordine in cui stanno sulla scheda. Nessuna: sono finite.
    pub async fn next(&mut self) -> Result<Vec<Entry>, Error> {
        let room = self.room.take().unwrap_or_else(|| Buffer::new(32 * 1024));
        let len = room.len();
        let (p, a) = exchange(Parcel { op: file::NEXT, file: self.held.0, data: Some((room, len, true)), ..Parcel::default() }).await;
        let a = a?;
        self.broken = a.size as u32;
        let mut list = Vec::new();
        if let Some((room, ..)) = p.data {
            let mut rest = room.get(..a.value as usize).unwrap_or_default();
            while let Some((head, tail)) = rest.split_first_chunk() {
                let e = file::Entry::from_bytes(head);
                let name = tail.get(..e.name as usize).map(String::from_utf8_lossy).unwrap_or_default().into_owned();
                let flags = e.flags as u32;
                list.push(Entry { name, size: e.size, changed: When(e.changed), folder: flags & file::IS_FOLDER != 0, hidden: flags & file::HIDDEN != 0 });
                rest = rest.get(file::Entry::span(e.name as usize)..).unwrap_or_default();
            }
            self.room = Some(room);
        }
        Ok(list)
    }
}

/// Tutta una cartella.
pub async fn list(path: &str) -> Result<Vec<Entry>, Error> {
    let mut folder = folder(path).await?;
    let mut all = Vec::new();
    loop {
        let more = folder.next().await?;
        if more.is_empty() {
            return Ok(all);
        }
        all.extend(more);
    }
}

/// Un file da leggere.
pub struct File {
    held: Held,
    pub size: u64,
    pub changed: When,
}

pub async fn open(path: &str) -> Result<File, Error> {
    let a = simple(file::OPEN, path, "").await?;
    let held = Held(a.value);
    if a.flags & file::IS_FOLDER != 0 {
        return Err(Error::Value);
    }
    Ok(File { held, size: a.size, changed: When(a.changed) })
}

impl File {
    /// Legge da `at` fino a riempire `room`, che torna con quanti byte ci sono: meno solo alla fine del file. Va più veloce
    /// quando `at` è un multiplo di 512 e `room` è grande.
    pub async fn read(&self, at: u64, room: Buffer) -> Result<(Buffer, usize), Error> {
        let len = room.len();
        self.read_some(at, room, len).await
    }

    /// Come [`File::read`], ma solo `len` byte, anche se in `room` ce ne stanno di più. Dopo quelli, in `room`, può esserci
    /// scritto altro: la microSD dà settori interi, e il DMA vuole righe di cache intere.
    pub async fn read_some(&self, at: u64, room: Buffer, len: usize) -> Result<(Buffer, usize), Error> {
        let len = len.min(room.len());
        let whole = len.next_multiple_of(512).min(room.len());
        let (p, a) = exchange(Parcel { op: file::READ, file: self.held.0, at, data: Some((room, whole, true)), ..Parcel::default() }).await;
        let a = a?;
        p.data.map(|(room, ..)| (room, (a.value as usize).min(len))).ok_or(Error::Device)
    }
}

/// Un file in preparazione: compare solo quando si salva, e prima non toglie posto a nessuno. Se ne prepara uno per volta.
pub struct Draft(Held);

/// `path` dice solo in quale volume; `size` quanto sarà lungo, o zero se non si sa.
pub async fn create(path: &str, size: u64) -> Result<Draft, Error> {
    let a = exchange(Parcel { op: file::CREATE, at: size, path: path.into(), ..Parcel::default() }).await.1?;
    Ok(Draft(Held(a.value)))
}

impl Draft {
    /// Aggiunge in fondo i primi `len` byte. Va più veloce con pezzi grandi e multipli di 512.
    pub async fn write(&mut self, data: Buffer, len: usize) -> Result<Buffer, Error> {
        let len = len.min(data.len());
        if len == 0 {
            return Ok(data);
        }
        let (p, a) = exchange(Parcel { op: file::WRITE, file: self.0.0, data: Some((data, len, false)), ..Parcel::default() }).await;
        a?;
        p.data.map(|(data, ..)| data).ok_or(Error::Device)
    }

    /// Riscrive i primi `len` byte di `data` a partire da `at`, su ciò che è già scritto: `at` e `len` multipli di 512, e
    /// dopo c'è almeno un altro byte scritto. Per l'intestazione che si sa solo alla fine. Dalla versione 9 del sistema.
    pub async fn patch(&mut self, data: Buffer, len: usize, at: u64) -> Result<Buffer, Error> {
        let len = len.min(data.len());
        let (p, a) = exchange(Parcel { op: file::PATCH, file: self.0.0, at, data: Some((data, len, false)), ..Parcel::default() }).await;
        a?;
        p.data.map(|(data, ..)| data).ok_or(Error::Device)
    }

    /// Gli dà il nome. Se è occupato dà [`Error::Exists`] e si può riprovare. `changed`: di quando è, `None` per adesso.
    pub async fn save(&mut self, path: &str, changed: Option<When>) -> Result<(), Error> {
        self.name(file::COMMIT, path, changed).await
    }

    /// Come [`Draft::save`], ma prende il posto del file che ha già quel nome: o resta quello di prima, o c'è questo.
    pub async fn replace(&mut self, path: &str) -> Result<(), Error> {
        self.name(file::REPLACE, path, None).await
    }

    async fn name(&mut self, op: u32, path: &str, changed: Option<When>) -> Result<(), Error> {
        let at = changed.map_or(0, |w| w.0 as u64);
        exchange(Parcel { op, file: self.0.0, at, path: path.into(), ..Parcel::default() }).await.1.map(|_| ())
    }
}

/// Una cartella nuova.
pub async fn make_folder(path: &str) -> Result<(), Error> {
    simple(file::FOLDER, path, "").await.map(|_| ())
}

/// Cancella un file, o una cartella vuota.
pub async fn remove(path: &str) -> Result<(), Error> {
    simple(file::REMOVE, path, "").await.map(|_| ())
}

/// Sposta o cambia nome, nello stesso volume.
pub async fn rename(path: &str, to: &str) -> Result<(), Error> {
    simple(file::MOVE, path, to).await.map(|_| ())
}

const _: () = assert!(Buffer::MOST % 64 == 0 && abi::VERSION >= 2);

/// Il nome dell'app che apre questo file, se c'è: a chi sceglie un file si può offrire di usarla, con [`hand`].
pub fn opener(path: &str) -> Option<String> {
    let mut name = [0; 64];
    let n = sys::opener(path, &mut name)?;
    Some(String::from_utf8_lossy(&name[..n]).into_owned())
}

/// Passa la mano all'app che apre questo file. Questa finisce; quando l'utente esce dall'altra riparte, e trova `state` in
/// [`App::state`](crate::App::state). Torna solo se non si può.
///
/// Se `path` è la cartella di un'app installata, come `1/App/orologio.app`, si prova quella: comunque finisca si torna qui, e
/// [`App::tale`](crate::App::tale) racconta com'è andata.
pub fn hand(path: &str, state: &[u8]) -> Error {
    sys::hand(path, &state[..state.len().min(abi::STATE)])
}
