//! Risponde alle richieste sui file di un'app ([`rusty_abi::file`]), con una microSD o una sua immagine.
//!
//! Chi ospita l'app mette insieme le richieste ([`Client`]), dopo averne controllato la memoria; qui si guarda solo che
//! cosa vogliono dire. Niente di ciò che c'è dentro è fidato: un numero sbagliato dà un errore, mai un panico.
//!
//! Il volume resta aperto tra una richiesta e l'altra, perché riaprirlo costerebbe dodici letture ogni volta; e chi ne usa
//! due insieme, per esempio per copiare dall'uno all'altro, li alterna senza riaprirli.

#![no_std]
#![deny(unsafe_code)]

#[cfg(feature = "std")]
extern crate std;
#[cfg(feature = "std")]
pub mod pc;

use rusty_abi::{
    Error,
    file::{self, Answer, Entry},
};
use rusty_fs::{Desk, Dir, DiskMut, Draft, Fault, File, Parts, Paused, Stamp, Time, Volume, parts};

/// Una scheda che può sparire.
pub trait Card: DiskMut {
    /// Se è ancora la stessa, e risponde.
    fn is_there(&mut self) -> bool;
}

impl<D: Card> Card for &mut D {
    fn is_there(&mut self) -> bool {
        (**self).is_there()
    }
}

/// La memoria dell'app che entra nella richiesta.
#[derive(Default)]
pub enum Data<'a> {
    #[default]
    None,
    /// Da riempire.
    To(&'a mut [u8]),
    /// Da scrivere sulla scheda.
    From(&'a [u8]),
}

/// Una richiesta, con la memoria già controllata.
#[derive(Default)]
pub struct Ask<'a> {
    pub op: u32,
    pub file: u32,
    pub path: &'a str,
    pub to: &'a str,
    pub data: Data<'a>,
    pub at: u64,
}

/// Che cosa è successo mentre si aspettava.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Signal {
    /// C'è una richiesta: [`Client::ask`].
    Ask,
    /// Niente da un po': si può mettere in ordine la scheda. Poi si torna ad aspettare.
    Rest,
    /// L'app è finita.
    Over,
}

/// Chi porta le richieste e riporta le risposte, una per volta.
pub trait Client {
    /// Aspetta la prossima richiesta. `untidy`: si è scritto da poco, e una pausa va detta con [`Signal::Rest`].
    fn wait(&mut self, untidy: bool) -> Signal;
    /// La richiesta in corso. Si può rileggere finché non ha risposta.
    fn ask(&mut self) -> Ask<'_>;
    fn reply(&mut self, answer: Answer);
    /// L'ora da dare a ciò che si scrive.
    fn now(&self) -> Stamp;
}

/// Perché si è smesso di rispondere.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// L'app è finita. Se ha cambiato qualcosa, i conti fatti prima sulla scheda non valgono più.
    Over { changed: bool },
    /// La scheda non risponde più: tutto ciò che era aperto è perso, e la richiesta ha già avuto risposta.
    Gone,
}

/// La risposta di chi dice di no.
pub fn error(e: Error) -> Answer {
    Answer { error: e.code(), ..Answer::default() }
}

type Got<T> = Result<T, Error>;

/// `None`: la scheda non risponde.
fn explain<E>(fault: Fault<E>) -> Option<Error> {
    Some(match fault {
        Fault::Disk(_) => return None,
        Fault::Broken => Error::Broken,
        Fault::Unknown(_) => Error::Format,
        Fault::NotFound => Error::NotFound,
        Fault::ReadOnly => Error::ReadOnly,
        Fault::Full => Error::Full,
        Fault::Exists => Error::Exists,
        Fault::BadName => Error::Name,
        Fault::Refused => Error::Refused,
    })
}

enum Open {
    File(File),
    Dir(Dir),
    /// Quello in [`Shelf::draft`]: pesa, e ce n'è uno solo.
    Draft,
}

