//! Dove cominciano i volumi: GPT, MBR, o nessuna tabella.

use crate::{BLOCK, Disk, Fault, Format, boot::identify, u32_at, u64_at};

/// Un volume: da quale blocco, e quanti.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub start: u64,
    pub blocks: u64,
}

const MOST: usize = 16;

/// I volumi trovati, al massimo sedici: su una scheda ce n'è quasi sempre uno.
#[derive(Clone, Copy, Debug)]
pub struct Parts {
    list: [Part; MOST],
    len: usize,
}

impl Parts {
    pub const NONE: Self = Self { list: [Part { start: 0, blocks: 0 }; MOST], len: 0 };

    /// Tiene solo ciò che sta nel disco.
    fn push(&mut self, start: u64, blocks: u64, disk: u64) {
        if self.len < MOST && start > 0 && blocks > 0 && start.checked_add(blocks).is_some_and(|end| end <= disk) {
            self.list[self.len] = Part { start, blocks };
            self.len += 1;
        }
    }
}

impl core::ops::Deref for Parts {
    type Target = [Part];

    fn deref(&self) -> &[Part] {
        &self.list[..self.len]
    }
}

/// Cerca i volumi.
pub fn parts<D: Disk>(disk: &mut D) -> Result<Parts, Fault<D::Error>> {
    let size = disk.blocks();
    let mut block = [0; BLOCK];
    disk.read(0, &mut block)?;
    // Prima il formato: un volume senza tabella ha la stessa firma di una tabella.
    if identify(&block) != Format::Other {
        return Ok(Parts { len: 1, list: [Part { start: 0, blocks: size }; MOST] });
    }
    if block[510..] != [0x55, 0xAA] {
        return Ok(Parts::NONE);
    }
    let mut found = Parts::NONE;
    let mut extended = None;
    let first = block;
    for (kind, start, blocks) in records(&first) {
        match kind {
            0 => {}
            // "Qui comanda GPT". Se la prima copia è rovinata, la seconda è nell'ultimo blocco.
            0xEE => {
                for header in [1, size.saturating_sub(1)] {
                    if let Some(found) = guid(disk, header, &mut block)? {
                        return Ok(found);
                    }
                }
                return Err(Fault::Broken);
            }
            0x05 | 0x0F | 0x85 => extended = Some((start, blocks)),
            _ => found.push(start, blocks, size),
        }
    }
    // I volumi oltre il quarto: ogni anello ne descrive uno, e dice dov'è il prossimo.
    if let Some((base, total)) = extended {
        let mut at = base;
        for _ in 0..MOST {
            if at >= size {
                break;
            }
            disk.read(at, &mut block)?;
            if block[510..] != [0x55, 0xAA] {
                break;
            }
            let mut pair = records(&block);
            let (Some(one), Some(next)) = (pair.next(), pair.next()) else { break };
            if one.0 != 0 {
                found.push(at + one.1, one.2, size);
            }
            if next.0 == 0 || next.1 == 0 || next.1 >= total {
                break;
            }
            at = base + next.1;
        }
    }
    Ok(found)
}

/// Le quattro righe di una tabella MBR: tipo, inizio, blocchi.
fn records(block: &[u8; BLOCK]) -> impl Iterator<Item = (u8, u64, u64)> {
    block[446..510].as_chunks::<16>().0.iter().map(|r| (r[4], u32_at(r, 8) as u64, u32_at(r, 12) as u64))
}

/// La tabella GPT la cui intestazione è in `at`, se è sana.
fn guid<D: Disk>(disk: &mut D, at: u64, block: &mut [u8; BLOCK]) -> Result<Option<Parts>, Fault<D::Error>> {
    disk.read(at, block)?;
    let length = u32_at(block, 12) as usize;
    if &block[..8] != b"EFI PART" || !(92..=BLOCK).contains(&length) || u64_at(block, 24) != at {
        return Ok(None);
    }
    let said = u32_at(block, 16);
    block[16..20].fill(0);
    if crc32(u32::MAX, &block[..length]) != !said {
        return Ok(None);
    }
    let (list, count, width) = (u64_at(block, 72), u32_at(block, 80) as usize, u32_at(block, 84) as usize);
    let said = u32_at(block, 88);
    // 128 byte a riga, o un suo raddoppio: oltre il blocco non ne esistono.
    if ![128, 256, 512].contains(&width) || count > 1024 {
        return Ok(None);
    }
    let mut found = Parts::NONE;
    let mut crc = u32::MAX;
    let mut left = count * width;
    for at in list.. {
        if left == 0 {
            break;
        }
        if at >= disk.blocks() {
            return Ok(None);
        }
        disk.read(at, block)?;
        let here = &block[..left.min(BLOCK)];
        crc = crc32(crc, here);
        left -= here.len();
        for r in here.chunks_exact(width) {
            // Tipo a zero: riga vuota. L'ultimo blocco è compreso.
            let (first, last) = (u64_at(r, 32), u64_at(r, 40));
            if r[..16] != [0; 16] && last >= first {
                found.push(first, (last - first).saturating_add(1), disk.blocks());
            }
        }
    }
    Ok((crc == !said).then_some(found))
}

/// Un pezzo del controllo CRC-32 di GPT: si parte da `u32::MAX`, e alla fine si nega.
fn crc32(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = crc >> 1 ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    crc
}
