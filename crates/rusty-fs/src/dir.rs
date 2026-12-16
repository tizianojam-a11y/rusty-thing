//! Le cartelle: exFAT e FAT le scrivono in due modi diversi, qui diventano uguali.

use crate::{
    BLOCK, Disk, Fault, Format,
    boot::Layout,
    u16_at, u32_at, u64_at,
    volume::{File, Stream, Volume},
};
use core::fmt;

type Got<D, T> = Result<T, Fault<<D as Disk>::Error>>;

/// Un nome, come sta sulla scheda: UTF-16, al massimo 255 unità.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Name {
    pub(crate) units: [u16; 255],
    pub(crate) len: u8,
}

impl Name {
    pub const EMPTY: Self = Self { units: [0; 255], len: 0 };

    pub fn chars(&self) -> impl Iterator<Item = char> + Clone + '_ {
        char::decode_utf16(self.units[..self.len as usize].iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Lo stesso nome, senza badare alle maiuscole.
    pub fn is(&self, other: &str) -> bool {
        let up = |c: char| {
            let mut big = c.to_uppercase();
            // Come fanno i file system: una lettera resta una lettera, e "ß" non diventa "SS".
            match (big.next(), big.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        };
        self.chars().map(up).eq(other.chars().map(up))
    }

    fn push(&mut self, unit: u16) -> bool {
        let room = (self.len as usize) < self.units.len();
        if room {
            self.units[self.len as usize] = unit;
            self.len += 1;
        }
        room
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.chars().try_for_each(|c| fmt::Write::write_char(f, c))
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "\"{self}\"")
    }
}

/// Data e ora del posto in cui il file è stato scritto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Time {
    /// I 32 bit che exFAT ha preso da FAT.
    pub fn unpack(v: u32) -> Self {
        let part = |at: u32, bits: u32| (v >> at & ((1 << bits) - 1)) as u8;
        Self { year: 1980 + part(25, 7) as u16, month: part(21, 4), day: part(16, 5), hour: part(11, 5), minute: part(5, 6), second: part(0, 5) * 2 }
    }

    /// Il contrario. Prima del 1980 e dopo il 2107 non si può scrivere: si usa l'estremo.
    pub fn pack(&self) -> u32 {
        let part = |v: u8, low: u8, high: u8, at: u32| (v.clamp(low, high) as u32) << at;
        let year = self.year.clamp(1980, 2107) as u32 - 1980;
        year << 25 | part(self.month, 1, 12, 21) | part(self.day, 1, 31, 16) | part(self.hour, 0, 23, 11) | part(self.minute, 0, 59, 5) | part(self.second / 2, 0, 29, 0)
    }
}

/// Un file o una cartella.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub name: Name,
    pub changed: Time,
    /// Nascosto, o del sistema.
    pub hidden: bool,
    folder: bool,
    file: File,
    spot: Option<Spot>,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.folder
    }

    pub fn size(&self) -> u64 {
        if self.folder { 0 } else { self.file.size() }
    }

    pub fn file(&self) -> Option<File> {
        (!self.folder).then_some(self.file)
    }

    /// Il primo cluster: due cartelle sono la stessa quando è lo stesso.
    pub(crate) fn first(&self) -> u32 {
        self.file.stream.first
    }

    pub fn dir(&self) -> Option<Dir> {
        self.folder.then_some(Dir { stream: self.file.stream, at: 0, broken: 0, spot: self.spot })
    }
}

/// Una cartella che si sta leggendo.
#[derive(Clone, Copy, Debug)]
pub struct Dir {
    pub(crate) stream: Stream,
    at: u64,
    broken: u32,
    /// Dov'è scritta la cartella stessa: serve se cresce. `None` per la principale, che non è scritta da nessuna parte.
    pub(crate) spot: Option<Spot>,
}

