//! I file WAV del registratore, e ciò che si fa sui campioni: togliere la corrente continua, normalizzare, tagliare,
//! disegnare la forma dell'onda. Senza memoria dinamica: chi chiama dà le fette.
//!
//! Il registratore scrive PCM a 16 bit, mono, 48 kHz ([`Format::MIC`]); per riascoltare si leggono anche gli altri WAV PCM
//! a 8 o 16 bit, mono o stereo, a qualunque frequenza: [`Reader`] li porta a mono 48 kHz.

/// Byte dell'intestazione che scrive [`header`].
pub const HEADER: usize = 44;

/// Com'è fatto il suono di un file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Format {
    pub channels: u16,
    pub rate: u32,
    /// 8 o 16.
    pub bits: u16,
}

impl Format {
    /// Quello del microfono.
    pub const MIC: Self = Self { channels: 1, rate: crate::RATE, bits: 16 };

    /// Byte di un istante, tutti i canali.
    pub const fn frame(&self) -> usize {
        self.channels as usize * self.bits as usize / 8
    }
}

/// L'intestazione di un WAV con `bytes` byte di suono.
pub fn header(format: Format, bytes: u32) -> [u8; HEADER] {
    let mut h = [0; HEADER];
    let frame = format.frame() as u32;
    let mut put = |at: usize, b: &[u8]| h[at..at + b.len()].copy_from_slice(b);
    put(0, b"RIFF");
    put(4, &(36 + bytes).to_le_bytes());
    put(8, b"WAVEfmt ");
    put(16, &16u32.to_le_bytes());
    put(20, &1u16.to_le_bytes());
    put(22, &format.channels.to_le_bytes());
    put(24, &format.rate.to_le_bytes());
    put(28, &(format.rate * frame).to_le_bytes());
    put(32, &(frame as u16).to_le_bytes());
    put(34, &format.bits.to_le_bytes());
    put(36, b"data");
    put(40, &bytes.to_le_bytes());
    h
}

/// Byte del blocco d'intestazione di [`block_header`]: il suono comincia lì, allineato ai settori della scheda.
pub const HEADER_BLOCK: usize = 512;

/// L'intestazione in un blocco da 512 byte: quella di [`header`] con un pezzo `JUNK` che riempie fino al suono. Chi
/// registra la scrive prima a zero e la riscrive alla fine, quando sa quanto è lungo, senza toccare il suono.
pub fn block_header(format: Format, bytes: u32) -> [u8; HEADER_BLOCK] {
    let mut b = [0; HEADER_BLOCK];
    let h = header(format, bytes);
    // RIFF e fmt come sempre, poi `JUNK` lungo quanto manca, poi `data`.
    b[..36].copy_from_slice(&h[..36]);
    let junk = (HEADER_BLOCK - 36 - 8 - 8) as u32;
    b[36..40].copy_from_slice(b"JUNK");
    b[40..44].copy_from_slice(&junk.to_le_bytes());
    let data = HEADER_BLOCK - 8;
    b[data..data + 4].copy_from_slice(b"data");
    b[data + 4..].copy_from_slice(&bytes.to_le_bytes());
    b[4..8].copy_from_slice(&((HEADER_BLOCK - 8) as u32 + bytes).to_le_bytes());
    b
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Non è un WAV.
    NotWav,
    /// È un WAV, ma non PCM a 8 o 16 bit con uno o due canali.
    Unsupported,
    /// Finisce prima del suono.
    Short,
}

/// Dove sta il suono in un file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    pub format: Format,
    /// Il primo byte del suono.
    pub start: u32,
    /// Byte di suono: un numero intero di istanti, e mai oltre la fine del file.
    pub bytes: u32,
}

impl Layout {
    pub fn frames(&self) -> u32 {
        self.bytes / self.format.frame() as u32
    }

