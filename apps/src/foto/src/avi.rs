//! Un video MJPEG in un file AVI, scritto mentre si gira: l'intestazione occupa esattamente il primo blocco da 512 byte, e a
//! fine ripresa, quando si sa quanti quadri ci sono, si riscrive al suo posto (`Draft::patch`). In fondo l'indice.
//!
//! Il tempo è fisso, [`FRAME_US`] a quadro: se la camera o la scheda ne perdono uno, l'indice ripete il precedente, e il
//! video dura quanto è durata la ripresa. Così lo leggono Windows, VLC e i telefoni.
//!
//! Il suono del microfono, se c'è, è il secondo flusso: PCM mono a 48 kHz, 16 bit, in pezzi `01wb` fra i quadri.

use alloc::vec::Vec;

/// 30 quadri al secondo.
pub const FRAME_US: u64 = 33_333;
/// L'intestazione, e dove comincia il primo quadro.
pub const HEAD: usize = 512;
/// Dove sta la parola `movi`: gli scostamenti dell'indice contano da lì.
const MOVI: u32 = HEAD as u32 - 4;
/// Il suono: campioni al secondo e byte a campione.
pub const RATE: u32 = 48_000;
const SAMPLE: u32 = 2;

fn put(out: &mut Vec<u8>, words: &[u32]) {
    for w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
}

fn tag(t: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*t)
}

/// L'intestazione di un video `width` × `height` di cui `ix` sa quadri, suono e indice.
pub fn head(width: u32, height: u32, ix: &Index) -> [u8; HEAD] {
    let (frames, movi, biggest, sound) = (ix.frames(), ix.movi, ix.biggest, ix.sound);
    let mut h = Vec::with_capacity(HEAD);
    // Il flusso del suono c'è se c'è suono: un video muto resta com'era.
    let audio = if sound > 0 { 8 + 94 } else { 0 };
    let file = HEAD as u32 + movi + 16 * ix.entries.len() as u32;
    put(&mut h, &[tag(b"RIFF"), file, tag(b"AVI ")]);
    put(&mut h, &[tag(b"LIST"), 192 + audio, tag(b"hdrl")]);
    // MainAVIHeader: AVIF_HASINDEX | AVIF_ISINTERLEAVED.
    let rate = (biggest as u64 * 1_000_000 / FRAME_US) as u32 + if sound > 0 { RATE * SAMPLE } else { 0 };
    let streams = 1 + u32::from(sound > 0);
    let flags = 0x10 | if sound > 0 { 0x100 } else { 0 };
    put(&mut h, &[tag(b"avih"), 56, FRAME_US as u32, rate, 0, flags, frames, 0, streams, biggest, width, height, 0, 0, 0, 0]);
    put(&mut h, &[tag(b"LIST"), 116, tag(b"strl")]);
    // AVIStreamHeader: un quadro ogni `FRAME_US` microsecondi.
    put(&mut h, &[tag(b"strh"), 56, tag(b"vids"), tag(b"MJPG"), 0, 0, 0, FRAME_US as u32, 1_000_000, 0, frames, biggest, u32::MAX, 0]);
    put(&mut h, &[0, width & 0xFFFF | (height & 0xFFFF) << 16]);
    // BITMAPINFOHEADER.
    put(&mut h, &[tag(b"strf"), 40, 40, width, height, 1 | 24 << 16, tag(b"MJPG"), width * height * 3, 0, 0, 0, 0]);
    if sound > 0 {
        put(&mut h, &[tag(b"LIST"), 94, tag(b"strl")]);
        // AVIStreamHeader del suono: scala 1 e frequenza RATE, la lunghezza in campioni; un campione è 2 byte.
        let samples = sound / SAMPLE;
        put(&mut h, &[tag(b"strh"), 56, tag(b"auds"), 0, 0, 0, 0, 1, RATE, 0, samples, RATE * SAMPLE / 4, u32::MAX, SAMPLE, 0, 0]);
        // WAVEFORMATEX: PCM, un canale, 48 kHz, 2 byte a campione, 16 bit, nessuna aggiunta.
        put(&mut h, &[tag(b"strf"), 18, 1 | 1 << 16, RATE, RATE * SAMPLE, SAMPLE | 16 << 16]);
        h.extend_from_slice(&[0, 0]);
    }
    put(&mut h, &[tag(b"JUNK"), 280 - audio]);
    h.resize(HEAD - 12, 0);
    put(&mut h, &[tag(b"LIST"), 4 + movi, tag(b"movi")]);
    h.try_into().expect("512 byte")
}

