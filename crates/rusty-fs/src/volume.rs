//! Un volume aperto: i cluster, i file, lo spazio.

use crate::{
    BLOCK, Disk, Fault, Format, Part,
    boot::{self, Layout},
    dir::{self, Dir, Entry, Name},
    format::seal,
    space::Pen,
    u16_at, u32_at,
};

/// Un blocco già letto. Senza, ogni voce di una cartella costerebbe una richiesta alla scheda.
pub(crate) struct Held {
    pub at: u64,
    pub data: [u8; BLOCK],
}

impl Held {
    const NONE: Self = Self { at: u64::MAX, data: [0; BLOCK] };

    pub fn load<D: Disk>(&mut self, disk: &mut D, at: u64) -> Result<&[u8; BLOCK], D::Error> {
        if self.at != at {
            // Se la lettura fallisce il contenuto non è più quello di prima.
            self.at = u64::MAX;
            disk.read(at, &mut self.data)?;
            self.at = at;
        }
        Ok(&self.data)
    }
}

/// La scrivania di un volume aperto: i blocchi che ha sotto mano. Sta fuori dal [`Volume`] perché è grande: dentro,
/// il compilatore la copierebbe sulla pila a ogni passaggio. Una basta per sempre, se si apre un volume per volta.
pub struct Desk {
    /// Uno per la tabella dei cluster, uno per il contenuto e uno per la mappa dell'occupato: si usano alternati.
    pub(crate) table: Held,
    pub(crate) block: Held,
    pub(crate) bits: Held,
    pub(crate) label: Name,
}

impl Desk {
    pub const fn new() -> Self {
        Self { table: Held::NONE, block: Held::NONE, bits: Held::NONE, label: Name::EMPTY }
    }
}

impl Default for Desk {
    fn default() -> Self {
        Self::new()
    }
}

/// Un volume messo da parte: ciò che si sa di lui, senza i blocchi sotto mano.
pub struct Paused {
    start: u64,
    map: Layout,
    bitmap: Option<Stream>,
    upcase: Option<Stream>,
    pen: Pen,
    /// L'etichetta, che su ogni formato ha al massimo undici lettere.
    label: [u16; 11],
    len: usize,
}

pub struct Volume<'d, D> {
    pub(crate) disk: D,
    pub(crate) start: u64,
    pub(crate) map: Layout,
    pub(crate) desk: &'d mut Desk,
    pub(crate) bitmap: Option<Stream>,
    /// Come si confrontano maiuscole e minuscole su questa scheda.
    pub(crate) upcase: Option<Stream>,
    pub(crate) pen: Pen,
}

/// Byte sparsi per il volume, in ordine.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stream {
    pub first: u32,
    /// Cluster uno dietro l'altro: la tabella non serve.
    pub solid: bool,
    /// La cartella principale di FAT16 non sta nei cluster: primo blocco, e quanti.
    pub fixed: Option<(u64, u32)>,
    pub size: u64,
    /// L'ultimo cluster trovato, e che numero è: in avanti si riparte da lì.
    pub seen: (u32, u32),
}

impl Stream {
    pub fn new(first: u32, solid: bool, size: u64) -> Self {
        Self { first, solid, fixed: None, size, seen: (0, first) }
    }
}

/// Un file da leggere. È solo un segnaposto: copiarlo non costa, e non c'è niente da chiudere.
#[derive(Clone, Copy, Debug)]
pub struct File {
    pub(crate) stream: Stream,
    /// Oltre, lo spazio è del file ma non c'è ancora scritto niente: si legge zero.
    pub(crate) valid: u64,
}

impl File {
    pub fn size(&self) -> u64 {
        self.stream.size
    }
}