/// Un file aperto: il suo numero e il suo volume.
struct Slot {
    ticket: u32,
    volume: u32,
    open: Open,
}

/// Ciò che un'app ha aperto. Tenerlo fuori dalla pila: pesa più di un KB.
pub struct Shelf {
    slots: [Option<Slot>; file::OPEN_MOST],
    draft: Option<Draft>,
    /// Quanti se ne sono aperti: ogni numero si usa una volta sola, così chi ha chiuso un file non ne legge un altro.
    count: u32,
    parts: Parts,
    /// Gli ultimi volumi lasciati per un altro.
    paused: [Option<(u32, Paused)>; 2],
    changed: bool,
}

impl Shelf {
    pub const fn new() -> Self {
        Self { slots: [const { None }; file::OPEN_MOST], draft: None, count: 0, parts: Parts::NONE, paused: [None, None], changed: false }
    }

    fn put(&mut self, volume: u32, open: Open) -> Got<u32> {
        let free = self.slots.iter().position(Option::is_none).ok_or(Error::Busy)?;
        self.count = self.count.wrapping_add(1);
        let ticket = self.count << 3 | free as u32;
        self.slots[free] = Some(Slot { ticket, volume, open });
        Ok(ticket)
    }

    /// Mette da parte un volume. Se non c'è posto lascia l'altro, ma mai quello dove c'è un file in preparazione.
    fn pause(&mut self, n: u32, volume: Paused) {
        let drafting = self.slots.iter().flatten().find(|s| matches!(s.open, Open::Draft)).map(|s| s.volume);
        let free = self.paused.iter().position(Option::is_none);
        let free = free.or_else(|| self.paused.iter().position(|p| p.as_ref().map(|p| p.0) != drafting));
        self.paused[free.unwrap_or(0)] = Some((n, volume));
    }

    fn resume(&mut self, n: u32) -> Option<Paused> {
        self.paused.iter_mut().find(|p| p.as_ref().is_some_and(|p| p.0 == n))?.take().map(|p| p.1)
    }

    fn slot(&mut self, ticket: u32) -> Got<&mut Option<Slot>> {
        let slot = &mut self.slots[ticket as usize % file::OPEN_MOST];
        if slot.as_ref().is_some_and(|s| s.ticket == ticket) { Ok(slot) } else { Err(Error::NotFound) }
    }

    fn open(&mut self, ticket: u32) -> Got<&mut Open> {
        Ok(&mut self.slot(ticket)?.as_mut().ok_or(Error::NotFound)?.open)
    }

    /// Di quale volume parla la richiesta, da 1; `None` se della scheda intera.
    fn volume(&mut self, ask: &Ask) -> Got<Option<u32>> {
        let n = match ask.op {
            file::CARD => return Ok(None),
            file::VOLUME | file::FREE => ask.file,
            file::CLOSE | file::NEXT | file::READ | file::WRITE | file::PATCH | file::COMMIT | file::REPLACE => self.slot(ask.file)?.as_ref().ok_or(Error::NotFound)?.volume,
            file::OPEN | file::CREATE | file::FOLDER | file::REMOVE | file::MOVE => split(ask.path)?.0,
            _ => return Err(Error::Unknown),
        };
        if n == 0 || n as usize > self.parts.len() {
            return Err(Error::NotFound);
        }
        let changes = match ask.op {
            file::CREATE | file::FOLDER | file::REMOVE | file::MOVE => [ask.path, ask.to],
            file::COMMIT | file::REPLACE => [ask.path, ""],
            _ => ["", ""],
        };
        if changes.into_iter().any(is_system) {
            return Err(Error::Refused);
        }
        // Un secondo percorso sta nello stesso volume.
        if matches!(ask.op, file::COMMIT | file::REPLACE) && split(ask.path)?.0 != n || ask.op == file::MOVE && split(ask.to)?.0 != n {
            return Err(Error::Refused);
        }
        Ok(Some(n))
    }
}