    /// La durata in millesimi di secondo.
    pub fn millis(&self) -> u32 {
        (self.frames() as u64 * 1000 / self.format.rate as u64) as u32
    }
}

/// Legge l'inizio di un file lungo `size` byte: `head` ne contiene i primi (basta un centinaio, di più se ci sono pezzi
/// strani prima del suono).
pub fn parse(head: &[u8], size: u64) -> Result<Layout, Error> {
    if head.len() < 12 || &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err(Error::NotWav);
    }
    let u16_at = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let mut at = 12;
    let mut format = None;
    while at + 8 <= head.len() {
        let len = u32_at(at + 4) as usize;
        match &head[at..at + 4] {
            b"fmt " => {
                if len < 16 || at + 8 + 16 > head.len() {
                    return Err(Error::Short);
                }
                let tag = u16_at(at + 8);
                let f = Format { channels: u16_at(at + 10), rate: u32_at(at + 12), bits: u16_at(at + 22) };
                // 0xFFFE è il formato esteso: va bene se dentro c'è PCM, cioè se le misure sono quelle di sempre.
                if !(tag == 1 || tag == 0xFFFE) || !(1..=2).contains(&f.channels) || !(f.bits == 8 || f.bits == 16) || !(4_000..=192_000).contains(&f.rate) {
                    return Err(Error::Unsupported);
                }
                format = Some(f);
            }
            b"data" => {
                let format = format.ok_or(Error::Unsupported)?;
                let start = (at + 8) as u64;
                let room = size.saturating_sub(start);
                let frame = format.frame() as u64;
                let bytes = (len as u64).min(room) / frame * frame;
                return Ok(Layout { format, start: start as u32, bytes: bytes as u32 });
            }
            _ => {}
        }
        // I pezzi hanno lunghezza pari: quelli dispari hanno un byte di riempimento.
        at += 8 + len + (len & 1);
    }
    Err(Error::Short)
}

/// Porta i byte di un file a campioni mono a 48 kHz: media dei canali, e frequenza cambiata per interpolazione lineare.
/// I byte arrivano a pezzi qualunque; lo stato fra un pezzo e l'altro sta qui.
pub struct Reader {
    format: Format,
    /// Posizione del prossimo campione d'uscita fra `last` e il prossimo d'entrata, in 1/65536.
    phase: u32,
    step: u32,
    last: i16,
    /// Un istante a metà fra due pezzi.
    partial: [u8; 4],
    filled: usize,
    started: bool,
}

impl Reader {
    pub fn new(format: Format) -> Self {
        let step = ((format.rate as u64) << 16) / crate::RATE as u64;
        Self { format, phase: 0, step: step as u32, last: 0, partial: [0; 4], filled: 0, started: false }
    }

    fn sample(&self, frame: &[u8]) -> i16 {
        let one = |i: usize| -> i32 {
            match self.format.bits {
                8 => (frame[i] as i32 - 128) << 8,
                _ => i16::from_le_bytes([frame[2 * i], frame[2 * i + 1]]) as i32,
            }
        };
        if self.format.channels == 2 { ((one(0) + one(1)) / 2) as i16 } else { one(0) as i16 }
    }

