//! Le impostazioni e la cassaforte sulla microSD, cifrate: `rusty-thing/memoria.bin` (ADR 0023).
//!
//! La memoria è una, [`ROOM`], e se la passano in due: il task che salva la riempie e la cifra, quello della microSD la
//! scrive. Si scrive sul posto, sui blocchi del file, senza passare dal volume: così si salva anche mentre un'app ha i suoi
//! file aperti.

use core::{
    cell::Cell,
    sync::atomic::{AtomicU8, Ordering::*},
};
use critical_section::Mutex;
use log::{info, warn};
use rusty_bsp::{dice, settings::Region};
use rusty_fs::{Desk, Disk, DiskMut, Fault, Part, Stamp, Time, Volume, parts};
use rusty_rt as rt;
use rusty_sd::Sd;
use rusty_settings::sealed::{self, BLOCK, FILE, SLOT};

const FOLDER: &str = "rusty-thing";
const NAME: &str = "memoria.bin";

/// A righe di cache intere, per il DMA della microSD. La tocca uno solo per volta: chi ha portato `TURN` nello stato che gliela dà.
#[esp_hal::ram(unstable(psram, zeroed))]
static mut ROOM: [[u8; BLOCK]; SLOT / BLOCK + 1] = [[0; BLOCK]; SLOT / BLOCK + 1];

/// # Safety
/// Solo per chi ha il turno, e finché ce l'ha.
#[allow(clippy::mut_from_ref)]
unsafe fn room() -> &'static mut [u8; SLOT] {
    // SAFETY: chi chiama ha il turno: nessun altro prestito è vivo. C'è un blocco in più per allineare a 128.
    let all = unsafe { (*(&raw mut ROOM)).as_flattened_mut() };
    let skip = all.as_ptr().align_offset(128);
    (&mut all[skip..][..SLOT]).try_into().expect("ci sta")
}

/// Di chi è [`ROOM`].
static TURN: AtomicU8 = AtomicU8::new(READING);
/// Della microSD, che sta cercando ciò che era salvato.
const READING: u8 = 0;
/// Dell'avvio: dentro ci sono le impostazioni.
const FOUND: u8 = 1;
/// Di chi salva, se vuole.
const FREE: u8 = 2;
const FILLING: u8 = 3;
/// Della microSD, appena può.
const FULL: u8 = 4;
const WRITING: u8 = 5;
/// Di nessuno: non si sa che cosa c'era salvato, e scriverci sopra lo perderebbe.
const CLOSED: u8 = 6;

/// Il primo blocco del file, o zero se non si sa.
static PLACE: Long = Long::new();
/// L'ultimo numero usato: cresce e basta.
static NUMBER: Long = Long::new();
/// Il numero della copia buona che c'è già sulla microSD: su quella non si scrive mai.
static SAFE: Long = Long::new();
/// Dopo un errore non si riprova prima di allora.
static LATER: Long = Long::new();
const PAUSE: u64 = 5_000_000;

/// Il P4 non ha atomici da 64 bit.
struct Long(Mutex<Cell<u64>>);

impl Long {
    const fn new() -> Self {
        Self(Mutex::new(Cell::new(0)))
    }
    fn get(&self) -> u64 {
        critical_section::with(|cs| self.0.borrow(cs).get())
    }
    fn set(&self, v: u64) {
        critical_section::with(|cs| self.0.borrow(cs).set(v));
    }
}

fn turn(from: u8, to: u8) -> bool {
    TURN.compare_exchange(from, to, AcqRel, Acquire).is_ok()
}

/// La chiave: il numero unico che Espressif mette in ogni chip (eFuse `OPTIONAL_UNIQUE_ID`, 128 bit a caso) e il MAC. La
/// microSD da sola non si legge; chi ha anche il tablet sì, come prima con la flash.
fn key() -> sealed::Key {
    use esp_hal::efuse::{OPTIONAL_UNIQUE_ID, base_mac_address, read_field_le};
    let mut key = *b"rusty-thing memoria, prima forma";
    key[..16].copy_from_slice(&read_field_le::<[u8; 16]>(OPTIONAL_UNIQUE_ID));
    key[16..22].copy_from_slice(base_mac_address().as_bytes());
    key
}

