//! Registratore: il microfono su file WAV (mono, 48 kHz, 16 bit) nella cartella che si sceglie, e poi tagliare,
//! normalizzare e riascoltare. Il motore è in [`engine`], le schermate in [`face`].
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod engine;
pub mod face;

use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::Cell;
use engine::{Output, Player, Take};
use face::{Face, Screen, WORDS};
use rusty_audio::wav::{self, Layout, Reader};
use rusty_sdk::{
    App,
    files::{self, Buffer, Entry, Error, Task, poll},
    input, now, wait_until,
};
use rusty_ui::{Bands, Buffers, Painter, Rect, input::{Gesture, Pointer}, theme::DARK};

/// La cartella se non se n'è scelta un'altra.
const HOME: &str = "1/Registrazioni";
/// Colonne dell'onda dal vivo e di quella intera.
const LIVE: usize = 254;
const WAVE: usize = 230;

type Job<T> = Option<Task<Result<T, Error>>>;

struct Rec {
    face: Face,
    listing: Job<Vec<Entry>>,
    starting: Job<Take>,
    take: Option<Take>,
    saving: Job<String>,
    live_at: u64,
    // Modifica.
    path: String,
    loading: Job<(Layout, Vec<u16>, u64)>,
    opening: Job<Player>,
    player: Option<Player>,
    working: Job<String>,
    progress: Rc<Cell<u32>>,
    removing: Job<()>,
    // Cartella.
    subs: Job<Vec<Entry>>,
    // Il dito.
    down: Option<(i32, i32)>,
    drag: Option<bool>,
    dirty: bool,
    message_until: u64,
    /// Aperta da Sfoglia per una registrazione: si vede subito quella, e indietro vuol dire fuori.
    direct: bool,
}

async fn listing(folder: String) -> Result<Vec<Entry>, Error> {
    // La cartella nasce con la prima registrazione: aprire l'app non scrive niente sulla scheda.
    let mut all = match files::list(&folder).await {
        Err(Error::NotFound) => Vec::new(),
        other => other?,
    };
    all.retain(|e| !e.folder && !e.hidden && e.name.to_ascii_lowercase().ends_with(".wav"));
    // Le più nuove in alto.
    all.sort_by(|a, b| b.changed.0.cmp(&a.changed.0).then(a.name.cmp(&b.name)));
    Ok(all)
}

async fn folders(path: String) -> Result<Vec<Entry>, Error> {
    let mut all = files::list(&path).await?;
    all.retain(|e| e.folder && !e.hidden);
    all.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(all)
}

/// La forma di tutta l'onda, leggendo il file una volta.
async fn overview(path: String) -> Result<(Layout, Vec<u16>, u64), Error> {
    let (file, layout) = engine::open(&path).await?;
    let mut reader = Reader::new(layout.format);
    let total = layout.frames() as u64 * wav::Format::MIC.rate as u64 / layout.format.rate.max(1) as u64;
    let (mut at, end) = (layout.start as u64, layout.start as u64 + layout.bytes as u64);
    let (mut room, mut out, mut done) = (Buffer::new(64 << 10), vec![0i16; 2048], 0u64);
    let mut peaks = vec![0u16; WAVE];
    while at < end {
        let (got, n) = file.read(at, room).await?;
        room = got;
        let mut bytes = &room[..n.min((end - at) as usize)];
        if bytes.is_empty() {
            break;
        }
        at += bytes.len() as u64;
        while !bytes.is_empty() {
            let (took, wrote) = reader.convert(bytes, &mut out);
            wav::overview(&out[..wrote], done, total.max(1), &mut peaks);
            done += wrote as u64;
            bytes = &bytes[took..];
        }
        files::breathe().await;
    }
    Ok((layout, peaks, file.size))
}

async fn player(path: String) -> Result<Player, Error> {
    let (file, layout) = engine::open(&path).await?;
    Ok(Player::new(file, layout))
}

/// Il nome di un file senza `.wav` (in maiuscole o minuscole), come lo mostra la lista.
fn stem(file: &str) -> &str {
    match file.len().checked_sub(4) {
        Some(at) if file.is_char_boundary(at) && file[at..].eq_ignore_ascii_case(".wav") => &file[..at],
        _ => file,
    }
}

