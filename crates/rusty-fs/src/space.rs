//! Lo spazio di un volume exFAT: trovarne di libero, segnarlo, legarlo, restituirlo.
//!
//! Ogni modifica va subito sulla scheda, un blocco per volta: così l'ordine in cui le cose succedono è
//! quello scritto nel codice, ed è ciò che protegge chi toglie la corrente a metà.

use crate::{
    BLOCK, Disk, DiskMut, Fault, Format,
    volume::{Stream, Volume},
};

type Got<D, T> = Result<T, Fault<<D as Disk>::Error>>;

/// Cluster descritti da un blocco della mappa dell'occupato.
const PER_BLOCK: u32 = BLOCK as u32 * 8;
/// Quanti blocchi della mappa si guardano per trovare un posto tutto intero: 33 GB, coi cluster da 128 KB.
const PATIENCE: u32 = 64;
/// Allineati: così il DMA li prende da dove sono.
#[repr(align(64))]
struct Zeros([u8; 4096]);
static ZEROS: Zeros = Zeros([0; 4096]);
/// Nel blocco d'avvio: "si sta scrivendo", e quanto è pieno in percentuale.
const FLAGS: usize = 106;
const DIRTY: u8 = 2;
const PERCENT: usize = 112;

/// Ciò che serve per scrivere. I cluster qui si contano da zero.
#[derive(Default)]
pub(crate) struct Pen {
    able: bool,
    /// Il segno "si sta scrivendo" è sulla scheda.
    dirty: bool,
    /// C'era già quando si è aperta: qualcuno l'ha tolta a metà. Lo spegne solo chi la controlla per intero.
    was_dirty: bool,
    /// Da dove si cerca spazio: così un file nuovo finisce di seguito al precedente.
    cursor: u32,
    /// Il file in preparazione: da dove sono i suoi cluster, e quanti se ne sono passati da allora. Non
    /// sono segnati occupati finché non si salva, quindi fin lì non li si dà a nessun altro.
    draft: Option<(u32, u32)>,
    pub ticket: u32,
}

