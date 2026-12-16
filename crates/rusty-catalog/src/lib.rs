//! Le app installate: ciò che c'è nella cartella `App` della microSD.
//!
//! Installare è copiare, anche dal PC:
//!
//! ```text
//! App/
//!   note.app/         un'app sola: va nel mondo SD
//!   ufficio.suite/    una suite: diventa un mondo
//!     fogli.app/
//! ```
//!
//! Di ogni app si leggono la scheda, l'icona e l'elenco dei file: il programma si legge solo quando si apre. Niente di ciò
//! che c'è scritto è fidato. Chi ha qualcosa che non va compare lo stesso, spento, e dice perché ([`Flaw`]): chi ha appena
//! copiato una cartella deve capire che cosa manca.

#![no_std]

mod arena;

pub use arena::Arena;
use rusty_bundle::{File, Flaw, ICON_BYTES, Item, Main, Manifest, Package, Suite, SuiteManifest};
use rusty_fs::{Dir, Disk, Entry, Fault, Volume};

/// La cartella, nella radice di un volume.
pub const FOLDER: &str = "App";
/// Suite, e app in ognuna: di più la schermata iniziale non ne tiene.
pub const MOST: usize = 12;
/// File di un'app che si elencano.
const FILES: usize = 12;
/// Una scheda più lunga non è una scheda.
const CARD: usize = 4096;

/// Di chi non ha un'icona che si legge.
static NO_ICON: [u8; ICON_BYTES] = [0; ICON_BYTES];

/// Ciò che si è trovato.
#[derive(Clone, Copy, Default)]
pub struct Catalog<'a> {
    pub suites: &'a [Item<'a>],
    /// Le app che non stanno in una suite.
    pub loose: &'a [Package<'a>],
}

impl Catalog<'_> {
    pub const EMPTY: Catalog<'static> = Catalog { suites: &[], loose: &[] };
}

/// Perché si è smesso.
#[derive(Debug)]
pub enum Halt<E> {
    Disk(E),
    /// La memoria non basta: troppe app.
    Full,
}

type Got<T, D> = Result<T, Halt<<D as Disk>::Error>>;

/// Toglie di mezzo gli errori che vengono dal contenuto: conta solo se la scheda risponde.
fn found<T, E>(r: Result<T, Fault<E>>) -> Result<Option<T>, Halt<E>> {
    match r {
        Ok(it) => Ok(Some(it)),
        Err(Fault::Disk(e)) => Err(Halt::Disk(e)),
        Err(_) => Ok(None),
    }
}

/// Cerca le app nel volume numero `n`, nella cartella `folder`, di solito [`FOLDER`]. `known`: gli `id` che ci sono già, e che non si possono prendere.
pub fn scan<'a, D: Disk>(v: &mut Volume<D>, n: u32, folder: &str, arena: &mut Arena<'a>, known: &dyn Fn(&str) -> bool) -> Got<Catalog<'a>, D> {
    let root = v.root();
    let Some(home) = found(v.find(root, folder))?.and_then(|e| e.dir()) else { return Ok(Catalog::EMPTY) };
    let place = arena.text(&[digit(n), "/", folder]).ok_or(Halt::Full)?;
    let mut seen = Seen { known, ids: [""; 2 * MOST], count: 0 };
    let loose = apps(v, home, place, arena, &mut seen)?;
    let none = Suite { folder: "", manifest: "", icon: &NO_ICON, files: &[], apps: &[] };
    let list = arena.list(MOST, Item::Suite(none)).ok_or(Halt::Full)?;
    let mut count = 0;
    let mut dir = home;
    while count < MOST
        && let Some(e) = found(v.next(&mut dir))?.flatten()
    {
        let Some(inside) = e.dir().filter(|_| ends(&e, ".suite")) else { continue };
        match suite(v, inside, &e, place, arena, &mut seen) {
            Ok(s) => list[count] = Item::Suite(s),
            // Troppe app: restano quelle già lette.
            Err(Halt::Full) => break,
            Err(e) => return Err(e),
        }
        count += 1;
    }
    let suites = &mut list[..count];
    suites.sort_unstable_by_key(|i| match i {
        Item::App(a) => a.folder,
        Item::Suite(s) => s.folder,
    });
    Ok(Catalog { suites, loose })
}

