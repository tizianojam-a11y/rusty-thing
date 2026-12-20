//! Il motore del registratore, senza schermata: registrare ([`Take`]), tagliare e normalizzare ([`cut`]), riascoltare
//! ([`Player`]). I conti sui campioni sono in `rusty_audio::wav`, provati sul PC; qui ci sono i file e il suono.
//!
//! Tutto gira a passi: l'app chiama `step` a ogni quadro, e le scritture e le letture della scheda vanno avanti da sole
//! nel frattempo ([`files::Task`]). Il sistema tiene due secondi di microfono e un secondo di nastro: un quadro lento
//! non perde niente.

use alloc::{boxed::Box, format, string::String, vec::Vec};
use rusty_audio::wav::{self, Cutter, DcBlock, FADE, Format, HEADER_BLOCK, Layout, Reader};
use rusty_sdk::{
    files::{self, Buffer, Draft, Error, File, Task},
    sound,
};

/// Un pezzo di scrittura o di lettura: 64 KB, un terzo di secondo di registrazione, multiplo dei settori.
const CHUNK: usize = 64 * 1024;
/// Il file WAV più lungo: la sua lunghezza sta in 32 bit. Sono più di dodici ore.
const MOST: u64 = u32::MAX as u64 - HEADER_BLOCK as u64;

/// Millesimi di secondo di `bytes` byte del microfono.
pub fn millis(bytes: u64) -> u64 {
    bytes * 1000 / (2 * wav::Format::MIC.rate as u64)
}

type Written = Task<Result<(Draft, Buffer), Error>>;

/// Una registrazione in corso: il microfono acceso, un file in preparazione che compare solo con [`Take::finish`].
pub struct Take {
    draft: Option<Draft>,
    writing: Option<Written>,
    filling: Buffer,
    filled: usize,
    spare: Option<Buffer>,
    /// Byte di suono, scritti e da scrivere.
    pub bytes: u64,
    dc: DcBlock,
    /// Il picco da quando lo si è letto l'ultima volta ([`Take::peak`]).
    peak: u16,
    /// Una scrittura è andata male: la registrazione è finita lì.
    pub failed: Option<Error>,
    /// È arrivata alla lunghezza più grande di un WAV.
    pub full: bool,
}

impl Take {
    /// Accende il microfono e prepara il file nel volume di `folder`. Serve il permesso `mic = yes`.
    pub async fn start(folder: &str) -> Result<Self, Error> {
        sound::listen(true)?;
        let begun = async {
            let mut draft = files::create(folder, 0).await?;
            let mut head = Buffer::new(HEADER_BLOCK);
            head[..HEADER_BLOCK].copy_from_slice(&wav::block_header(Format::MIC, 0));
            draft.write(head, HEADER_BLOCK).await?;
            Ok::<_, Error>(draft)
        };
        let draft = match begun.await {
            Ok(d) => d,
            Err(e) => {
                sound::listen(false).ok();
                return Err(e);
            }
        };
        Ok(Self {
            draft: Some(draft),
            writing: None,
            filling: Buffer::new(CHUNK),
            filled: 0,
            spare: Some(Buffer::new(CHUNK)),
            bytes: 0,
            dc: DcBlock::default(),
            peak: 0,
            failed: None,
            full: false,
        })
    }

    /// A ogni quadro: prende ciò che il microfono ha sentito e, quando un pezzo è pieno, lo manda a scrivere. Mentre si
    /// scrive il pezzo di prima, i campioni aspettano nella coda del sistema.
    pub fn step(&mut self) {
        if let Some(done) = files::poll(&mut self.writing) {
            match done {
                Ok((draft, buffer)) => (self.draft, self.spare) = (Some(draft), Some(buffer)),
                Err(e) => self.failed = Some(e),
            }
        }
        if self.failed.is_some() || self.full {
            return;
        }
        let mut heard = [0i16; 960];
        loop {
            let room = ((CHUNK - self.filled) / 2).min(((MOST - self.bytes) / 2) as usize);
            if room == 0 {
                if self.bytes >= MOST {
                    self.full = true;
                    break;
                }
                if !self.send() {
                    break;
                }
                continue;
            }
            let n = sound::heard(&mut heard[..room.min(960)]);
            if n == 0 {
                break;
            }
            self.dc.run(&mut heard[..n]);
            self.peak = self.peak.max(wav::peak(&heard[..n]).min(32767) as u16);
            for (k, s) in heard[..n].iter().enumerate() {
                self.filling[self.filled + 2 * k..self.filled + 2 * k + 2].copy_from_slice(&s.to_le_bytes());
            }
            self.filled += 2 * n;
            self.bytes += 2 * n as u64;
        }
    }