/// Righe in un blocco.
const ROWS: usize = BLOCK / 32;
/// Le righe di un file: la testa, dov'è, e fino a 17 pezzi di nome.
pub(crate) const SET: usize = 19;

/// Dove sta sulla scheda un gruppo di righe: al massimo tre blocchi, non per forza vicini.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    pub blocks: [u64; 3],
    /// Quale riga del primo blocco.
    pub row: u8,
    pub rows: u8,
}

impl Spot {
    /// Il blocco e il byte della riga `i`.
    pub fn of(&self, i: usize) -> (u64, usize) {
        let i = self.row as usize + i;
        (self.blocks[(i / ROWS).min(2)], i % ROWS * 32)
    }
}

impl Dir {
    pub(crate) fn root(map: &Layout) -> Self {
        let size = if map.format == Format::ExFat { EXFAT_MOST } else { FAT_MOST };
        let mut stream = Stream::new(map.root, false, size);
        stream.fixed = map.fixed_root;
        Self { stream, at: 0, broken: 0, spot: None }
    }

    /// Le voci saltate finora perché non tornavano: chi mostra la cartella lo deve dire.
    pub fn broken(&self) -> u32 {
        self.broken
    }
}

/// Le cartelle più grandi ammesse. Sono anche ciò che ferma un giro in tondo su una scheda rovinata.
pub(crate) const EXFAT_MOST: u64 = 256 << 20;
const FAT_MOST: u64 = 65_536 * 32;

pub(crate) const FOLDER: u16 = 1 << 4;
const HIDDEN: u16 = 1 << 1 | 1 << 2;

pub(crate) fn next<D: Disk>(v: &mut Volume<'_, D>, dir: &mut Dir) -> Got<D, Option<Entry>> {
    if v.map.format == Format::ExFat { next_exfat(v, dir) } else { next_fat(v, dir) }
}

/// La riga seguente, e il blocco in cui sta.
fn step<D: Disk>(v: &mut Volume<'_, D>, dir: &mut Dir) -> Got<D, Option<(u64, [u8; 32])>> {
    let raw = v.raw(&mut dir.stream, dir.at)?;
    dir.at += 32;
    // Zero vuol dire che da qui in poi non c'è mai stato niente.
    Ok(raw.filter(|(_, r)| r[0] != 0))
}

fn next_exfat<D: Disk>(v: &mut Volume<'_, D>, dir: &mut Dir) -> Got<D, Option<Entry>> {
    while let Some((block, head)) = step(v, dir)? {
        if head[0] != 0x85 {
            continue;
        }
        let back = dir.at;
        let spot = Spot { blocks: [block; 3], row: ((back / 32 - 1) % ROWS as u64) as u8, rows: head[1].saturating_add(1) };
        match whole(v, dir, &head, spot)? {
            Some(entry) => return Ok(Some(entry)),
            None => {
                // Si riprende subito dopo: la voce seguente può essere sana.
                dir.at = back;
                dir.broken += 1;
            }
        }
    }
    dir.at = u64::MAX - 32;
    Ok(None)
}

