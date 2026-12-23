//! La camera: il mirino al centro, che il sistema riempie a ogni quadro senza che l'app ne veda i punti; a destra il
//! pulsante, a sinistra l'ultimo scatto, che apre la galleria.
//!
//! - Una foto è il quadro intero, 1288 × 728, compresso dal chip JPEG e scritto in `Foto/` col nome della data e dell'ora.
//!   Si può scattare subito o con l'autoscatto, 3 o 10 secondi.
//! - Un video è MJPEG in un AVI (`avi`), in `Video/`. Il secondo filo scatta e comprime un quadro dopo l'altro in una
//!   piccola fila di memorie; il primo le scrive sulla microSD mentre ridisegna e sente le dita. Se la scheda resta indietro
//!   un quadro si perde e nel video si ripete il precedente: la durata resta giusta.
//!
//! Le immagini non sono specchiate; l'anteprima sì, come uno specchio, perché la camera guarda chi tiene il tablet.

use crate::{
    Kind, avi,
    store::{self, Shot},
    ui::{self, Gesture, Icon, Rect, W, H},
};
use alloc::{boxed::Box, collections::VecDeque, format, string::String, vec, vec::Vec};
use core::{future::poll_fn, task::Poll};
use rusty_math::{sinf, sqrtf};
use rusty_fx::{Dirty, Mask, Picture as Sprite, Writer, color, dithered};
use rusty_sdk::{
    aside::{self, Shared},
    camera,
    files::{self, Buffer, Error, Task},
    jpeg::{self, Picture as Image},
    log, now, sound,
};

/// Il mirino: dove il sistema mette l'anteprima.
pub const VIEW: Rect = Rect::new((W as i32 - camera::PREVIEW.0 as i32) / 2, 112, camera::PREVIEW.0 as i32, camera::PREVIEW.1 as i32);
/// Il pulsante, a destra a metà del mirino.
const SHUTTER: (i32, i32) = (VIEW.x + VIEW.w + (W as i32 - VIEW.x - VIEW.w) / 2, VIEW.y + VIEW.h / 2);
const SHUTTER_R: i32 = 54;
/// L'autoscatto, sopra il pulsante.
const TIMER: (i32, i32) = (SHUTTER.0, SHUTTER.1 - 128);
const BACK: (i32, i32) = (52, 52);
const BUTTON_R: i32 = 28;
/// L'ultimo scatto, a sinistra: apre la galleria.
pub const LAST: Rect = Rect::new((VIEW.x - 128) / 2, VIEW.y + VIEW.h / 2 - 64, 128, 128);
/// La riga che dice che cosa succede, sotto il mirino.
const STATUS_Y: i32 = VIEW.y + VIEW.h + 46;

/// Qualità delle foto e dei video: un quadro di video deve stare in una memoria da 256 KB.
const PHOTO_Q: u8 = 92;
const VIDEO_Q: u8 = 72;
/// Le memorie dei quadri in fila: con sei la scheda può fermarsi più di 200 ms senza perderne.
/// Memorie per i quadri in attesa, da 256 KB: almeno 6, fino a 16 se c'è posto. La scheda a volte si ferma per mezzo
/// secondo a fare pulizia (misurato, docs/bench/bench.md): 16 quadri coprono quasi un secondo a 17 al secondo.
const QUEUE: (usize, usize) = (6, 16);
/// Memoria lasciata all'app oltre le code.
const SPARE: usize = 2 << 20;
/// Sotto questa qualità il passo della scheda non scende.
const LOWEST_Q: u8 = 40;

fn queue() -> usize {
    let (used, total) = rusty_sdk::memory();
    (total.saturating_sub(used).saturating_sub(SPARE) / Buffer::MOST).clamp(QUEUE.0, QUEUE.1)
}

/// La qualità del prossimo quadro, dato quanti aspettano di essere scritti su `room` memorie: se la scheda resta indietro
/// i quadri si fanno più leggeri, invece di perderli; quando li riprende la qualità torna su, un passo alla volta.
fn pace(quality: u8, waiting: usize, room: usize) -> u8 {
    if waiting * 2 > room {
        quality.saturating_sub(4).max(LOWEST_Q)
    } else if waiting <= 1 {
        (quality + 1).min(VIDEO_Q)
    } else {
        quality
    }
}
/// Quadri del lampo e del volo della miniatura verso la galleria.
const FLASH: u32 = 10;
const FLY: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eye {
    Starting,
    Live,
    Missing,
}

/// Che cosa è successo, per la schermata di sopra.
pub enum Event {
    /// Un file nuovo, con la sua miniatura se c'è già.
    Saved(Shot, Option<Image>),
    Gallery,
    Back,
}

/// Un quadro di video pronto: la memoria, quanti byte scrivere (testata, zero finale e riempitivo compresi), quanto è il
/// JPEG, quando.
struct Ready {
    buffer: Buffer,
    len: usize,
    jpeg: u32,
    at: u64,
}

/// Ciò che i due fili si dicono mentre si gira.
struct Rec {
    on: bool,
    /// Il secondo filo sta scattando: il quadro arriverà.
    busy: bool,
    free: Vec<Buffer>,
    ready: VecDeque<Ready>,
    /// Volte che le memorie erano tutte piene, e se lo sono adesso; l'ultimo errore della camera.
    dropped: u32,
    starved: bool,
    failed: Option<Error>,
    quality: u8,
    /// La qualità più bassa usata, e quante memorie ci sono.
    lowest: u8,
    room: usize,
    /// Byte scritti finora e quadri: per la riga sotto il mirino.
    bytes: u64,
    shots: u32,
}

