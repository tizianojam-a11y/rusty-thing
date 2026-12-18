//! Scrivere su exFAT senza mai mettere a rischio ciò che c'è già.
//!
//! exFAT non ha un diario, quindi conta l'ordine: prima i dati in posti liberi, poi la mappa dell'occupato,
//! per ultima la voce nella cartella, con **una sola scrittura di un blocco**. Se la corrente manca prima, il
//! file nuovo non c'è e quello vecchio è intero; se manca dopo, c'è quello nuovo. Al peggio resta occupato un
//! po' di spazio che non è di nessuno. Lo prova `tests/write.rs`, fermandosi dopo ogni scrittura.
//!
//! C'è un'eccezione, rara: la voce di una cartella a cavallo fra due blocchi, scritta così da un altro
//! sistema, quando la cartella cresce. Lì le scritture sono due.

use crate::{
    BLOCK, Disk, DiskMut, Fault,
    dir::{Dir, EXFAT_MOST, FOLDER, SET, Spot, Time, add},
    space::Which,
    u16_at, u32_at, u64_at,
    volume::{Stream, Volume},
};

type Got<D, T> = Result<T, Fault<<D as Disk>::Error>>;

/// Quando: l'ora del posto, e di quanti quarti d'ora è avanti su Greenwich, se si sa.
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub time: Time,
    pub zone: Option<i8>,
}

/// Un file in preparazione. Sulla scheda non compare finché non si salva, e buttarlo via non lascia niente.
pub struct Draft {
    ticket: u32,
    body: Body,
}

impl Draft {
    /// Quanto è lungo finora.
    pub fn size(&self) -> u64 {
        self.body.size
    }
}

/// Dati che si allungano.
struct Body {
    /// La sua grandezza è lo spazio preso, non i byte scritti.
    stream: Stream,
    last: u32,
    count: u32,
    size: u64,
    /// L'ultimo blocco, finché non è pieno.
    rest: [u8; BLOCK],
    /// Segnare subito occupati i cluster presi.
    owned: bool,
}

impl Body {
    const fn new(owned: bool) -> Self {
        let stream = Stream { first: 0, solid: true, fixed: None, size: 0, seen: (0, 0) };
        Self { stream, last: 0, count: 0, size: 0, rest: [0; BLOCK], owned }
    }
}

/// Un nome pronto per essere cercato e scritto.
struct Wanted<'a> {
    text: &'a str,
    upper: [u16; 255],
    len: usize,
    hash: u16,
}

impl Wanted<'_> {
    fn rows(&self) -> usize {
        2 + self.len.div_ceil(15)
    }
}

/// Le righe di un file, come stanno sulla scheda. È grande: ce n'è una per operazione, e si passa per riferimento.
struct Set {
    rows: [[u8; 32]; SET],
    len: usize,
}

impl Set {
    const EMPTY: Self = Self { rows: [[0; 32]; SET], len: 0 };

    fn stream(&self) -> Stream {
        let r = &self.rows[1];
        Stream::new(u32_at(r, 20), r[1] & 2 != 0, u64_at(r, 24))
    }

    fn is_dir(&self) -> bool {
        self.attributes() & FOLDER != 0
    }

    fn attributes(&self) -> u16 {
        u16_at(&self.rows[0], 4)
    }

    fn sum(&self) -> u16 {
        let head = &self.rows[0];
        self.rows[1..self.len].iter().fold(add(add(0, &head[..2]), &head[4..]), |s, r| add(s, r))
    }

    /// Dopo ogni modifica.
    fn seal(&mut self) {
        let sum = self.sum();
        self.rows[0][2..4].copy_from_slice(&sum.to_le_bytes());
    }

    fn set_name(&mut self, name: &Wanted) {
        self.len = name.rows();
        self.rows[0][1] = self.len as u8 - 1;
        self.rows[1][3] = name.len as u8;
        self.rows[1][4..6].copy_from_slice(&name.hash.to_le_bytes());
        let mut units = name.text.encode_utf16();
        for row in &mut self.rows[2..name.rows()] {
            *row = [0; 32];
            row[0] = 0xC1;
            for (to, unit) in row[2..].as_chunks_mut::<2>().0.iter_mut().zip(&mut units) {
                *to = unit.to_le_bytes();
            }
        }
    }

