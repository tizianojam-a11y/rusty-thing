//! Un video MJPEG in un file AVI, scritto mentre si gira: l'intestazione occupa esattamente il primo blocco da 512 byte, e a
//! fine ripresa, quando si sa quanti quadri ci sono, si riscrive al suo posto (`Draft::patch`). In fondo l'indice.
//!
//! Il tempo è fisso, [`FRAME_US`] a quadro: se la camera o la scheda ne perdono uno, l'indice ripete il precedente, e il
//! video dura quanto è durata la ripresa. Così lo leggono Windows, VLC e i telefoni.

use alloc::vec::Vec;

/// 30 quadri al secondo.
pub const FRAME_US: u64 = 33_333;
/// L'intestazione, e dove comincia il primo quadro.
pub const HEAD: usize = 512;
/// Dove sta la parola `movi`: gli scostamenti dell'indice contano da lì.
const MOVI: u32 = HEAD as u32 - 4;

fn put(out: &mut Vec<u8>, words: &[u32]) {
    for w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
}

fn tag(t: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*t)
}

/// L'intestazione di un video di `frames` quadri `width` × `height`, con i quadri lunghi in tutto `movi` byte (testate
/// comprese) e un indice di `frames` voci dopo. Il quadro più grande è `biggest` byte.
pub fn head(width: u32, height: u32, frames: u32, movi: u32, biggest: u32) -> [u8; HEAD] {
    let mut h = Vec::with_capacity(HEAD);
    let file = 4 + (8 + 192) + (8 + 280) + (8 + 4 + movi) + (8 + 16 * frames);
    put(&mut h, &[tag(b"RIFF"), file, tag(b"AVI ")]);
    put(&mut h, &[tag(b"LIST"), 192, tag(b"hdrl")]);
    // MainAVIHeader: AVIF_HASINDEX.
    let rate = (biggest as u64 * 1_000_000 / FRAME_US) as u32;
    put(&mut h, &[tag(b"avih"), 56, FRAME_US as u32, rate, 0, 0x10, frames, 0, 1, biggest, width, height, 0, 0, 0, 0]);
    put(&mut h, &[tag(b"LIST"), 116, tag(b"strl")]);
    // AVIStreamHeader: un quadro ogni `FRAME_US` microsecondi.
    put(&mut h, &[tag(b"strh"), 56, tag(b"vids"), tag(b"MJPG"), 0, 0, 0, FRAME_US as u32, 1_000_000, 0, frames, biggest, u32::MAX, 0]);
    put(&mut h, &[0, width & 0xFFFF | (height & 0xFFFF) << 16]);
    // BITMAPINFOHEADER.
    put(&mut h, &[tag(b"strf"), 40, 40, width, height, 1 | 24 << 16, tag(b"MJPG"), width * height * 3, 0, 0, 0, 0]);
    put(&mut h, &[tag(b"JUNK"), 280]);
    h.resize(HEAD - 12, 0);
    put(&mut h, &[tag(b"LIST"), 4 + movi, tag(b"movi")]);
    h.try_into().expect("512 byte")
}

/// La testata di un quadro lungo `len` byte, e quanti zeri vanno dopo perché il prossimo cominci pari.
pub fn chunk(len: u32) -> ([u8; 8], usize) {
    let mut c = [0; 8];
    c[..4].copy_from_slice(b"00dc");
    c[4..].copy_from_slice(&len.to_le_bytes());
    (c, (len % 2) as usize)
}

/// L'indice, man mano: per ogni quadro del tempo, dov'è nel file il quadro da mostrare.
#[derive(Default)]
pub struct Index {
    /// Scostamento da `movi` e lunghezza.
    pub entries: Vec<(u32, u32)>,
    /// Byte dei quadri scritti, testate comprese.
    pub movi: u32,
    pub biggest: u32,
    /// Quando è arrivato il primo quadro.
    start: Option<u64>,
}

impl Index {
    /// Un quadro di `len` byte, arrivato all'istante `at`, scritto subito dopo i precedenti. Dice quante volte conta: più di
    /// una se ne sono saltati, zero se è arrivato prima del suo turno.
    pub fn add(&mut self, len: u32, at: u64) -> usize {
        let start = *self.start.get_or_insert(at);
        let slot = ((at - start + FRAME_US / 2) / FRAME_US) as usize;
        let place = (HEAD as u32 - MOVI + self.movi, len);
        self.movi += 8 + len + len % 2;
        self.biggest = self.biggest.max(len);
        let times = (slot + 1).saturating_sub(self.entries.len()).max(usize::from(self.entries.is_empty()));
        for _ in 0..times {
            self.entries.push(place);
        }
        times
    }

    /// L'indice da scrivere in fondo: `idx1` e le sue voci.
    pub fn tail(&self) -> Vec<u8> {
        let mut t = Vec::with_capacity(8 + 16 * self.entries.len());
        put(&mut t, &[tag(b"idx1"), 16 * self.entries.len() as u32]);
        for &(at, len) in &self.entries {
            put(&mut t, &[tag(b"00dc"), 0x10, at, len]);
        }
        t
    }