/// Il nome di una registrazione nuova: la data e l'ora, se la scheda le sa.
fn fresh_name(words: &face::Words, count: usize) -> String {
    match rusty_sdk::clock() {
        Some(us) => {
            let d = rusty_time::DateTime::central_europe(us);
            format!("{} {:02}-{:02} {:02}.{:02}.{:02}", words.take, d.day, d.month, d.hour, d.minute, d.second)
        }
        None => format!("{} {}", words.take, count + 1),
    }
}

impl Rec {
    /// `document`: la registrazione da aprire subito, se l'app parte per un file.
    fn new(english: bool, state: &[u8], document: Option<&str>) -> Self {
        let saved = core::str::from_utf8(state).ok().filter(|s| !s.is_empty() && s.len() < 200).unwrap_or(HOME);
        // La cartella del file, che non si salva: la prossima volta l'app torna nella sua.
        let opened = document.and_then(|d| d.rsplit_once('/'));
        let folder = opened.map_or(saved, |(folder, _)| folder);
        let words = &WORDS[english as usize];
        let face = Face {
            words,
            screen: Screen::Main,
            folder: folder.into(),
            list: Vec::new(),
            scroll: 0,
            state: words.ready,
            recording: false,
            millis: 0,
            live: vec![0; LIVE],
            level: 0,
            message: None,
            name: String::new(),
            info: String::new(),
            wave: Vec::new(),
            from: 0,
            to: 10_000,
            head: None,
            total_ms: 0,
            playing: false,
            normalize: false,
            gain_db: None,
            sure: false,
            busy: None,
            pick: String::new(),
            subs: Vec::new(),
        };
        let mut rec = Self {
            face,
            listing: None,
            starting: None,
            take: None,
            saving: None,
            live_at: 0,
            path: String::new(),
            loading: None,
            opening: None,
            player: None,
            working: None,
            progress: Rc::new(Cell::new(0)),
            removing: None,
            subs: None,
            down: None,
            drag: None,
            dirty: true,
            message_until: 0,
            direct: false,
        };
        rec.relist();
        if let (Some(path), Some((_, file))) = (document, opened) {
            rec.direct = true;
            rec.open_path(path.into(), stem(file).into());
        }
        rec
    }

    fn relist(&mut self) {
        self.listing = Some(Box::pin(listing(self.face.folder.clone())));
    }

    fn say(&mut self, m: &'static str, t: u64) {
        self.face.message = Some(m);
        self.message_until = t + 3_000_000;
        self.dirty = true;
    }

    /// Un tocco breve: dice `false` per uscire dall'app.
    fn tap(&mut self, x: i32, y: i32, t: u64) -> bool {
        let inside = |r: Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
        self.dirty = true;
        if inside(face::BACK) {
            return match self.face.screen {
                Screen::Main => {
                    if let Some(take) = self.take.take() {
                        take.cancel();
                    }
                    false
                }
                Screen::Edit if self.direct => false,
                Screen::Edit => {
                    self.close_edit();
                    true
                }
                Screen::Folder => {
                    self.face.screen = Screen::Main;
                    true
                }
            };
        }
        match self.face.screen {
            Screen::Main => {
                if face::near(x, y, face::RECORD) {
                    self.record(t);
                } else if inside(face::FOLDER) && self.take.is_none() && self.starting.is_none() {
                    self.face.pick = self.face.folder.clone();
                    self.face.scroll = 0;
                    self.face.screen = Screen::Folder;
                    self.subs = Some(Box::pin(folders(self.face.pick.clone())));
                } else if inside(face::ROWS) && self.take.is_none() {
                    let i = self.face.scroll + ((y - face::ROWS.y) / face::ROW) as usize;
                    if let Some((name, _, _)) = self.face.list.get(i) {
                        let name = name.clone();
                        self.open_edit(name);
                    }
                }
            }
            Screen::Edit => self.tap_edit(x, y, t),
            Screen::Folder => {
                if inside(face::UP) {
                    if let Some((up, _)) = self.face.pick.rsplit_once('/') {
                        self.face.pick = up.into();
                        self.subs = Some(Box::pin(folders(self.face.pick.clone())));
                    }
                } else if inside(face::HERE) {
                    self.face.folder = self.face.pick.clone();
                    rusty_sdk::keep(self.face.folder.as_bytes()).ok();
                    self.face.list.clear();
                    self.relist();
                    self.face.screen = Screen::Main;
                } else if inside(face::SUBS) {
                    let i = self.face.scroll + ((y - face::SUBS.y) / face::ROW) as usize;
                    if let Some(name) = self.face.subs.get(i) {
                        self.face.pick = format!("{}/{}", self.face.pick, name);
                        self.face.scroll = 0;
                        self.subs = Some(Box::pin(folders(self.face.pick.clone())));
                    }
                }
            }
        }
        true
    }