    /// Converte `bytes` e scrive in `out`; dice quanti byte ha preso e quanti campioni ha scritto. Prende meno byte solo
    /// se `out` è pieno: si richiama col resto.
    pub fn convert(&mut self, bytes: &[u8], out: &mut [i16]) -> (usize, usize) {
        let frame = self.format.frame();
        let (mut took, mut wrote) = (0, 0);
        loop {
            // L'istante d'entrata dopo `last`.
            let next = if self.filled > 0 || bytes.len() - took < frame {
                let need = frame - self.filled;
                let have = (bytes.len() - took).min(need);
                self.partial[self.filled..self.filled + have].copy_from_slice(&bytes[took..took + have]);
                self.filled += have;
                if self.filled < frame {
                    return (took + have, wrote);
                }
                self.filled = 0;
                let s = self.sample(&self.partial[..frame]);
                took += have;
                s
            } else {
                let s = self.sample(&bytes[took..took + frame]);
                took += frame;
                s
            };
            if !self.started {
                (self.last, self.started) = (next, true);
                continue;
            }
            // Escono i campioni che cadono fra `last` e `next`.
            while self.phase < 1 << 16 {
                if wrote == out.len() {
                    // Pieno: l'istante preso torna indietro, se intero in questo pezzo; altrimenti lo si tiene a metà.
                    if took >= frame && self.filled == 0 {
                        return (took - frame, wrote);
                    }
                    return (took, wrote);
                }
                let f = self.phase as i32;
                out[wrote] = (self.last as i32 + (((next as i32 - self.last as i32) * f) >> 16)) as i16;
                wrote += 1;
                self.phase += self.step;
            }
            self.phase -= 1 << 16;
            self.last = next;
            if took == bytes.len() {
                return (took, wrote);
            }
        }
    }
}

/// Toglie la corrente continua del microfono: un passa-alto a un polo, sotto i 20 Hz.
#[derive(Clone, Copy, Default, Debug)]
pub struct DcBlock {
    x: i32,
    /// L'uscita di prima, in 1/256.
    y: i32,
}

impl DcBlock {
    pub fn run(&mut self, samples: &mut [i16]) {
        for s in samples {
            let x = (*s as i32) << 8;
            // y = x - x1 + 0.9974 y1: il polo a 20 Hz a 48 kHz (1 - 2π·20/48000).
            self.y = x - self.x + ((self.y as i64 * 65365) >> 16) as i32;
            self.x = x;
            *s = (self.y >> 8).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        }
    }
}

/// Il picco: il campione più lontano dallo zero, da 0 a 32768.
pub fn peak(samples: &[i16]) -> u32 {
    samples.iter().map(|s| s.unsigned_abs() as u32).max().unwrap_or(0)
}

/// Il guadagno, in 1/65536, che porta `peak` a 1 dB sotto il massimo. Mai più di 64 volte: il silenzio resta silenzio.
pub fn normalize_gain(peak: u32) -> u32 {
    /// 32767 · 10^(-1/20).
    const TOP: u64 = 29_204;
    if peak == 0 {
        return 1 << 16;
    }
    ((TOP << 16) / peak as u64).min(64 << 16) as u32
}

/// Moltiplica per `gain` (in 1/65536), arrotondando, col tetto ai limiti.
pub fn amplify(samples: &mut [i16], gain: u32) {
    for s in samples {
        *s = ((*s as i64 * gain as i64 + (1 << 15)) >> 16).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
    }
}

/// Dissolvenza di `len` campioni all'inizio (in entrata) o alla fine (in uscita): dove si taglia non resta uno scatto.
pub fn fade(samples: &mut [i16], len: usize, entering: bool) {
    let n = len.min(samples.len());
    if n == 0 {
        return;
    }
    let total = samples.len();
    for k in 0..n {
        let i = if entering { k } else { total - 1 - k };
        samples[i] = (samples[i] as i32 * k as i32 / n as i32) as i16;
    }
}

/// Durata delle dissolvenze dove si taglia: 5 ms.
pub const FADE: usize = 240;

/// Il taglio: porta i byte di un pezzo di file a campioni mono 48 kHz ([`Reader`]), li moltiplica per un guadagno
/// ([`normalize_gain`]) e sfuma i primi e gli ultimi [`FADE`]. Gli ultimi li tiene indietro finché non sa che sono gli
/// ultimi: escono con [`Cutter::finish`].
pub struct Cutter {
    reader: Reader,
    gain: u32,
    /// Campioni usciti, per la dissolvenza d'entrata.
    out: usize,
    held: [i16; FADE],
    kept: usize,
}

