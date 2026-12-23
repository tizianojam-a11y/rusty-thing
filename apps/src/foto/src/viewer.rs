//! Una foto o un video a tutto schermo.
//!
//! - Le foto scorrono col dito verso le vicine, già sciolte in memoria; con due dita, o due tocchi, si ingrandiscono, e da
//!   ingrandite si spostano. Per l'ingrandimento si scioglie la foto intera.
//! - I video girati qui li mostrano i chip ([`reel`](crate::reel)); se restano indietro si salta avanti, così il tempo resta
//!   giusto. Sotto, la barra del tempo: si trascina.
//! - I film (MP4) li guarda il lettore del sistema ([`film`](crate::film)): stessi comandi, disegnati sopra ai suoi quadri.
//!
//! Un tocco mostra o nasconde i comandi; il cestino chiede conferma.

use crate::{
    Kind,
    avi::{self, Movie},
    film::{Fast, Showing},
    reel::Reel,
    store::{self, Shot},
    ui::{self, Gesture, Icon, Rect, W, H},
};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec::Vec};
use rusty_play::{
    card::{self, Film, Why},
    player::{Cover, bands},
};
use rusty_fx::{Mask, Picture as Sprite, Writer, color};
use rusty_sdk::{
    Picture as Paint, Screen,
    files::{self, Error, File, Task},
    jpeg::{Blank, Picture as Image},
    now, sound,
};

const BUTTON_R: i32 = 28;
const BACK: (i32, i32) = (52, 52);
const TRASH: (i32, i32) = (W as i32 - 52, 52);
const PLAY: (i32, i32) = (W as i32 / 2, H as i32 / 2);
const BAR: Rect = Rect::new(150, 556, W as i32 - 300, 6);
/// Il raggio dei suoi angoli.
const ROUND: i32 = 3;
/// Fra una foto e la vicina, scorrendo.
const SPACE: f32 = 40.0;
/// I comandi restano tanto dopo l'ultimo tocco, mentre il video va.
const CONTROLS_US: u64 = 2_500_000;
const MOST_ZOOM: f32 = 4.0;

pub enum Action {
    Close,
    /// Tolto: la galleria deve dimenticarlo.
    Removed(usize),
}

/// Le fasce che toccano i comandi: in alto, il tasto al centro, la barra.
const COVER: u128 = bands(0, 96) | bands(PLAY.1 as usize - 48, PLAY.1 as usize + 48) | bands(BAR.y as usize - 48, H);

/// Dove si è nel video che si guarda, comunque sia fatto.
#[derive(Clone, Copy)]
struct Timeline {
    time: u64,
    duration: u64,
    playing: bool,
    ended: bool,
    scrubbing: bool,
}

impl Timeline {
    fn player(p: &Player) -> Self {
        Self { time: p.time(), duration: p.duration(), playing: p.playing, ended: p.time() >= p.duration(), scrubbing: p.scrubbing }
    }

    /// Quanta barra del tempo è già passata, in punti.
    fn done(&self) -> i32 {
        (self.time * BAR.w as u64 / self.duration.max(1)) as i32
    }

    fn film(f: &Showing) -> Self {
        Self { time: f.time(), duration: f.duration(), playing: f.playing(), ended: f.ended(), scrubbing: f.scrubbing() }
    }
}

/// I comandi sopra un film.
struct Controls<'a>(&'a Viewer, Timeline);

impl Paint for Controls<'_> {
    fn paint(&self, rows: &mut [u16], _: usize, y0: usize) {
        self.0.paint_controls(rows, y0, Some(self.1));
    }
}

/// Un video girato qui, aperto.
struct Player {
    file: ui::Only<Rc<File>>,
    movie: Movie,
    /// I quadri.
    reel: ui::Only<Reel>,
    playing: bool,
    /// Il tempo del video quando si è fermato, o `now()` meno il tempo del video se va.
    clock: u64,
    /// Il dito sulla barra.
    scrubbing: bool,
    /// Il suono: i pezzi (dalla parola `movi`, byte), il campione con cui comincia ognuno, il prossimo da mettere sul
    /// nastro, e la lettura in corso con il suo giro (un salto nel tempo ne comincia un altro, e butta le letture vecchie).
    sounds: Vec<(u32, u32)>,
    starts: Vec<u64>,
    heard: u64,
    turn: u32,
    hearing: ui::Only<Option<Task<(u32, Option<Vec<u8>>)>>>,
    /// Per il registro: ripartenze del suono fuori tempo, volte che il nastro era vuoto, la lettura più lenta (us) e quando
    /// è cominciata quella in corso.
    restarts: u32,
    empty: u32,
    slowest: u64,
    asked: u64,
    dry: bool,
}

/// Campioni del suono al secondo.
const RATE: u64 = avi::RATE as u64;
/// Byte letti per volta: un quarto di secondo.
const SIP: usize = 24_000;
/// Sotto quanti campioni sul nastro se ne leggono altri: mezzo secondo. Il nastro ne tiene uno, e una lettura può aspettare
/// i quadri del video davanti a lei.
const LOW: u64 = RATE / 2;