impl Pen {
    /// `sound`: il volume si è aperto dal suo primo avvio, non dalla copia.
    pub fn new(boot: &[u8; BLOCK], sound: bool) -> Self {
        let was_dirty = boot[FLAGS] & DIRTY != 0;
        // Con due tabelle (TexFAT) le regole sono altre, e nessuna scheda le usa.
        Self { able: sound && boot[110] == 1, was_dirty, ..Self::default() }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Which {
    Table,
    Block,
    Bits,
}

impl<D: DiskMut> Volume<'_, D> {
    /// Se qui si può scrivere.
    pub fn writable(&self) -> bool {
        self.pen.able && self.map.format == Format::ExFat && self.upcase.is_some()
    }

    /// Prima di ogni modifica: segna sulla scheda che si sta scrivendo.
    pub(crate) fn wake(&mut self) -> Got<D, ()> {
        if !self.writable() {
            return Err(Fault::ReadOnly);
        }
        if !self.pen.dirty {
            self.edit(Which::Block, self.start, |b| {
                b[FLAGS] |= DIRTY;
                b[PERCENT] = 0xFF; // "non si sa": lo conta chi vuole saperlo
            })?;
            self.pen.dirty = true;
        }
        Ok(())
    }

    /// Da chiamare quando non si scrive più per un po', e prima di togliere la scheda: il PC non chiederà di
    /// controllarla. I dati sono al sicuro anche senza.
    pub fn sync(&mut self) -> Got<D, ()> {
        if self.pen.dirty {
            if !self.pen.was_dirty {
                self.edit(Which::Block, self.start, |b| b[FLAGS] &= !DIRTY)?;
            }
            self.pen.dirty = false;
        }
        Ok(())
    }

    /// Modifica un blocco sulla scheda.
    pub(crate) fn edit(&mut self, which: Which, at: u64, change: impl FnOnce(&mut [u8; BLOCK])) -> Got<D, ()> {
        let [held, a, b] = match which {
            Which::Table => [&mut self.desk.table, &mut self.desk.block, &mut self.desk.bits],
            Which::Block => [&mut self.desk.block, &mut self.desk.table, &mut self.desk.bits],
            Which::Bits => [&mut self.desk.bits, &mut self.desk.block, &mut self.desk.table],
        };
        held.load(&mut self.disk, at)?;
        change(&mut held.data);
        for other in [a, b] {
            if other.at == at {
                other.at = u64::MAX;
            }
        }
        if let Err(e) = self.disk.write(at, &held.data) {
            // Non si sa che cosa ci sia adesso sulla scheda.
            held.at = u64::MAX;
            return Err(Fault::Disk(e));
        }
        Ok(())
    }

    /// Scrive blocchi interi di dati.
    pub(crate) fn blast(&mut self, at: u64, data: &[u8]) -> Got<D, ()> {
        let end = at + (data.len() / BLOCK) as u64;
        for held in [&mut self.desk.block, &mut self.desk.table, &mut self.desk.bits] {
            if (at..end).contains(&held.at) {
                held.at = u64::MAX;
            }
        }
        Ok(self.disk.write(at, data)?)
    }

    /// Il primo blocco di un cluster.
    fn base(&self, cluster: u32) -> u64 {
        self.start + self.map.heap + (cluster - 2) as u64 * self.map.cluster_blocks as u64
    }

    /// Riempie un cluster di zeri: una cartella nuova dev'essere vuota davvero.
    pub(crate) fn clear(&mut self, cluster: u32) -> Got<D, ()> {
        let (mut at, mut left) = (self.base(cluster), self.map.cluster_blocks as usize);
        while left > 0 {
            let n = left.min(ZEROS.0.len() / BLOCK);
            self.blast(at, &ZEROS.0[..n * BLOCK])?;
            (at, left) = (at + n as u64, left - n);
        }
        Ok(())
    }

    /// Lega `count` cluster di seguito fra loro, e segna l'ultimo come fine.
    pub(crate) fn chain(&mut self, first: u32, count: u32) -> Got<D, ()> {
        let last = first + count - 1;
        let mut c = first;
        while c <= last {
            let (block, row) = (c / 128, c as usize % 128);
            let n = (128 - row as u32).min(last - c + 1);
            self.edit(Which::Table, self.start + self.map.fat + block as u64, |b| {
                for (i, to) in b.as_chunks_mut::<4>().0[row..].iter_mut().take(n as usize).enumerate() {
                    let c = c + i as u32;
                    *to = if c == last { u32::MAX } else { c + 1 }.to_le_bytes();
                }
            })?;
            c += n;
        }
        Ok(())
    }

    /// Dopo `from` viene `to`.
    pub(crate) fn link(&mut self, from: u32, to: u32) -> Got<D, ()> {
        let block = self.start + self.map.fat + (from / 128) as u64;
        self.edit(Which::Table, block, |b| b.as_chunks_mut::<4>().0[from as usize % 128] = to.to_le_bytes())
    }

    /// Il blocco della mappa dell'occupato che parla del cluster `i`, contato da zero.
    fn bit_block(&mut self, i: u32) -> Got<D, u64> {
        let mut bits = self.bitmap.ok_or(Fault::Broken)?;
        let (block, _) = self.place(&mut bits, i as u64 / 8)?.ok_or(Fault::Broken)?;
        self.bitmap = Some(bits);
        Ok(block)
    }

    /// Segna occupati, o liberi, `count` cluster di seguito.
    pub(crate) fn mark(&mut self, first: u32, count: u32, used: bool) -> Got<D, ()> {
        let (mut i, end) = (first - 2, first - 2 + count);
        while i < end {
            let stop = end.min((i / PER_BLOCK + 1) * PER_BLOCK);
            let block = self.bit_block(i)?;
            self.edit(Which::Bits, block, |b| {
                for i in i..stop {
                    let (byte, bit) = (&mut b[i as usize / 8 % BLOCK], 1 << (i % 8));
                    *byte = if used { *byte | bit } else { *byte & !bit };
                }
            })?;
            i = stop;
        }
        Ok(())
    }

    /// Il primo tratto libero fra `from` ed `end`, contati da zero: dove, e quanti fino a `want`.
    fn search(&mut self, from: u32, end: u32, want: u32) -> Got<D, Option<(u32, u32)>> {
        let (mut i, mut run) = (from, 0);
        while i < end {
            let block = self.bit_block(i)?;
            let b = self.desk.bits.load(&mut self.disk, block)?;
            let stop = end.min((i / PER_BLOCK + 1) * PER_BLOCK);
            while i < stop {
                let byte = b[i as usize / 8 % BLOCK];
                if run == 0 && byte == 0xFF && i % 8 == 0 {
                    i += 8;
                } else if byte >> (i % 8) & 1 == 0 {
                    (i, run) = (i + 1, run + 1);
                    if run == want {
                        return Ok(Some((i - run, run)));
                    }
                } else if run > 0 {
                    return Ok(Some((i - run, run)));
                } else {
                    i += 1;
                }
            }
        }
        Ok((run > 0).then(|| (i - run, run)))
    }

    /// Prende fino a `want` cluster liberi di seguito, meglio se cominciano da `near`. Non li segna.
    pub(crate) fn claim(&mut self, want: u32, near: Option<u32>) -> Got<D, (u32, u32)> {
        let all = self.map.clusters;
        if let Some(i) = near.map(|c| c - 2).filter(|&i| i < all) {
            let mut end = all.min(i.saturating_add(want));
            let mut free = true;
            if let Some((from, passed)) = self.pen.draft {
                free = (i + (all - from)) % all >= passed;
                end = if from > i { end.min(from) } else { end };
            }
            if free && let Some((at, count)) = self.search(i, end, want)? && at == i {
                return Ok((i + 2, count));
            }
        }
        let (cursor, draft) = (self.pen.cursor, self.pen.draft);
        let mut left = all - draft.map_or(0, |d| d.1);
        while left > 0 {
            let from = self.pen.cursor;
            let end = all.min(from.saturating_add(left));
            let found = self.search(from, end, want)?;
            let passed = found.map_or(end, |(i, n)| i + n) - from;
            self.pen.cursor = (from + passed) % all;
            if let Some(d) = &mut self.pen.draft {
                d.1 += passed;
            }
            if let Some((i, count)) = found {
                return Ok((i + 2, count));
            }
            left -= passed;
        }
        (self.pen.cursor, self.pen.draft) = (cursor, draft);
        Err(Fault::Full)
    }

    /// Comincia un file in preparazione, che sarà lungo circa `clusters`: se c'è un posto tutto intero si parte da lì.
    pub(crate) fn begin(&mut self, clusters: u32) -> Got<D, ()> {
        self.pen.draft = None;
        if clusters > 1 {
            let (mut at, end) = (self.pen.cursor, self.map.clusters);
            let limit = end.min(at.saturating_add(PATIENCE * PER_BLOCK));
            while let Some((i, count)) = self.search(at, limit, clusters)? {
                if count == clusters {
                    self.pen.cursor = i;
                    break;
                }
                at = i + count;
            }
        }
        self.pen.draft = Some((self.pen.cursor, 0));
        self.pen.ticket = self.pen.ticket.wrapping_add(1);
        Ok(())
    }

    /// Il file in preparazione è finito, o non serve più.
    pub(crate) fn done(&mut self) {
        self.pen.draft = None;
    }

    /// Segna occupato, o libero, tutto ciò che una cosa occupa.
    pub(crate) fn mark_all(&mut self, s: &Stream, used: bool) -> Got<D, ()> {
        let count = s.size.div_ceil(self.cluster()) as u32;
        if count == 0 {
            return Ok(());
        }
        if s.solid {
            return self.mark(s.first, count, used);
        }
        let (mut first, mut run, mut c) = (s.first, 1, s.first);
        for _ in 1..count {
            // Se la catena è rotta si tiene occupato il resto: perdere spazio è meglio che darlo due volte.
            let Ok(Some(next)) = self.after(c) else { break };
            if next == c + 1 {
                run += 1;
            } else {
                self.mark(first, run, used)?;
                (first, run) = (next, 1);
            }
            c = next;
        }
        self.mark(first, run, used)
    }

    /// L'ultimo cluster, e quanti sono.
    pub(crate) fn tail(&mut self, s: &Stream) -> Got<D, (u32, u32)> {
        let most = s.size.div_ceil(self.cluster()).min(self.map.clusters as u64) as u32;
        if s.solid {
            return Ok((s.first + most - 1, most));
        }
        let (mut c, mut count) = (s.first, 1);
        while count < most {
            let Some(next) = self.after(c)? else { break };
            (c, count) = (next, count + 1);
        }
        Ok((c, count))
    }
}