impl Default for Shelf {
    fn default() -> Self {
        Self::new()
    }
}

/// La cartella da cui parte il sistema, con le impostazioni: le app la leggono e basta.
const SYSTEM: &str = "rusty-thing";

fn is_system(path: &str) -> bool {
    path.split('/').filter(|s| !s.is_empty()).nth(1).is_some_and(|top| top.trim_end_matches(['.', ' ']).eq_ignore_ascii_case(SYSTEM))
}

/// Il numero del volume, e il resto del percorso.
fn split(path: &str) -> Got<(u32, &str)> {
    let path = path.trim_start_matches('/');
    let (volume, rest) = path.split_once('/').unwrap_or((path, ""));
    Ok((volume.parse().map_err(|_| Error::NotFound)?, rest))
}

/// La cartella che contiene ciò di cui parla il percorso, e il nome.
fn parent<'a, D: Card>(v: &mut Volume<D>, path: &'a str) -> Result<(Dir, &'a str), Fault<D::Error>> {
    let path = path.trim_matches('/');
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let root = v.root();
    let dir = if dir.is_empty() { root } else { v.find(root, dir)?.dir().ok_or(Fault::NotFound)? };
    Ok((dir, name))
}

/// Risponde finché l'app non finisce o la scheda non sparisce. `card` è appena stata riconosciuta, e `id` è il numero che
/// cambia quando la cambiano. `room` serve a contare lo spazio libero: più è grande, meno richieste si fanno.
pub fn serve<D: Card>(card: &mut D, id: u32, desk: &mut Desk, shelf: &mut Shelf, room: &mut [u8], client: &mut impl Client) -> Stop {
    shelf.slots.iter_mut().for_each(|s| *s = None);
    shelf.draft = None;
    shelf.paused = [None, None];
    shelf.changed = false;
    shelf.parts = match parts(card) {
        Ok(p) => p,
        Err(Fault::Disk(_)) => return Stop::Gone,
        // La tabella non torna: la scheda c'è, e i suoi volumi no.
        Err(_) => Parts::NONE,
    };
    let gone = |client: &mut dyn FnMut(Answer)| {
        client(error(Error::Gone));
        Stop::Gone
    };
    // Una richiesta già arrivata che voleva un altro volume.
    let mut waiting = false;
    'volume: loop {
        if !core::mem::take(&mut waiting) {
            match client.wait(false) {
                Signal::Ask => {}
                Signal::Rest => continue,
                Signal::Over => return Stop::Over { changed: shelf.changed },
            }
        }
        // Finché non serve un volume, si risponde senza aprirne.
        let wanted = shelf.volume(&client.ask());
        let n = match wanted {
            Ok(Some(n)) => n,
            Ok(None) => {
                let answer = about(card, id, &shelf.parts);
                let Some(answer) = answer else { return gone(&mut |a| client.reply(a)) };
                client.reply(answer);
                continue;
            }
            Err(e) => {
                client.reply(error(e));
                continue;
            }
        };
        let opened = match shelf.resume(n) {
            Some(paused) => Ok(Volume::resume(&mut *card, paused, desk)),
            None => Volume::open(&mut *card, shelf.parts[n as usize - 1], desk),
        };
        let mut v = match opened {
            Ok(v) => v,
            Err(fault) => match explain(fault) {
                Some(e) => {
                    client.reply(error(e));
                    continue;
                }
                None => return gone(&mut |a| client.reply(a)),
            },
        };
        let mut untidy = false;
        loop {
            let now = client.now();
            let ask = client.ask();
            let answer = match shelf.volume(&ask) {
                // Un altro volume: si mette da parte questo, e la richiesta si rilegge.
                Ok(Some(other)) if other != n => {
                    if untidy && matches!(v.sync(), Err(Fault::Disk(_))) {
                        return gone(&mut |a| client.reply(a));
                    }
                    shelf.pause(n, v.pause());
                    waiting = true;
                    continue 'volume;
                }
                Ok(Some(_)) => {
                    let writes = ask.op >= file::CREATE;
                    untidy |= writes;
                    shelf.changed |= writes;
                    match shelf.answer(&mut v, n, ask, now, room) {
                        Ok(answer) => Some(answer),
                        Err(fault) => explain(fault).map(error),
                    }
                }
                Ok(None) => about(v.disk(), id, &shelf.parts),
                Err(e) => Some(error(e)),
            };
            let Some(answer) = answer else { return gone(&mut |a| client.reply(a)) };
            client.reply(answer);
            loop {
                match client.wait(untidy) {
                    Signal::Ask => break,
                    Signal::Over => {
                        // Se la scheda è sparita adesso, non c'è più nessuno a cui dirlo.
                        let _ = if untidy { v.sync() } else { Ok(()) };
                        return Stop::Over { changed: shelf.changed };
                    }
                    Signal::Rest => {
                        if matches!(v.sync(), Err(Fault::Disk(_))) {
                            return Stop::Gone;
                        }
                        untidy = false;
                    }
                }
            }
        }
    }
}

