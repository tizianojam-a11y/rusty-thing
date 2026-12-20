//! Sfoglia: le cartelle e i file della microSD.
//!
//! [`face`] è la schermata, [`work`] e [`preview`] fanno i lavori, e qui si tengono insieme: ogni giro sente le dita, porta
//! avanti i lavori e ridisegna ciò che è cambiato. Quando non succede niente l'app dorme.
//!
//! I nomi dei file sono dell'utente: si vedono a schermo, e nel registro non ci vanno mai.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod face;
pub mod names;
pub mod preview;
pub mod words;
pub mod work;

use alloc::{boxed::Box, format, rc::Rc, string::String, vec::Vec};
use core::mem::take;
use face::{Act, Face, Mode, ROOM, Row, Slot};
use preview::Preview;
use rusty_sdk::{
    App,
    files::{self, Entry, Error, Task, When, poll},
    input, now, sound, wait_until,
};
use rusty_ui::{Buffers, Painter, input::Pointer, strings::Lang, theme::DARK};
use words::{Word, explain};
use work::{Halt, Item, Progress, join};

/// Ogni quanto si guarda se la scheda è ancora quella.
const LOOK_US: u64 = 2_000_000;
/// Dopo quanto si dice che si sta leggendo.
const SLOW_US: u64 = 300_000;

/// Una cartella attraversata.
#[derive(Clone, Debug)]
struct Level {
    /// Il suo percorso; vuoto per l'elenco dei volumi.
    path: String,
    /// Come si chiama a schermo.
    name: String,
    /// Dov'era lo scorrimento quando si è entrati più dentro.
    place: i32,
}

/// Un volume, se si legge.
type Volume = Result<files::Volume, Error>;

/// Una cartella che si sta aprendo.
struct Opening {
    trail: Vec<Level>,
    task: Option<Task<Result<Vec<Entry>, Error>>>,
    since: u64,
    /// Il file da scegliere appena si vede.
    then: Option<String>,
}

/// Un lavoro sui file.
struct Job {
    progress: Rc<Progress>,
    task: Option<Task<Result<String, Halt>>>,
    /// Alla fine si sceglie ciò che ha fatto.
    choose: bool,
}

struct Files {
    face: Face,
    card: Option<u32>,
    volumes: Vec<Volume>,
    trail: Vec<Level>,
    look: Option<Task<Result<Option<(u32, Vec<Volume>)>, Error>>>,
    look_at: u64,
    opening: Option<Opening>,
    preview: Option<Task<Preview>>,
    free: Option<Task<Result<u64, Error>>>,
    job: Option<Job>,
    carried: Option<(Item, bool)>,
    /// Dov'era chi torna da un'altra app: la si ritrova una volta, se la scheda c'è ancora.
    resume: Option<Place>,
}

/// Un file in una cartella, da ritrovare: ciò che resta di Sfoglia mentre un'altra app è aperta.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Place {
    folder: String,
    name: String,
    scroll: i32,
}

impl Place {
    /// Nei nomi non ci può essere un a capo. Se è troppo lungo per [`files::hand`], si ricomincia dalla radice.
    fn write(&self) -> String {
        let text = format!("{}\n{}\n{}", self.scroll, self.folder, self.name);
        if text.len() > rusty_sdk::abi::STATE { String::new() } else { text }
    }

    fn read(state: &[u8]) -> Option<Self> {
        let mut parts = core::str::from_utf8(state).ok()?.split('\n');
        let (scroll, folder, name) = (parts.next()?.parse().ok()?, parts.next()?, parts.next()?);
        Some(Self { folder: folder.into(), name: name.into(), scroll })
    }
}

/// La scheda, se non è quella che si conosce già, e i suoi volumi.
async fn look(known: Option<u32>) -> Result<Option<(u32, Vec<Volume>)>, Error> {
    let card = files::card().await?;
    if known == Some(card.id) {
        return Ok(None);
    }
    let mut volumes = Vec::new();
    for n in 1..=card.volumes {
        volumes.push(files::volume(n).await);
    }
    Ok(Some((card.id, volumes)))
}