impl<'d, D: Disk> Volume<'d, D> {
    pub fn open(mut disk: D, part: Part, desk: &'d mut Desk) -> Result<Self, Fault<D::Error>> {
        // Ciò che c'era sopra era di un altro volume, o di questo prima che qualcuno lo cambiasse.
        for held in [&mut desk.table, &mut desk.block, &mut desk.bits] {
            held.at = u64::MAX;
        }
        desk.label.len = 0;
        let block = &mut desk.block.data;
        disk.read(part.start, block)?;
        let format = boot::identify(block);
        let mut pen = Pen::default();
        let map = match format {
            Format::ExFat => {
                // La seconda copia sta dodici blocchi dopo: serve se la prima si è rovinata.
                let mut map = None;
                for copy in [0, 12] {
                    if map.is_none() && sealed(&mut disk, part.start + copy, block)? {
                        disk.read(part.start + copy, block)?;
                        map = boot::exfat(block, part.blocks);
                        pen = Pen::new(block, copy == 0);
                    }
                }
                map
            }
            Format::Fat32 | Format::Fat16 => boot::fat(block).filter(|m| m.heap + m.clusters as u64 * m.cluster_blocks as u64 <= part.blocks),
            Format::Other if part.blocks > 2 => {
                disk.read(part.start + 2, block)?;
                return Err(Fault::Unknown(boot::identify_far(block)));
            }
            other => return Err(Fault::Unknown(other)),
        };
        let map = map.ok_or(Fault::Broken)?;
        let mut volume = Self { disk, start: part.start, map, desk, bitmap: None, upcase: None, pen };
        (volume.bitmap, volume.upcase) = dir::about(&mut volume)?;
        // Senza la mappa dei cluster occupati un volume exFAT non si può dire sano.
        if format == Format::ExFat && volume.bitmap.is_none() {
            return Err(Fault::Broken);
        }
        Ok(volume)
    }

    /// Mette da parte il volume per aprirne un altro sulla stessa scrivania: [`Volume::resume`] lo riprende senza rileggere
    /// niente, e un file in preparazione resta valido. Se ci si è scritto, prima va chiamata [`Volume::sync`].
    pub fn pause(self) -> Paused {
        let mut label = [0; 11];
        let len = (self.desk.label.len as usize).min(label.len());
        label[..len].copy_from_slice(&self.desk.label.units[..len]);
        Paused { start: self.start, map: self.map, bitmap: self.bitmap, upcase: self.upcase, pen: self.pen, label, len }
    }

    /// Riprende un volume messo da parte. Intanto non deve averlo cambiato nessuno, e la scheda dev'essere la stessa.
    pub fn resume(disk: D, paused: Paused, desk: &'d mut Desk) -> Self {
        for held in [&mut desk.table, &mut desk.block, &mut desk.bits] {
            held.at = u64::MAX;
        }
        desk.label.units[..paused.len].copy_from_slice(&paused.label[..paused.len]);
        desk.label.len = paused.len as u8;
        let Paused { start, map, bitmap, upcase, pen, .. } = paused;
        Self { disk, start, map, desk, bitmap, upcase, pen }
    }

    /// Restituisce la scheda. Se ci si è scritto, prima va chiamata [`Volume::sync`].
    pub fn into_disk(self) -> D {
        self.disk
    }

    /// La scheda, per chiederle se c'è ancora. Chi ci scrive da qui rovina il volume.
    pub fn disk(&mut self) -> &mut D {
        &mut self.disk
    }

    pub fn format(&self) -> Format {
        self.map.format
    }

    pub fn label(&self) -> &Name {
        &self.desk.label
    }

    /// Quanto contiene, in byte.
    pub fn size(&self) -> u64 {
        self.map.clusters as u64 * self.cluster()
    }

    /// Byte di un cluster.
    pub fn cluster(&self) -> u64 {
        self.map.cluster_blocks as u64 * BLOCK as u64
    }