    /// Manda a scrivere il pezzo pieno, se il file e l'altro pezzo sono liberi.
    fn send(&mut self) -> bool {
        if self.writing.is_some() || self.draft.is_none() || self.spare.is_none() {
            return false;
        }
        let (Some(mut draft), Some(spare)) = (self.draft.take(), self.spare.take()) else { return false };
        let full = core::mem::replace(&mut self.filling, spare);
        let len = core::mem::take(&mut self.filled);
        self.writing = Some(Box::pin(async move {
            let buffer = draft.write(full, len).await?;
            Ok((draft, buffer))
        }));
        true
    }

    /// Il picco da quando lo si è chiesto l'ultima volta, da 0 a 32767: per l'indicatore.
    pub fn peak(&mut self) -> u16 {
        core::mem::take(&mut self.peak)
    }

    /// Millesimi di secondo registrati.
    pub fn millis(&self) -> u64 {
        millis(self.bytes)
    }

    /// Spegne il microfono, scrive il resto e l'intestazione e dà al file il nome `path`; se c'è già, `path` con " 2",
    /// " 3"... prima del `.wav`. Dice il nome che ha avuto.
    pub async fn finish(mut self, path: &str) -> Result<String, Error> {
        self.step();
        sound::listen(false).ok();
        if let Some(e) = self.failed {
            return Err(e);
        }
        let mut draft = match self.writing.take() {
            Some(w) => w.await?.0,
            None => self.draft.take().ok_or(Error::Device)?,
        };
        // Senza suono la riscrittura dell'intestazione non ha niente dopo di sé: un campione di silenzio.
        if self.bytes == 0 {
            self.filling[..2].fill(0);
            self.filled = 2;
            self.bytes = 2;
        }
        if self.filled > 0 {
            let filled = self.filled;
            draft.write(core::mem::replace(&mut self.filling, Buffer::new(1)), filled).await?;
        }
        let mut head = Buffer::new(HEADER_BLOCK);
        head[..HEADER_BLOCK].copy_from_slice(&wav::block_header(Format::MIC, self.bytes as u32));
        draft.patch(head, HEADER_BLOCK, 0).await?;
        save(&mut draft, path).await
    }

    /// Butta la registrazione: il file non compare.
    pub fn cancel(self) {
        sound::listen(false).ok();
    }
}

/// Dà il nome al file, aggiungendo un numero se c'è già.
async fn save(draft: &mut Draft, path: &str) -> Result<String, Error> {
    let (stem, ext) = path.rsplit_once('.').map_or((path, ""), |(s, e)| (s, e));
    for n in 1..100 {
        let name = if n == 1 { String::from(path) } else if ext.is_empty() { format!("{stem} {n}") } else { format!("{stem} {n}.{ext}") };
        match draft.save(&name, None).await {
            Ok(()) => return Ok(name),
            Err(Error::Exists) => continue,
            Err(e) => return Err(e),
        }
    }
    Err(Error::Exists)
}

/// Apre un WAV e dice com'è fatto.
pub async fn open(path: &str) -> Result<(File, Layout), Error> {
    let file = files::open(path).await?;
    let (head, n) = file.read(0, Buffer::new(4096)).await?;
    let layout = wav::parse(&head[..n], file.size).map_err(|_| Error::Format)?;
    Ok((file, layout))
}

/// I byte del suono fra due istanti del file.
fn span(layout: &Layout, from: u32, to: u32) -> (u64, u64) {
    let frame = layout.format.frame() as u64;
    let to = to.min(layout.frames()).max(from);
    (layout.start as u64 + from as u64 * frame, layout.start as u64 + to as u64 * frame)
}