/// Il numero del volume di un percorso.
fn volume(path: &str) -> u32 {
    path.split('/').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

impl Files {
    fn new(lang: Lang) -> Self {
        Self {
            face: Face::new(lang),
            card: None,
            volumes: Vec::new(),
            trail: Vec::new(),
            look: None,
            look_at: 0,
            opening: None,
            preview: None,
            free: None,
            job: None,
            carried: None,
            resume: None,
        }
    }

    fn here(&self) -> &str {
        self.trail.last().map_or("", |l| &l.path)
    }

    fn writable(&self, path: &str) -> bool {
        matches!(self.volumes.get((volume(path) as usize).wrapping_sub(1)), Some(Ok(v)) if v.writable)
    }

    fn volume_name(&self, i: usize) -> String {
        match &self.volumes[i] {
            Ok(v) if !v.label.is_empty() => v.label.clone(),
            _ if self.volumes.len() == 1 => Word::Card.get(self.face.lang).into(),
            _ => format!("{} {}", Word::Volume.get(self.face.lang), i + 1),
        }
    }

    fn root(&self, i: usize) -> Level {
        Level { path: format!("{}", i + 1), name: self.volume_name(i), place: 0 }
    }

    /// Porta avanti ciò che è in corso. Restituisce quando va richiamato, se non succede altro.
    fn work(&mut self, now: u64) -> u64 {
        if self.look.is_none() && now >= self.look_at {
            self.look = Some(Box::pin(look(self.card)));
        }
        if let Some(seen) = poll(&mut self.look) {
            self.look_at = now + LOOK_US;
            match seen {
                Ok(None) => {}
                Ok(Some((id, volumes))) => self.insert(id, volumes, now),
                Err(_) => self.lose(Slot::Missing),
            }
        }
        if let Some(opening) = &mut self.opening {
            if let Some(list) = poll(&mut opening.task) {
                let Opening { trail, then, .. } = self.opening.take().expect("c'era");
                match list {
                    Ok(list) => self.arrive(trail, list, then),
                    // Ciò che si ritrovava non c'è più: si ricomincia da capo.
                    Err(Error::NotFound) if self.trail.is_empty() => (self.card, self.look_at) = (None, now),
                    Err(e) => self.fail(e, now),
                }
            } else if now >= opening.since + SLOW_US {
                self.face.set_slow();
            }
        }
        if let Some(p) = poll(&mut self.preview) {
            self.face.set_preview(p);
        }
        if let Some(free) = poll(&mut self.free) {
            self.face.set_free(free.ok());
        }
        if let Some(job) = &mut self.job {
            self.face.set_percent(job.progress.percent());
            if let Some(end) = poll(&mut job.task) {
                let choose = job.choose;
                self.job = None;
                self.finish(end, choose, now);
            }
        }
        let slow = self.opening.as_ref().map_or(u64::MAX, |o| o.since + SLOW_US);
        let look = if self.look.is_some() { u64::MAX } else { self.look_at };
        look.min(if slow > now { slow } else { u64::MAX })
    }

    /// Una scheda nuova: si comincia dal suo volume, se ne ha uno solo.
    fn insert(&mut self, id: u32, volumes: Vec<Volume>, now: u64) {
        self.lose(Slot::Looking);
        (self.card, self.volumes) = (Some(id), volumes);
        self.face.set_slot(Slot::In);
        if let Some(place) = self.resume.take() {
            let trail = self.follow(&place);
            return self.open(trail, Some(place.name), now);
        }
        let first = match self.volumes.len() {
            1 => self.root(0),
            _ => Level { path: String::new(), name: Word::Card.get(self.face.lang).into(), place: 0 },
        };
        self.open(Vec::from([first]), None, now);
    }

    /// Le cartelle da attraversare per arrivarci.
    fn follow(&self, place: &Place) -> Vec<Level> {
        let mut trail = Vec::new();
        if self.volumes.len() != 1 {
            trail.push(Level { path: String::new(), name: Word::Card.get(self.face.lang).into(), place: 0 });
        }
        for part in place.folder.split('/').filter(|p| !p.is_empty()) {
            trail.push(match trail.last().filter(|l: &&Level| !l.path.is_empty()) {
                Some(l) => Level { path: join(&l.path, part), name: part.into(), place: 0 },
                None => match part.parse::<usize>().ok().filter(|n| (1..=self.volumes.len()).contains(n)) {
                    Some(n) => self.root(n - 1),
                    None => break,
                },
            });
        }
        if trail.is_empty() {
            trail.push(self.root(0));
        }
        if let Some(last) = trail.last_mut() {
            last.place = place.scroll;
        }
        trail
    }

    /// La scheda non c'è più: ogni lavoro in corso è perso, e non ha lasciato niente a metà.
    fn lose(&mut self, slot: Slot) {
        (self.card, self.opening, self.preview, self.free, self.job, self.carried) = (None, None, None, None, None, None);
        self.volumes.clear();
        self.trail.clear();
        self.face.set_slot(slot);
    }

    fn fail(&mut self, e: Error, now: u64) {
        self.face.set_mode(Mode::Said(explain(e)));
        if e == Error::Gone {
            // Lo dirà la scheda: si guarda subito.
            self.look_at = now;
        }
    }

    /// Comincia ad aprire una cartella. Quella di prima resta a schermo finché l'altra non è pronta.
    fn open(&mut self, trail: Vec<Level>, then: Option<String>, now: u64) {
        let path = trail.last().map(|l| l.path.clone()).unwrap_or_default();
        let task: Task<_> = if path.is_empty() {
            let entry = |i| Entry { name: self.volume_name(i), size: 0, changed: When(0), folder: true, hidden: false };
            let list = (0..self.volumes.len()).map(entry).collect();
            Box::pin(async { Ok(list) })
        } else {
            Box::pin(async move { files::list(&path).await })
        };
        self.opening = Some(Opening { trail, task: Some(task), since: now, then });
    }

    /// Rilegge la cartella che si vede, dopo averla cambiata.
    fn refresh(&mut self, then: Option<String>, now: u64) {
        let mut trail = self.trail.clone();
        if let Some(last) = trail.last_mut() {
            last.place = self.face.place();
        }
        self.open(trail, then, now);
    }

    /// Una cartella è pronta: prima le cartelle e poi i file, in ordine di nome.
    fn arrive(&mut self, trail: Vec<Level>, mut list: Vec<Entry>, then: Option<String>) {
        let was = volume(self.here());
        self.trail = trail;
        let inside = !self.here().is_empty();
        let all = list.len();
        if inside {
            // Nascosti anche per chi viene da Mac e Linux, dove basta un punto davanti.
            list.retain(|e| !e.hidden && !e.name.starts_with('.'));
            list.sort_by_cached_key(|e| (!e.folder, names::key(&e.name)));
        }
        let hidden = all - list.len();
        let rows: Vec<Row> = list.into_iter().map(|e| Row::new(e, !inside)).collect();
        let place = self.trail.last().map_or(0, |l| l.place);
        let writable = self.writable(self.here());
        self.face.show(self.trail.iter().map(|l| l.name.clone()).collect(), rows, hidden, place, (inside, writable));
        self.preview = None;
        if volume(self.here()) != was {
            self.face.set_free(None);
            self.count_free();
        }
        self.show_carried();
        if let Some(i) = then.and_then(|name| self.face.rows().iter().position(|r| r.entry.name == name)) {
            self.choose(i);
            self.face.reveal();
        }
    }

    fn count_free(&mut self) {
        let n = volume(self.here());
        self.free = (n > 0).then(|| Box::pin(files::free(n)) as Task<_>);
    }

    /// Sceglie una riga, e ne prepara l'anteprima.
    fn choose(&mut self, i: usize) {
        self.face.choose(Some(i));
        self.preview = self.face.chosen().filter(|r| !r.entry.folder).map(|r| {
            let path = join(self.here(), &r.entry.name);
            Box::pin(preview::look(path, ROOM)) as Task<_>
        });
        let file = self.face.chosen().filter(|r| !r.entry.folder).map(|r| join(self.here(), &r.entry.name));
        self.face.set_program(file.and_then(|f| files::opener(&f)).as_deref());
    }

    /// Ciò che si sta portando, e se qui si può posare.
    fn show_carried(&mut self) {
        let Some((item, moving)) = &self.carried else { return self.face.set_carried(None) };
        let here = self.here();
        // Non nella cartella da cui si sposta, non dentro sé stessa, e non tra i volumi.
        let fits = self.writable(here) && !(*moving && item.parent() == here) && !(item.folder && item.holds(here));
        self.face.set_carried(Some((item.name(), *moving, fits)));
    }

    fn start(&mut self, what: Word, choose: bool, work: impl FnOnce(Rc<Progress>) -> Task<Result<String, Halt>>) {
        let progress = Rc::<Progress>::default();
        self.job = Some(Job { task: Some(work(progress.clone())), progress, choose });
        // Il nome nuovo si prova restando sulla tastiera: ci vuole un attimo, e se non va si corregge lì.
        if what != Word::NewName {
            self.face.set_mode(Mode::Work(what));
        }
    }

    fn finish(&mut self, end: Result<String, Halt>, choose: bool, now: u64) {
        sound::cue(match (&end, self.face.mode()) {
            (Ok(_), Mode::Work(Word::Erasing)) => sound::Cue::Trash,
            (Ok(_), _) => sound::Cue::Saved,
            (Err(Halt::Stopped), _) => sound::Cue::Stop,
            (Err(Halt::Error(_)), _) => sound::Cue::Error,
        });
        match end {
            Err(Halt::Error(e @ (Error::Exists | Error::Name))) if self.face.mode() == Mode::Rename => return self.face.set_wrong(explain(e)),
            Err(Halt::Error(e)) => self.fail(e, now),
            Ok(_) | Err(Halt::Stopped) => self.face.set_mode(Mode::Look),
        }
        let made = end.ok().filter(|_| choose).and_then(|path| path.rsplit('/').next().map(String::from));
        self.refresh(made, now);
        self.count_free();
    }

    /// Fa ciò che ha scelto l'utente. `false`: si esce.
    fn act(&mut self, act: Act, now: u64) -> bool {
        // Finché si lavora si può solo fermare.
        if self.job.is_some() && act != Act::Stop {
            return true;
        }
        match act {
            Act::Back if self.trail.len() > 1 => return self.act(Act::Level(self.trail.len() - 2), now),
            Act::Back if self.carried.is_some() => return self.act(Act::Drop, now),
            Act::Back => return false,
            Act::Level(i) => {
                self.face.set_mode(Mode::Look);
                if i + 1 < self.trail.len() {
                    self.open(self.trail[..=i].to_vec(), None, now);
                } else if self.carried.is_none() {
                    // Toccare la cartella in cui si è toglie la scelta: si rivede che cosa contiene.
                    self.preview = None;
                    self.face.choose(None);
                }
            }
            Act::Open(i) => {
                self.face.set_mode(Mode::Look);
                let Some(entry) = self.face.rows().get(i).map(|r| r.entry.clone()) else { return true };
                if !entry.folder {
                    self.choose(i);
                    return true;
                }
                let mut trail = self.trail.clone();
                if let Some(last) = trail.last_mut() {
                    last.place = self.face.place();
                }
                let level = match self.here() {
                    "" => self.root(i),
                    here => Level { path: join(here, &entry.name), name: entry.name, place: 0 },
                };
                trail.push(level);
                self.open(trail, None, now);
            }
            Act::Launch => {
                let Some(row) = self.face.chosen() else { return true };
                let place = Place { folder: self.here().into(), name: row.entry.name.clone(), scroll: self.face.place() };
                let e = files::hand(&join(&place.folder, &place.name), place.write().as_bytes());
                self.fail(e, now);
            }
            Act::Take { moving } => {
                let item = self.chosen();
                self.carried = item.map(|item| (item, moving));
                self.face.set_mode(Mode::Look);
                self.show_carried();
            }
            Act::Drop => {
                self.carried = None;
                self.show_carried();
            }
            Act::Put => {
                let here = String::from(self.here());
                if let Some((item, moving)) = take(&mut self.carried) {
                    self.show_carried();
                    match moving {
                        true => self.start(Word::Moving, true, |p| Box::pin(work::carry(item, here, p))),
                        false => self.start(Word::Copying, true, |p| Box::pin(work::copy(item, here, p))),
                    }
                }
            }
            Act::Rename(name) => {
                if let Some(item) = self.chosen() {
                    self.start(Word::NewName, true, |_| Box::pin(work::rename(item, name)));
                }
            }
            Act::Erase => {
                if let Some(item) = self.chosen() {
                    self.preview = None;
                    self.start(Word::Erasing, false, |p| Box::pin(work::erase(item, p)));
                }
            }
            Act::Stop => self.job.iter().for_each(|j| j.progress.stop()),
        }
        true
    }

    fn chosen(&self) -> Option<Item> {
        self.face.chosen().map(|r| Item::new(self.here(), &r.entry))
    }
}

/// Solo la schermata: la disegnano due fili insieme, e i lavori non si possono spartire.
struct View<'a>(&'a Face);

impl rusty_sdk::Picture for View<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        self.0.paint(&mut Painter::new(rows, width, y as i32, &DARK));
    }
}

pub fn main(mut app: App) {
    let mut files = Files::new(Lang::from_code(app.language));
    files.resume = Place::read(app.state);
    let (mut pointer, mut buffers) = (Pointer::new(), Buffers::<{ rusty_sdk::abi::FRAMES }>::new());
    // Il dito che ha aperto l'app non tocca niente di ciò che c'è dentro.
    pointer.ignore(&input().0);
    loop {
        let t = now();
        for g in pointer.update(&input().0, files.face.typing()).into_iter().flatten() {
            if let Some(act) = files.face.touch(g, t)
                && !files.act(act, t)
            {
                return;
            }
        }
        if let Some(i) = files.face.tick(t) {
            // Intanto si prepara anche l'anteprima, per quando si chiude la scelta.
            files.choose(i);
            files.face.set_mode(Mode::Choose);
        }
        let next = files.work(t).min(files.face.next(t));
        let bands = buffers.plan(files.face.take_dirty(), app.screen.back_index());
        if !bands.is_empty() {
            app.screen.draw(&View(&files.face), bands.iter());
            app.screen.show();
        } else {
            wait_until(next);
        }
    }
}