    pub fn frames(&self) -> u32 {
        self.entries.len() as u32
    }

    /// Quanto dura, in millisecondi.
    pub fn millis(&self) -> u64 {
        self.entries.len() as u64 * FRAME_US / 1000
    }
}

/// Un video da guardare: quanto dura un quadro, quanto è grande, e dove stanno i quadri.
#[derive(Debug, Default)]
pub struct Movie {
    pub frame_us: u32,
    pub width: u32,
    pub height: u32,
    /// Dove sta la parola `movi`: da lì contano le voci dell'indice.
    pub movi: u64,
    /// Dove comincia l'indice, e quanto è lungo.
    pub index: (u64, u32),
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Legge l'inizio del file: almeno fino alla lista `movi`. `None` se non è un AVI che si capisce.
pub fn movie(head: &[u8], size: u64) -> Option<Movie> {
    if head.get(..4)? != b"RIFF" || head.get(8..12)? != b"AVI " {
        return None;
    }
    let mut m = Movie::default();
    let mut at = 12usize;
    loop {
        let (id, len) = (head.get(at..at + 4)?, word(head, at + 4)? as usize);
        if id == b"LIST" && head.get(at + 8..at + 12)? == b"hdrl" {
            // La prima voce di `hdrl` è `avih`.
            let avih = at + 12;
            if head.get(avih..avih + 4)? == b"avih" {
                (m.frame_us, m.width, m.height) = (word(head, avih + 8)?, word(head, avih + 8 + 32)?, word(head, avih + 8 + 36)?);
            }
        }
        if id == b"LIST" && head.get(at + 8..at + 12)? == b"movi" {
            m.movi = at as u64 + 8;
            let end = at as u64 + 8 + len as u64 + (len as u64 & 1);
            // Dopo i quadri, l'indice.
            m.index = (end + 8, 0);
            return (end < size).then_some(m);
        }
        at += 8 + len + (len & 1);
    }
}

/// Le voci dell'indice che sono quadri: dove (dalla parola `movi`, testata compresa) e quanto è lungo il JPEG.
pub fn frames(index: &[u8]) -> Vec<(u32, u32)> {
    index
        .chunks_exact(16)
        .filter(|e| e[2..4] == *b"dc" || e[2..4] == *b"db")
        .map(|e| (u32::from_le_bytes(e[8..12].try_into().unwrap()), u32::from_le_bytes(e[12..16].try_into().unwrap())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    /// Un file intero, come lo scrive l'app, si regge: ogni lista ha la lunghezza giusta e l'indice punta ai quadri.
    #[test]
    fn un_video_si_regge() {
        let mut ix = Index::default();
        let mut movi = Vec::new();
        let jpegs: Vec<Vec<u8>> = (0..5).map(|i| (0..(1000 + i * 7)).map(|b| b as u8).collect()).collect();
        // Il terzo arriva in ritardo di due quadri: il secondo si ripete.
        for (i, (j, at)) in jpegs.iter().zip([0, 33_000, 133_000, 166_000, 200_000]).enumerate() {
            let (c, pad) = chunk(j.len() as u32);
            assert_eq!(ix.add(j.len() as u32, at), if i == 2 { 3 } else { 1 });
            movi.extend(c);
            movi.extend(j);
            movi.extend(core::iter::repeat_n(0, pad));
        }
        let head = head(1288, 728, ix.frames(), ix.movi, ix.biggest);
        let mut file = head.to_vec();
        file.extend(&movi);
        file.extend(ix.tail());
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(u32_at(&file, 4) as usize, file.len() - 8);
        assert_eq!(&file[12..16], b"LIST");
        assert_eq!(&file[212..216], b"JUNK");
        assert_eq!(&file[500..504], b"LIST");
        assert_eq!(&file[508..512], b"movi");
        assert_eq!(u32_at(&file, 504) as usize, 4 + movi.len());
        assert_eq!(ix.frames(), 7);
        assert_eq!(u32_at(&file, 32 + 16), 7);
        let idx = HEAD + movi.len();
        assert_eq!(&file[idx..idx + 4], b"idx1");
        let m = movie(&file, file.len() as u64).expect("si legge");
        assert_eq!((m.frame_us, m.width, m.height, m.movi), (FRAME_US as u32, 1288, 728, MOVI as u64));
        assert_eq!(m.index.0 as usize, idx + 8);
        let list = frames(&file[idx + 8..]);
        assert_eq!(list.len(), 7);
        assert_eq!(list[2], list[3], "il quadro in ritardo si ripete");
        for e in 0..7 {
            let (at, len) = (u32_at(&file, idx + 8 + e * 16 + 8) as usize, u32_at(&file, idx + 8 + e * 16 + 12) as usize);
            let chunk = MOVI as usize + at;
            assert_eq!(&file[chunk..chunk + 4], b"00dc");
            assert_eq!(u32_at(&file, chunk + 4) as usize, len);
            assert_eq!(file[chunk + 8], 0);
        }
    }
}