    /// Quanto è libero, in byte, contando davvero: il numero già pronto di FAT32 è spesso sbagliato.
    ///
    /// `room` contiene un numero intero di blocchi: più è grande, meno richieste si fanno.
    pub fn free(&mut self, room: &mut [u8]) -> Result<u64, Fault<D::Error>> {
        let clusters = self.map.clusters as u64;
        let mut free = 0;
        if let Some(mut bits) = self.bitmap {
            let bytes = clusters.div_ceil(8);
            let mut at = 0;
            while at < bytes {
                let want = room.len().min((bytes - at) as usize);
                let n = self.gather(&mut bits, bytes, at, &mut room[..want])?;
                if n == 0 {
                    return Err(Fault::Broken);
                }
                free += room[..n].iter().map(|b| b.count_zeros() as u64).sum::<u64>();
                at += n as u64;
                if at == bytes && !clusters.is_multiple_of(8) {
                    // I bit oltre l'ultimo cluster non vogliono dire niente.
                    free -= (room[n - 1] >> (clusters % 8)).count_zeros() as u64 - clusters % 8;
                }
            }
            return Ok(free * self.cluster());
        }
        let width = if self.map.format == Format::Fat16 { 2 } else { 4 };
        let bytes = (clusters + 2) * width;
        let mut at = 0;
        while at < bytes {
            let blocks = (room.len() / BLOCK).min((bytes - at).div_ceil(BLOCK as u64) as usize);
            let here = &mut room[..blocks * BLOCK];
            self.disk.read(self.start + self.map.fat + at / BLOCK as u64, here)?;
            let here = &here[..here.len().min((bytes - at) as usize)];
            // Le prime due voci non sono cluster.
            let skip = if at == 0 { 2 } else { 0 };
            free += match width {
                2 => here.as_chunks::<2>().0.iter().skip(skip).filter(|e| **e == [0; 2]).count(),
                _ => here.as_chunks::<4>().0.iter().skip(skip).filter(|e| u32::from_le_bytes(**e) << 4 == 0).count(),
            } as u64;
            at += here.len() as u64;
        }
        Ok(free * self.cluster())
    }

    /// La cartella principale.
    pub fn root(&self) -> Dir {
        Dir::root(&self.map)
    }

    /// La prossima voce di una cartella.
    pub fn next(&mut self, dir: &mut Dir) -> Result<Option<Entry>, Fault<D::Error>> {
        dir::next(self, dir)
    }

    /// Cerca da una cartella in giù. I nomi si separano con `/`, e maiuscole e minuscole sono uguali.
    pub fn find(&mut self, mut dir: Dir, path: &str) -> Result<Entry, Fault<D::Error>> {
        let mut steps = path.split('/').filter(|s| !s.is_empty()).peekable();
        while let Some(step) = steps.next() {
            let entry = loop {
                let entry = self.next(&mut dir)?.ok_or(Fault::NotFound)?;
                if entry.name.is(step) {
                    break entry;
                }
            };
            if steps.peek().is_none() {
                return Ok(entry);
            }
            dir = entry.dir().ok_or(Fault::NotFound)?;
        }
        Err(Fault::NotFound)
    }

    /// Legge da `at`, e dice quanti byte: meno di quelli chiesti solo alla fine del file.
    ///
    /// Va alla massima velocità quando `at` è un multiplo di 512: i dati arrivano dritti in `to`.
    pub fn read(&mut self, file: &mut File, at: u64, to: &mut [u8]) -> Result<usize, Fault<D::Error>> {
        let want = file.size().saturating_sub(at).min(to.len() as u64) as usize;
        let written = file.valid.saturating_sub(at).min(want as u64) as usize;
        let mut done = 0;
        while done < written {
            done += self.gather(&mut file.stream, file.valid, at + done as u64, &mut to[done..written])?;
        }
        to[written..want].fill(0);
        Ok(want)
    }

    /// Il blocco della scheda da cui comincia un file, se è tutto in fila: così ci si può riscrivere sopra senza toccare il
    /// volume, finché nessuno lo sposta o lo cancella.
    pub fn straight(&mut self, file: &mut File) -> Result<Option<u64>, Fault<D::Error>> {
        let blocks = file.size().div_ceil(BLOCK as u64);
        let (mut at, mut first) = (0, None);
        while at < blocks {
            let Some((block, near)) = self.place(&mut file.stream, at * BLOCK as u64)? else { return Err(Fault::Broken) };
            if *first.get_or_insert(block) + at != block {
                return Ok(None);
            }
            at += near.max(1) as u64;
        }
        Ok(first)
    }