/// All'avvio, dal task della microSD appena la scheda risponde.
pub fn recall(card: &mut Sd, desk: &mut Desk) {
    // Senza il numero del chip la chiave si indovinerebbe: meglio non salvare niente.
    if esp_hal::efuse::read_field_le::<[u8; 16]>(esp_hal::efuse::OPTIONAL_UNIQUE_ID) == [0; 16] {
        warn!("impostazioni: il chip non ha un numero suo, non si salva");
        TURN.store(CLOSED, Release);
        return;
    }
    let t = rt::now();
    // SAFETY: `TURN` nasce in `READING`, e lo lascia solo chi chiude qui sotto.
    let room = unsafe { room() };
    let next = match find(card, desk, Some(room)).and_then(|at| Ok((at, newest(card, at, room)?))) {
        Ok((_, Some(n))) => {
            SAFE.set(n);
            info!("impostazioni: ritrovate sulla microSD in {} us", rt::now() - t);
            FOUND
        }
        Ok((_, None)) => {
            info!("impostazioni: sulla microSD non ce n'erano, {} us", rt::now() - t);
            FREE
        }
        Err(e) => {
            warn!("impostazioni: la microSD non le dà, {e:?}; per questa volta non si salva");
            CLOSED
        }
    };
    if !turn(READING, next) {
        warn!("impostazioni: arrivate tardi, per questa volta non si salva");
    }
}

/// Dov'è il file. Va richiamata per ogni scheda riconosciuta: potrebbe essere un'altra.
pub fn locate(card: &mut Sd, desk: &mut Desk) {
    if TURN.load(Acquire) != CLOSED && find(card, desk, None).is_err() {
        PLACE.set(0);
    }
}