    fn record(&mut self, t: u64) {
        if let Some(take) = self.take.take() {
            let name = fresh_name(self.face.words, self.face.list.len());
            let path = format!("{}/{}.wav", self.face.folder, name);
            self.saving = Some(Box::pin(async move { take.finish(&path).await }));
            self.face.state = self.face.words.saving;
            self.face.recording = false;
        } else if self.starting.is_none() && self.saving.is_none() {
            let folder = self.face.folder.clone();
            self.starting = Some(Box::pin(async move {
                match files::make_folder(&folder).await {
                    Ok(()) | Err(Error::Exists) => {}
                    Err(e) => return Err(e),
                }
                Take::start(&folder).await
            }));
            self.face.state = self.face.words.starting;
            self.face.millis = 0;
            self.face.live.fill(0);
            self.live_at = t;
        }
    }

    fn open_edit(&mut self, name: String) {
        let path = format!("{}/{}.wav", self.face.folder, name);
        self.open_path(path, name);
    }

    /// Apre la registrazione in `path`; `name` è quello che si vede.
    fn open_path(&mut self, path: String, name: String) {
        self.path = path;
        self.face.name = name;
        self.face.info.clear();
        self.face.wave.clear();
        (self.face.from, self.face.to, self.face.head) = (0, 10_000, None);
        (self.face.normalize, self.face.sure, self.face.playing, self.face.busy) = (false, false, false, None);
        self.face.gain_db = None;
        self.loading = Some(Box::pin(overview(self.path.clone())));
        self.opening = Some(Box::pin(player(self.path.clone())));
        self.face.screen = Screen::Edit;
    }

    fn close_edit(&mut self) {
        // Dopo aver tolto o rinominato la registrazione aperta da Sfoglia si resta nell'app, nella sua cartella.
        self.direct = false;
        if let Some(mut p) = self.player.take() {
            p.stop();
        }
        (self.loading, self.opening, self.working) = (None, None, None);
        self.face.screen = Screen::Main;
        self.relist();
    }

    /// Gli istanti del file del pezzo tenuto.
    fn span(&self) -> Option<(u32, u32)> {
        let frames = self.player.as_ref()?.layout().frames() as u64;
        Some(((frames * self.face.from as u64 / 10_000) as u32, (frames * self.face.to as u64 / 10_000) as u32))
    }

    fn tap_edit(&mut self, x: i32, y: i32, t: u64) {
        let inside = |r: Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
        if self.working.is_some() || self.removing.is_some() {
            return;
        }
        if !inside(face::DELETE) {
            self.face.sure = false;
        }
        if inside(face::PLAY) {
            let span = self.span();
            if let (Some(p), Some((from, to))) = (self.player.as_mut(), span) {
                if self.face.playing {
                    p.stop();
                } else {
                    p.play(from, to);
                }
                self.face.playing = !self.face.playing;
            }
        } else if inside(face::NORMALIZE) {
            self.face.normalize = !self.face.normalize;
            self.update_gain();
        } else if inside(face::RESET) {
            (self.face.from, self.face.to) = (0, 10_000);
            self.update_gain();
        } else if inside(face::DELETE) {
            if self.face.sure {
                if let Some(mut p) = self.player.take() {
                    p.stop();
                }
                let path = self.path.clone();
                self.removing = Some(Box::pin(async move { files::remove(&path).await }));
            }
            self.face.sure = !self.face.sure;
        } else if (inside(face::COPY) || inside(face::REPLACE)) && let Some((from, to)) = self.span() {
            if let Some(p) = self.player.as_mut() {
                p.stop();
                self.face.playing = false;
            }
            let replace = inside(face::REPLACE);
            let (path, normalize, progress) = (self.path.clone(), self.face.normalize, self.progress.clone());
            let name = format!("{}/{} ({})", self.face.folder, self.face.name, self.face.words.keep);
            progress.set(0);
            self.working = Some(Box::pin(async move {
                let output = if replace { Output::Replace(&path) } else { Output::New(&name) };
                engine::cut(&path, from, to, normalize, output, |k| progress.set(k)).await
            }));
            // Chi sostituisce non deve leggere il file mentre cambia.
            if replace {
                self.player = None;
            }
        }
        let _ = t;
    }