/// Com'è la scheda. `None` se non c'è più.
fn about(card: &mut impl Card, id: u32, parts: &Parts) -> Option<Answer> {
    card.is_there().then(|| Answer { value: id, flags: parts.len() as u32, size: card.blocks() * rusty_fs::BLOCK as u64, ..Answer::default() })
}

impl Shelf {
    /// Risponde a una richiesta che riguarda il volume aperto.
    fn answer<D: Card>(&mut self, v: &mut Volume<D>, n: u32, ask: Ask, now: Stamp, room: &mut [u8]) -> Result<Answer, Fault<D::Error>> {
        let done = Answer::default();
        let said = |e: Error| Ok(error(e));
        // Ciò che una richiesta tiene in mano: o c'è, o la risposta è già pronta.
        macro_rules! held {
            ($got:expr) => {
                match $got {
                    Ok(it) => it,
                    Err(e) => return said(e),
                }
            };
        }
        let path = split(ask.path).map_or("", |p| p.1);
        Ok(match (ask.op, ask.data) {
            (file::VOLUME, Data::To(to)) => {
                let mut len = 0;
                for c in v.label().chars() {
                    let Some(room) = to.get_mut(len..len + c.len_utf8()) else { break };
                    c.encode_utf8(room);
                    len += c.len_utf8();
                }
                Answer { value: len as u32, size: v.size(), flags: if v.writable() { file::WRITABLE } else { 0 }, ..done }
            }
            (file::FREE, _) => Answer { size: v.free(room)?, ..done },
            (file::OPEN, _) => {
                let root = v.root();
                let (open, size, changed, flags) = if path.trim_matches('/').is_empty() {
                    (Open::Dir(root), 0, 0, file::IS_FOLDER)
                } else {
                    let e = v.find(root, path)?;
                    let open = match (e.dir(), e.file()) {
                        (Some(d), _) => Open::Dir(d),
                        (_, Some(f)) => Open::File(f),
                        _ => return Err(Fault::Broken),
                    };
                    (open, e.size(), e.changed.pack(), flags(&e))
                };
                Answer { value: held!(self.put(n, open)), size, changed, flags, ..done }
            }
            (file::CLOSE, _) => {
                *held!(self.slot(ask.file)) = None;
                done
            }
            (file::NEXT, Data::To(to)) => {
                let Open::Dir(dir) = held!(self.open(ask.file)) else { return said(Error::Value) };
                let mut used = 0;
                loop {
                    let before = *dir;
                    let Some(e) = v.next(dir)? else { break };
                    let name = e.name.chars().map(char::len_utf8).sum();
                    let Some(to) = to.get_mut(used..used + Entry::span(name)) else {
                        // Non ci sta: la si ritrova la prossima volta. Se non ci sta nemmeno da sola, la memoria è poca.
                        *dir = before;
                        if used == 0 {
                            return said(Error::Value);
                        }
                        break;
                    };
                    let (head, to) = to.split_at_mut(Entry::BYTES);
                    head.copy_from_slice(&Entry { size: e.size(), changed: e.changed.pack(), flags: flags(&e) as u16, name: name as u16 }.to_bytes());
                    let mut at = 0;
                    for c in e.name.chars() {
                        c.encode_utf8(&mut to[at..]);
                        at += c.len_utf8();
                    }
                    to[at..].fill(0);
                    used += Entry::span(name);
                }
                Answer { value: used as u32, size: dir.broken() as u64, ..done }
            }
            (file::READ, Data::To(to)) => {
                let Open::File(f) = held!(self.open(ask.file)) else { return said(Error::Value) };
                Answer { value: v.read(f, ask.at, to)? as u32, size: f.size(), ..done }
            }
            (file::CREATE, _) => {
                self.draft = None;
                for slot in &mut self.slots {
                    if matches!(slot, Some(Slot { open: Open::Draft, .. })) {
                        *slot = None;
                    }
                }
                let ticket = held!(self.put(n, Open::Draft));
                self.draft = Some(v.draft(ask.at)?);
                Answer { value: ticket, ..done }
            }
            (file::WRITE, Data::From(from)) => {
                let drafting = matches!(held!(self.open(ask.file)), Open::Draft);
                let Some(draft) = self.draft.as_mut().filter(|_| drafting) else { return said(Error::Value) };
                v.push(draft, from)?;
                Answer { size: draft.size(), ..done }
            }
            (file::PATCH, Data::From(from)) => {
                let drafting = matches!(held!(self.open(ask.file)), Open::Draft);
                let Some(draft) = self.draft.as_mut().filter(|_| drafting) else { return said(Error::Value) };
                if ask.at % file::BLOCK != 0 || from.len() as u64 % file::BLOCK != 0 || ask.at + from.len() as u64 > draft.size() - draft.size() % file::BLOCK {
                    return said(Error::Value);
                }
                v.patch(draft, ask.at, from)?;
                Answer { size: draft.size(), ..done }
            }
            (file::COMMIT | file::REPLACE, _) => {
                if !matches!(held!(self.open(ask.file)), Open::Draft) {
                    return said(Error::Value);
                }
                let (dir, name) = parent(v, path)?;
                // Chi trova il nome occupato può riprovare con un altro: il file resta in preparazione.
                match v.find(dir, name) {
                    Err(Fault::NotFound) => {}
                    Err(e) => return Err(e),
                    Ok(it) if ask.op == file::REPLACE && !it.is_dir() => {}
                    Ok(_) => return Err(Fault::Exists),
                }
                let stamp = if ask.at == 0 { now } else { Stamp { time: Time::unpack(ask.at as u32), zone: None } };
                *held!(self.slot(ask.file)) = None;
                if let Some(draft) = self.draft.take() {
                    v.save(draft, &dir, name, stamp)?;
                }
                done
            }
            (file::FOLDER, _) => {
                let (dir, name) = parent(v, path)?;
                v.make_dir(&dir, name, now)?;
                done
            }
            (file::REMOVE, _) => {
                let (dir, name) = parent(v, path)?;
                v.remove(&dir, name)?;
                done
            }
            (file::MOVE, _) => {
                v.relocate(path, split(ask.to).map_or("", |p| p.1))?;
                done
            }
            // Manca la memoria, o è di quelle in cui non si scrive.
            _ => error(Error::Value),
        })
    }
}

fn flags(e: &rusty_fs::Entry) -> u32 {
    (if e.is_dir() { file::IS_FOLDER } else { 0 }) | if e.hidden { file::HIDDEN } else { 0 }
}