#[inline(never)]
fn suite<'a, D: Disk>(v: &mut Volume<D>, dir: Dir, e: &Entry, place: &str, arena: &mut Arena<'a>, seen: &mut Seen<'a, '_>) -> Got<Suite<'a>, D> {
    let folder = arena.chars(e.name.chars()).ok_or(Halt::Full)?;
    let place = arena.text(&[place, "/", folder]).ok_or(Halt::Full)?;
    let card = text(v, dir, "suite.toml", arena)?.filter(|c| SuiteManifest::parse(c).is_ok());
    let manifest = match card {
        Some(c) => c,
        None => arena.text(&["id = ", folder, "\nname = ", folder]).ok_or(Halt::Full)?,
    };
    let icon = icon(v, dir, arena)?.unwrap_or(&NO_ICON);
    let files = files(v, dir, arena)?;
    Ok(Suite { folder, manifest, icon, files, apps: apps(v, dir, place, arena, seen)? })
}

/// Gli `id` già visti: ognuno è di un'app sola.
struct Seen<'a, 'k> {
    known: &'k dyn Fn(&str) -> bool,
    ids: [&'a str; 2 * MOST],
    count: usize,
}

impl<'a> Seen<'a, '_> {
    /// `false` se c'era già. Oltre un certo numero non si controlla più: vince comunque la prima che si trova.
    fn fresh(&mut self, id: &'a str) -> bool {
        if (self.known)(id) || self.ids[..self.count].contains(&id) {
            return false;
        }
        if let Some(to) = self.ids.get_mut(self.count) {
            *to = id;
            self.count += 1;
        }
        true
    }
}

/// Le cartelle `.app` di `dir`, in ordine di nome.
#[inline(never)]
fn apps<'a, D: Disk>(v: &mut Volume<D>, dir: Dir, place: &'a str, arena: &mut Arena<'a>, seen: &mut Seen<'a, '_>) -> Got<&'a [Package<'a>], D> {
    let none = Package { folder: "", manifest: "", icon: &NO_ICON, files: &[], place: "", flaw: None };
    let list = arena.list(MOST, none).ok_or(Halt::Full)?;
    let mut count = 0;
    let mut dir = dir;
    while count < MOST
        && let Some(e) = found(v.next(&mut dir))?.flatten()
    {
        let Some(inside) = e.dir().filter(|_| ends(&e, ".app")) else { continue };
        let folder = arena.chars(e.name.chars()).ok_or(Halt::Full)?;
        let place = arena.text(&[place, "/", folder]).ok_or(Halt::Full)?;
        match app(v, inside, folder, place, arena, seen) {
            Ok(a) => list[count] = a,
            Err(Halt::Full) => break,
            Err(e) => return Err(e),
        }
        count += 1;
    }
    let apps = &mut list[..count];
    apps.sort_unstable_by_key(|p| p.folder);
    Ok(apps)
}