    /// Quanto alzerebbe la normalizzazione, dai picchi dell'onda del pezzo tenuto.
    fn update_gain(&mut self) {
        let n = self.face.wave.len() as u32;
        if n == 0 {
            return;
        }
        let (a, b) = ((self.face.from * n / 10_000) as usize, ((self.face.to * n / 10_000) as usize).min(n as usize - 1));
        let peak = self.face.wave[a..=b.max(a)].iter().copied().max().unwrap_or(0);
        let gain = wav::normalize_gain(peak as u32) as f32 / 65536.0;
        self.face.gain_db = Some(20.0 * libm::log10f(gain.max(1e-6)));
    }

    fn gesture(&mut self, g: Gesture, t: u64) -> bool {
        match g {
            Gesture::Down { x, y } => {
                self.down = Some((x, y));
                if self.face.screen == Screen::Edit && !self.face.wave.is_empty() && y > face::WAVE.y - 20 && y < face::WAVE.bottom() + 48 {
                    let (a, b) = (face::at(self.face.from), face::at(self.face.to));
                    self.drag = Some((x - b).abs() < (x - a).abs());
                    self.slide(x);
                }
            }
            Gesture::Move { x, y } => {
                if self.drag.is_some() {
                    self.slide(x);
                } else if let Some((x0, y0)) = self.down
                    && (x - x0).abs() + (y - y0).abs() > 24
                {
                    // Uno scorrimento in verticale sposta gli elenchi.
                    let step = (y0 - y) / face::ROW;
                    if step != 0 {
                        let len = if self.face.screen == Screen::Folder { self.face.subs.len() } else { self.face.list.len() };
                        self.face.scroll = (self.face.scroll as i32 + step).clamp(0, len.saturating_sub(5) as i32) as usize;
                        self.down = Some((x, y));
                        self.dirty = true;
                    }
                    self.down = self.down.map(|d| if step != 0 { d } else { (x0, y0) });
                    if (x - x0).abs() + (y - y0).abs() > 24 && step == 0 {
                        return true;
                    }
                }
            }
            Gesture::Up => {
                let was = (self.down.take(), self.drag.take());
                if let (Some((x, y)), None) = was {
                    return self.tap(x, y, t);
                }
                if was.1.is_some() {
                    self.update_gain();
                }
            }
        }
        true
    }

    fn slide(&mut self, x: i32) {
        let p = face::part(x);
        if self.drag == Some(true) {
            self.face.to = p.max(self.face.from + 50).min(10_000);
        } else {
            self.face.from = p.min(self.face.to.saturating_sub(50));
        }
        self.dirty = true;
    }