/// Il picco fra due istanti, dopo la conversione a mono: per la normalizzazione.
pub async fn peak(file: &File, layout: &Layout, from: u32, to: u32) -> Result<u32, Error> {
    let (mut at, end) = span(layout, from, to);
    let mut reader = Reader::new(layout.format);
    let (mut room, mut out, mut top) = (Buffer::new(CHUNK), [0i16; 1024], 0);
    while at < end {
        let len = ((end - at) as usize).min(CHUNK);
        let (got, n) = file.read(at, room).await?;
        room = got;
        let mut bytes = &room[..n.min(len)];
        if bytes.is_empty() {
            break;
        }
        at += bytes.len() as u64;
        while !bytes.is_empty() {
            let (took, wrote) = reader.convert(bytes, &mut out);
            top = top.max(wav::peak(&out[..wrote]));
            bytes = &bytes[took..];
        }
        files::breathe().await;
    }
    Ok(top)
}

/// Dove va il risultato di [`cut`].
pub enum Output<'a> {
    /// Un file nuovo con questo nome (con un numero se c'è già).
    New(&'a str),
    /// Al posto del file: o resta quello di prima, o c'è questo.
    Replace(&'a str),
}

/// Tiene il suono fra `from` e `to` (istanti del file), lo porta a mono 48 kHz, con `normalize` lo alza a 1 dB sotto il
/// massimo, sfuma 5 ms ai due tagli e lo scrive. `progress` riceve da 0 a 1000 mentre va. Dice il nome del file.
pub async fn cut(path: &str, from: u32, to: u32, normalize: bool, output: Output<'_>, mut progress: impl FnMut(u32)) -> Result<String, Error> {
    let (file, layout) = open(path).await?;
    let gain = if normalize { wav::normalize_gain(peak(&file, &layout, from, to).await?) } else { 1 << 16 };
    let (start, end) = span(&layout, from, to);
    let mut draft = files::create(match output {
        Output::New(p) | Output::Replace(p) => p,
    }, 0)
    .await?;
    let mut head = Buffer::new(HEADER_BLOCK);
    head[..HEADER_BLOCK].copy_from_slice(&wav::block_header(Format::MIC, 0));
    draft.write(head, HEADER_BLOCK).await?;
    let mut cutter = Cutter::new(layout.format, gain);
    let (mut room, mut out, mut filled, mut written) = (Buffer::new(CHUNK), Buffer::new(CHUNK), 0usize, 0u64);
    let mut samples = [0i16; 1024];
    let mut at = start;
    loop {
        let len = ((end - at) as usize).min(CHUNK);
        let n = if len == 0 {
            0
        } else {
            let (got, n) = file.read(at, room).await?;
            room = got;
            n.min(len)
        };
        let last = n == 0;
        let mut bytes = &room[..n];
        at += n as u64;
        loop {
            let wrote = if last {
                let mut tail = [0i16; FADE];
                let k = cutter.finish(&mut tail);
                samples[..k].copy_from_slice(&tail[..k]);
                k
            } else {
                if bytes.is_empty() {
                    break;
                }
                let (took, wrote) = cutter.feed(bytes, &mut samples);
                bytes = &bytes[took..];
                wrote
            };
            for s in &samples[..wrote] {
                if filled + 2 > CHUNK {
                    out = draft.write(out, filled).await?;
                    written += filled as u64;
                    filled = 0;
                }
                out[filled..filled + 2].copy_from_slice(&s.to_le_bytes());
                filled += 2;
            }
            if last {
                break;
            }
        }
        progress(((at - start) * 1000 / (end - start).max(1)) as u32);
        if last {
            break;
        }
    }
    if filled == 0 && written == 0 {
        out[..2].fill(0);
        filled = 2;
    }
    draft.write(out, filled).await?;
    written += filled as u64;
    let mut head = Buffer::new(HEADER_BLOCK);
    head[..HEADER_BLOCK].copy_from_slice(&wav::block_header(Format::MIC, written as u32));
    draft.patch(head, HEADER_BLOCK, 0).await?;
    match output {
        Output::New(p) => save(&mut draft, p).await,
        Output::Replace(p) => draft.replace(p).await.map(|_| String::from(p)),
    }
}

type Read = Task<Result<(File, Buffer, usize), Error>>;

/// Riascoltare un WAV dal nastro del sistema, da un istante a un altro.
pub struct Player {
    file: Option<File>,
    reading: Option<Read>,
    room: Option<Buffer>,
    layout: Layout,
    reader: Reader,
    /// Il prossimo byte da leggere e dove fermarsi.
    at: u64,
    end: u64,
    /// Campioni pronti che il nastro non ha ancora preso.
    ready: Vec<i16>,
    /// Campioni mandati al nastro, e da quale istante del file si è partiti.
    sent: u64,
    from: u32,
    pub failed: Option<Error>,
}

impl Player {
    pub fn new(file: File, layout: Layout) -> Self {
        Self { file: Some(file), reading: None, room: Some(Buffer::new(CHUNK / 2)), layout, reader: Reader::new(layout.format), at: 0, end: 0, ready: Vec::new(), sent: 0, from: 0, failed: None }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Suona da `from` a `to` (istanti del file), al posto di ciò che suonava.
    pub fn play(&mut self, from: u32, to: u32) {
        sound::tape_stop();
        (self.at, self.end) = span(&self.layout, from, to);
        self.reader = Reader::new(self.layout.format);
        self.ready.clear();
        (self.sent, self.from) = (0, from);
    }

    /// Si ferma subito.
    pub fn stop(&mut self) {
        sound::tape_stop();
        self.end = self.at;
        self.ready.clear();
    }

    /// A ogni quadro: legge avanti e passa i campioni al nastro, finché ce ne stanno.
    pub fn step(&mut self) {
        if let Some(done) = files::poll(&mut self.reading) {
            match done {
                Ok((file, room, n)) => {
                    let n = n.min((self.end.saturating_sub(self.at)) as usize);
                    let mut bytes = &room[..n];
                    let mut out = [0i16; 1024];
                    while !bytes.is_empty() {
                        let (took, wrote) = self.reader.convert(bytes, &mut out);
                        self.ready.extend_from_slice(&out[..wrote]);
                        bytes = &bytes[took..];
                    }
                    self.at += if n == 0 { self.end - self.at } else { n as u64 };
                    (self.file, self.room) = (Some(file), Some(room));
                }
                Err(e) => {
                    self.failed = Some(e);
                    self.end = self.at;
                }
            }
        }
        if !self.ready.is_empty() {
            let n = sound::tape(&self.ready);
            self.ready.drain(..n);
            self.sent += n as u64;
        }
        // Mezzo secondo pronto basta: il nastro ne tiene uno.
        if self.reading.is_none() && self.at < self.end && self.ready.len() < 24_000 {
            if let (Some(file), Some(room)) = (self.file.take(), self.room.take()) {
                let at = self.at;
                self.reading = Some(Box::pin(async move {
                    let (room, n) = file.read(at, room).await?;
                    Ok((file, room, n))
                }));
            }
        }
    }

    /// Suona ancora qualcosa?
    pub fn playing(&self) -> bool {
        self.at < self.end || !self.ready.is_empty() || self.reading.is_some() || sound::tape_left() > 0
    }

    /// L'istante del file che si sente adesso.
    pub fn position(&self) -> u32 {
        let heard = self.sent.saturating_sub(sound::tape_left() as u64);
        self.from + (heard * self.layout.format.rate as u64 / Format::MIC.rate as u64) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_of_microphone_is_a_minute() {
        assert_eq!(millis(2 * 48_000 * 60), 60_000);
    }

    #[test]
    fn the_span_never_leaves_the_sound() {
        let l = Layout { format: Format { channels: 2, rate: 44_100, bits: 16 }, start: 44, bytes: 4000 };
        assert_eq!(span(&l, 0, 1000), (44, 44 + 4000));
        assert_eq!(span(&l, 10, 20), (84, 124));
        assert_eq!(span(&l, 30, 20), (164, 164));
    }
}
