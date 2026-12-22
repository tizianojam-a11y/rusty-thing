//! Le cadute sulla microSD, in `rusty-thing/cadute.txt`: lontano dal PC il log si perde, e con lui il perché di un
//! riavvio. Il motivo resta nella memoria che sopravvive al riavvio (`rusty_bsp::fate`) solo fino all'avvio dopo; qui si
//! scrive una riga per caduta, o per un riavvio che nessuno ha chiesto, e a ogni avvio il log racconta le ultime. Si tengono al più [`MOST`] byte.

use core::fmt::Write;
use log::{info, warn};
use rusty_bsp::fate;
use rusty_fs::{Desk, Fault, Stamp, Time, Volume, parts};
use rusty_sd::Sd;

const FOLDER: &str = "rusty-thing";
const NAME: &str = "cadute.txt";
const MOST: u64 = 64 << 10;
/// Quanta coda si legge per il log: le ultime righe.
const TAIL: usize = 1024;

/// All'avvio, dal task della microSD. `room` è memoria sua, per scrivere e leggere. Fuori riga, come la copia dei programmi:
/// la pila del task è di 16 KB, e dentro `storage::run` resterebbe occupata per sempre (la prima prova l'ha finita).
#[inline(never)]
pub fn note(card: &mut Sd, desk: &mut Desk, room: &mut [u8]) {
    let Ok(all) = parts(&mut *card) else { return };
    for &part in all.iter() {
        match note_in(card, part, desk, room) {
            Err(Fault::NotFound) => continue,
            Err(e) => warn!("cadute: la microSD non le prende, {e:?}"),
            Ok(()) => {}
        }
        return;
    }
}

#[inline(never)]
fn note_in(card: &mut Sd, part: rusty_fs::Part, desk: &mut Desk, room: &mut [u8]) -> Result<(), Fault<rusty_sd::Fault>> {
    let mut volume = Volume::open(card, part, desk)?;
    let root = volume.root();
    let folder = volume.find(root, FOLDER)?.dir().ok_or(Fault::NotFound)?;
    let size = |v: &mut Volume<_>| v.find(folder.clone(), NAME).ok().and_then(|e| e.file()).map_or(0, |f| f.size());
    if let Some(line) = line(room) {
        if size(&mut volume) + line.len() as u64 > MOST {
            warn!("cadute: il file è pieno, questa non si scrive");
        } else {
            let now = Stamp { time: Time { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 }, zone: None };
            volume.append(&folder, NAME, line, now)?;
            volume.sync()?;
            info!("cadute: scritta sulla microSD");
        }
    }
    let Some(mut file) = volume.find(folder, NAME).ok().and_then(|e| e.file()) else { return Ok(()) };
    let n = (file.size() as usize).min(TAIL).min(room.len());
    let at = file.size() - n as u64;
    let got = volume.read(&mut file, at, &mut room[..n])?;
    let text = core::str::from_utf8(&room[..got]).unwrap_or_else(|e| core::str::from_utf8(&room[..e.valid_up_to()]).unwrap_or(""));
    // La prima riga può essere tagliata: si salta, se non è l'inizio del file.
    let mut last: [&str; 3] = [""; 3];
    let mut total = 0;
    for l in text.lines().skip(usize::from(at > 0)) {
        last[total % 3] = l;
        total += 1;
    }
    for i in total.saturating_sub(3)..total {
        info!("cadute sulla microSD, {} di {total} in coda: {}", i + 1, last[i % 3]);
    }
    Ok(())
}

/// La riga da scrivere in `room`, se questo avvio ne merita una: dopo una caduta, o ripartita senza che lo volesse nessuno
/// (calo di tensione, watchdog). L'accensione e il riavvio dal PC (USB) no.
#[inline(never)]
fn line(room: &mut [u8]) -> Option<&[u8]> {
    use esp_hal::rtc_cntl::SocResetReason::*;
    let reason = esp_hal::system::reset_reason();
    let fell = fate::fell();
    if !fell && matches!(reason, None | Some(ChipPowerOn | CoreUsbUart | CoreUsbJtag)) {
        return None;
    }
    struct To<'a>(&'a mut [u8], usize);
    impl Write for To<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let n = s.len().min(self.0.len() - self.1);
            self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
            self.1 += n;
            Ok(())
        }
    }
    let room = &mut room[..512];
    let mut to = To(room, 0);
    let _ = if fell {
        write!(to, "versione {}, avvio per {reason:?}: {}", env!("CARGO_PKG_VERSION"), fate::Reason)
    } else {
        write!(to, "versione {}, ripartita senza caduta, avvio per {reason:?}", env!("CARGO_PKG_VERSION"))
    };
    let n = to.1.min(511);
    room[n] = b'\n';
    Some(&room[..=n])
}
