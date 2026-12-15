//! La formattazione veloce in exFAT. Cancella tutto: chi la chiama l'ha già chiesto a chi ne è il padrone.

use crate::{BLOCK, DiskMut, Part, dir::EXFAT_MOST};

/// La tabella delle maiuscole che la specifica raccomanda (paragrafo 7.2.5.1), compressa.
const UPCASE: &[u8; 5836] = include_bytes!("upcase.bin");

/// Come si vuole il volume nuovo.
#[derive(Clone, Copy, Debug)]
pub struct Blank<'a> {
    /// Al massimo 11 lettere: oltre si taglia.
    pub label: &'a str,
    /// Distingue una scheda dall'altra: va bene un numero a caso.
    pub serial: u32,
    /// Blocchi in un cluster, potenza di due; zero è la misura che userebbe Windows.
    pub cluster: u32,
}

/// Un volume che non si può fare.
#[derive(Debug, PartialEq, Eq)]
pub enum Trouble<E> {
    Disk(E),
    /// Meno di un mega, o cluster di una misura che non esiste.
    Size,
}

impl<E> From<E> for Trouble<E> {
    fn from(e: E) -> Self {
        Self::Disk(e)
    }
}

/// Rifà una scheda da capo: una tabella con una partizione sola, come quelle vendute nei negozi, e dentro un
/// volume exFAT vuoto. **Cancella tutto ciò che c'era.**
pub fn renew<D: DiskMut>(disk: &mut D, want: Blank, room: &mut [u8]) -> Result<Part, Trouble<D::Error>> {
    let all = disk.blocks();
    let start = if all >= 1 << 19 { 8192 } else { 2048 };
    let part = Part { start, blocks: all.saturating_sub(start).min(u32::MAX as u64) };
    if part.blocks < 2048 {
        return Err(Trouble::Size);
    }
    // Via la tabella vecchia. Una GPT ne tiene una copia in fondo, e qualcuno la andrebbe a cercare.
    let mut block = [0; BLOCK];
    for at in [0, 1, all - 1] {
        disk.write(at, &block)?;
    }
    format(disk, part, want, room)?;
    block[440..444].copy_from_slice(&want.serial.to_le_bytes());
    // Tipo 7: exFAT. Cilindri e testine non esistono più, ma il posto c'è.
    block[446..454].copy_from_slice(&[0, 0xFE, 0xFF, 0xFF, 7, 0xFE, 0xFF, 0xFF]);
    block[454..458].copy_from_slice(&(part.start as u32).to_le_bytes());
    block[458..462].copy_from_slice(&(part.blocks as u32).to_le_bytes());
    block[510..].copy_from_slice(&[0x55, 0xAA]);
    disk.write(0, &block)?;
    Ok(part)
}

