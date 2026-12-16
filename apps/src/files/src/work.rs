//! I lavori lunghi: copiare, spostare, eliminare. Si possono fermare, e non lasciano mai cose a metà.

use crate::names::numbered;
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::Cell;
use rusty_sdk::files::{self, Buffer, Entry, Error, When};

/// A che punto è un lavoro, e se deve fermarsi.
#[derive(Default)]
pub struct Progress {
    done: Cell<u64>,
    total: Cell<u64>,
    stop: Cell<bool>,
}

impl Progress {
    /// In centesimi. `None` finché non si sa quanto c'è da fare.
    pub fn percent(&self) -> Option<u32> {
        let total = self.total.get();
        (total > 0).then(|| (self.done.get().min(total) as u128 * 100 / total as u128) as u32)
    }

    pub fn stop(&self) {
        self.stop.set(true);
    }

    fn add(&self, n: u64) {
        self.done.set(self.done.get() + n);
    }

    fn check(&self) -> Result<(), Halt> {
        if self.stop.get() { Err(Halt::Stopped) } else { Ok(()) }
    }
}

/// Perché un lavoro non è arrivato in fondo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Halt {
    /// L'ha fermato l'utente.
    Stopped,
    Error(Error),
}

impl From<Error> for Halt {
    fn from(e: Error) -> Self {
        Self::Error(e)
    }
}

/// Un file o una cartella, col suo percorso.
#[derive(Clone, Debug)]
pub struct Item {
    pub path: String,
    pub folder: bool,
    pub size: u64,
    pub changed: When,
}

impl Item {
    pub fn new(folder: &str, e: &Entry) -> Self {
        Self { path: join(folder, &e.name), folder: e.folder, size: e.size, changed: e.changed }
    }

    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }

    /// La cartella che lo contiene.
    pub fn parent(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |p| p.0)
    }

    /// `path` è lui, o qualcosa che contiene.
    pub fn holds(&self, path: &str) -> bool {
        path.strip_prefix(self.path.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

pub fn join(folder: &str, name: &str) -> String {
    format!("{folder}/{name}")
}

/// Un elemento e tutto ciò che contiene: le cartelle vengono prima di ciò che hanno dentro.
async fn tree(root: Item, p: &Progress) -> Result<Vec<Item>, Halt> {
    let mut all = vec![root];
    let mut i = 0;
    while let Some(item) = all.get(i) {
        p.check()?;
        if item.folder {
            let path = item.path.clone();
            all.extend(files::list(&path).await?.iter().map(|e| Item::new(&path, e)));
        }
        i += 1;
    }
    Ok(all)
}

/// Prova i nomi "mare.jpg", "mare (2).jpg"... finché uno è libero: non si sovrascrive mai.
macro_rules! free_name {
    ($item:expr, $to:expr, |$path:ident| $try:expr) => {{
        let mut n = 1;
        loop {
            let $path = join($to, &numbered($item.name(), $item.folder, n));
            match $try {
                Ok(()) => break $path,
                Err(Error::Exists) if n < 1000 => n += 1,
                Err(e) => return Err(Halt::Error(e)),
            }
        }
    }};
}

/// Copia `item` nella cartella `to`, con tutto ciò che contiene. Restituisce il percorso nuovo. Se si ferma, toglie ciò che
/// aveva già copiato.
pub async fn copy(item: Item, to: String, p: Rc<Progress>) -> Result<String, Halt> {
    if !item.folder {
        p.total.set(item.size.max(1));
        return copy_file(&item, &to, true, &p).await;
    }
    let all = tree(item.clone(), &p).await?;
    p.total.set(all.iter().map(|i| i.size).sum::<u64>().max(1));
    let root = free_name!(item, &to, |path| files::make_folder(&path).await);
    let moved = |old: &str| format!("{root}{}", old.get(item.path.len()..).unwrap_or_default());
    let mut made = 1;
    let mut outcome = Ok(());
    for i in &all[1..] {
        let step = async {
            p.check()?;
            match i.folder {
                true => files::make_folder(&moved(&i.path)).await.map_err(Halt::Error),
                false => copy_file(i, &moved(i.parent()), false, &p).await.map(|_| ()),
            }
        };
        outcome = step.await;
        if outcome.is_err() {
            break;
        }
        made += 1;
    }
    if outcome.is_err() {
        for i in all[..made].iter().rev() {
            // Se la scheda non c'è più non si può fare altro.
            let _ = files::remove(&moved(&i.path)).await;
        }
    }
    outcome.map(|()| root)
}

/// `rename`: se il nome è preso se ne trova un altro.
async fn copy_file(item: &Item, to: &str, rename: bool, p: &Progress) -> Result<String, Halt> {
    let from = files::open(&item.path).await?;
    let mut draft = files::create(to, from.size).await?;
    let mut room = Buffer::new(Buffer::MOST.min(from.size as usize));
    let mut at = 0;
    while at < from.size {
        p.check()?;
        let (back, n) = from.read(at, room).await?;
        if n == 0 {
            return Err(Halt::Error(Error::Broken));
        }
        room = draft.write(back, n).await?;
        at += n as u64;
        p.add(n as u64);
    }
    if !rename {
        let path = join(to, item.name());
        draft.save(&path, Some(from.changed)).await?;
        return Ok(path);
    }
    Ok(free_name!(item, to, |path| draft.save(&path, Some(from.changed)).await))
}

/// Sposta `item` nella cartella `to`. Nello stesso volume cambia solo il posto; tra due volumi si copia e poi si toglie.
pub async fn carry(item: Item, to: String, p: Rc<Progress>) -> Result<String, Halt> {
    let volume = |path: &str| path.split('/').next().map(String::from);
    if volume(&item.path) == volume(&to) {
        return Ok(free_name!(item, &to, |path| files::rename(&item.path, &path).await));
    }
    let path = copy(item.clone(), to, p.clone()).await?;
    // Da qui in poi non si torna indietro: la copia c'è già tutta.
    p.stop.set(false);
    erase(item, p).await.map(|_| path)
}

/// Elimina, con tutto ciò che contiene. Se si ferma, ciò che è già andato è andato.
pub async fn erase(item: Item, p: Rc<Progress>) -> Result<String, Halt> {
    let path = item.path.clone();
    let all = tree(item, &p).await?;
    p.done.set(0);
    p.total.set(all.len() as u64);
    for i in all.iter().rev() {
        p.check()?;
        files::remove(&i.path).await?;
        p.add(1);
    }
    Ok(path)
}

/// Cambia nome, restando dov'è.
pub async fn rename(item: Item, name: String) -> Result<String, Halt> {
    let path = join(item.parent(), &name);
    files::rename(&item.path, &path).await?;
    Ok(path)
}