impl Cutter {
    pub fn new(format: Format, gain: u32) -> Self {
        Self { reader: Reader::new(format), gain, out: 0, held: [0; FADE], kept: 0 }
    }

    /// Converte `bytes` e mette i campioni pronti in `out`; dice quanti byte ha preso e quanti campioni ha scritto. Come
    /// [`Reader::convert`]: con `out` pieno prende meno byte, e si richiama col resto.
    pub fn feed(&mut self, bytes: &[u8], out: &mut [i16]) -> (usize, usize) {
        // Si converte in un pezzo a parte, lasciando in `out` il posto per ciò che esce dalla coda.
        let mut scratch = [0i16; 512];
        let room = out.len().min(scratch.len());
        let (took, got) = self.reader.convert(bytes, &mut scratch[..room]);
        let mut wrote = 0;
        for &s in &scratch[..got] {
            let s = ((s as i64 * self.gain as i64 + (1 << 15)) >> 16).clamp(i16::MIN as i64, i16::MAX as i64) as i16;
            // La coda è piena: il più vecchio esce, e al suo posto entra questo.
            if self.kept == FADE {
                let i = self.out % FADE;
                let mut old = self.held[i];
                if self.out < FADE {
                    old = (old as i32 * self.out as i32 / FADE as i32) as i16;
                }
                out[wrote] = old;
                wrote += 1;
                self.out += 1;
                self.held[i] = s;
            } else {
                self.held[(self.out + self.kept) % FADE] = s;
                self.kept += 1;
            }
        }
        (took, wrote)
    }

    /// Gli ultimi campioni, sfumati fino a zero: al più [`FADE`].
    pub fn finish(&mut self, out: &mut [i16; FADE]) -> usize {
        let n = self.kept;
        for k in 0..n {
            let mut s = self.held[(self.out + k) % FADE] as i32;
            if self.out + k < FADE {
                s = s * (self.out + k) as i32 / FADE as i32;
            }
            out[k] = (s * (n - k) as i32 / n.max(1) as i32) as i16;
        }
        self.out += n;
        self.kept = 0;
        n
    }
}