#[inline(never)]
fn app<'a, D: Disk>(v: &mut Volume<D>, dir: Dir, folder: &'a str, place: &'a str, arena: &mut Arena<'a>, seen: &mut Seen<'a, '_>) -> Got<Package<'a>, D> {
    let card = text(v, dir, "app.toml", arena)?;
    let files = files(v, dir, arena)?;
    let icon = icon(v, dir, arena)?.unwrap_or(&NO_ICON);
    let (manifest, flaw) = match card.map(|c| (c, Manifest::parse(c))) {
        None => (None, Some(Flaw::NoCard)),
        Some((_, Err(_))) => (None, Some(Flaw::Card)),
        Some((c, Ok(m))) => {
            let flaw = match m.main {
                // Le pagine del sistema sono del sistema.
                Main::System(_) => Some(Flaw::Card),
                Main::File(path) if found(v.find(dir, path))?.and_then(|e| e.file()).is_none_or(|f| f.size() == 0) => Some(Flaw::NoProgram),
                Main::File(_) if !seen.fresh(m.id) => Some(Flaw::Twin),
                Main::File(_) => None,
            };
            (Some(c), flaw)
        }
    };
    let manifest = match manifest {
        Some(c) => c,
        None => arena.text(&["id = ", folder, "\nname = ", folder, "\nversion = ?\nmain = -"]).ok_or(Halt::Full)?,
    };
    Ok(Package { folder, manifest, icon, files, place, flaw })
}

/// Un file di testo intero, se c'è ed è una scheda.
fn text<'a, D: Disk>(v: &mut Volume<D>, dir: Dir, name: &str, arena: &mut Arena<'a>) -> Got<Option<&'a str>, D> {
    let Some(bytes) = whole(v, dir, name, CARD, arena)? else { return Ok(None) };
    // Alcuni programmi di Windows mettono questa marca in testa ai testi.
    Ok(core::str::from_utf8(bytes).ok().map(|t| t.trim_start_matches('\u{FEFF}')))
}

fn icon<'a, D: Disk>(v: &mut Volume<D>, dir: Dir, arena: &mut Arena<'a>) -> Got<Option<&'a [u8; ICON_BYTES]>, D> {
    Ok(whole(v, dir, "icon.bin", ICON_BYTES, arena)?.and_then(|b| b.try_into().ok()))
}

fn whole<'a, D: Disk>(v: &mut Volume<D>, dir: Dir, name: &str, most: usize, arena: &mut Arena<'a>) -> Got<Option<&'a [u8]>, D> {
    let Some(mut file) = found(v.find(dir, name))?.and_then(|e| e.file()).filter(|f| f.size() <= most as u64) else { return Ok(None) };
    let to = arena.bytes(file.size() as usize).ok_or(Halt::Full)?;
    let n = found(v.read(&mut file, 0, to))?;
    Ok(if n == Some(to.len()) { Some(to) } else { None })
}

/// I file della cartella, e quelli di `bin`, `lib` e `res`.
#[inline(never)]
fn files<'a, D: Disk>(v: &mut Volume<D>, dir: Dir, arena: &mut Arena<'a>) -> Got<&'a [File<'a>], D> {
    let list = arena.list(FILES, File { path: "", bytes: 0 }).ok_or(Halt::Full)?;
    let mut count = 0;
    for part in ["", "bin", "lib", "res"] {
        let mut at = match part {
            "" => dir,
            _ => match found(v.find(dir, part))?.and_then(|e| e.dir()) {
                Some(d) => d,
                None => continue,
            },
        };
        while count < FILES
            && let Some(e) = found(v.next(&mut at))?.flatten()
        {
            if e.is_dir() || e.hidden {
                continue;
            }
            let name = arena.chars(e.name.chars()).ok_or(Halt::Full)?;
            let path = if part.is_empty() { name } else { arena.text(&[part, "/", name]).ok_or(Halt::Full)? };
            list[count] = File { path, bytes: e.size().min(u32::MAX as u64) as u32 };
            count += 1;
        }
    }
    Ok(&list[..count])
}

/// Il nome finisce così, e prima c'è qualcosa.
fn ends(e: &Entry, kind: &str) -> bool {
    let skip = e.name.chars().count().saturating_sub(kind.len());
    !e.hidden && skip > 0 && e.name.chars().next() != Some('.') && e.name.chars().skip(skip).map(|c| c.to_ascii_lowercase()).eq(kind.chars())
}

/// I volumi di una scheda sono al massimo nove.
fn digit(n: u32) -> &'static str {
    ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"][(n as usize).min(9)]
}