    /// Un giro di lettura: il pezzo più lungo che si può chiedere in una volta. `end` è la fine dei dati.
    fn gather(&mut self, s: &mut Stream, end: u64, at: u64, to: &mut [u8]) -> Result<usize, Fault<D::Error>> {
        let (block, mut near) = self.place(s, at)?.ok_or(Fault::Broken)?;
        let inside = (at % BLOCK as u64) as usize;
        // I blocchi interi; l'ultimo può finire oltre i dati, purché ci stia in `to`.
        let whole = to.len() / BLOCK;
        if inside != 0 || whole == 0 {
            let n = to.len().min(BLOCK - inside).min((end - at) as usize);
            to[..n].copy_from_slice(&self.desk.block.load(&mut self.disk, block)?[inside..inside + n]);
            return Ok(n);
        }
        // I cluster che seguono sulla scheda si leggono con la stessa richiesta.
        while (near as usize) < whole {
            match self.place(s, at + near as u64 * BLOCK as u64)? {
                Some((next, more)) if next == block + near as u64 => near += more,
                _ => break,
            }
        }
        let n = whole.min(near as usize) * BLOCK;
        self.disk.read(block, &mut to[..n])?;
        Ok(n)
    }

    /// Il blocco che contiene il byte `at`, e quanti ne seguono di sicuro, lui compreso. `None` oltre la fine.
    pub(crate) fn place(&mut self, s: &mut Stream, at: u64) -> Result<Option<(u64, u32)>, Fault<D::Error>> {
        if at >= s.size {
            return Ok(None);
        }
        let block = at / BLOCK as u64;
        if let Some((first, count)) = s.fixed {
            return Ok((block < count as u64).then(|| (self.start + first + block, count - block as u32)));
        }
        let per = self.map.cluster_blocks;
        let (index, inside) = ((block / per as u64) as u32, (block % per as u64) as u32);
        let cluster = if s.solid {
            s.first.checked_add(index).ok_or(Fault::Broken)?
        } else {
            let (mut i, mut c) = if index >= s.seen.0 { s.seen } else { (0, s.first) };
            while i < index {
                let Some(next) = self.after(c)? else { return Ok(None) };
                (i, c) = (i + 1, next);
            }
            s.seen = (i, c);
            c
        };
        if !self.holds(cluster) {
            return Err(Fault::Broken);
        }
        Ok(Some((self.start + self.map.heap + (cluster - 2) as u64 * per as u64 + inside as u64, per - inside)))
    }

    pub(crate) fn holds(&self, cluster: u32) -> bool {
        cluster >= 2 && cluster - 2 < self.map.clusters
    }

    /// Il cluster che viene dopo, o `None` se era l'ultimo.
    pub(crate) fn after(&mut self, cluster: u32) -> Result<Option<u32>, Fault<D::Error>> {
        if !self.holds(cluster) {
            return Err(Fault::Broken);
        }
        let narrow = self.map.format == Format::Fat16;
        let byte = cluster as u64 * if narrow { 2 } else { 4 };
        let (block, at) = (byte / BLOCK as u64, (byte % BLOCK as u64) as usize);
        let data = self.desk.table.load(&mut self.disk, self.start + self.map.fat + block)?;
        let (next, last) = match self.map.format {
            Format::Fat16 => (u16_at(data, at) as u32, 0xFFF8),
            Format::Fat32 => (u32_at(data, at) & 0x0FFF_FFFF, 0x0FFF_FFF8),
            _ => (u32_at(data, at), 0xFFFF_FFF8),
        };
        if next >= last {
            return Ok(None);
        }
        if self.holds(next) { Ok(Some(next)) } else { Err(Fault::Broken) }
    }

    /// Una voce grezza di una cartella, e il blocco in cui sta.
    pub(crate) fn raw(&mut self, s: &mut Stream, at: u64) -> Result<Option<(u64, [u8; 32])>, Fault<D::Error>> {
        let Some((block, _)) = self.place(s, at)? else { return Ok(None) };
        let inside = (at % BLOCK as u64) as usize;
        let data = self.desk.block.load(&mut self.disk, block)?;
        Ok(data[inside..].first_chunk().map(|r| (block, *r)))
    }
}

/// Se gli undici blocchi d'avvio di exFAT in `at` tornano con la somma che sta nel dodicesimo.
fn sealed<D: Disk>(disk: &mut D, at: u64, block: &mut [u8; BLOCK]) -> Result<bool, D::Error> {
    let mut sum = 0;
    for i in 0..11 {
        disk.read(at + i, block)?;
        sum = seal(sum, i == 0, block);
    }
    disk.read(at + 11, block)?;
    Ok(block.as_chunks::<4>().0.iter().all(|w| u32::from_le_bytes(*w) == sum))
}