/// Il primo blocco del file. Con un posto dove prepararlo, se manca lo crea: solo dove c'è la cartella del sistema.
fn find(card: &mut Sd, desk: &mut Desk, mut make: Option<&mut [u8; SLOT]>) -> Result<u64, Fault<rusty_sd::Fault>> {
    let mut last = Fault::NotFound;
    for &part in parts(card)?.iter() {
        match find_in(card, part, desk, make.as_deref_mut()) {
            Ok(at) => {
                PLACE.set(at);
                return Ok(at);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn find_in(card: &mut Sd, part: Part, desk: &mut Desk, mut make: Option<&mut [u8; SLOT]>) -> Result<u64, Fault<rusty_sd::Fault>> {
    let mut volume = Volume::open(card, part, desk)?;
    let root = volume.root();
    let folder = volume.find(root, FOLDER)?.dir().ok_or(Fault::NotFound)?;
    for again in [false, true] {
        if let Ok(entry) = volume.find(folder, NAME)
            && let Some(mut file) = entry.file()
            && file.size() == FILE as u64
            && let Some(at) = volume.straight(&mut file)?
        {
            return Ok(at);
        }
        if again {
            break;
        }
        let Some(room) = make.as_deref_mut() else { break };
        // Di zeri, con le due teste: da qui in poi si scrive solo sul posto.
        let now = Stamp { time: Time { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 }, zone: None };
        let mut draft = volume.draft(FILE as u64)?;
        room.fill(0);
        sealed::empty(room);
        for _ in 0..2 {
            volume.push(&mut draft, room)?;
        }
        volume.save(draft, &folder, NAME, now)?;
        volume.sync()?;
    }
    Err(Fault::NotFound)
}

/// I numeri delle due copie. `None`: lì non ci sono le nostre.
fn numbers(card: &mut Sd, at: u64) -> Result<Option<[u64; 2]>, rusty_sd::Fault> {
    let mut found = [0; 2];
    for (i, n) in found.iter_mut().enumerate() {
        let mut head = [0; BLOCK];
        card.read(at + (i * SLOT / BLOCK) as u64, &mut head)?;
        match sealed::number(&head) {
            Some(it) => *n = it,
            None => return Ok(None),
        }
    }
    Ok(Some(found))
}

/// Mette in `room` la copia più recente che sia integra, e ne dice il numero. In [`NUMBER`] resta il più alto dei due.
fn newest(card: &mut Sd, at: u64, room: &mut [u8; SLOT]) -> Result<Option<u64>, Fault<rusty_sd::Fault>> {
    let Some(n) = numbers(card, at).map_err(Fault::Disk)? else { return Err(Fault::Broken) };
    NUMBER.set(n[0].max(n[1]));
    let first = (n[1] > n[0]) as usize;
    for i in [first, 1 - first] {
        if n[i] == 0 {
            continue;
        }
        card.read(at + (i * SLOT / BLOCK) as u64, room).map_err(Fault::Disk)?;
        if let Some(number) = sealed::open(room, &key()) {
            return Ok(Some(number));
        }
        warn!("impostazioni: una copia non si apre");
    }
    Ok(None)
}

/// Aspetta un poco ciò che era salvato, e lo mette in una zona nuova. All'avvio, una volta.
pub fn region() -> Region {
    let deadline = rt::now() + 1_500_000;
    while TURN.load(Acquire) == READING && rt::now() < deadline {
        rt::sleep(2_000);
    }
    turn(READING, CLOSED);
    let mut region = Region::blank();
    if TURN.load(Acquire) == FOUND {
        // SAFETY: in `FOUND` è di chi chiama, che è uno.
        let room = unsafe { room() };
        region.bytes().copy_from_slice(&room[BLOCK..]);
        room.fill(0);
        TURN.store(FREE, Release);
    }
    region
}

/// Prende una copia della zona, cifrata, e la lascia alla microSD. `false`: sta scrivendo quella di prima, si riprova.
pub fn post(region: &mut Region) -> bool {
    if TURN.load(Acquire) == CLOSED {
        return true;
    }
    if !turn(FREE, FILLING) && !turn(FULL, FILLING) {
        return false;
    }
    // SAFETY: in `FILLING` è di chi ce l'ha portata, cioè di qui.
    let room = unsafe { room() };
    room[BLOCK..].copy_from_slice(region.bytes());
    let number = NUMBER.get() + 1;
    NUMBER.set(number);
    let mut nonce = [0; 24];
    dice::fill(&mut nonce);
    sealed::seal(room, &key(), number, nonce);
    TURN.store(FULL, Release);
    true
}

/// Il file c'è, quindi il sistema parte da questa scheda.
pub fn here() -> bool {
    PLACE.get() != 0
}

/// C'è qualcosa da scrivere, ed è il momento.
pub fn due() -> bool {
    TURN.load(Acquire) == FULL && rt::now() >= LATER.get()
}

/// C'è qualcosa che non è ancora al sicuro.
pub fn busy() -> bool {
    matches!(TURN.load(Acquire), FILLING | FULL | WRITING)
}

/// Scrive sulla copia che non serve più. Solo dal task della microSD, fra una richiesta e l'altra.
pub fn flush(card: &mut Sd) {
    if !due() || !turn(FULL, WRITING) {
        return;
    }
    let t = rt::now();
    let at = PLACE.get();
    // SAFETY: in `WRITING` è di qui.
    let room = unsafe { room() };
    let done = match (at != 0).then(|| numbers(card, at)) {
        // Si controlla ogni volta che lì ci siano le nostre copie: il file potrebbe essere stato spostato.
        Some(Ok(Some(n))) => {
            let safe = SAFE.get();
            let to = if n.contains(&safe) { (n[0] == safe) as usize } else { (n[0] > n[1]) as usize };
            card.write(at + (to * SLOT / BLOCK) as u64, room).is_ok()
        }
        _ => false,
    };
    if done {
        SAFE.set(sealed::number(room).unwrap_or(0));
        info!("impostazioni: sulla microSD in {} us", rt::now() - t);
        TURN.store(FREE, Release);
    } else {
        warn!("impostazioni: la microSD non le prende, si riprova");
        LATER.set(rt::now() + PAUSE);
        TURN.store(FULL, Release);
    }
}