impl Drop for Player {
    fn drop(&mut self) {
        if !self.sounds.is_empty() {
            sound::tape_stop();
            rusty_sdk::log!("video: suono, {} ripartenze, {} volte il nastro vuoto, la lettura più lenta {} ms", self.restarts, self.empty, self.slowest / 1000);
        }
    }
}

impl Player {
    fn duration(&self) -> u64 {
        self.reel.0.duration()
    }

    fn time(&self) -> u64 {
        if self.playing { now().saturating_sub(self.clock) } else { self.clock }.min(self.duration())
    }

    fn seek(&mut self, at: u64) {
        let at = at.min(self.duration());
        self.clock = if self.playing { now() - at } else { at };
    }

    /// Il campione del suono che va con l'istante `at` del video.
    fn sample_at(at: u64) -> u64 {
        at * RATE / 1_000_000
    }

    /// Tiene il nastro pieno quanto il tempo del video: se si è fermato, saltato o ripartito, ricomincia da lì.
    fn listen(&mut self) {
        if self.sounds.is_empty() {
            return;
        }
        let mut left = sound::tape_left() as u64;
        if !self.playing {
            if left > 0 || self.hearing.0.is_some() {
                sound::tape_stop();
                self.hearing.0 = None;
                self.turn += 1;
            }
            return;
        }
        let dry = left == 0 && self.heard > 0;
        if dry && !core::mem::replace(&mut self.dry, dry) {
            self.empty += 1;
        }
        self.dry = dry;
        if let Some((turn, data)) = files::poll(&mut self.hearing.0)
            && turn == self.turn
            && let Some(data) = data
        {
            self.slowest = self.slowest.max(now() - self.asked);
            let samples: Vec<i16> = data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            self.heard += sound::tape(&samples) as u64;
            // Quanto resta va riletto: con quello di prima i campioni appena messi sembravano già suonati in anticipo, e
            // ogni lettura faceva ripartire il suono (misurato: 3363 ripartenze in 15 s, e i quadri in coda dietro).
            left = sound::tape_left() as u64;
        }
        // Dove si è col suono, e dove si dovrebbe essere: oltre 0,15 s di scarto si riparte dal tempo del video.
        let want = Self::sample_at(self.time());
        let at = self.heard.saturating_sub(left);
        if at.abs_diff(want) > RATE * 15 / 100 && self.hearing.0.is_none() {
            sound::tape_stop();
            self.turn += 1;
            self.heard = want;
            self.restarts += 1;
        }
        if self.hearing.0.is_some() || left > LOW {
            return;
        }
        let k = self.starts.partition_point(|&s| s <= self.heard).saturating_sub(1);
        let Some(&(off, len)) = self.sounds.get(k) else { return };
        let inside = ((self.heard - self.starts[k]) * 2) as u32;
        if inside >= len {
            return;
        }
        let take = ((len - inside) as usize).min(SIP);
        let (file, at, turn) = (self.file.0.clone(), self.movie.movi + off as u64 + 8 + inside as u64, self.turn);
        self.asked = now();
        self.hearing.0 = Some(Box::pin(async move { (turn, store::read(&file, at, take).await.ok()) }));
    }
}

async fn open_video(path: String) -> Option<(Rc<File>, Movie, Vec<(u32, u32)>, Vec<(u32, u32)>)> {
    let file = files::open(&path).await.ok()?;
    let head = store::read(&file, 0, 64 * 1024).await.ok()?;
    let movie = avi::movie(&head, file.size)?;
    let at = movie.index.0 - 8;
    let tail = store::read(&file, at, (file.size - at) as usize).await.ok()?;
    if tail.get(..4)? != b"idx1" {
        return None;
    }
    let len = u32::from_le_bytes(tail.get(4..8)?.try_into().ok()?) as usize;
    let index = tail.get(8..8 + len.min(tail.len() - 8))?;
    Some((Rc::new(file), movie, avi::frames(index), avi::sounds(index)))
}

/// "2026-12-17 22.04.01" diventa "17/12/2026  22:04"; gli altri nomi restano come sono.
/// Quanto si può sciogliere grande una foto di `full` punti, con `memory` byte (in uso, in tutto) e il file di `file` byte da
/// leggere intero: al più l'originale. Ogni punto costa 4 byte, perché una foto da girare si copia; e un MB per il chip e le
/// righe. Sciogliere la foto intera di un telefono (12 megapixel, 24 MB) chiudeva l'app, che ne ha 11 (2026-12-22).
fn big(full: (u32, u32), file: u64, (used, total): (usize, usize)) -> (u32, u32) {
    const MARGIN: u64 = 1 << 20;
    let (w, h) = (full.0.clamp(1, 4096) as u64, full.1.clamp(1, 4096) as u64);
    // Un file che non si sa quanto è, come un JPEG normale: mezzo byte a punto.
    let file = if file > 0 { file } else { w * h / 2 };
    let points = (total.saturating_sub(used) as u64).saturating_sub(file + MARGIN) / 4;
    if points >= w * h {
        return (w as u32, h as u32);
    }
    let k = rusty_math::sqrtf(points as f32 / (w * h) as f32);
    ((w as f32 * k) as u32, (h as f32 * k) as u32)
}

