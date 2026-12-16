//! Mette in memoria un'app e i suoi moduli.
//!
//! I file sono ELF a 32 bit per RISC-V, collegati per stare a qualunque indirizzo (`-pie` le app, `-shared` i moduli).
//! Un modulo si chiede per nome con `DT_NEEDED`, come fanno tutti i sistemi: dove cercarlo lo decide chi carica.
//!
//! ```text
//! let file = Elf::parse(bytes)?;                  controlla tutto ciò che userà
//! for name in file.needed() { ... }               quali moduli vuole
//! let a = file.load(base, &mut memory, &[])?;     copia, azzera, aggiusta gli indirizzi
//! let b = other.load(base2, &mut more, &[&a])?;   `other` può chiamare le funzioni di `a`
//! ```
//!
//! **Il file non è affidabile**: può venire da una microSD qualunque. Ogni numero letto si controlla prima di usarlo, e si
//! scrive solo dentro la memoria data. Un file sbagliato dà un errore, mai un panico: lo provano i test con migliaia di file
//! rovinati apposta.

#![no_std]

/// Quanto è grande, al minimo, la separazione tra codice e dati perché il chip li protegga in modo diverso.
pub const GRAIN: u32 = 128;
/// Segmenti caricabili di un file. Il nostro collegatore ne fa due: codice e costanti, dati.
pub const MAX_SEGMENTS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error<'a> {
    /// Non è un ELF a 32 bit per RISC-V, o non è fatto per stare a qualunque indirizzo.
    Format,
    /// Il file dice cose che non tornano: un numero esce dal file o dalla memoria.
    Broken,
    /// Più di [`MAX_SEGMENTS`] segmenti, o due con permessi diversi nella stessa grana.
    Segments,
    /// Un segmento vuole essere insieme scrivibile ed eseguibile.
    WritableCode,
    /// Una correzione di un tipo che non si conosce.
    Relocation(u8),
    /// Manca questa funzione: nessun modulo la offre.
    Missing(&'a str),
    /// La memoria data è più piccola di [`Elf::size`], o comincia a un indirizzo non multiplo di [`Elf::align`].
    Memory,
}

/// Che cosa si può fare con un pezzo di memoria.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rights {
    Read,
    ReadWrite,
    ReadExecute,
}

/// Un segmento: dove va, contando dall'inizio dell'immagine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Segment {
    pub start: u32,
    pub len: u32,
    pub rights: Rights,
    file_at: u32,
    file_len: u32,
}

/// Un file controllato, ancora da caricare.
#[derive(Clone, Copy, Debug)]
pub struct Elf<'a> {
    bytes: &'a [u8],
    entry: u32,
    size: u32,
    align: u32,
    segments: [Segment; MAX_SEGMENTS],
    count: usize,
    /// La tabella dinamica, già nel file.
    dynamic: Dynamic,
}

/// Le voci della tabella dinamica che servono: indirizzi nell'immagine, o zero.
#[derive(Clone, Copy, Default, Debug)]
struct Dynamic {
    at: u32,
    len: u32,
    strings: u32,
    strings_len: u32,
    symbols: u32,
    hash: u32,
    /// Le due tabelle di correzioni: indirizzo e lunghezza.
    fixes: [(u32, u32); 2],
}

fn half(b: &[u8], at: u32) -> Option<u32> {
    let at = at as usize;
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?) as u32)
}