/// I blocchi della microSD. Ogni pezzo del film finisce a un multiplo: la scheda li prende interi, col DMA dritto dalla
/// memoria dell'app, e scrive i quadri da 200 KB al 20-35% più in fretta (misurato, docs/bench/bench.md).
pub const BLOCK: usize = 512;

/// Quanto riempitivo va dopo `used` byte perché il prossimo pezzo cominci a un blocco: zero, o almeno gli 8 byte della
/// testata `JUNK`, che i lettori saltano.
pub fn junk(used: usize) -> usize {
    let r = used.next_multiple_of(BLOCK) - used;
    if r == 0 || r >= 8 { r } else { r + BLOCK }
}

/// Fa di `room`, lunga almeno 8 byte, un pezzo `JUNK` che la occupa tutta.
pub fn fill_junk(room: &mut [u8]) {
    let len = room.len() as u32 - 8;
    room[..4].copy_from_slice(b"JUNK");
    room[4..8].copy_from_slice(&len.to_le_bytes());
    room[8..].fill(0);
}

/// Quanto occupa nel file un quadro di `len` byte: testata, zero per il pari, riempitivo.
pub fn stored(len: u32) -> usize {
    let body = 8 + len as usize + len as usize % 2;
    body + junk(body)
}

/// Quanto occupa nel file un pezzo di suono di `len` byte.
pub fn stored_sound(len: u32) -> usize {
    let body = 8 + len as usize;
    body + junk(body)
}

/// La testata di un quadro lungo `len` byte, e quanti zeri vanno dopo perché il prossimo cominci pari.
pub fn chunk(len: u32) -> ([u8; 8], usize) {
    let mut c = [0; 8];
    c[..4].copy_from_slice(b"00dc");
    c[4..].copy_from_slice(&len.to_le_bytes());
    (c, (len % 2) as usize)
}

/// La testata di un pezzo di suono di `len` byte (sempre pari).
pub fn sound_chunk(len: u32) -> [u8; 8] {
    let mut c = [0; 8];
    c[..4].copy_from_slice(b"01wb");
    c[4..].copy_from_slice(&len.to_le_bytes());
    c
}

/// L'indice, man mano: per ogni quadro del tempo, dov'è nel file il quadro da mostrare; e i pezzi di suono, nell'ordine
/// in cui stanno nel file.
#[derive(Default)]
pub struct Index {
    /// Suono o quadro, scostamento da `movi` e lunghezza.
    pub entries: Vec<(bool, u32, u32)>,
    /// Quadri nell'indice, ripetuti compresi.
    video: usize,
    /// Byte di suono.
    pub sound: u32,
    /// Byte dei quadri scritti, testate comprese.
    pub movi: u32,
    pub biggest: u32,
    /// Quando è arrivato il primo quadro.
    start: Option<u64>,
}

impl Index {
    /// Un quadro di `len` byte, arrivato all'istante `at`, scritto subito dopo i precedenti col suo riempitivo. Dice quante volte conta: più di
    /// una se ne sono saltati, zero se è arrivato prima del suo turno.
    pub fn add(&mut self, len: u32, at: u64) -> usize {
        let start = *self.start.get_or_insert(at);
        let slot = ((at - start + FRAME_US / 2) / FRAME_US) as usize;
        let place = (false, HEAD as u32 - MOVI + self.movi, len);
        self.movi += stored(len) as u32;
        self.biggest = self.biggest.max(len);
        let times = (slot + 1).saturating_sub(self.video).max(usize::from(self.video == 0));
        for _ in 0..times {
            self.entries.push(place);
        }
        self.video += times;
        times
    }

    /// Un pezzo di suono di `len` byte, scritto subito dopo ciò che c'è già.
    pub fn add_sound(&mut self, len: u32) {
        self.entries.push((true, HEAD as u32 - MOVI + self.movi, len));
        self.movi += stored_sound(len) as u32;
        self.sound += len;
    }

    /// L'indice da scrivere in fondo: `idx1` e le sue voci.
    pub fn tail(&self) -> Vec<u8> {
        let mut t = Vec::with_capacity(8 + 16 * self.entries.len());
        put(&mut t, &[tag(b"idx1"), 16 * self.entries.len() as u32]);
        for &(sound, at, len) in &self.entries {
            put(&mut t, &[tag(if sound { b"01wb" } else { b"00dc" }), 0x10, at, len]);
        }
        t
    }

    pub fn frames(&self) -> u32 {
        self.video as u32
    }