    fn set_body(&mut self, first: u32, solid: bool, size: u64) {
        let r = &mut self.rows[1];
        r[1] = if size > 0 && solid { 3 } else { 1 };
        r[8..16].copy_from_slice(&size.to_le_bytes());
        r[20..24].copy_from_slice(&first.to_le_bytes());
        r[24..32].copy_from_slice(&size.to_le_bytes());
    }

    fn set_changed(&mut self, now: &Stamp) {
        let (r, time) = (&mut self.rows[0], now.time.pack().to_le_bytes());
        let zone = now.zone.map_or(0, |z| 0x80 | z as u8 & 0x7F);
        r[12..16].copy_from_slice(&time);
        r[16..20].copy_from_slice(&time);
        // I secondi sono a due a due: il resto va in centesimi.
        r[21] = (now.time.second % 2) * 100;
        (r[23], r[24]) = (zone, zone);
    }

    /// Le righe di una cosa che non c'era.
    fn begin(&mut self, name: &Wanted, attributes: u16, now: &Stamp) {
        self.rows.fill([0; 32]);
        (self.rows[0][0], self.rows[1][0]) = (0x85, 0xC0);
        self.rows[0][4..6].copy_from_slice(&attributes.to_le_bytes());
        self.set_name(name);
        self.set_changed(now);
        let r = &mut self.rows[0];
        r.copy_within(12..16, 8);
        (r[20], r[22]) = (r[21], r[23]);
    }
}

/// Dove mettere righe nuove in una cartella.
#[derive(Clone, Copy)]
struct Room {
    at: u64,
    /// La riga prima di `at` è quella che dice "qui finisce": va riempita, e per ultima.
    filler: bool,
    /// Dove finiva la cartella.
    end: u64,
}

/// Ciò che si trova cercando un nome.
struct Look {
    found: Option<Spot>,
    room: Room,
}

const ARCHIVE: u16 = 1 << 5;
const PROTECTED: u16 = 1;