/// Un gruppo di voci exFAT che parlano dello stesso file. `None` se qualcosa non torna.
fn whole<D: Disk>(v: &mut Volume<'_, D>, dir: &mut Dir, head: &[u8; 32], mut spot: Spot) -> Got<D, Option<Entry>> {
    let more = head[1];
    if !(2..=18).contains(&more) {
        return Ok(None);
    }
    // La somma non conta sé stessa.
    let mut sum = add(add(0, &head[..2]), &head[4..]);
    let (mut name, mut length, mut stream, mut valid) = (Name::EMPTY, 0, None, 0);
    for i in 0..more {
        let Some((block, r)) = step(v, dir)? else { return Ok(None) };
        spot.blocks[(spot.row as usize + 1 + i as usize) / ROWS..].fill(block);
        sum = add(sum, &r);
        match (i, r[0]) {
            (0, 0xC0) => {
                length = r[3] as usize;
                valid = u64_at(&r, 8);
                stream = Some(Stream::new(u32_at(&r, 20), r[1] & 2 != 0, u64_at(&r, 24)));
            }
            (1.., 0xC1) => {
                for j in 0..15 {
                    if (name.len as usize) < length {
                        name.push(u16_at(&r, 2 + j * 2));
                    }
                }
            }
            // Aggiunte di altri sistemi: si possono ignorare. Le altre no.
            (1.., 0xE0..) => {}
            _ => return Ok(None),
        }
    }
    let attributes = u16_at(head, 4);
    let folder = attributes & FOLDER != 0;
    let Some(stream) = stream.filter(|s| fits(v, s)) else { return Ok(None) };
    if sum != u16_at(head, 2) || length == 0 || name.len as usize != length || valid > stream.size || folder && stream.size > EXFAT_MOST {
        return Ok(None);
    }
    let changed = Time::unpack(u32_at(head, 12));
    Ok(Some(Entry { name, changed, hidden: attributes & HIDDEN != 0, folder, file: File { stream, valid }, spot: Some(spot) }))
}

/// La somma di controllo di exFAT, un pezzo alla volta.
pub(crate) fn add(sum: u16, bytes: &[u8]) -> u16 {
    bytes.iter().fold(sum, |s, &b| s.rotate_right(1).wrapping_add(b as u16))
}

/// Se ciò che una voce dice di occupare può esistere.
fn fits<D: Disk>(v: &Volume<'_, D>, s: &Stream) -> bool {
    if s.size == 0 {
        return true;
    }
    let clusters = s.size.div_ceil(v.cluster());
    let last = s.first as u64 + if s.solid { clusters } else { 1 };
    v.holds(s.first) && clusters <= v.map.clusters as u64 && last <= v.map.clusters as u64 + 2
}

fn next_fat<D: Disk>(v: &mut Volume<'_, D>, dir: &mut Dir) -> Got<D, Option<Entry>> {
    // Il nome lungo arriva prima, a pezzi da 13 e dall'ultimo al primo.
    let mut long = Long::NONE;
    while let Some((_, r)) = step(v, dir)? {
        let attributes = r[11] as u16;
        if r[0] == 0xE5 {
            long = Long::NONE;
        } else if attributes & 0x3F == 0x0F {
            long.take(&r);
        } else if attributes & 8 != 0 || r[0] == b'.' {
            // L'etichetta del volume, e le voci "." e "..".
            long = Long::NONE;
        } else {
            let folder = attributes & FOLDER != 0;
            let high = if v.map.format == Format::Fat32 { u16_at(&r, 20) as u32 } else { 0 };
            let size = if folder { FAT_MOST } else { u32_at(&r, 28) as u64 };
            let stream = Stream::new(high << 16 | u16_at(&r, 26) as u32, false, size);
            let good = if folder { v.holds(stream.first) } else { fits(v, &stream) };
            if !good {
                dir.broken += 1;
                long = Long::NONE;
                continue;
            }
            let name = long.finish(&r).unwrap_or_else(|| short(&r));
            let changed = Time::unpack(u32_at(&r, 22));
            return Ok(Some(Entry { name, changed, hidden: attributes & HIDDEN != 0, folder, file: File { stream, valid: size }, spot: None }));
        }
    }
    dir.at = u64::MAX - 32;
    Ok(None)
}

struct Long {
    name: Name,
    /// Il pezzo che manca ancora, contando all'indietro; a zero è completo.
    left: u8,
    sum: u8,
}

impl Long {
    const NONE: Self = Self { name: Name::EMPTY, left: u8::MAX, sum: 0 };