    /// Quanto dura, in millisecondi.
    pub fn millis(&self) -> u64 {
        self.video as u64 * FRAME_US / 1000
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

/// Le voci dell'indice che sono suono, nell'ordine del file: dove (dalla parola `movi`) e quanti byte.
pub fn sounds(index: &[u8]) -> Vec<(u32, u32)> {
    index
        .chunks_exact(16)
        .filter(|e| e[2..4] == *b"wb")
        .map(|e| (u32::from_le_bytes(e[8..12].try_into().unwrap()), u32::from_le_bytes(e[12..16].try_into().unwrap())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    /// Come fa l'app: dopo ogni pezzo il riempitivo, contando da dove comincia il primo quadro.
    fn pad_to_block(movi: &mut Vec<u8>) {
        let mut z = alloc::vec![0; junk(movi.len())];
        if !z.is_empty() {
            fill_junk(&mut z);
        }
        movi.extend(z);
    }

    #[test]
    fn il_riempitivo_porta_al_blocco() {
        assert_eq!([junk(0), junk(512), junk(504), junk(505), junk(511), junk(1)], [0, 0, 8, 519, 513, 511]);
        for len in [0u32, 1, 7, 495, 496, 497, 503, 504, 1000, 204_799] {
            assert_eq!(stored(len) % BLOCK, 0);
            assert_eq!(stored_sound(len * 2) % BLOCK, 0);
        }
        let mut j = [9u8; 20];
        fill_junk(&mut j);
        assert_eq!((&j[..4], u32_at(&j, 4), &j[8..]), (&b"JUNK"[..], 12, &[0u8; 12][..]));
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
            pad_to_block(&mut movi);
        }
        let head = head(1288, 728, &ix);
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
            assert_eq!(chunk % BLOCK, 0, "ogni quadro comincia a un blocco");
            assert_eq!(u32_at(&file, chunk + 4) as usize, len);
            assert_eq!(file[chunk + 8], 0);
        }
    }

    /// Col suono: due flussi, l'intestazione resta di 512 byte, i pezzi `01wb` stanno nell'indice al loro posto.
    #[test]
    fn un_video_col_suono_si_regge() {
        let mut ix = Index::default();
        let mut movi = Vec::new();
        for i in 0..4u64 {
            let j: Vec<u8> = (0..1001).map(|b| b as u8).collect();
            let (c, pad) = chunk(j.len() as u32);
            ix.add(j.len() as u32, i * FRAME_US);
            movi.extend(c);
            movi.extend(&j);
            movi.extend(core::iter::repeat_n(0, pad));
            pad_to_block(&mut movi);
            let pcm = [7u8; 3200];
            ix.add_sound(pcm.len() as u32);
            movi.extend(sound_chunk(pcm.len() as u32));
            movi.extend(pcm);
            pad_to_block(&mut movi);
        }
        let mut file = head(1288, 728, &ix).to_vec();
        file.extend(&movi);
        file.extend(ix.tail());
        assert_eq!(u32_at(&file, 4) as usize, file.len() - 8);
        assert_eq!(u32_at(&file, 16), 294, "hdrl");
        assert_eq!(u32_at(&file, 32 + 24), 2, "due flussi");
        assert_eq!(&file[212..216], b"LIST");
        assert_eq!(&file[220..224], b"strl");
        assert_eq!(&file[232..236], b"auds");
        // Frequenza, lunghezza in campioni, grandezza del campione.
        assert_eq!((u32_at(&file, 256), u32_at(&file, 264), u32_at(&file, 276)), (RATE, 4 * 1600, 2));
        assert_eq!(&file[288..292], b"strf");
        assert_eq!(u32_at(&file, 300), RATE);
        assert_eq!(&file[314..318], b"JUNK");
        assert_eq!(&file[500..504], b"LIST");
        assert_eq!(&file[508..512], b"movi");
        let idx = HEAD + movi.len();
        let m = movie(&file, file.len() as u64).expect("si legge");
        assert_eq!(m.index.0 as usize, idx + 8);
        assert_eq!(frames(&file[idx + 8..]).len(), 4);
        assert_eq!(sounds(&file[idx + 8..]).iter().map(|s| s.1).sum::<u32>(), 4 * 3200);
        for e in 0..8 {
            let entry = &file[idx + 8 + e * 16..];
            let at = MOVI as usize + u32_at(entry, 8) as usize;
            assert_eq!(&file[at..at + 4], &entry[..4]);
            assert_eq!(at % BLOCK, 0);
            assert_eq!(&entry[..4], if e % 2 == 1 { b"01wb" } else { b"00dc" });
        }
    }
}
