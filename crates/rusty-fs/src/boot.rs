//! Il primo blocco di un volume: che formato è, e dov'è ogni cosa.

use crate::{BLOCK, u16_at, u32_at, u64_at};

/// Che cosa c'è in un volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    ExFat,
    Fat32,
    Fat16,
    /// Riconosciuti, e basta (docs/adr/0013).
    Fat12,
    Ntfs,
    Ext,
    Apple,
    Other,
}

/// Dove sono le cose, in blocchi dall'inizio del volume.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub format: Format,
    pub fat: u64,
    pub heap: u64,
    pub cluster_blocks: u32,
    /// Si numerano da 2.
    pub clusters: u32,
    /// Il primo cluster della cartella principale; per FAT16 è un posto fisso.
    pub root: u32,
    pub fixed_root: Option<(u64, u32)>,
}

/// Dal solo primo blocco. [`Format::Ext`] e [`Format::Apple`] si vedono più avanti: [`identify_far`].
pub fn identify(block: &[u8; BLOCK]) -> Format {
    if block[510..] != [0x55, 0xAA] {
        // APFS non ha un settore d'avvio: la sua firma sta dopo l'intestazione del blocco.
        return if &block[32..36] == b"NXSB" { Format::Apple } else { Format::Other };
    }
    match &block[3..11] {
        b"EXFAT   " => Format::ExFat,
        b"NTFS    " => Format::Ntfs,
        _ => fat(block).map_or(Format::Other, |l| l.format),
    }
}

/// Dal terzo blocco, per ciò che il primo non dice.
pub(crate) fn identify_far(third: &[u8; BLOCK]) -> Format {
    match (&third[56..58], &third[..2]) {
        ([0x53, 0xEF], _) => Format::Ext,
        (_, b"H+" | b"HX" | b"BD") => Format::Apple,
        _ => Format::Other,
    }
}

/// `None` se i numeri non stanno in piedi. `blocks` è la grandezza del posto.
pub(crate) fn exfat(b: &[u8; BLOCK], blocks: u64) -> Option<Layout> {
    let (total, fat, fat_blocks) = (u64_at(b, 72), u32_at(b, 80) as u64, u32_at(b, 84) as u64);
    let (heap, clusters, root) = (u32_at(b, 88) as u64, u32_at(b, 92), u32_at(b, 96));
    let (sector, cluster, fats) = (b[108], b[109], b[110]);
    // Blocchi da 512: gli altri esistono solo sui dischi che non sono schede.
    if sector != 9 || cluster > 16 || !(1..=2).contains(&fats) || b[11..64] != [0; 53] {
        return None;
    }
    let cluster_blocks = 1u32 << cluster;
    let end = heap + ((clusters as u64) << cluster);
    let enough = fat_blocks * BLOCK as u64 / 4 >= clusters as u64 + 2;
    let good = total <= blocks && end <= total && fat >= 24 && fat + fat_blocks * fats as u64 <= heap && enough;
    // Con due tabelle il volume dice quale vale.
    let second = fats == 2 && b[106] & 1 == 1;
    (good && clusters > 0 && clusters <= 0xFFFF_FFF5 && (2..clusters + 2).contains(&root)).then_some(Layout {
        format: Format::ExFat,
        fat: fat + if second { fat_blocks } else { 0 },
        heap,
        cluster_blocks,
        clusters,
        root,
        fixed_root: None,
    })
}

/// FAT12, 16 o 32: lo decide il numero di cluster, non la scritta che c'è nel blocco.
pub(crate) fn fat(b: &[u8; BLOCK]) -> Option<Layout> {
    let (cluster, reserved, fats) = (b[13] as u32, u16_at(b, 14) as u64, b[16] as u64);
    let root_entries = u16_at(b, 17) as u64;
    let either = |short: u16, long: u32| if short != 0 { short as u64 } else { long as u64 };
    let total = either(u16_at(b, 19), u32_at(b, 32));
    let fat_blocks = either(u16_at(b, 22), u32_at(b, 36));
    let jump = b[0] == 0xE9 || b[0] == 0xEB;
    if !jump || u16_at(b, 11) as usize != BLOCK || !cluster.is_power_of_two() || reserved == 0 || !(1..=2).contains(&fats) || fat_blocks == 0 {
        return None;
    }
    let root_at = reserved + fats * fat_blocks;
    let root_blocks = (root_entries * 32).div_ceil(BLOCK as u64);
    let heap = root_at + root_blocks;
    let clusters = (total.checked_sub(heap)? / cluster as u64) as u32;
    let (format, width) = match clusters {
        0 => return None,
        1..4085 => (Format::Fat12, 0),
        4085..65525 => (Format::Fat16, 2),
        65525..=0x0FFF_FFF5 => (Format::Fat32, 4),
        _ => return None,
    };
    // Bit 7: si usa una tabella sola, e dice quale. Vale solo per FAT32.
    let flags = u16_at(b, 40) as u64;
    let active = if format == Format::Fat32 && flags & 0x80 != 0 { flags & 0xF } else { 0 };
    let root = if format == Format::Fat32 { u32_at(b, 44) } else { 0 };
    let good = fat_blocks * BLOCK as u64 >= (clusters as u64 + 2) * width && active < fats;
    let rooted = if format == Format::Fat32 { root_entries == 0 && (2..clusters + 2).contains(&root) } else { root_entries > 0 };
    (good && rooted).then_some(Layout {
        format,
        fat: reserved + active * fat_blocks,
        heap,
        cluster_blocks: cluster,
        clusters,
        root,
        fixed_root: (format != Format::Fat32).then_some((root_at, root_blocks as u32)),
    })
}