static REC: Shared<Option<Rec>> = Shared::new(None);

/// Il secondo filo: finché si gira, un quadro dopo l'altro.
fn filmer(side: &mut aside::Side) {
    loop {
        let job = REC.with(|r| {
            let r = r.as_mut()?;
            if !r.on {
                return None;
            }
            match r.free.pop() {
                Some(b) => {
                    (r.busy, r.starved) = (true, false);
                    Some((b, r.quality))
                }
                None => {
                    // Si aspetta che il primo filo ne liberi una: suona lui.
                    r.dropped += u32::from(!r.starved);
                    r.starved = true;
                    None
                }
            }
        });
        let Some((mut buffer, quality)) = job else {
            side.rest();
            continue;
        };
        // Il JPEG va da 128 in poi, dove il chip lo vuole; la testata nei 8 byte prima, poi tutto torna all'inizio.
        let done = side.work(|| camera::snap(&mut buffer[128..], quality));
        let at = now();
        REC.with(|r| {
            let Some(r) = r.as_mut() else { return };
            r.busy = false;
            match done {
                Ok(n) if 128 + n + 1 <= buffer.len() && avi::stored(n as u32) <= buffer.len() => {
                    let (head, pad) = avi::chunk(n as u32);
                    buffer[120..128].copy_from_slice(&head);
                    buffer[128 + n..128 + n + pad].fill(0);
                    buffer.copy_within(120..128 + n + pad, 0);
                    let (body, len) = (8 + n + pad, avi::stored(n as u32));
                    if len > body {
                        avi::fill_junk(&mut buffer[body..len]);
                    }
                    r.ready.push_back(Ready { buffer, len, jpeg: n as u32, at });
                    r.quality = pace(r.quality, r.ready.len(), r.room);
                    r.lowest = r.lowest.min(r.quality);
                }
                Ok(_) | Err(Error::Full) => {
                    // Troppo grande: la prossima volta un po' meno qualità.
                    r.quality = r.quality.saturating_sub(6).max(30);
                    r.free.push(buffer);
                }
                Err(Error::Busy) => r.free.push(buffer),
                Err(e) => {
                    r.failed = Some(e);
                    r.free.push(buffer);
                }
            }
        });
        side.ring();
    }
}

/// Il nome di uno scatto: la data e l'ora, se si sanno.
fn stamp() -> String {
    match rusty_sdk::clock() {
        Some(t) => {
            let d = rusty_time::Zone::from_number(rusty_sdk::zone()).local(t);
            format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}", d.year, d.month, d.day, d.hour, d.minute, d.second)
        }
        // Senza l'ora (acceso senza rete): un nome che lo dice, e `name` aggiunge (2), (3)... Prima erano i
        // millisecondi dall'accensione, un numero che non diceva niente.
        None => String::from("senza data"),
    }
}