/// La forma dell'onda per lo schermo: per ognuna delle colonne di `out`, il picco della sua parte di `samples`, da 0 a
/// 32768. Si chiama a pezzi: `from` è il campione da cui comincia il pezzo e `total` quanti ne ha il suono intero.
pub fn overview(samples: &[i16], from: u64, total: u64, out: &mut [u16]) {
    let columns = out.len() as u64;
    if columns == 0 || total == 0 {
        return;
    }
    for (k, s) in samples.iter().enumerate() {
        let c = ((from + k as u64) * columns / total).min(columns - 1) as usize;
        out[c] = out[c].max(s.unsigned_abs().min(32767));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn wav(format: Format, data: &[u8]) -> Vec<u8> {
        let mut f = header(format, data.len() as u32).to_vec();
        f.extend_from_slice(data);
        f
    }

    #[test]
    fn our_header_reads_back() {
        let data: Vec<u8> = (0..960u32).map(|i| i as u8).collect();
        let file = wav(Format::MIC, &data);
        let l = parse(&file, file.len() as u64).unwrap();
        assert_eq!(l, Layout { format: Format::MIC, start: 44, bytes: 960 });
        assert_eq!(l.frames(), 480);
        assert_eq!(l.millis(), 10);
    }

    #[test]
    fn other_chunks_are_skipped_and_a_cut_file_is_measured() {
        let format = Format { channels: 2, rate: 44_100, bits: 16 };
        let h = header(format, 1000);
        let mut file = h[..36].to_vec();
        // Un pezzo `LIST` dispari, col suo byte di riempimento.
        file.extend_from_slice(b"LIST");
        file.extend_from_slice(&5u32.to_le_bytes());
        file.extend_from_slice(b"abcde\0");
        file.extend_from_slice(&h[36..]);
        file.extend_from_slice(&[0; 401]);
        let l = parse(&file, file.len() as u64).unwrap();
        assert_eq!(l.start as usize, 36 + 14 + 8);
        // 401 byte arrivati di 1000: 100 istanti interi da 4 byte.
        assert_eq!(l.bytes, 400);
    }

    #[test]
    fn wrong_files_are_refused() {
        assert_eq!(parse(b"hello world, not a wav", 22), Err(Error::NotWav));
        let mut file = wav(Format { channels: 1, rate: 48_000, bits: 24 }, &[0; 6]);
        assert_eq!(parse(&file, file.len() as u64), Err(Error::Unsupported));
        file = wav(Format::MIC, &[0; 4]);
        file[20] = 3; // virgola mobile
        assert_eq!(parse(&file, file.len() as u64), Err(Error::Unsupported));
    }

    fn convert_all(format: Format, data: &[u8], piece: usize, room: usize) -> Vec<i16> {
        let mut r = Reader::new(format);
        let mut out = Vec::new();
        let mut buf = alloc::vec![0i16; room];
        for mut chunk in data.chunks(piece) {
            while !chunk.is_empty() {
                let (took, wrote) = r.convert(chunk, &mut buf);
                out.extend_from_slice(&buf[..wrote]);
                chunk = &chunk[took..];
                assert!(took > 0 || wrote > 0, "nessun progresso");
            }
        }
        out
    }

    #[test]
    fn the_same_format_passes_unchanged() {
        let samples: Vec<i16> = (0..1000).map(|i| (i * 37 % 2000 - 1000) as i16).collect();
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let out = convert_all(Format::MIC, &data, 333, 64);
        assert_eq!(out[..], samples[..out.len()]);
        assert!(out.len() >= 999);
    }

    #[test]
    fn stereo_44k_becomes_mono_48k_whatever_the_pieces() {
        // Una rampa lenta: dopo la conversione resta una rampa, con 48/44.1 campioni per ogni istante.
        let format = Format { channels: 2, rate: 44_100, bits: 16 };
        let data: Vec<u8> = (0..4410i32).flat_map(|i| {
            let l = (i * 4) as i16;
            let r = (i * 4 + 2) as i16;
            [l.to_le_bytes(), r.to_le_bytes()].concat()
        }).collect();
        let whole = convert_all(format, &data, data.len(), 100_000);
        let bits = convert_all(format, &data, 7, 13);
        assert_eq!(whole, bits);
        assert!((4797..=4800).contains(&whole.len()), "{}", whole.len());
        for (k, w) in whole.windows(2).enumerate() {
            let d = w[1] - w[0];
            assert!((3..=4).contains(&d), "al campione {k} il salto è {d}");
        }
        assert_eq!(whole[0], 1);
    }

    #[test]
    fn eight_bits_are_centred() {
        let format = Format { channels: 1, rate: 48_000, bits: 8 };
        let out = convert_all(format, &[128, 255, 0, 128], 4, 16);
        assert_eq!(out, [0, 127 << 8, -128 << 8]);
    }

    #[test]
    fn the_dc_offset_goes_away_and_the_voice_stays() {
        let mut dc = DcBlock::default();
        // -300 fissi più un 1 kHz di ampiezza 5000.
        let mut s: Vec<i16> = (0..48_000).map(|i| (-300.0 + 5000.0 * libm::sinf(i as f32 * 2.0 * core::f32::consts::PI / 48.0)) as i16).collect();
        dc.run(&mut s);
        let tail = &s[24_000..];
        let mean = tail.iter().map(|&x| x as i64).sum::<i64>() / tail.len() as i64;
        assert!(mean.abs() < 10, "media {mean}");
        assert!((4800..=5100).contains(&peak(tail)), "picco {}", peak(tail));
    }

    #[test]
    fn normalizing_reaches_minus_one_db() {
        let mut s = [1000i16, -2000, 500, 0];
        let gain = normalize_gain(peak(&s));
        amplify(&mut s, gain);
        assert_eq!(peak(&s), 29_204);
        assert_eq!(s[0], 14_602);
        // Il silenzio non diventa rumore enorme.
        assert_eq!(normalize_gain(0), 1 << 16);
        assert_eq!(normalize_gain(10), 64 << 16);
        let mut loud = [32767i16, -32768];
        amplify(&mut loud, 3 << 16);
        assert_eq!(loud, [32767, -32768]);
    }

    #[test]
    fn fades_start_and_end_at_zero() {
        let mut s = [1000i16; 10];
        fade(&mut s, 4, true);
        assert_eq!(&s[..5], &[0, 250, 500, 750, 1000]);
        let mut s = [1000i16; 10];
        fade(&mut s, 4, false);
        assert_eq!(&s[5..], &[1000, 750, 500, 250, 0]);
    }

    #[test]
    fn the_block_header_reads_back_with_the_sound_at_512() {
        let mut file = block_header(Format::MIC, 960).to_vec();
        file.extend((0..960u32).map(|i| i as u8));
        let l = parse(&file, file.len() as u64).unwrap();
        assert_eq!(l, Layout { format: Format::MIC, start: 512, bytes: 960 });
        assert_eq!(u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize, file.len() - 8);
    }

    fn cut_all(format: Format, data: &[u8], gain: u32, piece: usize) -> Vec<i16> {
        let mut c = Cutter::new(format, gain);
        let mut out = Vec::new();
        let mut buf = [0i16; 100];
        for mut chunk in data.chunks(piece) {
            while !chunk.is_empty() {
                let (took, wrote) = c.feed(chunk, &mut buf);
                out.extend_from_slice(&buf[..wrote]);
                chunk = &chunk[took..];
            }
        }
        let mut tail = [0i16; FADE];
        let n = c.finish(&mut tail);
        out.extend_from_slice(&tail[..n]);
        out
    }

    #[test]
    fn a_cut_keeps_every_sample_with_fades_and_gain() {
        let data: Vec<u8> = (0..4800).flat_map(|_| 1000i16.to_le_bytes()).collect();
        let out = cut_all(Format::MIC, &data, 2 << 16, 333);
        // Il primo campione d'entrata fa solo da partenza all'interpolazione: ne escono 4799.
        assert_eq!(out.len(), 4799);
        assert_eq!(out[0], 0);
        assert_eq!(out[FADE / 2], 1000);
        assert_eq!(out[2000], 2000);
        assert_eq!(*out.last().unwrap(), 2000 / FADE as i16);
        assert!(out[out.len() - FADE / 2] < 1100 && out[out.len() - FADE / 2] > 900);
        assert_eq!(out, cut_all(Format::MIC, &data, 2 << 16, data.len()));
    }

    #[test]
    fn a_tiny_cut_still_ends_at_zero() {
        let data: Vec<u8> = (0..50).flat_map(|_| 8000i16.to_le_bytes()).collect();
        let out = cut_all(Format::MIC, &data, 1 << 16, 7);
        assert_eq!(out.len(), 49);
        assert_eq!(out[0], 0);
        assert!(out.iter().all(|s| (0..8000).contains(s)));
    }

    #[test]
    fn the_overview_is_the_same_in_pieces() {
        let s: Vec<i16> = (0..1000).map(|i| if i == 510 { -20000 } else { (i % 100) as i16 }).collect();
        let mut whole = [0u16; 10];
        overview(&s, 0, 1000, &mut whole);
        let mut parts = [0u16; 10];
        for (k, chunk) in s.chunks(77).enumerate() {
            overview(chunk, k as u64 * 77, 1000, &mut parts);
        }
        assert_eq!(whole, parts);
        assert_eq!(whole[5], 20000);
        assert_eq!(whole[0], 99);
    }
}
