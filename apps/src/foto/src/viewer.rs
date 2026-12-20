//! Una foto o un video a tutto schermo.
//!
//! - Le foto scorrono col dito verso le vicine, già sciolte in memoria; con due dita, o due tocchi, si ingrandiscono, e da
//!   ingrandite si spostano. Per l'ingrandimento si scioglie la foto intera.
//! - I video partono dal loro primo quadro: si leggono un quadro alla volta, quello che serve adesso, e se il chip resta
//!   indietro si salta avanti, così il tempo resta giusto. Sotto, la barra del tempo: si trascina.
//!
//! Un tocco mostra o nasconde i comandi; il cestino chiede conferma.

use crate::{
    Kind,
    avi::{self, Movie},
    store::{self, Shot},
    ui::{self, Gesture, Icon, Rect, W, H},
};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec::Vec};
use rusty_fx::{Mask, Picture as Sprite, Writer, color};
use rusty_sdk::{
    files::{self, Error, File, Task},
    jpeg::{self, Picture as Image},
    now, sound,
};

const BUTTON_R: i32 = 28;
const BACK: (i32, i32) = (52, 52);
const TRASH: (i32, i32) = (W as i32 - 52, 52);
const PLAY: (i32, i32) = (W as i32 / 2, H as i32 / 2);
const BAR: Rect = Rect::new(150, 556, W as i32 - 300, 6);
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

/// Un video aperto.
struct Player {
    file: ui::Only<Rc<File>>,
    movie: Movie,
    frames: Vec<(u32, u32)>,
    playing: bool,
    /// Il tempo del video quando si è fermato, o `now()` meno il tempo del video se va.
    clock: u64,
    /// Il quadro che si vede, e quello che si sta leggendo.
    shown: Option<usize>,
    reading: ui::Only<Option<Task<(usize, Option<Image>)>>>,
    picture: Option<Image>,
    /// Il dito sulla barra.
    scrubbing: bool,
    /// Quadri saltati perché il chip non stava al passo, per il registro.
    skipped: u32,
    /// Il suono: i pezzi (dalla parola `movi`, byte), il campione con cui comincia ognuno, il prossimo da mettere sul
    /// nastro, e la lettura in corso con il suo giro (un salto nel tempo ne comincia un altro, e butta le letture vecchie).
    sounds: Vec<(u32, u32)>,
    starts: Vec<u64>,
    heard: u64,
    turn: u32,
    hearing: ui::Only<Option<Task<(u32, Option<Vec<u8>>)>>>,
}

/// Campioni del suono al secondo.
const RATE: u64 = avi::RATE as u64;
/// Byte letti per volta, e quanto deve restare sul nastro prima di leggerne altri: mezzo secondo.
const SIP: usize = 24_000;

impl Drop for Player {
    fn drop(&mut self) {
        if !self.sounds.is_empty() {
            sound::tape_stop();
        }
    }
}