fn word(b: &[u8], at: u32) -> Option<u32> {
    let at = at as usize;
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Una voce di tabella: `base + i * size`, se non trabocca.
fn item(base: u32, i: u32, size: u32) -> Option<u32> {
    base.checked_add(i.checked_mul(size)?)
}

impl<'a> Elf<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error<'a>> {
        // ELF, 32 bit, little endian; tipo ET_DYN (3), macchina RISC-V (243).
        if bytes.get(..6) != Some(&[0x7F, b'E', b'L', b'F', 1, 1]) || half(bytes, 16) != Some(3) || half(bytes, 18) != Some(243) {
            return Err(Error::Format);
        }
        Self::read(bytes).unwrap_or(Err(Error::Broken))
    }

    /// `None` se un numero porta fuori dal file.
    fn read(bytes: &'a [u8]) -> Option<Result<Self, Error<'a>>> {
        let (entry, table) = (word(bytes, 24)?, word(bytes, 28)?);
        let (size, count) = (half(bytes, 42)?, half(bytes, 44)?);
        let none = Segment { start: 0, len: 0, rights: Rights::Read, file_at: 0, file_len: 0 };
        let mut elf = Self { bytes, entry, size: 0, align: GRAIN, segments: [none; MAX_SEGMENTS], count: 0, dynamic: Dynamic::default() };
        if size < 32 {
            return None;
        }
        let mut end = 0;
        for i in 0..count {
            let at = item(table, i, size)?;
            let get = |n| word(bytes, at.checked_add(n)?);
            let (kind, file_at, start, file_len, len, flags, align) = (get(0)?, get(4)?, get(8)?, get(16)?, get(20)?, get(24)?, get(28)?);
            match kind {
                1 if len > 0 => {
                    let rights = match flags & 7 {
                        4 => Rights::Read,
                        6 => Rights::ReadWrite,
                        5 | 1 => Rights::ReadExecute,
                        _ => return Some(Err(Error::WritableCode)),
                    };
                    if elf.count == MAX_SEGMENTS {
                        return Some(Err(Error::Segments));
                    }
                    // In ordine, e due segmenti non si dividono una grana: i permessi valgono per grana intera.
                    if start / GRAIN * GRAIN < end {
                        return Some(Err(Error::Segments));
                    }
                    if file_len > len {
                        return None;
                    }
                    bytes.get(file_at as usize..file_at.checked_add(file_len)? as usize)?;
                    end = start.checked_add(len)?.checked_next_multiple_of(GRAIN)?;
                    if align > 4096 || !align.max(1).is_power_of_two() {
                        return None;
                    }
                    elf.align = elf.align.max(align);
                    elf.segments[elf.count] = Segment { start, len, rights, file_at, file_len };
                    elf.count += 1;
                }
                2 => (elf.dynamic.at, elf.dynamic.len) = (start, file_len),
                _ => {}
            }
        }
        // Un indirizzo è un `i32` per le distanze nel codice, e nessuna app è così grande.
        if elf.count == 0 || end > 1 << 30 {
            return None;
        }
        elf.size = end;
        elf.read_dynamic()?;
        Some(Ok(elf))
    }

    /// I byte del file che finiranno a `at`, fino alla fine del loro segmento.
    fn at(&self, at: u32) -> Option<&'a [u8]> {
        let s = self.segments().iter().find(|s| at >= s.start && at - s.start < s.file_len)?;
        self.bytes.get((s.file_at + (at - s.start)) as usize..(s.file_at + s.file_len) as usize)
    }

    fn entries(&self) -> impl Iterator<Item = (u32, u32)> + 'a {
        let table = self.at(self.dynamic.at).unwrap_or(&[]);
        let table = &table[..table.len().min(self.dynamic.len as usize)];
        table.chunks_exact(8).map(|e| (word(e, 0).unwrap_or(0), word(e, 4).unwrap_or(0))).take_while(|(tag, _)| *tag != 0)
    }

    fn read_dynamic(&mut self) -> Option<()> {
        let mut d = self.dynamic;
        for (tag, value) in self.entries() {
            match tag {
                4 => d.hash = value,
                5 => d.strings = value,
                6 => d.symbols = value,
                10 => d.strings_len = value,
                7 => d.fixes[0].0 = value,
                8 => d.fixes[0].1 = value,
                23 => d.fixes[1].0 = value,
                2 => d.fixes[1].1 = value,
                // Le voci dei simboli e delle correzioni hanno sempre queste misure.
                11 if value != 16 => return None,
                9 if value != 12 => return None,
                // Correzioni nel formato vecchio, senza il numero da sommare: il nostro collegatore non le fa.
                17 => return None,
                _ => {}
            }
        }
        self.dynamic = d;
        Some(())
    }

    fn string(&self, at: u32) -> Option<&'a str> {
        let table = self.at(self.dynamic.strings)?;
        let table = table.get(..table.len().min(self.dynamic.strings_len as usize))?;
        let s = table.get(at as usize..)?;
        core::str::from_utf8(&s[..s.iter().position(|b| *b == 0)?]).ok()
    }

    /// I moduli che vuole, per nome di file.
    pub fn needed(&self) -> impl Iterator<Item = &'a str> {
        let me = *self;
        self.entries().filter(|(tag, _)| *tag == 1).filter_map(move |(_, at)| me.string(at))
    }

    /// Byte di memoria che serviranno, multiplo di [`GRAIN`].
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Di quanto deve essere multiplo l'indirizzo a cui si carica: da [`GRAIN`] a 4096.
    pub fn align(&self) -> u32 {
        self.align
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments[..self.count]
    }

    /// Nome, valore e "c'è davvero" (non solo richiesto) di un simbolo.
    fn symbol(&self, i: u32) -> Option<(&'a str, u32, bool, bool)> {
        let s = self.at(item(self.dynamic.symbols, i, 16)?)?;
        let (name, value) = (word(s, 0)?, word(s, 4)?);
        let weak = *s.get(12)? >> 4 == 2;
        Some((self.string(name)?, value, half(s, 14)? != 0, weak))
    }

    /// Dove sta la funzione `name`, dall'inizio dell'immagine, se questo file la offre.
    fn offer(&self, name: &str) -> Option<u32> {
        if self.dynamic.hash == 0 {
            return None;
        }
        // La tabella classica (`--hash-style=sysv`): quanti cassetti, quante voci, poi le teste e le catene.
        let table = self.at(self.dynamic.hash)?;
        let (buckets, count) = (word(table, 0)?, word(table, 4)?);
        let mut h = 0u32;
        for b in name.bytes() {
            h = (h << 4).wrapping_add(b as u32);
            h = (h ^ (h >> 24 & 0xF0)) & 0x0FFF_FFFF;
        }
        let mut i = word(table, item(8, h.checked_rem(buckets)?, 4)?)?;
        // Al massimo tante volte quante voci: una catena in tondo non deve bloccare il sistema.
        for _ in 0..count {
            if i == 0 {
                return None;
            }
            let (found, value, here, _) = self.symbol(i)?;
            if here && found == name {
                return (value < self.size).then_some(value);
            }
            i = word(table, item(8, buckets.checked_add(i)?, 4)?)?;
        }
        None
    }

    /// Mette il file in `memory`, che l'app vedrà all'indirizzo `base`: copia i segmenti, azzera il resto, corregge gli
    /// indirizzi. Le funzioni che mancano si cercano in `modules`, in ordine.
    ///
    /// `base` è multiplo di [`Elf::align`].
    pub fn load(&self, base: u32, memory: &mut [u8], modules: &[Loaded<'a>]) -> Result<Loaded<'a>, Error<'a>> {
        let memory = memory.get_mut(..self.size as usize).ok_or(Error::Memory)?;
        if base % self.align != 0 || base.checked_add(self.size).is_none() {
            return Err(Error::Memory);
        }
        memory.fill(0);
        for s in self.segments() {
            let from = &self.bytes[s.file_at as usize..][..s.file_len as usize];
            memory[s.start as usize..][..from.len()].copy_from_slice(from);
        }
        for (at, len) in self.dynamic.fixes {
            if len == 0 {
                continue;
            }
            let table = self.at(at).and_then(|t| t.get(..len as usize)).ok_or(Error::Broken)?;
            for fix in table.chunks_exact(12) {
                self.fix(fix, base, memory, modules)?;
            }
        }
        if self.entry != 0 && !self.segments().iter().any(|s| s.rights == Rights::ReadExecute && self.entry >= s.start && self.entry < s.start + s.len) {
            return Err(Error::Broken);
        }
        Ok(Loaded { elf: *self, base })
    }

    fn fix(&self, fix: &[u8], base: u32, memory: &mut [u8], modules: &[Loaded<'a>]) -> Result<(), Error<'a>> {
        let get = |at| word(fix, at).ok_or(Error::Broken);
        let (to, info, plus) = (get(0)?, get(4)?, get(8)?);
        let value = match info as u8 {
            0 => return Ok(()),
            // R_RISCV_RELATIVE: un indirizzo dentro l'immagine.
            3 => base.wrapping_add(plus),
            // R_RISCV_32 e R_RISCV_JUMP_SLOT: l'indirizzo di un simbolo.
            kind @ (1 | 5) => {
                let (name, value, here, weak) = self.symbol(info >> 8).ok_or(Error::Broken)?;
                let found = if here {
                    base.wrapping_add(value)
                } else {
                    match modules.iter().find_map(|m| m.find(name)) {
                        Some(at) => at,
                        None if weak => 0,
                        None => return Err(Error::Missing(name)),
                    }
                };
                found.wrapping_add(if kind == 1 { plus } else { 0 })
            }
            other => return Err(Error::Relocation(other)),
        };
        // Si corregge solo nei dati: il codice resta com'era nel file, e due app non possono farselo cambiare.
        let room = self.segments().iter().any(|s| s.rights == Rights::ReadWrite && to >= s.start && s.len >= 4 && to - s.start <= s.len - 4);
        if !room {
            return Err(Error::Broken);
        }
        memory[to as usize..][..4].copy_from_slice(&value.to_le_bytes());
        Ok(())
    }
}

/// Un file in memoria.
#[derive(Clone, Copy, Debug)]
pub struct Loaded<'a> {
    elf: Elf<'a>,
    base: u32,
}

impl<'a> Loaded<'a> {
    /// Da dove si parte, se è un'app.
    pub fn entry(&self) -> Option<u32> {
        (self.elf.entry != 0).then(|| self.base + self.elf.entry)
    }

    /// L'indirizzo della funzione `name`.
    pub fn find(&self, name: &str) -> Option<u32> {
        self.elf.offer(name).map(|at| self.base.wrapping_add(at))
    }

    /// I pezzi di memoria coi loro permessi: inizio e fine, a grana intera, in ordine.
    pub fn regions(&self) -> impl Iterator<Item = (u32, u32, Rights)> {
        let base = self.base;
        self.elf.segments.into_iter().take(self.elf.count).map(move |s| {
            let end = (s.start + s.len).next_multiple_of(GRAIN);
            (base + s.start / GRAIN * GRAIN, base + end, s.rights)
        })
    }
}