impl<D: DiskMut> Volume<'_, D> {
    /// Comincia un file nuovo. `size` è quanto sarà lungo, o zero se non si sa: serve a tenerlo in un pezzo solo.
    ///
    /// Se ne prepara uno per volta: cominciarne un altro butta via il precedente.
    pub fn draft(&mut self, size: u64) -> Got<D, Draft> {
        self.wake()?;
        let clusters = size.div_ceil(self.cluster());
        self.begin(clusters.min(self.map.clusters as u64) as u32)?;
        Ok(Draft { ticket: self.pen.ticket, body: Body::new(false) })
    }

    /// Aggiunge dati in fondo. Va alla massima velocità con pezzi grandi e multipli di 512 byte.
    pub fn push(&mut self, draft: &mut Draft, data: &[u8]) -> Got<D, ()> {
        if draft.ticket != self.pen.ticket {
            return Err(Fault::NotFound);
        }
        self.wake()?;
        self.pour(&mut draft.body, data)
    }

    /// Riscrive blocchi interi già sulla scheda: `at` e la lunghezza di `data` sono multipli di 512, e tutto sta prima
    /// dell'ultimo blocco ancora a metà. Per l'intestazione che si sa solo alla fine.
    pub fn patch(&mut self, draft: &mut Draft, at: u64, data: &[u8]) -> Got<D, ()> {
        let done = draft.body.size - draft.body.size % BLOCK as u64;
        if draft.ticket != self.pen.ticket {
            return Err(Fault::NotFound);
        }
        if at % BLOCK as u64 != 0 || data.len() % BLOCK != 0 || at + data.len() as u64 > done {
            return Err(Fault::Refused);
        }
        self.wake()?;
        for (i, piece) in data.chunks(BLOCK).enumerate() {
            let (block, _) = self.place(&mut draft.body.stream, at + (i * BLOCK) as u64)?.ok_or(Fault::Broken)?;
            self.blast(block, piece)?;
        }
        Ok(())
    }

    /// Dà un nome al file. Se c'era già lo sostituisce, tutto insieme: o quello di prima, o quello nuovo.
    pub fn save(&mut self, draft: Draft, dir: &Dir, name: &str, now: Stamp) -> Got<D, ()> {
        if draft.ticket != self.pen.ticket {
            return Err(Fault::NotFound);
        }
        self.wake()?;
        let mut body = draft.body;
        self.finish(&mut body)?;
        let (mut dir, name) = (self.fresh(dir)?, self.wanted(name)?);
        let mut set = Set::EMPTY;
        let look = self.look(&mut dir, &name, name.rows(), &mut set)?;
        if look.found.is_some() && set.is_dir() {
            return Err(Fault::Exists);
        }
        if look.found.is_some() && set.attributes() & PROTECTED != 0 {
            return Err(Fault::Refused);
        }
        self.make_room(&mut dir, &look, name.rows())?;
        let stream = Stream { size: body.size, ..body.stream };
        self.mark_all(&stream, true)?;
        self.done();
        self.pen.ticket = self.pen.ticket.wrapping_add(1);
        let old = look.found.map(|_| set.stream());
        if old.is_none() {
            set.begin(&name, ARCHIVE, &now);
        }
        set.set_body(stream.first, stream.solid, body.size);
        self.commit(&mut dir, &look, &mut set, &now)?;
        old.map_or(Ok(()), |old| self.mark_all(&old, false))
    }

    /// Un file intero, in un colpo solo.
    pub fn put(&mut self, dir: &Dir, name: &str, data: &[u8], now: Stamp) -> Got<D, ()> {
        let mut draft = self.draft(data.len() as u64)?;
        self.push(&mut draft, data)?;
        self.save(draft, dir, name, now)
    }

    /// Allunga un file, o lo crea. Finché non è tutto scritto il file resta com'era.
    pub fn append(&mut self, dir: &Dir, name: &str, data: &[u8], now: Stamp) -> Got<D, ()> {
        self.wake()?;
        let (mut dir, name) = (self.fresh(dir)?, self.wanted(name)?);
        let mut set = Set::EMPTY;
        let look = self.look(&mut dir, &name, name.rows(), &mut set)?;
        let mut body = Body::new(true);
        let mut gap = 0;
        if look.found.is_some() {
            if set.is_dir() || set.attributes() & PROTECTED != 0 {
                return Err(Fault::Refused);
            }
            let old = set.stream();
            if old.size > 0 {
                let valid = u64_at(&set.rows[1], 8).min(old.size);
                (body.last, body.count) = self.tail(&old)?;
                body.stream = Stream { size: body.count as u64 * self.cluster(), ..old };
                if body.stream.size < old.size {
                    return Err(Fault::Broken);
                }
                (body.size, gap) = (valid, old.size - valid);
                if !valid.is_multiple_of(BLOCK as u64) {
                    let (block, _) = self.place(&mut body.stream, valid)?.ok_or(Fault::Broken)?;
                    body.rest = *self.desk.block.load(&mut self.disk, block)?;
                }
            }
        }
        self.make_room(&mut dir, &look, name.rows())?;
        let before = (body.last, body.count);
        // Spazio del file mai scritto: si leggeva zero, e deve restare zero.
        let mut poured = Ok(());
        while gap > 0 && poured.is_ok() {
            let n = gap.min(BLOCK as u64 - body.size % BLOCK as u64);
            poured = self.pour(&mut body, &[0; BLOCK][..n as usize]);
            gap -= n;
        }
        let poured = poured.and_then(|()| self.pour(&mut body, data)).and_then(|()| self.finish(&mut body));
        if let Err(e) = poured {
            self.give_back(&body, before)?;
            return Err(e);
        }
        if look.found.is_none() {
            set.begin(&name, ARCHIVE, &now);
        }
        set.set_body(body.stream.first, body.stream.solid, body.size);
        self.commit(&mut dir, &look, &mut set, &now)
    }

    /// Una cartella nuova, vuota.
    pub fn make_dir(&mut self, dir: &Dir, name: &str, now: Stamp) -> Got<D, ()> {
        self.wake()?;
        let (mut dir, name) = (self.fresh(dir)?, self.wanted(name)?);
        let mut set = Set::EMPTY;
        let look = self.look(&mut dir, &name, name.rows(), &mut set)?;
        if look.found.is_some() {
            return Err(Fault::Exists);
        }
        self.make_room(&mut dir, &look, name.rows())?;
        let (cluster, _) = self.claim(1, None)?;
        self.clear(cluster)?;
        self.mark(cluster, 1, true)?;
        set.begin(&name, FOLDER, &now);
        set.set_body(cluster, true, self.cluster());
        self.commit(&mut dir, &look, &mut set, &now)
    }

    /// Cancella un file, o una cartella vuota. Chi lo sta leggendo, da qui in poi legge qualunque cosa.
    pub fn remove(&mut self, dir: &Dir, name: &str) -> Got<D, ()> {
        self.wake()?;
        let (mut dir, name) = (self.fresh(dir)?, self.wanted(name)?);
        let mut set = Set::EMPTY;
        let spot = self.look(&mut dir, &name, 1, &mut set)?.found.ok_or(Fault::NotFound)?;
        if set.attributes() & PROTECTED != 0 || !set.plain() || set.is_dir() && !self.is_empty(&set)? {
            return Err(Fault::Refused);
        }
        self.erase(&spot)?;
        self.mark_all(&set.stream(), false)
    }

    /// Cambia nome a un file o a una cartella, o sposta un file in un'altra cartella. Per spostare una cartella serve
    /// sapere da dove passa la destinazione: [`Volume::relocate`].
    pub fn rename(&mut self, from: &Dir, name: &str, to: &Dir, new: &str) -> Got<D, ()> {
        self.carry(from, name, to, new, false)
    }

    /// Sposta o cambia nome a qualsiasi cosa, per percorso dalla cartella principale. Una cartella non può finire dentro
    /// sé stessa: si guarda ogni passo del percorso nuovo, e se c'è lei dà [`Fault::Refused`].
    pub fn relocate(&mut self, from: &str, to: &str) -> Got<D, ()> {
        let cut = |path: &'_ str| path.trim_matches('/').rfind('/').map_or(0, |i| i + 1);
        let (from, to) = (from.trim_matches('/'), to.trim_matches('/'));
        let ((from, name), (to, new)) = (from.split_at(cut(from)), to.split_at(cut(to)));
        let from = self.folder(from, None)?;
        let moved = self.find(from, name)?;
        let to = self.folder(to, moved.is_dir().then(|| moved.first()))?;
        self.carry(&from, name, &to, new, true)
    }

    /// La cartella con questo percorso. Passare da `not`, il primo cluster di un'altra, è un errore.
    #[inline(never)]
    fn folder(&mut self, path: &str, not: Option<u32>) -> Got<D, Dir> {
        let mut dir = self.root();
        for step in path.split('/').filter(|s| !s.is_empty()) {
            let entry = self.find(dir, step)?;
            if not == Some(entry.first()) {
                return Err(Fault::Refused);
            }
            dir = entry.dir().ok_or(Fault::NotFound)?;
        }
        Ok(dir)
    }

    /// `free`: si sa già che una cartella non finisce dentro sé stessa.
    fn carry(&mut self, from: &Dir, name: &str, to: &Dir, new: &str, free: bool) -> Got<D, ()> {
        self.wake()?;
        let (mut from, mut to) = (self.fresh(from)?, self.fresh(to)?);
        let same = from.stream.first == to.stream.first;
        let mut set = Set::EMPTY;
        let name = self.wanted(name)?;
        let spot = self.look(&mut from, &name, 1, &mut set)?.found.ok_or(Fault::NotFound)?;
        // Una cartella spostata dentro sé stessa sparirebbe con tutto ciò che contiene.
        if !set.plain() || set.is_dir() && !same && !free {
            return Err(Fault::Refused);
        }
        let new = self.wanted(new)?;
        let look = self.look(&mut to, &new, new.rows(), &mut set)?;
        if look.found.is_some_and(|at| at != spot) {
            return Err(Fault::Exists);
        }
        // La seconda ricerca ha usato lo stesso posto.
        self.rows(&spot, &mut set)?;
        set.set_name(&new);
        set.seal();
        if set.len == spot.rows as usize && spot.row as usize + set.len <= BLOCK / 32 {
            if same {
                return self.put_rows(&spot, &set.rows[..set.len]);
            }
        }
        let look = Look { found: None, ..look };
        self.make_room(&mut to, &look, set.len)?;
        self.write_new(&mut to, &look.room, &set)?;
        self.erase(&spot)
    }

    // --- i dati ---

    fn pour(&mut self, body: &mut Body, mut data: &[u8]) -> Got<D, ()> {
        while !data.is_empty() {
            let inside = (body.size % BLOCK as u64) as usize;
            if inside != 0 || data.len() < BLOCK {
                let n = data.len().min(BLOCK - inside);
                body.rest[inside..inside + n].copy_from_slice(&data[..n]);
                if inside + n == BLOCK {
                    self.put_rest(body, body.size - inside as u64)?;
                }
                body.size += n as u64;
                data = &data[n..];
                continue;
            }
            let whole = data.len() / BLOCK;
            let (block, mut near) = self.spread(body, body.size, whole as u64 * BLOCK as u64)?;
            while (near as usize) < whole {
                match self.place(&mut body.stream, body.size + near as u64 * BLOCK as u64)? {
                    Some((next, more)) if next == block + near as u64 => near += more,
                    _ => break,
                }
            }
            let n = whole.min(near as usize) * BLOCK;
            self.blast(block, &data[..n])?;
            body.size += n as u64;
            data = &data[n..];
        }
        Ok(())
    }

    /// L'ultimo blocco, se non è ancora sulla scheda.
    fn finish(&mut self, body: &mut Body) -> Got<D, ()> {
        let inside = body.size % BLOCK as u64;
        if inside != 0 {
            body.rest[inside as usize..].fill(0);
            self.put_rest(body, body.size - inside)?;
        }
        Ok(())
    }

    fn put_rest(&mut self, body: &mut Body, at: u64) -> Got<D, ()> {
        let (block, _) = self.spread(body, at, BLOCK as u64)?;
        self.blast(block, &body.rest)
    }

    /// Il blocco del byte `at`, prendendo altri cluster se serve posto per `more` byte.
    fn spread(&mut self, body: &mut Body, at: u64, more: u64) -> Got<D, (u64, u32)> {
        if at == body.stream.size {
            let want = more.div_ceil(self.cluster()).min(self.map.clusters as u64) as u32;
            let near = (body.owned && body.count > 0).then_some(body.last + 1);
            let (first, count) = self.claim(want, near)?;
            if body.owned {
                self.mark(first, count, true)?;
            }
            if body.count == 0 {
                body.stream = Stream::new(first, true, 0);
            } else if !body.stream.solid || first != body.last + 1 {
                // Non più tutto di seguito: da qui serve la tabella, anche per ciò che c'era già.
                if body.stream.solid {
                    self.chain(body.stream.first, body.count)?;
                    body.stream.solid = false;
                    body.stream.seen = (0, body.stream.first);
                }
                self.chain(first, count)?;
                self.link(body.last, first)?;
            }
            body.last = first + count - 1;
            body.count += count;
            body.stream.size = body.count as u64 * self.cluster();
        }
        self.place(&mut body.stream, at)?.ok_or(Fault::Broken)
    }

    /// Un file che non si è riusciti ad allungare restituisce ciò che aveva preso. `before`: ultimo cluster, e quanti.
    fn give_back(&mut self, body: &Body, (last, count): (u32, u32)) -> Got<D, ()> {
        if body.count == count {
            return Ok(());
        }
        let first = match (count, body.stream.solid) {
            (0, _) => body.stream.first,
            (_, true) => last + 1,
            _ => self.after(last)?.ok_or(Fault::Broken)?,
        };
        let size = (body.count - count) as u64 * self.cluster();
        self.mark_all(&Stream::new(first, body.stream.solid, size), false)
    }

    // --- le cartelle ---

    /// La cartella com'è adesso: chi la tiene in mano può averla vista prima che crescesse.
    #[inline(never)]
    fn fresh(&mut self, dir: &Dir) -> Got<D, Dir> {
        let mut dir = *dir;
        if let Some(spot) = dir.spot {
            let mut set = Set::EMPTY;
            self.rows(&spot, &mut set)?;
            let stream = set.stream();
            let good = set.rows[0][0] == 0x85 && set.sum() == u16_at(&set.rows[0], 2) && set.is_dir();
            if !good || stream.first != dir.stream.first || stream.size == 0 {
                return Err(Fault::NotFound);
            }
            dir.stream = stream;
        }
        Ok(dir)
    }

    fn rows(&mut self, spot: &Spot, set: &mut Set) -> Got<D, ()> {
        set.len = spot.rows as usize;
        for (i, row) in set.rows[..spot.rows as usize].iter_mut().enumerate() {
            let (block, at) = spot.of(i);
            row.copy_from_slice(&self.desk.block.load(&mut self.disk, block)?[at..at + 32]);
        }
        Ok(())
    }

    /// Scrive le righe di un posto. Il primo blocco va per ultimo: è la testa che fa comparire il file.
    fn put_rows(&mut self, spot: &Spot, rows: &[[u8; 32]]) -> Got<D, ()> {
        let mut end = rows.len();
        while end > 0 {
            // Da quale riga comincia il blocco che contiene l'ultima rimasta.
            let start = (end - 1).saturating_sub((spot.row as usize + end - 1) % (BLOCK / 32));
            self.edit(Which::Block, spot.of(start).0, |b| {
                for i in start..end {
                    b[spot.of(i).1..][..32].copy_from_slice(&rows[i]);
                }
            })?;
            end = start;
        }
        Ok(())
    }

    /// Toglie le righe di un file: basta spegnere un bit. La testa va per prima.
    fn erase(&mut self, spot: &Spot) -> Got<D, ()> {
        let mut i = 0;
        while i < spot.rows as usize {
            let end = (spot.rows as usize).min(i + BLOCK / 32 - (spot.row as usize + i) % (BLOCK / 32));
            self.edit(Which::Block, spot.of(i).0, |b| (i..end).for_each(|i| b[spot.of(i).1] &= 0x7F))?;
            i = end;
        }
        Ok(())
    }

    fn is_empty(&mut self, set: &Set) -> Got<D, bool> {
        let (mut stream, mut at) = (set.stream(), 0);
        while let Some((_, r)) = self.raw(&mut stream, at)? {
            match r[0] {
                0 => break,
                0x80.. => return Ok(false),
                _ => at += 32,
            }
        }
        Ok(true)
    }

    /// Cerca un nome, e intanto un posto per `rows` righe. Se lo trova, le sue righe finiscono in `set`.
    fn look(&mut self, dir: &mut Dir, name: &Wanted, rows: usize, set: &mut Set) -> Got<D, Look> {
        // La testa e la riga dopo devono stare nello stesso blocco: così si aggiornano con una scrittura sola.
        let lone = |at: u64| at / 32 % (BLOCK as u64 / 32) == BLOCK as u64 / 32 - 1;
        let (mut at, mut run, mut room, mut found) = (0, None, None, None);
        while let Some((block, r)) = self.raw(&mut dir.stream, at)?.filter(|(_, r)| r[0] != 0) {
            if r[0] & 0x80 == 0 {
                if run.is_none() && !lone(at) {
                    run = Some(at);
                }
                if let Some(run) = run && room.is_none() && at + 32 - run == rows as u64 * 32 {
                    room = Some(run);
                }
            } else {
                run = None;
                if r[0] == 0x85 && found.is_none() && (2..SET as u8).contains(&r[1]) {
                    found = self.matches(dir, at, block, r[1] as usize + 1, name, set)?;
                }
            }
            at += 32;
        }
        let start = room.or(run).unwrap_or(if lone(at) { at + 32 } else { at });
        Ok(Look { found, room: Room { at: start, filler: start == at + 32, end: at } })
    }

    /// Se il file scritto in `at` si chiama così.
    fn matches(&mut self, dir: &mut Dir, at: u64, block: u64, rows: usize, name: &Wanted, set: &mut Set) -> Got<D, Option<Spot>> {
        let Some((_, r)) = self.raw(&mut dir.stream, at + 32)? else { return Ok(None) };
        if r[0] != 0xC0 || r[3] as usize != name.len || u16_at(&r, 4) != name.hash {
            return Ok(None);
        }
        let Some(mut spot) = self.spot(&mut dir.stream, at, rows)? else { return Ok(None) };
        spot.blocks[0] = block;
        self.rows(&spot, set)?;
        if set.sum() != u16_at(&set.rows[0], 2) {
            return Ok(None);
        }
        Ok(self.same(set, name)?.then_some(spot))
    }

    /// Se le righe portano questo nome. In disparte, perché le serve molta pila e intanto non si fa altro.
    #[inline(never)]
    fn same(&mut self, set: &Set, name: &Wanted) -> Got<D, bool> {
        let mut units = [0; 255];
        let names = set.rows[2..set.len].iter().filter(|r| r[0] == 0xC1).flat_map(|r| r[2..].as_chunks::<2>().0);
        units.iter_mut().zip(names).take(name.len).for_each(|(to, u)| *to = u16::from_le_bytes(*u));
        self.raise(&mut units[..name.len])?;
        Ok(units[..name.len] == name.upper[..name.len])
    }

    /// I blocchi di `rows` righe da `at`, o `None` se la cartella è più corta.
    fn spot(&mut self, stream: &mut Stream, at: u64, rows: usize) -> Got<D, Option<Spot>> {
        let mut spot = Spot { blocks: [0; 3], row: (at / 32 % (BLOCK as u64 / 32)) as u8, rows: rows as u8 };
        for i in 0..(spot.row as usize + rows).div_ceil(BLOCK / 32) {
            let Some((block, _)) = self.place(stream, at + (i * BLOCK) as u64)? else { return Ok(None) };
            spot.blocks[i..].fill(block);
        }
        Ok(Some(spot))
    }

    /// Fa crescere la cartella finché `look` ci sta. Va fatto prima di tutto il resto: può non esserci spazio.
    fn make_room(&mut self, dir: &mut Dir, look: &Look, rows: usize) -> Got<D, ()> {
        // Un file che si aggiorna al suo posto non ne ha bisogno.
        if look.found.is_some_and(|spot| spot.together()) {
            return Ok(());
        }
        while self.place(&mut dir.stream, look.room.at + rows as u64 * 32 - 32)?.is_none() {
            self.grow(dir)?;
        }
        Ok(())
    }

    /// Un cluster in più, vuoto, in fondo a una cartella.
    #[inline(never)]
    fn grow(&mut self, dir: &mut Dir) -> Got<D, ()> {
        let stream = dir.stream;
        let (last, count) = self.tail(&stream)?;
        let size = (count as u64 + 1) * self.cluster();
        if size > EXFAT_MOST {
            return Err(Fault::Full);
        }
        let (cluster, _) = self.claim(1, Some(last + 1))?;
        self.clear(cluster)?;
        let solid = stream.solid && cluster == last + 1;
        if !solid {
            if stream.solid {
                self.chain(stream.first, count)?;
            }
            self.chain(cluster, 1)?;
        }
        self.mark(cluster, 1, true)?;
        if !solid {
            self.link(last, cluster)?;
        }
        match dir.spot {
            None => dir.stream.seen = (0, stream.first),
            Some(spot) => {
                let mut set = Set::EMPTY;
                self.rows(&spot, &mut set)?;
                set.set_body(stream.first, solid, size);
                set.seal();
                self.put_rows(&spot, &set.rows[..2])?;
                dir.stream = Stream::new(stream.first, solid, size);
            }
        }
        Ok(())
    }

    /// Il momento in cui la modifica diventa vera.
    fn commit(&mut self, dir: &mut Dir, look: &Look, set: &mut Set, now: &Stamp) -> Got<D, ()> {
        set.set_changed(now);
        let attributes = set.attributes() | if set.is_dir() { 0 } else { ARCHIVE };
        set.rows[0][4..6].copy_from_slice(&attributes.to_le_bytes());
        set.seal();
        match look.found {
            Some(spot) if spot.together() => self.put_rows(&spot, &set.rows[..2]),
            // A cavallo di due blocchi: se ne scrive una copia altrove, e poi si toglie la vecchia.
            Some(spot) => {
                self.write_new(dir, &look.room, set)?;
                self.erase(&spot)
            }
            None => self.write_new(dir, &look.room, set),
        }
    }

    fn write_new(&mut self, dir: &mut Dir, room: &Room, set: &Set) -> Got<D, ()> {
        let next = room.at + set.len as u64 * 32;
        // Oltre la vecchia fine qualcuno può aver lasciato resti, che ora si leggerebbero.
        if next > room.end && let Some((block, r)) = self.raw(&mut dir.stream, next)? && r[0] != 0 {
            self.edit(Which::Block, block, |b| b[(next % BLOCK as u64) as usize..][..32].fill(0))?;
        }
        let spot = self.spot(&mut dir.stream, room.at, set.len)?.ok_or(Fault::Broken)?;
        self.put_rows(&spot, &set.rows[..set.len])?;
        if room.filler {
            let (block, _) = self.place(&mut dir.stream, room.at - 32)?.ok_or(Fault::Broken)?;
            self.edit(Which::Block, block, |b| {
                b[BLOCK - 32..].fill(0);
                b[BLOCK - 32] = 0x05;
            })?;
        }
        Ok(())
    }

    // --- i nomi ---

    fn wanted<'a>(&mut self, name: &'a str) -> Got<D, Wanted<'a>> {
        let mut w = Wanted { text: name, upper: [0; 255], len: 0, hash: 0 };
        let bad = |c: char| c < ' ' || matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|');
        // Punto e spazio in fondo: Windows li toglie, e poi non trova più il file.
        if name.is_empty() || name.ends_with(['.', ' ']) || name.chars().any(bad) {
            return Err(Fault::BadName);
        }
        for unit in name.encode_utf16() {
            *w.upper.get_mut(w.len).ok_or(Fault::BadName)? = unit;
            w.len += 1;
        }
        self.raise(&mut w.upper[..w.len])?;
        w.hash = w.upper[..w.len].iter().fold(0, |h, u| add(h, &u.to_le_bytes()));
        Ok(w)
    }

    /// In maiuscolo, con la tabella della scheda: Windows cerca i file così. L'ASCII è uguale per tutte.
    fn raise(&mut self, units: &mut [u16]) -> Got<D, ()> {
        let mut plain = true;
        for u in units.iter_mut() {
            match *u {
                0..128 => *u = (*u as u8).to_ascii_uppercase() as u16,
                _ => plain = false,
            }
        }
        if plain {
            return Ok(());
        }
        self.raise_far(units)
    }

    #[inline(never)]
    fn raise_far(&mut self, units: &mut [u16]) -> Got<D, ()> {
        let mut table = self.upcase.ok_or(Fault::ReadOnly)?;
        let mut old = [0; 255];
        old[..units.len()].copy_from_slice(units);
        let (mut at, mut c, mut skip) = (0, 0u32, false);
        while at + 1 < table.size && c < 0x1_0000 {
            let (block, _) = self.place(&mut table, at)?.ok_or(Fault::Broken)?;
            let row = u16_at(self.desk.block.load(&mut self.disk, block)?, (at % BLOCK as u64) as usize);
            at += 2;
            if skip {
                // "Da qui in poi, tanti uguali a sé stessi".
                (c, skip) = (c + row as u32, false);
            } else if row == 0xFFFF && c != 0xFFFF {
                skip = true;
            } else {
                for (to, _) in units.iter_mut().zip(&old).filter(|(_, o)| **o as u32 == c && c >= 128) {
                    *to = row;
                }
                c += 1;
            }
        }
        Ok(())
    }
}

impl Set {
    /// Solo righe che conosciamo: le aggiunte di altri sistemi possono occupare spazio loro.
    fn plain(&self) -> bool {
        self.rows[2..self.len].iter().all(|r| r[0] == 0xC1)
    }
}

impl Spot {
    /// La testa e la riga dopo stanno nello stesso blocco.
    fn together(&self) -> bool {
        (self.row as usize) < BLOCK / 32 - 1
    }
}