/// La cartella, se non c'è.
async fn folder(path: &str) -> Result<(), Error> {
    match files::make_folder(path).await {
        Ok(()) | Err(Error::Exists) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Dà al file un nome libero: `nome.ext`, `nome (2).ext`... Dice il nome scelto.
async fn name(draft: &mut files::Draft, folder: &str, stem: &str, ext: &str) -> Result<String, Error> {
    for n in 1..100 {
        let file = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") };
        match draft.save(&format!("{folder}/{file}"), None).await {
            Ok(()) => return Ok(file),
            Err(Error::Exists) => continue,
            Err(e) => return Err(e),
        }
    }
    Err(Error::Exists)
}

/// Memoria allineata a 128 byte, più grande di un [`Buffer`]: per una foto intera.
#[derive(Clone, Copy)]
#[repr(C, align(128))]
struct Line([u8; 128]);

struct Photo {
    lines: Vec<Line>,
    len: usize,
}

impl Photo {
    fn new(bytes: usize) -> Self {
        Self { lines: vec![Line([0; 128]); bytes / 128], len: 0 }
    }

    fn room(&mut self) -> &mut [u8] {
        // SAFETY: `Line` sono 128 byte senza buchi.
        unsafe { core::slice::from_raw_parts_mut(self.lines.as_mut_ptr().cast(), self.lines.len() * 128) }
    }

    fn data(&self) -> &[u8] {
        // SAFETY: come sopra; `len` sta dentro.
        unsafe { core::slice::from_raw_parts(self.lines.as_ptr().cast(), self.len) }
    }
}

/// Scrive la foto in `Foto/`.
async fn save_photo(photo: Box<Photo>) -> (Box<Photo>, Result<Shot, Error>) {
    let done = async {
        folder(store::PHOTOS).await?;
        let mut draft = files::create("1", photo.len as u64).await?;
        let mut room = Buffer::new(Buffer::MOST);
        for piece in photo.data().chunks(Buffer::MOST) {
            room[..piece.len()].copy_from_slice(piece);
            room = draft.write(room, piece.len()).await?;
        }
        let name = name(&mut draft, store::PHOTOS, &stamp(), "jpg").await?;
        Ok(Shot { name, size: photo.len as u64 })
    }
    .await;
    (photo, done)
}

/// Come è andata una ripresa, per il registro.
/// Byte di suono per pezzo: un quarto di secondo. Pochi pezzi grandi, perché la microSD scrive meglio così.
const SOUND: usize = 24_000;
/// La memoria del suono: un pezzo e quanto arriva mentre si scrive un quadro.
const EAR: usize = 32 << 10;

/// Il microfono mentre si gira. Senza il permesso, o se non risponde, il video resta muto.
///
/// Il suono va a tempo coi quadri: il primo quadro è stato scattato mentre l'app apriva il file (fino a un secondo e
/// mezzo prima di essere scritto, misurato), per cui il microfono si accende subito e al primo quadro si tiene ciò che ha
/// sentito da quell'istante in poi; se si è acceso dopo, davanti va silenzio. Se poi il microfono tace (non manda
/// niente) il suono si allunga di silenzio fino al tempo vero, e alla fine si taglia ciò che va oltre l'ultimo quadro.
/// Prima il suono cominciava quando si scriveva il primo quadro: era avanti e più corto (misurato: 10,4 s su 11,7).
struct Ear {
    on: bool,
    room: Option<Buffer>,
    filled: usize,
    dc: rusty_audio::wav::DcBlock,
    /// Il suono da mettere prima di quello che arriva: ciò che si è sentito dal primo quadro, e il silenzio davanti.
    lead: VecDeque<i16>,
    /// Quando è stato scattato il primo quadro, e i campioni dati da allora.
    start: Option<u64>,
    made: u64,
    /// Per il registro: campioni di silenzio messi perché il microfono taceva, e tagliati in fondo.
    padded: u64,
}

/// Campioni al microsecondo, in conti interi.
fn samples(us: u64) -> u64 {
    us * avi::RATE as u64 / 1_000_000
}

/// Quanto può restare indietro il microfono prima di metterci silenzio: i blocchi arrivano ogni 5 ms, e il task del suono
/// li passa a ogni giro; un quinto di secondo è largo.
const LATE: u64 = avi::RATE as u64 / 5;

impl Ear {
    fn new() -> Self {
        let on = sound::listen(true).is_ok();
        Self { on, room: on.then(|| Buffer::new(8 + EAR + avi::BLOCK + 8)), filled: 0, dc: Default::default(), lead: VecDeque::new(), start: None, made: 0, padded: 0 }
    }

    /// Il primo quadro, scattato all'istante `at`: il suono comincia lì.
    fn begin(&mut self, at: u64) {
        self.start = Some(at);
        if !self.on {
            return;
        }
        let back = samples(now().saturating_sub(at)).min(2 * avi::RATE as u64) as usize;
        // Tutto ciò che è arrivato (la coda del sistema tiene due secondi), e di quello gli ultimi `back` campioni.
        let mut heard = Vec::new();
        let mut s = [0i16; 1024];
        loop {
            let n = sound::heard(&mut s);
            heard.extend_from_slice(&s[..n]);
            if n < s.len() {
                break;
            }
        }
        let silent = back.saturating_sub(heard.len());
        self.lead = core::iter::repeat_n(0, silent).chain(heard[heard.len().saturating_sub(back)..].iter().copied()).collect();
        self.filled = 0;
        log!("video: il primo quadro è di {} ms fa; sentiti {} ms, {} ms di silenzio davanti", back as u64 * 1000 / avi::RATE as u64, heard.len() as u64 * 1000 / avi::RATE as u64, silent as u64 * 1000 / avi::RATE as u64);
    }

    /// Prende ciò che il microfono ha sentito. Dice i byte che aspettano di essere scritti.
    fn hear(&mut self) -> usize {
        let Some(room) = self.room.as_mut() else { return 0 };
        let mut s = [0i16; 1024];
        loop {
            let ask = ((EAR - self.filled) / 2).min(s.len());
            if ask == 0 {
                break;
            }
            let mut n = 0;
            while n < ask
                && let Some(v) = self.lead.pop_front()
            {
                s[n] = v;
                n += 1;
            }
            let quiet = n < ask && {
                let got = sound::heard(&mut s[n..ask]);
                n += got;
                n < ask
            };
            // Il microfono non ha più niente: se è indietro col tempo vero, la differenza diventa silenzio.
            if quiet && let Some(start) = self.start {
                let due = samples(now().saturating_sub(start));
                let have = self.made + n as u64;
                if have + LATE < due {
                    let zeros = ((due - have) as usize).min(ask - n);
                    s[n..n + zeros].fill(0);
                    n += zeros;
                    self.padded += zeros as u64;
                }
            }
            self.dc.run(&mut s[..n]);
            for (o, v) in room[8 + self.filled..8 + self.filled + 2 * n].chunks_exact_mut(2).zip(&s[..n]) {
                o.copy_from_slice(&v.to_le_bytes());
            }
            self.filled += 2 * n;
            self.made += n as u64;
            if n < ask {
                break;
            }
        }
        self.filled
    }

    /// Alla fine: il suono non va oltre i quadri (`frames` posti da [`avi::FRAME_US`]). Dice i campioni tagliati.
    fn finish(&mut self, frames: u32) -> u64 {
        self.hear();
        self.lead.clear();
        let video = samples(frames as u64 * avi::FRAME_US);
        let cut = self.made.saturating_sub(video).min(self.filled as u64 / 2);
        self.filled -= 2 * cut as usize;
        self.made -= cut;
        cut
    }

    /// Scrive il pezzo che aspetta, se è grande abbastanza o se `all`.
    async fn write(&mut self, draft: &mut files::Draft, index: &mut avi::Index, all: bool) -> Result<u64, Error> {
        let len = if all { self.filled } else { self.hear() };
        if len == 0 || len < SOUND && !all {
            return Ok(0);
        }
        let mut room = self.room.take().expect("c'è");
        room[..8].copy_from_slice(&avi::sound_chunk(len as u32));
        let stored = avi::stored_sound(len as u32);
        if stored > 8 + len {
            avi::fill_junk(&mut room[8 + len..stored]);
        }
        index.add_sound(len as u32);
        self.room = Some(draft.write(room, stored).await?);
        self.filled = 0;
        Ok(stored as u64)
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        if self.on {
            sound::listen(false).ok();
        }
    }
}

struct Take {
    shot: Shot,
    millis: u64,
    shots: u32,
    bytes: u64,
    writing: u64,
    /// Il quadro scritto più lentamente, suono compreso, e la qualità più bassa usata.
    slowest: u64,
    lowest: u8,
    starved: u32,
    /// Quanto suono c'è, in millisecondi, e la scrittura più lenta dei primi 30 scatti.
    sound_ms: u64,
    slow_start: u64,
}

/// Gira finché il primo filo non dice basta, scrivendo i quadri man mano.
async fn record() -> Result<Take, Error> {
    // Il microfono per primo: i quadri arrivano già mentre si apre il file, e il loro suono va tenuto.
    let mut ear = Ear::new();
    let opened = now();
    folder(store::VIDEOS).await?;
    let mut draft = files::create("1", 0).await?;
    let made = now();
    let mut head = Buffer::new(avi::HEAD);
    draft.write(Buffer::new(avi::HEAD), avi::HEAD).await?;
    log!("video: file aperto in {} ms, testata scritta in {} ms", (made - opened) / 1000, (now() - made) / 1000);
    let mut index = avi::Index::default();
    let (mut shots, mut bytes, mut writing, mut slowest, mut slow_start) = (0u32, 0u64, 0u64, 0u64, 0u64);
    loop {
        let next = poll_fn(|_| {
            REC.with(|r| {
                let r = r.as_mut().expect("si sta girando");
                match r.ready.pop_front() {
                    Some(f) => Poll::Ready(Some(f)),
                    None if !r.on && !r.busy => Poll::Ready(None),
                    None => Poll::Pending,
                }
            })
        })
        .await;
        let Some(f) = next else { break };
        if index.frames() == 0 {
            ear.begin(f.at);
        }
        index.add(f.jpeg, f.at);
        let begun = now();
        let len = f.len;
        let buffer = draft.write(f.buffer, len).await?;
        let heard = ear.write(&mut draft, &mut index, false).await?;
        let spent = now() - begun;
        (shots, bytes, writing, slowest) = (shots + 1, bytes + len as u64 + heard, writing + spent, slowest.max(spent));
        if shots <= 30 {
            slow_start = slow_start.max(spent);
        }
        // Le scritture lente, per capire dove la microSD si ferma: lo scatto, i byte, e dove nel file.
        if spent > 150_000 {
            log!("video: scatto {shots} scritto in {} ms, {} KB di quadro e {} KB di suono, a {} MB dall'inizio", spent / 1000, len / 1024, heard / 1024, bytes / (1 << 20));
        }
        REC.with(|r| {
            let r = r.as_mut().expect("si sta girando");
            r.free.push(buffer);
            (r.bytes, r.shots) = (bytes, shots);
        });
        aside::ring();
    }
    if index.frames() == 0 {
        return Err(Error::NotFound);
    }
    let cut = ear.finish(index.frames());
    bytes += ear.write(&mut draft, &mut index, true).await?;
    log!("video: suono, {} ms di silenzio dove il microfono taceva, {} ms tagliati in fondo", ear.padded * 1000 / avi::RATE as u64, cut * 1000 / avi::RATE as u64);
    drop(ear);
    let tail = index.tail();
    let mut room = Buffer::new(Buffer::MOST);
    for piece in tail.chunks(Buffer::MOST) {
        room[..piece.len()].copy_from_slice(piece);
        room = draft.write(room, piece.len()).await?;
    }
    head[..avi::HEAD].copy_from_slice(&avi::head(camera::WIDTH, camera::HEIGHT, &index));
    draft.patch(head, avi::HEAD, 0).await?;
    let name = name(&mut draft, store::VIDEOS, &stamp(), "avi").await?;
    let (starved, lowest) = REC.with(|r| r.as_ref().map_or((0, VIDEO_Q), |r| (r.dropped, r.lowest)));
    let size = avi::HEAD as u64 + bytes + tail.len() as u64;
    let sound_ms = index.sound as u64 * 1000 / (2 * avi::RATE as u64);
    Ok(Take { shot: Shot { name, size }, millis: index.millis(), shots, bytes, writing, slowest, lowest, starved, sound_ms, slow_start })
}

/// Il pulsante grande: un anello bianco e dentro il disco, bianco per le foto, rosso per i video, un quadrato rosso mentre
/// si gira.
fn shutter(kind: usize) -> Sprite {
    let r = SHUTTER_R as f32;
    let side = (2 * SHUTTER_R + 8) as usize;
    let mut p = Sprite::new(side, side);
    let c = side as f32 / 2.0;
    for y in 0..side {
        for x in 0..side {
            let (fx, fy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let d = sqrtf(fx * fx + fy * fy);
            let i = y * side + x;
            let ring = (d - r + 3.0).abs() - 3.0;
            let inner = match kind {
                0 => d - (r - 11.0),
                1 => d - (r - 13.0),
                _ => ui::rounded(fx, fy, &Rect::new(-19, -19, 38, 38), 8.0),
            };
            let top = 1.0 - (fy + r) / (2.0 * r);
            let (fill, a) = if inner < 0.5 {
                let fill = if kind == 0 { (228.0 + 27.0 * top, 228.0 + 27.0 * top, 234.0 + 21.0 * top) } else { (255.0, 48.0 + 34.0 * top, 40.0 + 22.0 * top) };
                (fill, ui::cover(inner))
            } else {
                ((245.0, 245.0, 250.0), ui::cover(ring))
            };
            p.px[i] = dithered(fill.0, fill.1, fill.2, x, y);
            p.alpha[i] = (a * 32.0) as u8;
        }
    }
    p
}

/// Il fondo con il mirino incorniciato e il posto per l'ultimo scatto.
fn base() -> Vec<u16> {
    let mut px = ui::backdrop();
    // Un alone tenue attorno al mirino, come una luce che viene da lì.
    let halo = Rect::new(VIEW.x - 40, VIEW.y - 40, VIEW.w + 80, VIEW.h + 80);
    for y in halo.y..halo.y + halo.h {
        for x in halo.x..halo.x + halo.w {
            let d = ui::rounded(x as f32 + 0.5, y as f32 + 0.5, &Rect::new(VIEW.x, VIEW.y, VIEW.w, VIEW.h), 18.0);
            if d > 0.0 {
                let a = ((1.0 - d / 40.0).max(0.0) * 6.0) as u32;
                let i = y as usize * W + x as usize;
                px[i] = color::add(px[i], color::scale(color::rgb(120, 130, 170), a));
            }
        }
    }
    let frame = Rect::new(VIEW.x - 5, VIEW.y - 5, VIEW.w + 10, VIEW.h + 10);
    for y in frame.y - 3..frame.y + frame.h + 3 {
        for x in frame.x - 3..frame.x + frame.w + 3 {
            let i = y as usize * W + x as usize;
            let d = ui::rounded(x as f32 + 0.5, y as f32 + 0.5, &frame, 16.0);
            ui::ink(&mut px, i, d, 0, 1.0);
            ui::ink(&mut px, i, (d + 1.0).abs() - 1.0, color::rgb(76, 80, 98), 1.0);
        }
    }
    let last = Rect::new(LAST.x - 3, LAST.y - 3, LAST.w + 6, LAST.h + 6);
    for y in last.y - 2..last.y + last.h + 2 {
        for x in last.x - 2..last.x + last.w + 2 {
            let i = y as usize * W + x as usize;
            let d = ui::rounded(x as f32 + 0.5, y as f32 + 0.5, &last, 20.0);
            ui::ink(&mut px, i, d, color::rgb(16, 17, 23), 1.0);
            ui::ink(&mut px, i, d.abs() - 0.6, color::rgb(84, 88, 108), 1.0);
        }
    }
    px
}

/// Che cosa sta facendo con la scheda.
enum Work {
    Idle,
    Saving(Task<(Box<Photo>, Result<Shot, Error>)>),
    Filming(Task<Result<Take, Error>>, u64),
}

pub struct Capture {
    kind: Kind,
    base: Vec<u16>,
    shutters: [Sprite; 3],
    shutter_glow: Mask,
    back: Sprite,
    timer_on: Sprite,
    timer_off: Sprite,
    title: Mask,
    detail: Mask,
    starting: Mask,
    missing: Mask,
    status: Mask,
    count: Mask,
    timer_label: Mask,
    rec: Mask,
    rec_info: Mask,
    countdown: Mask,
    empty: Sprite,
    pub eye: Eye,
    photo: Option<Box<Photo>>,
    work: ui::Only<Work>,
    pressed: bool,
    flash: u32,
    /// La miniatura appena fatta, che vola verso la galleria: quanti quadri ancora.
    fly: Option<(u32, Image)>,
    /// Autoscatto: 0, 3 o 10 secondi; e quando scatta.
    timer: u8,
    due: Option<u64>,
    shown_secs: (u64, u64),
    filmer: bool,
}

impl Capture {
    pub fn new(kind: Kind, writer: &mut Writer) -> Self {
        let w = kind.words();
        let side = 2 * SHUTTER_R as usize;
        let ball = Mask::shape(side, side, |x, y| {
            let (dx, dy) = (x - side as f32 / 2.0, y - side as f32 / 2.0);
            side as f32 / 2.0 - sqrtf(dx * dx + dy * dy)
        });
        Self {
            kind,
            base: Vec::new(),
            shutters: [shutter(0), shutter(1), shutter(2)],
            shutter_glow: ball.padded(24).blur(10).boost(1.3),
            back: ui::button(Icon::Back, BUTTON_R, None),
            timer_on: ui::button(Icon::Timer, BUTTON_R, Some(color::hex(0x8A5A1E))),
            timer_off: ui::button(Icon::Timer, BUTTON_R, None),
            title: writer.text(30, true, 1, w.title),
            detail: writer.text(15, false, 1, w.detail),
            starting: writer.text(19, false, 0, w.starting),
            missing: writer.text(19, false, 0, w.missing),
            status: writer.text(18, false, 0, w.hint),
            count: Mask::default(),
            timer_label: Mask::default(),
            rec: writer.text(20, true, 1, "00:00"),
            rec_info: Mask::default(),
            countdown: Mask::default(),
            empty: ui::icon(kind.icon(), 56),
            eye: Eye::Starting,
            photo: (kind == Kind::Photo).then(|| Box::new(Photo::new(1 << 20))),
            work: ui::Only(Work::Idle),
            pressed: false,
            flash: 0,
            fly: None,
            timer: 0,
            due: None,
            shown_secs: (u64::MAX, u64::MAX),
            filmer: false,
        }
    }

    pub fn set_count(&mut self, n: usize, writer: &mut Writer) {
        let w = self.kind.words();
        self.count = writer.text(15, false, 0, &format!("{n} {}", if n == 1 { w.one } else { w.many }));
    }

    /// Mentre salva o gira non si va altrove.
    pub fn busy(&self) -> bool {
        !matches!(self.work.0, Work::Idle) || self.due.is_some()
    }

    pub fn filming(&self) -> bool {
        matches!(self.work.0, Work::Filming(..))
    }

    /// Si va altrove: la camera si spegne, e l'anteprima non copre più niente.
    pub fn leave(&mut self) {
        camera::off();
        self.eye = Eye::Starting;
    }

    fn say(&mut self, writer: &mut Writer, text: &str) {
        self.status = writer.text(18, false, 0, text);
    }

    fn shoot(&mut self, writer: &mut Writer) {
        let Some(mut p) = self.photo.take() else { return };
        let t = now();
        match camera::snap(p.room(), PHOTO_Q) {
            Ok(n) => {
                sound::cue(sound::Cue::Shutter);
                p.len = n;
                log!("foto: {} KB in {} ms", n / 1024, (now() - t) / 1000);
                // La miniatura: vola verso la galleria e ci resta.
                let thumb = jpeg::decode(p.data(), store::want(crate::gallery::TILE_W as u32, crate::gallery::TILE_H as u32));
                self.fly = thumb.map(|t| (FLY, t));
                self.flash = FLASH;
                self.say(writer, self.kind.words().saving);
                self.work.0 = Work::Saving(Box::pin(save_photo(p)));
            }
            Err(e) => {
                sound::cue(sound::Cue::Error);
                log!("foto: {e:?}");
                self.photo = Some(p);
                self.say(writer, self.kind.words().failed);
            }
        }
    }

    fn start_filming(&mut self, t: u64, writer: &mut Writer) {
        let room = queue();
        let free = (0..room).map(|_| Buffer::new(Buffer::MOST)).collect();
        REC.with(|r| {
            *r = Some(Rec { on: true, busy: false, free, ready: VecDeque::new(), dropped: 0, starved: false, failed: None, quality: VIDEO_Q, lowest: VIDEO_Q, room, bytes: 0, shots: 0 })
        });
        if !core::mem::replace(&mut self.filmer, true) {
            aside::start(filmer);
        }
        aside::ring();
        sound::cue(sound::Cue::Record);
        self.work.0 = Work::Filming(Box::pin(record()), t);
        self.shown_secs = (u64::MAX, u64::MAX);
        self.say(writer, self.kind.words().recording);
    }

    pub fn gesture(&mut self, g: Gesture, writer: &mut Writer) -> Option<Event> {
        match g {
            Gesture::Down { x, y } if ui::near(x, y, SHUTTER, SHUTTER_R) => {
                self.pressed = true;
                None
            }
            Gesture::Release { .. } => {
                self.pressed = false;
                None
            }
            Gesture::Tap { x, y } | Gesture::DoubleTap { x, y } => {
                self.pressed = false;
                if ui::near(x, y, BACK, BUTTON_R) && !self.busy() {
                    return Some(Event::Back);
                }
                if LAST.contains(x, y) && !self.busy() {
                    return Some(Event::Gallery);
                }
                if self.kind == Kind::Photo && ui::near(x, y, TIMER, BUTTON_R) && self.due.is_none() {
                    self.timer = match self.timer {
                        0 => 3,
                        3 => 10,
                        _ => 0,
                    };
                    self.timer_label = if self.timer == 0 { Mask::default() } else { writer.text(14, true, 0, &format!("{} s", self.timer)) };
                    return None;
                }
                if !ui::near(x, y, SHUTTER, SHUTTER_R) || self.eye != Eye::Live {
                    return None;
                }
                let t = now();
                match (self.kind, &self.work.0) {
                    (Kind::Photo, Work::Idle) if self.due.is_some() => {
                        // Un tocco durante l'autoscatto lo ferma.
                        self.due = None;
                        self.say(writer, self.kind.words().hint);
                    }
                    (Kind::Photo, Work::Idle) if self.timer > 0 => {
                        self.due = Some(t + self.timer as u64 * 1_000_000);
                        self.shown_secs.0 = u64::MAX;
                    }
                    (Kind::Photo, Work::Idle) => self.shoot(writer),
                    (Kind::Video, Work::Idle) => self.start_filming(t, writer),
                    (Kind::Video, Work::Filming(..)) => {
                        sound::cue(sound::Cue::Stop);
                        REC.with(|r| r.as_mut().map(|r| r.on = false));
                        aside::ring();
                        self.say(writer, self.kind.words().saving);
                    }
                    _ => {}
                }
                None
            }
            _ => None,
        }
    }

    /// Un passo. `changed` diventa vero se c'è da ridisegnare.
    /// Un giro: `changed` se lo schermo va rifatto tutto, `dirty` per le sole righe che cambiano.
    pub fn step(&mut self, writer: &mut Writer, changed: &mut bool, dirty: &mut Dirty) -> Option<Event> {
        let t = now();
        // La camera: accesa a ogni giro, perché il sistema la spegne quando lo schermo si spegne.
        let seen = match camera::on(VIEW.x as usize, VIEW.y as usize, true) {
            Ok(true) => Eye::Live,
            Ok(false) => Eye::Starting,
            Err(_) => Eye::Missing,
        };
        if seen != self.eye {
            self.eye = seen;
            *changed = true;
        }
        if let Some(due) = self.due {
            let left = due.saturating_sub(t).div_ceil(1_000_000);
            if left != self.shown_secs.0 {
                self.shown_secs.0 = left;
                self.countdown = writer.text(40, true, 0, &format!("{left}"));
            }
            if t >= due {
                self.due = None;
                self.shoot(writer);
            }
            *changed = true;
        }
        let mut event = None;
        match core::mem::replace(&mut self.work.0, Work::Idle) {
            Work::Saving(task) => {
                let mut slot = Some(task);
                match files::poll(&mut slot) {
                    Some((p, done)) => {
                        self.photo = Some(p);
                        match done {
                            Ok(shot) => {
                                log!("foto: salvata, {}", shot.name);
                                self.say(writer, self.kind.words().saved);
                                // La miniatura, se c'è ancora, va con lei.
                                let thumb = self.fly.as_ref().map(|(_, t)| Image { width: t.width, height: t.height, pixels: t.pixels.clone(), full: t.full });
                                event = Some(Event::Saved(shot, thumb));
                            }
                            Err(e) => {
                                log!("foto: {e:?}");
                                self.say(writer, self.kind.words().failed);
                            }
                        }
                        *changed = true;
                    }
                    None => self.work.0 = Work::Saving(slot.expect("ancora in corso")),
                }
            }
            Work::Filming(task, since) => {
                let mut slot = Some(task);
                match files::poll(&mut slot) {
                    Some(done) => {
                        let failed = REC.with(|r| r.take().and_then(|r| r.failed));
                        match done {
                            Ok(take) => {
                                let shots = take.shots.max(1) as u64;
                                log!(
                                    "video: {}, {} s, {} scatti ({} al secondo), {} KB l'uno, scritti in {} ms l'uno e al più in {} ms; qualità fino a {}; memorie piene {} volte, camera {failed:?}; suono {} ms su {} ms; primi 30 scatti scritti al più in {} ms",
                                    take.shot.name,
                                    take.millis / 1000,
                                    take.shots,
                                    take.shots as u64 * 1000 / take.millis.max(1),
                                    take.bytes / shots / 1024,
                                    take.writing / shots / 1000,
                                    take.slowest / 1000,
                                    take.lowest,
                                    take.starved,
                                    take.sound_ms,
                                    take.millis,
                                    take.slow_start / 1000
                                );
                                self.say(writer, self.kind.words().saved);
                                event = Some(Event::Saved(take.shot, None));
                            }
                            Err(e) => {
                                log!("video: {e:?}");
                                self.say(writer, self.kind.words().failed);
                            }
                        }
                        *changed = true;
                    }
                    None => {
                        let secs = (t - since) / 1_000_000;
                        if self.shown_secs.0 != secs {
                            let (bytes, shots) = REC.with(|r| r.as_ref().map_or((0, 0), |r| (r.bytes, r.shots)));
                            let fps = shots as u64 * 1_000_000 / (t - since).max(1);
                            self.rec = writer.text(20, true, 1, &format!("{:02}:{:02}", secs / 60, secs % 60));
                            self.rec_info = writer.text(15, false, 0, &format!("{:.1} MB  ·  {fps} fps", bytes as f32 / 1_048_576.0));
                            self.shown_secs.0 = secs;
                            dirty.rows(STATUS_Y - 24, STATUS_Y + 50);
                        }
                        // Il punto rosso pulsa, e accanto c'è il tempo: solo la testata. Rifare tutto lo schermo 30 volte al
                        // secondo voleva 70 MB/s di PSRAM, tolti alla microSD che intanto scrive (docs/bench/bench.md).
                        dirty.rows(0, 100);
                        self.work.0 = Work::Filming(slot.expect("ancora in corso"), since);
                    }
                }
            }
            Work::Idle => {}
        }
        if self.flash > 0 {
            self.flash -= 1;
            *changed = true;
        }
        if let Some((left, _)) = &mut self.fly {
            if *left > 0 {
                *left -= 1;
                *changed = true;
            }
        }
        if self.pressed {
            *changed = true;
        }
        event
    }

    /// Il fondo pesa 1,2 MB: si fa la prima volta che si vede, e si lascia quando la memoria serve a un film.
    pub fn dress(&mut self, on: bool) {
        if !on {
            self.base = Vec::new();
        } else if self.base.is_empty() {
            self.base = base();
        }
    }

    /// Dopo [`Capture::dress`]. `last`: la miniatura dell'ultimo scatto, se c'è.
    pub fn paint(&self, rows: &mut [u16], y0: usize, last: Option<&Image>) {
        let n = rows.len() / W;
        rows.copy_from_slice(&self.base[y0 * W..(y0 + n) * W]);
        let band = (y0 as i32, (y0 + n) as i32);
        let touches = |(a, b): (i32, i32)| a < band.1 && b > band.0;
        let words = self.kind.words();
        // In alto: indietro, il nome, i dettagli; e se si gira, il punto rosso e il tempo.
        if touches((0, 100)) {
            ui::put(rows, y0, &self.back, BACK);
            self.title.paint(rows, W, y0, 96, 26, |_| ui::WHITE);
            self.detail.paint(rows, W, y0, 98, 64, |_| ui::DIM);
            if self.filming() {
                let x = W as i32 - 56 - self.rec.w as i32;
                self.rec.paint(rows, W, y0, x, 52 - self.rec.h as i32 / 2, |_| color::rgb(255, 236, 236));
                let pulse = 0.6 + 0.4 * sinf(now() as f32 / 160_000.0);
                let (dx, dy) = (x - 22, 52);
                for y in (dy - 10).max(band.0)..(dy + 10).min(band.1) {
                    for xx in dx - 10..dx + 10 {
                        let (fx, fy) = (xx as f32 + 0.5 - dx as f32, y as f32 + 0.5 - dy as f32);
                        ui::ink(rows, (y - band.0) as usize * W + xx as usize, sqrtf(fx * fx + fy * fy) - 7.5, color::hex(ui::RED), pulse);
                    }
                }
            }
        }
        // Il mirino, finché la camera non dà immagini: lì il sistema non mette niente.
        if self.eye != Eye::Live && touches(VIEW.rows(0)) {
            let m = if self.eye == Eye::Missing { &self.missing } else { &self.starting };
            m.paint(rows, W, y0, VIEW.x + (VIEW.w - m.w as i32) / 2, VIEW.y + (VIEW.h - m.h as i32) / 2, |_| ui::DIM);
        }
        // L'ultimo scatto, o l'icona finché non ce n'è.
        if touches(LAST.rows(30)) {
            match last.filter(|t| t.width > 0) {
                Some(t) if self.fly.as_ref().is_none_or(|(left, _)| *left == 0) => ui::cover_blit(rows, y0, &t.pixels, t.width, t.height, &LAST, 18.0),
                _ => ui::put(rows, y0, &self.empty, (LAST.x + LAST.w / 2, LAST.y + LAST.h / 2)),
            }
            let c = &self.count;
            c.paint(rows, W, y0, LAST.x + (LAST.w - c.w as i32) / 2, LAST.y + LAST.h + 14, |_| ui::DIM);
        }
        // Il volo della miniatura, dal mirino all'ultimo scatto.
        if let Some((left, t)) = &self.fly
            && *left > 0
        {
            let k = 1.0 - *left as f32 / FLY as f32;
            let e = k * k * (3.0 - 2.0 * k);
            let lerp = |a: i32, b: i32| a + ((b - a) as f32 * e) as i32;
            let r = Rect::new(lerp(VIEW.x, LAST.x), lerp(VIEW.y, LAST.y), lerp(VIEW.w, LAST.w), lerp(VIEW.h, LAST.h));
            ui::cover_blit(rows, y0, &t.pixels, t.width, t.height, &r, 18.0);
        }
        // Il pulsante, e sopra l'autoscatto.
        if touches((SHUTTER.1 - SHUTTER_R - 30, SHUTTER.1 + SHUTTER_R + 30)) {
            let kind = match (self.kind, self.filming()) {
                (Kind::Photo, _) => 0,
                (Kind::Video, false) => 1,
                (Kind::Video, true) => 2,
            };
            if self.pressed || self.filming() || self.due.is_some() {
                let g = &self.shutter_glow;
                let tint = if kind == 0 { ui::ACCENT } else { ui::RED };
                g.glow(rows, W, y0, SHUTTER.0 - g.w as i32 / 2, SHUTTER.1 - g.h as i32 / 2, 22, |_| color::hex(tint));
            }
            ui::put(rows, y0, &self.shutters[kind], SHUTTER);
            if self.due.is_some() {
                let m = &self.countdown;
                m.paint(rows, W, y0, SHUTTER.0 - m.w as i32 / 2, SHUTTER.1 - m.h as i32 / 2, |_| color::rgb(40, 26, 14));
            }
        }
        if self.kind == Kind::Photo && touches((TIMER.1 - 40, TIMER.1 + 52)) {
            ui::put(rows, y0, if self.timer > 0 { &self.timer_on } else { &self.timer_off }, TIMER);
            let m = &self.timer_label;
            m.paint(rows, W, y0, TIMER.0 - m.w as i32 / 2, TIMER.1 + BUTTON_R + 8, |_| color::hex(ui::ACCENT));
        }
        // Sotto il mirino: che cosa succede, o mentre si gira quanto è grande.
        if touches((STATUS_Y - 24, STATUS_Y + 50)) && self.eye == Eye::Live {
            let m = &self.status;
            m.paint(rows, W, y0, (W as i32 - m.w as i32) / 2, STATUS_Y - m.h as i32 / 2, |_| ui::SOFT);
            if self.filming() {
                let m = &self.rec_info;
                m.paint(rows, W, y0, (W as i32 - m.w as i32) / 2, STATUS_Y + 22, |_| ui::DIM);
            }
        }
        let _ = words;
        // Il lampo: tutto si accende e torna.
        if self.flash > 0 {
            let a = self.flash * 20 / FLASH;
            for p in rows.iter_mut() {
                *p = color::mix(*p, ui::WHITE, a);
            }
        }
        let _ = H;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Se la scheda resta indietro i quadri si alleggeriscono, mai sotto il minimo; quando recupera, la qualità risale piano.
    #[test]
    fn il_passo_segue_la_scheda() {
        assert_eq!(pace(VIDEO_Q, 9, 16), VIDEO_Q - 4);
        assert_eq!(pace(42, 12, 16), LOWEST_Q);
        assert_eq!(pace(60, 4, 16), 60);
        assert_eq!(pace(60, 1, 16), 61);
        assert_eq!(pace(VIDEO_Q, 0, 16), VIDEO_Q);
    }
}