/// Fa di `part` un volume exFAT vuoto. `room` contiene un numero intero di blocchi: più è grande, prima finisce.
///
/// Per prima cosa toglie l'avvio vecchio e per ultima scrive quello nuovo: se ci si ferma a metà la scheda
/// risulta da formattare, mai un misto dei due volumi.
pub fn format<D: DiskMut>(disk: &mut D, part: Part, want: Blank, room: &mut [u8]) -> Result<(), Trouble<D::Error>> {
    let total = part.blocks;
    // Le stesse misure di Windows.
    let cluster = match (want.cluster, total >> 11) {
        (0, 0..=256) => 8,
        (0, 257..=32_768) => 64,
        (0, _) => 256,
        (n, _) => n,
    };
    if total < 2048 || !cluster.is_power_of_two() || cluster > 1 << 16 || room.len() < BLOCK || part.start.checked_add(total).is_none_or(|e| e > disk.blocks()) {
        return Err(Trouble::Size);
    }
    // Le memorie flash si cancellano a pezzi da qualche mega: i dati cominciano all'inizio di uno.
    let big = total >= 1 << 19;
    let (fat, align) = if big { (2048u64, 8192) } else { (32, cluster as u64) };
    let most = ((total - fat) / cluster as u64).min(0xFFFF_FFF5);
    let fat_blocks = ((most + 2) * 4).div_ceil(BLOCK as u64);
    let heap = (part.start + fat + fat_blocks).next_multiple_of(align) - part.start;
    let clusters = (total.saturating_sub(heap) / cluster as u64).min(most) as u32;

    let bytes = cluster as u64 * BLOCK as u64;
    let map_bytes = (clusters as u64).div_ceil(8);
    let map = (2u32, map_bytes.div_ceil(bytes) as u32);
    let upcase = (map.0 + map.1, (UPCASE.len() as u64).div_ceil(bytes) as u32);
    let root = (upcase.0 + upcase.1, 1u32);
    let used = map.1 + upcase.1 + root.1;
    if clusters < used + 1 || fat_blocks > u32::MAX as u64 || heap > u32::MAX as u64 || bytes > EXFAT_MOST {
        return Err(Trouble::Size);
    }
    let place = |c: u32| part.start + heap + (c - 2) as u64 * cluster as u64;

    let mut block = [0; BLOCK];
    for copy in [0, 12] {
        disk.write(part.start + copy, &block)?;
    }
    let whole = room.len() / BLOCK * BLOCK;
    let room = &mut room[..whole];
    room.fill(0);
    for (from, count) in [(part.start + fat, fat_blocks), (place(map.0), used as u64 * cluster as u64)] {
        let mut done = 0;
        while done < count {
            let n = (count - done).min((room.len() / BLOCK) as u64);
            disk.write(from + done, &room[..n as usize * BLOCK])?;
            done += n;
        }
    }

    // La tabella: i tre pezzi occupati, ognuno con la sua fine.
    let mut c = 0;
    while c < 2 + used {
        for (c, to) in (c..2 + used).zip(block.as_chunks_mut::<4>().0) {
            let last = [map, upcase, root].iter().any(|(first, n)| c == first + n - 1);
            *to = match c {
                0 => 0xFFFF_FFF8,
                1 => u32::MAX,
                _ if last => u32::MAX,
                _ => c + 1,
            }
            .to_le_bytes();
        }
        disk.write(part.start + fat + (c / 128) as u64, &block)?;
        (c, block) = (c + 128, [0; BLOCK]);
    }
    let mut i = 0;
    while i < used {
        for i in i..used.min(i + BLOCK as u32 * 8) {
            block[i as usize / 8 % BLOCK] |= 1 << (i % 8);
        }
        disk.write(place(map.0) + (i as usize / 8 / BLOCK) as u64, &block)?;
        (i, block) = (i + BLOCK as u32 * 8, [0; BLOCK]);
    }
    let mut sum = 0u32;
    for (i, piece) in UPCASE.chunks(BLOCK).enumerate() {
        sum = piece.iter().fold(sum, |s, &b| s.rotate_right(1).wrapping_add(b as u32));
        block[..piece.len()].copy_from_slice(piece);
        block[piece.len()..].fill(0);
        disk.write(place(upcase.0) + i as u64, &block)?;
    }

    // La cartella principale: l'etichetta, la mappa, la tabella delle maiuscole.
    block = [0; BLOCK];
    let rows = block.as_chunks_mut::<32>().0;
    rows[0][0] = if want.label.is_empty() { 0x03 } else { 0x83 };
    for (unit, to) in want.label.encode_utf16().zip(rows[0][2..24].as_chunks_mut::<2>().0) {
        *to = unit.to_le_bytes();
    }
    rows[0][1] = want.label.encode_utf16().count().min(11) as u8;
    for (row, kind, first, size) in [(1, 0x81, map.0, map_bytes), (2, 0x82, upcase.0, UPCASE.len() as u64)] {
        rows[row][0] = kind;
        rows[row][20..24].copy_from_slice(&first.to_le_bytes());
        rows[row][24..].copy_from_slice(&size.to_le_bytes());
    }
    rows[2][4..8].copy_from_slice(&sum.to_le_bytes());
    disk.write(place(root.0), &block)?;

    // L'avvio: la copia prima, e il blocco che lo fa riconoscere per ultimo.
    let mut boot = [0; BLOCK];
    boot[..11].copy_from_slice(b"\xEB\x76\x90EXFAT   ");
    boot[64..72].copy_from_slice(&part.start.to_le_bytes());
    boot[72..80].copy_from_slice(&total.to_le_bytes());
    let words = [fat as u32, fat_blocks as u32, heap as u32, clusters, root.0, want.serial];
    for (to, w) in boot[80..104].as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *to = w.to_le_bytes();
    }
    // Versione 1.00, blocchi da 512, una tabella.
    boot[104..106].copy_from_slice(&[0, 1]);
    (boot[108], boot[109], boot[110], boot[111]) = (9, cluster.trailing_zeros() as u8, 1, 0x80);
    boot[112] = (used as u64 * 100 / clusters as u64) as u8;
    boot[120..510].fill(0xF4);
    boot[510..].copy_from_slice(&[0x55, 0xAA]);
    let mut more = [0; BLOCK];
    more[510..].copy_from_slice(&[0x55, 0xAA]);
    let blank = [0; BLOCK];
    let pieces: [&[u8; BLOCK]; 11] = core::array::from_fn(|i| match i {
        0 => &boot,
        1..=8 => &more,
        _ => &blank,
    });
    let sum = pieces.iter().enumerate().fold(0, |s, (i, p)| seal(s, i == 0, *p));
    block.as_chunks_mut::<4>().0.fill(sum.to_le_bytes());
    for copy in [12, 0] {
        disk.write(part.start + copy + 11, &block)?;
        for (i, piece) in pieces.iter().enumerate().rev() {
            disk.write(part.start + copy + i as u64, *piece)?;
        }
    }
    Ok(())
}

/// La somma dei blocchi d'avvio. Nel primo non contano i segni di stato e la percentuale, che cambiano mentre si usa.
pub(crate) fn seal(sum: u32, first: bool, block: &[u8; BLOCK]) -> u32 {
    let counts = |i: usize| !(first && matches!(i, 106 | 107 | 112));
    block.iter().enumerate().filter(|(i, _)| counts(*i)).fold(sum, |s, (_, &b)| s.rotate_right(1).wrapping_add(b as u32))
}