fn pretty(title: &str) -> String {
    let b = title.as_bytes();
    let digits = |r: core::ops::Range<usize>| b.get(r.clone()).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    if b.len() >= 16 && digits(0..4) && b[4] == b'-' && digits(5..7) && digits(8..10) && b[10] == b' ' && digits(11..13) && digits(14..16) {
        let more = title.get(19..).unwrap_or("").trim();
        return format!("{}/{}/{}  {}:{} {more}", &title[8..10], &title[5..7], &title[0..4], &title[11..13], &title[14..16]);
    }
    title.into()
}

fn clock(us: u64) -> String {
    let s = us / 1_000_000;
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

/// Perché un film non si guarda, in parole.
fn say(why: Why) -> String {
    let it = !crate::english();
    match why {
        Why::File(_) => if it { "Il file non si legge." } else { "The file cannot be read." }.into(),
        Why::Shape => if it { "Questo file non è un MP4 che il tablet sappia leggere." } else { "This is not an MP4 the tablet can read." }.into(),
        Why::NoVideo => if it { "In questo file non c'è un video." } else { "There is no video in this file." }.into(),
        Why::Memory => if it { "Questo video non sta nella memoria del tablet." } else { "This video does not fit in the tablet's memory." }.into(),
        Why::Large(w, h) if it => format!("Questo video è {w} × {h}: il tablet arriva a 854 × 480."),
        Why::Large(w, h) => format!("This video is {w} × {h}: the tablet goes up to 854 × 480."),
        Why::Codec(name) if &name == b"avc1" => if it { "Questo video usa un tipo di H.264 che il tablet non sa leggere." } else { "This video uses a kind of H.264 the tablet cannot read." }.into(),
        Why::Codec(name) => {
            let name = core::str::from_utf8(&name).unwrap_or("?");
            if it { format!("Questo video è compresso in {name}: il tablet legge solo H.264.") } else { format!("This video is compressed as {name}: the tablet only reads H.264.") }
        }
    }
}

pub struct Viewer {
    kind: Kind,
    pub index: usize,
    /// Le foto sciolte a misura di schermo: questa e le vicine.
    cache: Vec<(usize, Image)>,
    task: ui::Only<Option<Task<(usize, Option<Image>)>>>,
    /// Quelle che non si sciolgono: non si riprovano.
    broken: Vec<usize>,
    /// La foto intera, per ingrandire.
    full: Option<(usize, Image)>,
    full_task: ui::Only<Option<Task<(usize, Option<Image>)>>>,
    dx: f32,
    sliding: Option<f32>,
    zoom: f32,
    /// Il punto della foto al centro dello schermo, da 0 a 1.
    focus: (f32, f32),
    controls: bool,
    touched: u64,
    confirm: bool,
    removing: ui::Only<Option<Task<Result<(), Error>>>>,
    opening: ui::Only<Option<Task<Option<(Rc<File>, Movie, Vec<(u32, u32)>, Vec<(u32, u32)>)>>>>,
    player: Option<Player>,
    /// Il film che si apre, quello che si guarda (e quando va ripreso), e la memoria interna che gli serve.
    finding: ui::Only<Option<Task<Result<Film, Why>>>>,
    film: ui::Only<Option<Showing>>,
    pub due: u64,
    /// È finito mentre lo si mostrava.
    news: bool,
    fast: ui::Only<Option<Fast>>,
    /// Perché un film non si guarda.
    trouble: Mask,
    /// Un film che non sta in memoria con tutto il resto: chi tiene il resto lo lasci, e si riprova.
    tight: ui::Only<Option<Film>>,
    held: bool,
    // Disegni.
    back: Sprite,
    trash: Sprite,
    trash_red: Sprite,
    play: Sprite,
    pause_icon: Sprite,
    replay: Sprite,
    title: Mask,
    place: Mask,
    ask: Mask,
    times: (u64, Mask, Mask),
}

impl Viewer {
    pub fn new(kind: Kind, fast: &'static mut [u8]) -> Self {
        Self {
            kind,
            index: 0,
            cache: Vec::new(),
            task: ui::Only(None),
            broken: Vec::new(),
            full: None,
            full_task: ui::Only(None),
            dx: 0.0,
            sliding: None,
            zoom: 1.0,
            focus: (0.5, 0.5),
            controls: true,
            touched: 0,
            confirm: false,
            removing: ui::Only(None),
            opening: ui::Only(None),
            player: None,
            finding: ui::Only(None),
            film: ui::Only(None),
            due: u64::MAX,
            news: false,
            fast: ui::Only(Some(fast.split_at_mut(fast.len() / 2))),
            trouble: Mask::default(),
            tight: ui::Only(None),
            held: false,
            back: ui::button(Icon::Back, BUTTON_R, None),
            trash: ui::button(Icon::Trash, BUTTON_R, None),
            trash_red: ui::button(Icon::Trash, BUTTON_R, Some(color::hex(ui::RED))),
            play: ui::button(Icon::Play, 46, None),
            pause_icon: ui::button(Icon::Pause, 46, None),
            replay: ui::button(Icon::Replay, 46, None),
            title: Mask::default(),
            place: Mask::default(),
            ask: Mask::default(),
            times: (u64::MAX, Mask::default(), Mask::default()),
        }
    }

    /// Apre la foto o il video numero `i`.
    pub fn open(&mut self, i: usize, shots: &[Shot], writer: &mut Writer) {
        self.index = i;
        (self.dx, self.sliding, self.zoom, self.focus) = (0.0, None, 1.0, (0.5, 0.5));
        (self.controls, self.touched, self.confirm) = (true, now(), false);
        self.stop();
        self.full = None;
        self.full_task.0 = None;
        self.cache.retain(|(j, _)| j.abs_diff(i) <= 1);
        self.label(shots, writer);
        self.ask = writer.text(17, true, 0, self.kind.words().confirm);
    }

    /// Chiude il video che si guarda, o che si sta aprendo.
    pub fn stop(&mut self) {
        self.player = None;
        (self.opening.0, self.finding.0, self.tight.0) = (None, None, None);
        if let Some(f) = self.film.0.take() {
            self.fast.0 = Some(f.close());
        }
        (self.due, self.times.0, self.trouble) = (u64::MAX, u64::MAX, Mask::default());
    }

    /// Fa partire il video.
    pub fn start(&mut self, shots: &[Shot]) {
        let Some(shot) = shots.get(self.index).filter(|_| self.kind == Kind::Video && !self.starting()) else { return };
        let path = shot.path(self.kind.folder());
        if shot.film() {
            self.finding.0 = Some(Box::pin(async move { card::open(&path).await }));
        } else {
            self.opening.0 = Some(Box::pin(open_video(path)));
        }
        self.trouble = Mask::default();
    }

    /// Un film si sta aprendo, e non se ne vede ancora niente.
    fn starting(&self) -> bool {
        self.finding.0.is_some() || self.tight.0.is_some() || self.film.0.as_ref().is_some_and(|f| !f.started())
    }

    /// Un film o un video si apre, o si guarda: la memoria serve a lui.
    pub fn busy(&self) -> bool {
        self.opening.0.is_some() || self.player.is_some() || self.finding.0.is_some() || self.tight.0.is_some() || self.film.0.is_some()
    }

    /// Non è bastato lasciare i fondi: servono anche le miniature.
    pub fn tight(&self) -> bool {
        self.tight.0.is_some()
    }

    /// Lo schermo è di un film o di un video: si disegna con [`Viewer::present`], non con [`Viewer::paint`].
    pub fn filming(&self) -> bool {
        self.player.is_some() || self.film.0.as_ref().is_some_and(Showing::started)
    }

    /// Porta avanti il film e i suoi quadri a schermo, coi comandi sopra se si vedono; `fresh`: sono cambiati. Dice entro quando
    /// ripassare.
    pub fn present(&mut self, screen: &mut Screen, fresh: bool) -> u64 {
        // I comandi leggono tutto il resto: intanto il film sta fuori.
        if let Some(mut p) = self.player.take() {
            let (controls, t) = (Controls(self, Timeline::player(&p)), p.time());
            let cover = self.controls.then_some(Cover { picture: &controls, bands: COVER });
            let wake = p.reel.0.play(screen, cover, fresh, t, p.playing);
            self.player = Some(p);
            return wake;
        }
        let Some(mut film) = self.film.0.take() else { return 0 };
        let ended = film.ended();
        let controls = Controls(self, Timeline::film(&film));
        let cover = self.controls.then_some(Cover { picture: &controls, bands: COVER });
        let wake = film.play(screen, cover, fresh);
        if ended != film.ended() {
            (self.controls, self.news) = (true, true);
        }
        self.film.0 = Some(film);
        wake
    }

    fn timeline(&self) -> Option<Timeline> {
        match &self.film.0 {
            Some(f) if f.started() => Some(Timeline::film(f)),
            _ => self.player.as_ref().map(Timeline::player),
        }
    }

    /// Il dito è sulla barra, a `x`.
    fn aim(&mut self, x: i32) {
        let at = |duration: u64| (x - BAR.x).clamp(0, BAR.w) as u64 * duration / BAR.w as u64;
        if let Some(f) = &mut self.film.0 {
            f.aim(at(f.duration()));
        } else if let Some(p) = &mut self.player {
            p.scrubbing = true;
            p.seek(at(p.duration()));
        }
    }

    /// Porta avanti il film: lo apre, lo decodifica, si accorge quando finisce. Dice se è cambiato qualcosa da vedere.
    fn film_step(&mut self, writer: &mut Writer) -> bool {
        let mut changed = false;
        let again = self.tight.0.take();
        let last = again.is_some();
        if let Some(found) = again.map(Ok).or_else(|| files::poll(&mut self.finding.0))
            && let Some(fast) = self.fast.0.take()
        {
            // I quadri vogliono la memoria delle foto sciolte: resta solo questa, se basta.
            self.cache.retain(|(j, _)| *j == self.index && !last);
            self.task.0 = None;
            let made = match &found {
                Ok(film) => Showing::new(film, fast),
                Err(why) => Err((*why, fast)),
            };
            match made {
                Ok(s) => self.film.0 = Some(s),
                Err((Why::Memory, fast)) if !last => {
                    self.fast.0 = Some(fast);
                    self.tight.0 = found.ok();
                }
                Err((why, fast)) => {
                    rusty_sdk::log!("film: non si guarda, {why:?}");
                    self.fast.0 = Some(fast);
                    self.trouble = writer.text(20, true, 0, &say(why));
                }
            }
            self.touched = now();
            changed = true;
        }
        if let Some(f) = self.film.0.as_mut().filter(|f| !f.started()) {
            self.due = f.work();
            if f.started() {
                (self.due, self.touched, changed) = (u64::MAX, now(), true);
            }
        }
        changed |= core::mem::take(&mut self.news);
        if self.film.0.as_ref().is_some_and(Showing::failed) {
            self.stop();
            self.trouble = writer.text(20, true, 0, &say(Why::Shape));
        }
        changed
    }

    fn label(&mut self, shots: &[Shot], writer: &mut Writer) {
        if let Some(s) = shots.get(self.index) {
            self.title = writer.text(20, true, 0, &pretty(s.title()));
            let size = if s.size >= 1 << 20 { format!("{:.1} MB", s.size as f32 / 1_048_576.0) } else { format!("{} KB", s.size.div_ceil(1024)) };
            self.place = writer.text(15, false, 0, &format!("{} / {}  ·  {size}", self.index + 1, shots.len()));
        }
    }

    fn picture(&self, i: usize) -> Option<&Image> {
        self.cache.iter().find(|(j, _)| *j == i).map(|(_, p)| p)
    }

    fn zoomed(&self) -> bool {
        self.zoom > 1.01
    }

    /// Un passo: letture, scorrimento, il video. Dice se c'è da ridisegnare.
    pub fn step(&mut self, shots: &[Shot], writer: &mut Writer) -> (bool, Option<Action>) {
        let mut changed = false;
        let mut action = None;
        if let Some((i, pic)) = files::poll(&mut self.task.0) {
            match pic {
                Some(p) => self.cache.push((i, p)),
                None => self.broken.push(i),
            }
            changed = true;
        }
        if let Some((i, pic)) = files::poll(&mut self.full_task.0) {
            if let Some(p) = pic.filter(|_| i == self.index) {
                self.full = Some((i, p));
                changed = true;
            }
        }
        // Prima questa, poi la prossima, poi la precedente.
        if self.task.0.is_none() && !self.busy() {
            // Ingrandita, la memoria serve a lei: le vicine si riprendono dopo.
            let near = !self.zoomed();
            let want = [Some(self.index), self.index.checked_add(1).filter(|_| near), self.index.checked_sub(1).filter(|_| near)];
            if let Some(i) = want.into_iter().flatten().find(|&i| i < shots.len() && self.picture(i).is_none() && !self.broken.contains(&i)) {
                self.cache.retain(|(j, _)| j.abs_diff(self.index) <= 1);
                let path = shots[i].path(self.kind.folder());
                let (video, from) = (self.kind == Kind::Video, now());
                self.task.0 = Some(Box::pin(async move {
                    let pic = if video { store::poster(path, W as u32, H as u32).await } else { store::photo(path, W as u32, H as u32).await };
                    if let Some(p) = &pic {
                        rusty_sdk::log!("foto: {} x {}, pronta a {} x {} in {} ms", p.full.0, p.full.1, p.width, p.height, (now() - from) / 1000);
                    }
                    (i, pic)
                }));
            }
        }
        if self.zoomed()
            && self.kind == Kind::Photo
            && self.full.is_none()
            && self.full_task.0.is_none()
            && self.task.0.is_none()
            && let Some(full) = self.picture(self.index).map(|p| p.full)
        {
            self.cache.retain(|(j, _)| *j == self.index);
            let (i, path, file) = (self.index, shots[self.index].path(self.kind.folder()), shots[self.index].size);
            let (w, h) = big(full, file, rusty_sdk::memory());
            // Solo se c'è più di quella che si vede già.
            if w > W as u32 || h > H as u32 {
                let from = now();
                self.full_task.0 = Some(Box::pin(async move {
                    let pic = store::photo(path, w, h).await;
                    rusty_sdk::log!("foto: ingrandita a {} x {} ({} x {} al massimo) in {} ms", pic.as_ref().map_or(0, |p| p.width), pic.as_ref().map_or(0, |p| p.height), w, h, (now() - from) / 1000);
                    (i, pic)
                }));
            } else {
                self.full_task.0 = Some(Box::pin(async move { (i, None) }));
            }
        }
        // Lo scorrimento verso la vicina.
        if let Some(to) = self.sliding {
            self.dx += (to - self.dx) * 0.32;
            if (to - self.dx).abs() < 2.0 {
                self.dx = 0.0;
                self.sliding = None;
                if to != 0.0 {
                    let next = if to < 0.0 { self.index + 1 } else { self.index - 1 };
                    self.open(next, shots, writer);
                }
            }
            changed = true;
        }
        if let Some(done) = files::poll(&mut self.removing.0) {
            match done {
                Ok(()) => action = Some(Action::Removed(self.index)),
                Err(e) => rusty_sdk::log!("foto: non si toglie, {e:?}"),
            }
        }
        if let Some(opened) = files::poll(&mut self.opening.0) {
            match opened {
                Some((file, movie, frames, sounds)) if !frames.is_empty() => {
                    let starts = sounds.iter().scan(0u64, |at, s| Some(core::mem::replace(at, *at + s.1 as u64 / 2))).collect();
                    // Quanti quadri ripete l'indice (la camera ne ha persi), e quanto pesano: per capire uno scatto senza guardare il video.
                    let again = frames.windows(2).filter(|p| p[0].0 == p[1].0).count();
                    let (most, all) = frames.iter().fold((0, 0u64), |(m, a), f| (m.max(f.1), a + f.1 as u64));
                    rusty_sdk::log!("video: {} quadri da {} us ({} ripetuti, {} KB l'uno in media, {} al più), {} x {}, {} pezzi di suono", frames.len(), movie.frame_us, again, all / frames.len().max(1) as u64 / 1024, most / 1024, movie.width, movie.height, sounds.len());
                    let reel = ui::Only(Reel::new(file.clone(), movie.movi, frames, movie.frame_us));
                    self.player = Some(Player {
                        file: ui::Only(file),
                        reel,
                        movie,
                        playing: true,
                        clock: now(),
                        scrubbing: false,
                        sounds,
                        starts,
                        heard: 0,
                        turn: 0,
                        hearing: ui::Only(None),
                        restarts: 0,
                        empty: 0,
                        slowest: 0,
                        asked: 0,
                        dry: false,
                    });
                    self.touched = now();
                }
                _ => rusty_sdk::log!("video: non si legge"),
            }
            changed = true;
        }
        changed |= self.film_step(writer);
        if let Some(p) = &mut self.player {
            if p.playing && p.time() >= p.duration() {
                p.playing = false;
                p.clock = p.duration();
                self.controls = true;
                changed = true;
            }
            p.listen();
            if let Some(why) = p.reel.0.failed {
                self.stop();
                self.trouble = writer.text(20, true, 0, &say(if why == Blank::Memory { Why::Memory } else { Why::File(Error::Value) }));
                changed = true;
            }
        }
        if let Some(t) = self.timeline()
            && self.controls
        {
            // Il tempo scritto cambia una volta al secondo.
            let at = t.time / 1_000_000;
            if self.times.0 != at {
                self.times = (at, writer.text(15, true, 0, &clock(t.time)), writer.text(15, true, 0, &clock(t.duration + 999_999)));
                changed = true;
            }
            if t.playing && now() - self.touched > CONTROLS_US && !t.scrubbing {
                self.controls = false;
                changed = true;
            }
        }
        (changed, action)
    }

    pub fn gesture(&mut self, g: Gesture, shots: &[Shot]) -> Option<Action> {
        self.touched = now();
        let photo = self.kind == Kind::Photo;
        match g {
            Gesture::Down { x, y } => {
                self.held = true;
                if self.timeline().is_some() && self.controls && y > BAR.y - 40 && x >= BAR.x - 20 && x <= BAR.x + BAR.w + 20 {
                    self.aim(x);
                }
                None
            }
            Gesture::Drag { dx, dy, x, .. } => {
                let time = self.timeline();
                if time.is_some_and(|t| t.scrubbing) {
                    self.aim(x);
                    return None;
                }
                if self.zoomed() {
                    let s = self.scale();
                    let (w, h) = self.size();
                    self.focus.0 -= dx / (s * w as f32);
                    self.focus.1 -= dy / (s * h as f32);
                    self.clamp_focus();
                } else if time.is_none() && !self.starting() {
                    self.dx += dx;
                    // Al primo e all'ultimo si resiste.
                    if (self.index == 0 && self.dx > 0.0) || (self.index + 1 >= shots.len() && self.dx < 0.0) {
                        self.dx -= dx * 0.65;
                    }
                }
                None
            }
            Gesture::Release { vx, .. } => {
                self.held = false;
                if let Some(p) = &mut self.player {
                    p.scrubbing = false;
                }
                if let Some(f) = &mut self.film.0 {
                    f.release();
                }
                if !self.zoomed() && self.timeline().is_none() {
                    let go = self.dx.abs() > W as f32 / 5.0 || vx.abs() > 14.0 && self.dx.abs() > 30.0;
                    let to = if !go {
                        0.0
                    } else if self.dx < 0.0 && self.index + 1 < shots.len() {
                        -(W as f32 + SPACE)
                    } else if self.dx > 0.0 && self.index > 0 {
                        W as f32 + SPACE
                    } else {
                        0.0
                    };
                    self.sliding = Some(to);
                }
                None
            }
            Gesture::Pinch { ratio, x, y } if photo => {
                let before = self.zoom;
                self.zoom = (self.zoom * ratio).clamp(1.0, MOST_ZOOM);
                // Il punto fra le dita resta sotto le dita.
                let s0 = self.fit() * before;
                let s1 = self.fit() * self.zoom;
                let (w, h) = self.size();
                let (ox, oy) = (x - W as f32 / 2.0, y - H as f32 / 2.0);
                self.focus.0 += ox / (s0 * w as f32) - ox / (s1 * w as f32);
                self.focus.1 += oy / (s0 * h as f32) - oy / (s1 * h as f32);
                self.clamp_focus();
                (self.dx, self.sliding) = (0.0, None);
                None
            }
            Gesture::Pinch { .. } => None,
            Gesture::DoubleTap { x, y } if photo => {
                if self.zoomed() {
                    (self.zoom, self.focus) = (1.0, (0.5, 0.5));
                } else {
                    // Ingrandisce dove si è toccato.
                    let s = self.fit();
                    let (w, h) = self.size();
                    let at = (0.5 + (x as f32 - W as f32 / 2.0) / (s * w as f32), 0.5 + (y as f32 - H as f32 / 2.0) / (s * h as f32));
                    (self.zoom, self.focus) = (2.5, at);
                    self.clamp_focus();
                }
                None
            }
            Gesture::Tap { x, y } | Gesture::DoubleTap { x, y } => {
                self.held = false;
                if self.controls && ui::near(x, y, BACK, BUTTON_R) {
                    self.stop();
                    return Some(Action::Close);
                }
                if self.controls && ui::near(x, y, TRASH, BUTTON_R) {
                    if self.confirm && let Some(shot) = shots.get(self.index) {
                        let path = shot.path(self.kind.folder());
                        self.stop();
                        sound::cue(sound::Cue::Trash);
                        self.removing.0 = Some(Box::pin(store::remove(path)));
                        self.confirm = false;
                    } else {
                        self.confirm = true;
                    }
                    return None;
                }
                self.confirm = false;
                if !photo {
                    let near = ui::near(x, y, PLAY, 60);
                    if self.timeline().is_none() {
                        if near || !self.controls {
                            self.start(shots);
                            return None;
                        }
                    } else if self.controls && near {
                        if let Some(f) = &mut self.film.0 {
                            f.toggle();
                        } else if let Some(p) = &mut self.player {
                            if p.time() >= p.duration() {
                                p.clock = 0;
                            }
                            let at = p.time();
                            p.playing = !p.playing;
                            p.seek(at);
                            p.reel.0.forget();
                        }
                        return None;
                    }
                }
                self.controls = !self.controls;
                None
            }
        }
    }

    /// Quanto è grande la foto da cui si legge adesso, in punti.
    fn size(&self) -> (usize, usize) {
        match (&self.full, self.picture(self.index)) {
            (Some((_, f)), _) if self.zoomed() => (f.width, f.height),
            (_, Some(p)) => (p.width, p.height),
            _ => (W, H),
        }
    }

    /// Quanti punti di schermo per un punto della foto, quando sta tutta nello schermo.
    fn fit(&self) -> f32 {
        let (w, h) = self.size();
        (W as f32 / w as f32).min(H as f32 / h as f32)
    }

    fn scale(&self) -> f32 {
        self.fit() * self.zoom
    }

    fn clamp_focus(&mut self) {
        let s = self.scale();
        let (w, h) = self.size();
        for (f, side, screen) in [(&mut self.focus.0, w, W), (&mut self.focus.1, h, H)] {
            let half = screen as f32 / (2.0 * s * side as f32);
            *f = if half >= 0.5 { 0.5 } else { f.clamp(half, 1.0 - half) };
        }
    }

    pub fn paint(&self, rows: &mut [u16], y0: usize) {
        rows.fill(0);
        if self.zoomed() {
            match (&self.full, self.picture(self.index)) {
                (Some((_, f)), _) => blit(rows, y0, f, self.scale(), self.focus, 0.0),
                (None, Some(p)) => blit(rows, y0, p, self.fit() * self.zoom, self.focus, 0.0),
                _ => {}
            }
        } else {
            for (i, at) in [(self.index.wrapping_sub(1), self.dx - W as f32 - SPACE), (self.index, self.dx), (self.index + 1, self.dx + W as f32 + SPACE)] {
                if let Some(p) = self.picture(i)
                    && at.abs() < W as f32 + SPACE
                {
                    let s = (W as f32 / p.width as f32).min(H as f32 / p.height as f32);
                    blit(rows, y0, p, s, (0.5, 0.5), at);
                }
            }
        }
        self.paint_controls(rows, y0, self.timeline());
    }

    /// Ciò che sta sopra all'immagine: i tasti, il nome, e la barra del tempo se si guarda un video.
    fn paint_controls(&self, rows: &mut [u16], y0: usize, time: Option<Timeline>) {
        let band = (y0 as i32, (y0 + rows.len() / W) as i32);
        if self.kind == Kind::Video && (time.is_none() || self.controls) && self.dx.abs() < 1.0 && !self.starting() {
            let icon = match time {
                None => &self.play,
                Some(t) if t.playing => &self.pause_icon,
                Some(t) if t.ended => &self.replay,
                Some(_) => &self.play,
            };
            ui::put(rows, y0, icon, PLAY);
            let t = &self.trouble;
            t.paint(rows, W, y0, (W as i32 - t.w as i32) / 2, PLAY.1 + 84, |_| ui::SOFT);
        }
        if !self.controls {
            return;
        }
        if band.0 < 110 {
            ui::shade(rows, y0, 0, 110, true, 26);
            ui::put(rows, y0, &self.back, BACK);
            ui::put(rows, y0, if self.confirm { &self.trash_red } else { &self.trash }, TRASH);
            self.title.paint(rows, W, y0, 96, 30, |_| ui::WHITE);
            self.place.paint(rows, W, y0, 98, 62, |_| ui::DIM);
            if self.confirm {
                let a = &self.ask;
                a.paint(rows, W, y0, TRASH.0 - BUTTON_R - 16 - a.w as i32, TRASH.1 - a.h as i32 / 2, |_| color::hex(0xFF8A80));
            }
        }
        if let Some(p) = time
            && band.1 > BAR.y - 70
        {
            ui::shade(rows, y0, BAR.y - 70, H as i32, false, 24);
            let done = p.done();
            let (heard, rest) = (color::hex(ui::ACCENT), color::rgb(90, 94, 110));
            for y in BAR.y.max(band.0)..(BAR.y + BAR.h).min(band.1) {
                let row = &mut rows[(y - band.0) as usize * W..][..W];
                let done = (BAR.x + done.clamp(ROUND, BAR.w - ROUND)) as usize;
                row[(BAR.x + ROUND) as usize..done].fill(heard);
                row[done..(BAR.x + BAR.w - ROUND) as usize].fill(rest);
                // Solo gli angoli sono tondi.
                for x in (BAR.x..BAR.x + ROUND).chain(BAR.x + BAR.w - ROUND..BAR.x + BAR.w) {
                    let d = ui::rounded(x as f32 + 0.5, y as f32 + 0.5, &BAR, ROUND as f32);
                    ui::ink(row, x as usize, d, if x - BAR.x < p.done() { heard } else { rest }, 1.0);
                }
            }
            // Il pomello.
            let (kx, ky) = (BAR.x + done, BAR.y + BAR.h / 2);
            let r = if p.scrubbing { 12.0 } else { 9.0 };
            for y in (ky - 14).max(band.0)..(ky + 14).min(band.1) {
                for x in kx - 14..kx + 14 {
                    let (fx, fy) = (x as f32 + 0.5 - kx as f32, y as f32 + 0.5 - ky as f32);
                    let d = rusty_math::sqrtf(fx * fx + fy * fy) - r;
                    if (0..W as i32).contains(&x) {
                        ui::ink(rows, (y - band.0) as usize * W + x as usize, d, ui::WHITE, 1.0);
                    }
                }
            }
            let (_, now_m, total_m) = &self.times;
            now_m.paint(rows, W, y0, BAR.x - 20 - now_m.w as i32, BAR.y - 6, |_| ui::WHITE);
            total_m.paint(rows, W, y0, BAR.x + BAR.w + 20, BAR.y - 6, |_| ui::SOFT);
        }
    }
}

/// Mette una foto sullo schermo: `s` punti di schermo per punto della foto, il punto `focus` (da 0 a 1) al centro, spostata
/// di `dx`. Campiona il punto più vicino: ingrandendo va bene, e rimpicciolendo la foto è già quasi della misura giusta.
fn blit(rows: &mut [u16], y0: usize, p: &Image, s: f32, focus: (f32, f32), dx: f32) {
    let n = rows.len() / W;
    if p.width == 0 || p.height == 0 {
        return;
    }
    let (pw, ph) = (p.width as f32, p.height as f32);
    // Dove va l'angolo in alto a sinistra della foto.
    let left = W as f32 / 2.0 + dx - focus.0 * pw * s;
    let top = H as f32 / 2.0 - focus.1 * ph * s;
    let (x0, x1) = (left.max(0.0) as i32, (left + pw * s).min(W as f32) as i32);
    let (y_from, y_to) = ((top.max(0.0) as i32).max(y0 as i32), ((top + ph * s).min(H as f32) as i32).min((y0 + n) as i32));
    if x0 >= x1 {
        return;
    }
    let step = (65536.0 / s) as u32;
    let start = (((x0 as f32 - left) / s) * 65536.0) as u32;
    // Alla stessa misura: una copia di righe.
    let same = (s - 1.0).abs() < 0.002;
    for y in y_from..y_to {
        let sy = (((y as f32 - top) / s) as usize).min(p.height - 1);
        let src = &p.pixels[sy * p.width..][..p.width];
        let row = &mut rows[(y as usize - y0) * W..][..W];
        if same {
            let sx = (x0 as f32 - left).max(0.0) as usize;
            let len = ((x1 - x0) as usize).min(p.width - sx.min(p.width));
            row[x0 as usize..x0 as usize + len].copy_from_slice(&src[sx..sx + len]);
            continue;
        }
        let mut u = start;
        for px in &mut row[x0 as usize..x1 as usize] {
            *px = src[((u >> 16) as usize).min(p.width - 1)];
            u += step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::big;

    #[test]
    fn la_foto_ingrandita_sta_nella_memoria() {
        // La camera: intera.
        assert_eq!(big((1288, 728), 300_000, (4 << 20, 11 << 20)), (1288, 728));
        // Un telefono da 12 megapixel, file da 4 MB, 8 MB liberi: quanto ci sta, non l'originale.
        let (w, h) = big((4000, 3000), 4 << 20, (3 << 20, 11 << 20));
        assert!((w * h * 4) as u64 + (5 << 20) <= 8 << 20 && w * 3 / 4 == h && w >= 1024, "{w} x {h}");
        // Senza memoria: niente, e niente sotto zero.
        assert_eq!(big((4000, 3000), 0, (11 << 20, 11 << 20)), (0, 0));
    }
}