    /// Il lavoro di ogni giro: file, microfono, suono. Dice quando tornare.
    fn work(&mut self, t: u64) -> u64 {
        let mut next = t + 50_000;
        if self.face.message.is_some() && t > self.message_until {
            self.face.message = None;
            self.dirty = true;
        }
        if let Some(r) = poll(&mut self.listing) {
            if let Ok(list) = r {
                self.face.list = list.into_iter().map(|e| {
                    let name = String::from(&e.name[..e.name.len() - 4]);
                    let ms = engine::millis(e.size.saturating_sub(wav::HEADER_BLOCK as u64));
                    (name, ms, e.size)
                }).collect();
                self.face.scroll = 0;
            }
            self.dirty = true;
        }
        if let Some(r) = poll(&mut self.starting) {
            match r {
                Ok(take) => {
                    self.take = Some(take);
                    self.face.recording = true;
                    self.face.state = self.face.words.recording;
                }
                Err(_) => {
                    self.face.state = self.face.words.ready;
                    self.say(self.face.words.no_mic, t);
                }
            }
            self.dirty = true;
        }
        if let Some(take) = self.take.as_mut() {
            take.step();
            next = t + 16_000;
            if t >= self.live_at + 50_000 {
                self.live_at = t;
                let peak = take.peak();
                self.face.level = peak;
                self.face.live.rotate_left(1);
                *self.face.live.last_mut().unwrap() = peak;
                self.face.millis = take.millis();
                self.dirty = true;
            }
            if take.failed.is_some() || take.full {
                self.record(t);
            }
        }
        if let Some(r) = poll(&mut self.saving) {
            self.face.state = self.face.words.ready;
            self.face.level = 0;
            if r.is_err() {
                self.say(self.face.words.failed, t);
            }
            self.relist();
        }
        if let Some(r) = poll(&mut self.subs) {
            self.face.subs = r.map(|v| v.into_iter().map(|e| e.name).collect()).unwrap_or_default();
            self.dirty = true;
        }
        if let Some(r) = poll(&mut self.loading) {
            match r {
                Ok((layout, wave, size)) => {
                    self.face.wave = wave;
                    self.face.total_ms = layout.millis() as u64;
                    let mut s = String::new();
                    face::short(self.face.total_ms, &mut s);
                    let f = layout.format;
                    let kind = if f.channels == 1 { "mono" } else { "stereo" };
                    self.face.info = format!("{s} · {} kHz {kind} · {:.1} MB", f.rate / 1000, size as f32 / 1e6);
                    self.update_gain();
                }
                Err(_) => self.say(self.face.words.failed, t),
            }
            self.dirty = true;
        }
        if let Some(Ok(p)) = poll(&mut self.opening) {
            self.player = Some(p);
        }
        if let Some(p) = self.player.as_mut() {
            p.step();
            if self.face.playing {
                next = t + 16_000;
                let frames = p.layout().frames().max(1) as u64;
                self.face.head = Some((p.position() as u64 * 10_000 / frames) as u32);
                if !p.playing() {
                    self.face.playing = false;
                    self.face.head = None;
                }
                self.dirty = true;
            }
        }
        if self.working.is_some() {
            let k = self.progress.get();
            if self.face.busy != Some(k) {
                self.face.busy = Some(k);
                self.dirty = true;
            }
            next = t + 30_000;
        }
        if let Some(r) = poll(&mut self.working) {
            self.face.busy = None;
            match r {
                Ok(saved) => {
                    let name = saved.rsplit('/').next().unwrap_or(&saved);
                    let name = name.strip_suffix(".wav").unwrap_or(name).into();
                    self.open_edit(name);
                }
                Err(_) => {
                    self.say(self.face.words.failed, t);
                    self.opening = Some(Box::pin(player(self.path.clone())));
                }
            }
            self.dirty = true;
        }
        if let Some(r) = poll(&mut self.removing) {
            if r.is_ok() {
                self.close_edit();
            } else {
                self.say(self.face.words.failed, t);
            }
            self.dirty = true;
        }
        next
    }
}

struct View<'a>(&'a Face);

impl rusty_sdk::Picture for View<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        self.0.paint(&mut Painter::new(rows, width, y as i32, &DARK));
    }
}

pub fn main(mut app: App) {
    let mut rec = Rec::new(app.english, app.state, app.document);
    let (mut pointer, mut buffers) = (Pointer::new(), Buffers::<{ rusty_sdk::abi::FRAMES }>::new());
    pointer.ignore(&input().0);
    loop {
        let t = now();
        for g in pointer.update(&input().0, false).into_iter().flatten() {
            if !rec.gesture(g, t) {
                if let Some(mut p) = rec.player.take() {
                    p.stop();
                }
                return;
            }
        }
        let next = rec.work(t);
        let mut changed = Bands::NONE;
        if core::mem::take(&mut rec.dirty) {
            changed.mark(Rect::new(0, 0, face::W, face::H));
        }
        let bands = buffers.plan(changed, app.screen.back_index());
        if !bands.is_empty() {
            app.screen.draw(&View(&rec.face), bands.iter());
            app.screen.show();
        } else {
            wait_until(next);
        }
    }
}