impl Player {
    fn duration(&self) -> u64 {
        self.frames.len() as u64 * self.movie.frame_us.max(1) as u64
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
        let left = sound::tape_left() as u64;
        if !self.playing {
            if left > 0 || self.hearing.0.is_some() {
                sound::tape_stop();
                self.hearing.0 = None;
                self.turn += 1;
            }
            return;
        }
        if let Some((turn, data)) = files::poll(&mut self.hearing.0)
            && turn == self.turn
            && let Some(data) = data
        {
            let samples: Vec<i16> = data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            self.heard += sound::tape(&samples) as u64;
        }
        // Dove si è col suono, e dove si dovrebbe essere: oltre 0,15 s di scarto si riparte dal tempo del video.
        let want = Self::sample_at(self.time());
        let at = self.heard.saturating_sub(left);
        if at.abs_diff(want) > RATE * 15 / 100 && self.hearing.0.is_none() {
            sound::tape_stop();
            self.turn += 1;
            self.heard = want;
        }
        if self.hearing.0.is_some() || left > SIP as u64 / 2 {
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
        self.hearing.0 = Some(Box::pin(async move { (turn, store::read(&file, at, take).await.ok()) }));
    }

    fn frame_at(&self, at: u64) -> usize {
        ((at / self.movie.frame_us.max(1) as u64) as usize).min(self.frames.len().saturating_sub(1))
    }

    /// Fa partire la lettura del quadro di adesso, se non c'è già. Più quadri dell'indice possono essere lo stesso.
    fn feed(&mut self) {
        if self.reading.0.is_some() || self.frames.is_empty() {
            return;
        }
        let i = self.frame_at(self.time());
        if self.shown.is_some_and(|s| s == i || self.frames[s].0 == self.frames[i].0) {
            return;
        }
        if let Some(s) = self.shown {
            self.skipped += (i.saturating_sub(s + 1)) as u32;
        }
        let (off, len) = self.frames[i];
        let (file, at) = (self.file.0.clone(), self.movie.movi + off as u64 + 8);
        self.reading.0 = Some(Box::pin(async move {
            let data = store::read(&file, at, len as usize).await.ok();
            (i, data.and_then(|d| jpeg::decode(&d, store::want(W as u32, H as u32))))
        }));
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
    format!("{}:{:02}", s / 60, s % 60)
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
    pub fn new(kind: Kind) -> Self {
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
        self.player = None;
        self.opening.0 = None;
        self.full = None;
        self.full_task.0 = None;
        self.cache.retain(|(j, _)| j.abs_diff(i) <= 1);
        self.label(shots, writer);
        self.ask = writer.text(17, true, 0, self.kind.words().confirm);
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
        if self.task.0.is_none() {
            let want = [Some(self.index), self.index.checked_add(1), self.index.checked_sub(1)];
            if let Some(i) = want.into_iter().flatten().find(|&i| i < shots.len() && self.picture(i).is_none() && !self.broken.contains(&i)) {
                self.cache.retain(|(j, _)| j.abs_diff(self.index) <= 1);
                let path = shots[i].path(self.kind.folder());
                let video = self.kind == Kind::Video;
                self.task.0 = Some(Box::pin(async move {
                    let pic = if video { store::poster(path, W as u32, H as u32).await } else { store::photo(path, W as u32, H as u32).await };
                    (i, pic)
                }));
            }
        }
        if self.zoomed() && self.kind == Kind::Photo && self.full.is_none() && self.full_task.0.is_none() {
            let (i, path) = (self.index, shots[self.index].path(self.kind.folder()));
            self.full_task.0 = Some(Box::pin(async move { (i, store::photo(path, 4096, 4096).await) }));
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
                    rusty_sdk::log!("video: {} quadri da {} us, {} x {}, {} pezzi di suono", frames.len(), movie.frame_us, movie.width, movie.height, sounds.len());
                    let mut p = Player {
                        file: ui::Only(file),
                        movie,
                        frames,
                        playing: true,
                        clock: now(),
                        shown: None,
                        reading: ui::Only(None),
                        picture: None,
                        scrubbing: false,
                        skipped: 0,
                        sounds,
                        starts,
                        heard: 0,
                        turn: 0,
                        hearing: ui::Only(None),
                    };
                    p.feed();
                    self.player = Some(p);
                    self.touched = now();
                }
                _ => rusty_sdk::log!("video: non si legge"),
            }
            changed = true;
        }
        if let Some(p) = &mut self.player {
            if let Some((i, pic)) = files::poll(&mut p.reading.0) {
                if let Some(pic) = pic {
                    (p.picture, p.shown) = (Some(pic), Some(i));
                    changed = true;
                } else {
                    p.shown = Some(i);
                }
            }
            if p.playing && p.time() >= p.duration() {
                p.playing = false;
                p.clock = p.duration();
                rusty_sdk::log!("video: finito, {} quadri saltati", p.skipped);
                self.controls = true;
                changed = true;
            }
            p.feed();
            p.listen();
            // Il tempo scritto cambia una volta al secondo.
            let (at, total) = (p.time() / 1_000_000, p.duration());
            if self.times.0 != at {
                self.times = (at, writer.text(15, true, 0, &clock(p.time())), writer.text(15, true, 0, &clock(total + 999_999)));
                changed = true;
            }
            if p.playing && self.controls && now() - self.touched > CONTROLS_US && !p.scrubbing {
                self.controls = false;
                changed = true;
            }
            if p.playing {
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
                if let Some(p) = &mut self.player
                    && self.controls
                    && y > BAR.y - 40
                    && x >= BAR.x - 20
                    && x <= BAR.x + BAR.w + 20
                {
                    p.scrubbing = true;
                    let at = (x - BAR.x).clamp(0, BAR.w) as u64 * p.duration() / BAR.w as u64;
                    p.seek(at);
                }
                None
            }
            Gesture::Drag { dx, dy, x, .. } => {
                if let Some(p) = &mut self.player
                    && p.scrubbing
                {
                    let at = (x - BAR.x).clamp(0, BAR.w) as u64 * p.duration() / BAR.w as u64;
                    p.seek(at);
                    return None;
                }
                if self.zoomed() {
                    let s = self.scale();
                    let (w, h) = self.size();
                    self.focus.0 -= dx / (s * w as f32);
                    self.focus.1 -= dy / (s * h as f32);
                    self.clamp_focus();
                } else if self.player.is_none() {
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
                if !self.zoomed() && self.player.is_none() {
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
                    return Some(Action::Close);
                }
                if self.controls && ui::near(x, y, TRASH, BUTTON_R) {
                    if self.confirm {
                        let path = shots[self.index].path(self.kind.folder());
                        self.player = None;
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
                    match &mut self.player {
                        None if ui::near(x, y, PLAY, 60) || !self.controls => {
                            let path = shots[self.index].path(self.kind.folder());
                            self.opening.0 = Some(Box::pin(open_video(path)));
                            return None;
                        }
                        Some(p) if self.controls && ui::near(x, y, PLAY, 60) => {
                            if p.time() >= p.duration() {
                                (p.clock, p.shown) = (0, None);
                            }
                            let at = p.time();
                            p.playing = !p.playing;
                            p.seek(at);
                            return None;
                        }
                        _ => {}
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
        let n = rows.len() / W;
        rows.fill(0);
        let band = (y0 as i32, (y0 + n) as i32);
        if let Some(p) = &self.player
            && let Some(pic) = &p.picture
        {
            blit(rows, y0, pic, 1.0, (0.5, 0.5), 0.0);
        } else if self.zoomed() {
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
        let video = self.kind == Kind::Video;
        if video && (self.player.as_ref().is_none_or(|p| !p.playing) || self.controls) && self.dx.abs() < 1.0 {
            let icon = match &self.player {
                None => &self.play,
                Some(p) if p.playing => &self.pause_icon,
                Some(p) if p.time() >= p.duration() => &self.replay,
                Some(_) => &self.play,
            };
            if self.player.is_none() || self.controls {
                ui::put(rows, y0, icon, PLAY);
            }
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
        if let Some(p) = &self.player
            && band.1 > BAR.y - 60
        {
            ui::shade(rows, y0, BAR.y - 70, H as i32, false, 24);
            let done = (p.time() * BAR.w as u64 / p.duration().max(1)) as i32;
            for y in BAR.y.max(band.0)..(BAR.y + BAR.h).min(band.1) {
                for x in BAR.x..BAR.x + BAR.w {
                    let d = ui::rounded(x as f32 + 0.5, y as f32 + 0.5, &BAR, 3.0);
                    let c = if x - BAR.x < done { color::hex(ui::ACCENT) } else { color::rgb(90, 94, 110) };
                    ui::ink(rows, (y - band.0) as usize * W + x as usize, d, c, 1.0);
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