    fn take(&mut self, r: &[u8; 32]) {
        let order = r[0] & 0x3F;
        if r[0] & 0x40 != 0 && (1..=20).contains(&order) {
            *self = Self { name: Name::EMPTY, left: order, sum: r[13] };
        }
        if order == 0 || order != self.left || r[13] != self.sum {
            *self = Self::NONE;
            return;
        }
        self.left -= 1;
        for (i, at) in (1..11).step_by(2).chain((14..26).step_by(2)).chain((28..32).step_by(2)).enumerate() {
            let unit = u16_at(r, at);
            if unit == 0 {
                break;
            }
            // Il ventesimo pezzo arriva a 260: oltre 255 un nome non è valido.
            let i = self.left as usize * 13 + i;
            if i >= 255 {
                *self = Self::NONE;
                return;
            }
            self.name.units[i] = unit;
            self.name.len = self.name.len.max(i as u8 + 1);
        }
    }

    /// Il nome, se è completo ed è proprio di questa voce: i sistemi vecchi spostano la corta e basta.
    fn finish(&self, r: &[u8; 32]) -> Option<Name> {
        let sum = r[..11].iter().fold(0u8, |s, &b| s.rotate_right(1).wrapping_add(b));
        (self.left == 0 && sum == self.sum && !self.name.is_empty()).then_some(self.name)
    }
}

/// Il nome di otto lettere più tre.
fn short(r: &[u8; 32]) -> Name {
    let mut name = Name::EMPTY;
    let mut part = |bytes: &[u8], low: bool, dot: bool| {
        let bytes = bytes.trim_ascii_end();
        if dot && !bytes.is_empty() {
            name.push(b'.' as u16);
        }
        for &b in bytes {
            // Oltre l'ASCII dipende dalla lingua del PC che l'ha scritto, e non sta scritto quale.
            let c = if b.is_ascii() { b as u16 } else { b'_' as u16 };
            name.push(if low { (c as u8).to_ascii_lowercase() as u16 } else { c });
        }
    };
    part(&r[..8], r[12] & 8 != 0, false);
    part(&r[8..11], r[12] & 16 != 0, true);
    name
}

/// Ciò che la cartella principale dice del volume: l'etichetta, che va sulla scrivania, e su exFAT le tabelle dei
/// cluster occupati e delle maiuscole.
pub(crate) fn about<D: Disk>(v: &mut Volume<'_, D>) -> Got<D, (Option<Stream>, Option<Stream>)> {
    let mut dir = v.root();
    let (mut bitmap, mut upcase) = (None, None);
    let exfat = v.map.format == Format::ExFat;
    while let Some((_, r)) = step(v, &mut dir)? {
        match (exfat, r[0]) {
            (true, 0x83) => {
                for i in 0..r[1].min(11) as usize {
                    v.desk.label.push(u16_at(&r, 2 + i * 2));
                }
            }
            (true, 0x81) if bitmap.is_none() => {
                let s = Stream::new(u32_at(&r, 20), false, u64_at(&r, 24));
                if !fits(v, &s) || s.size < (v.map.clusters as u64).div_ceil(8) {
                    return Err(Fault::Broken);
                }
                bitmap = Some(s);
            }
            (true, 0x82) if upcase.is_none() => {
                let s = Stream::new(u32_at(&r, 20), false, u64_at(&r, 24));
                upcase = Some(s).filter(|s| fits(v, s) && (1..=0x2_0000).contains(&s.size));
            }
            // L'etichetta: otto più tre, ma senza punto.
            (false, 0xE5) => {}
            (false, _) if r[11] & 0x3F == 8 => {
                for &b in r[..11].trim_ascii_end() {
                    v.desk.label.push(if b.is_ascii() { b as u16 } else { b'_' as u16 });
                }
            }
            _ => {}
        }
        // Su exFAT stanno prima dei file: non serve leggere una cartella da migliaia di voci.
        if bitmap.is_some() && !v.desk.label.is_empty() && upcase.is_some() || exfat && r[0] == 0x85 && bitmap.is_some() {
            break;
        }
    }
    Ok((bitmap, upcase))
}
