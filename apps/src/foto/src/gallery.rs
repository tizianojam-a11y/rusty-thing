//! La galleria: le miniature in quattro colonne, dalla più nuova, che scorrono sotto il dito e continuano per inerzia.
//! Le miniature si sciolgono una alla volta, prima quelle che si vedono; quelle lontane si lasciano andare.

use crate::{
    Kind,
    store::{self, Shot},
    ui::{self, Gesture, Icon, Rect, W, H},
};
use alloc::{boxed::Box, format, vec::Vec};
use rusty_fx::{Mask, Picture as Sprite, Writer, color};
use rusty_sdk::{
    files::{self, Task},
    jpeg::Picture as Image,
};

const COLS: usize = 4;
pub const TILE_W: i32 = 236;
pub const TILE_H: i32 = 133;
const GAP: i32 = 12;
const X0: i32 = (W as i32 - (COLS as i32 * TILE_W + (COLS as i32 - 1) * GAP)) / 2;
/// Sotto la testata.
const TOP: i32 = 104;
pub const BACK: (i32, i32) = (52, 52);
pub const CAMERA: (i32, i32) = (W as i32 - 52, 52);
const BUTTON_R: i32 = 28;
/// Più di tante miniature in memoria e si lasciano quelle lontane.
const KEEP: usize = 40;

pub enum Action {
    Open(usize),
    Camera,
    Back,
}

pub struct Gallery {
    pub shots: Vec<Shot>,
    thumbs: Vec<Option<Image>>,
    /// Quella che si sta sciogliendo.
    task: ui::Only<Option<Task<(usize, Option<Image>)>>>,
    loading: Option<usize>,
    scroll: f32,
    speed: f32,
    held: bool,
    pub listed: bool,
    kind: Kind,
    back: Sprite,
    camera: Sprite,
    badge: Sprite,
    title: Mask,
    count: Mask,
    empty: (Mask, Mask, Sprite),
}

fn tile(i: usize, scroll: f32) -> Rect {
    let (c, r) = ((i % COLS) as i32, (i / COLS) as i32);
    Rect::new(X0 + c * (TILE_W + GAP), TOP + r * (TILE_H + GAP) - scroll as i32, TILE_W, TILE_H)
}

impl Gallery {
    pub fn new(kind: Kind, writer: &mut Writer) -> Self {
        let w = kind.words();
        Self {
            shots: Vec::new(),
            thumbs: Vec::new(),
            task: ui::Only(None),
            loading: None,
            scroll: 0.0,
            speed: 0.0,
            held: false,
            listed: false,
            kind,
            back: ui::button(Icon::Back, BUTTON_R, None),
            camera: ui::button(kind.icon(), BUTTON_R, None),
            badge: ui::button(Icon::Play, 16, None),
            title: writer.text(30, true, 1, w.title),
            count: Mask::default(),
            empty: (writer.text(24, true, 0, w.empty), writer.text(18, false, 0, w.empty_hint), ui::icon(kind.icon(), 120)),
        }
    }

    pub fn set(&mut self, shots: Vec<Shot>, writer: &mut Writer) {
        self.thumbs = (0..shots.len()).map(|_| None).collect();
        self.shots = shots;
        (self.task.0, self.loading, self.listed) = (None, None, true);
        self.scroll = self.scroll.min(self.most());
        self.recount(writer);
    }

    /// Lascia le miniature: si rifanno quando si rivedono.
    pub fn forget(&mut self) {
        self.thumbs.iter_mut().for_each(|t| *t = None);
        (self.task.0, self.loading) = (None, None);
    }

    fn recount(&mut self, writer: &mut Writer) {
        let n = self.shots.len();
        let w = self.kind.words();
        self.count = writer.text(17, false, 0, &format!("{n} {}", if n == 1 { w.one } else { w.many }));
    }

    /// Uno nuovo, appena fatto: va per primo, con la sua miniatura se c'è già.
    pub fn add(&mut self, shot: Shot, thumb: Option<Image>, writer: &mut Writer) {
        self.shots.insert(0, shot);
        self.thumbs.insert(0, thumb);
        // Quella che si stava sciogliendo è scesa di un posto.
        self.loading = self.loading.map(|i| i + 1);
        self.recount(writer);
    }

    pub fn remove(&mut self, i: usize, writer: &mut Writer) {
        if i < self.shots.len() {
            self.shots.remove(i);
            self.thumbs.remove(i);
            self.loading = match self.loading {
                Some(l) if l == i => {
                    self.task.0 = None;
                    None
                }
                Some(l) if l > i => Some(l - 1),
                other => other,
            };
            self.recount(writer);
        }
    }

    pub fn thumb(&self, i: usize) -> Option<&Image> {
        self.thumbs.get(i)?.as_ref()
    }

    fn most(&self) -> f32 {
        let rows = self.shots.len().div_ceil(COLS) as i32;
        (TOP + rows * (TILE_H + GAP) + 24 - H as i32).max(0) as f32
    }

    fn visible(&self) -> (usize, usize) {
        let first = ((self.scroll as i32 - TILE_H) / (TILE_H + GAP)).max(0) as usize * COLS;
        let last = (((self.scroll as i32 + H as i32 - TOP) / (TILE_H + GAP)) as usize + 1) * COLS;
        (first, last.min(self.shots.len()))
    }

    /// Un passo: l'inerzia e le miniature. Dice se è cambiato qualcosa da vedere.
    pub fn step(&mut self) -> bool {
        let mut changed = false;
        if !self.held && self.speed.abs() > 0.3 {
            self.scroll = (self.scroll - self.speed).clamp(0.0, self.most());
            self.speed *= 0.94;
            changed = true;
        }
        if let Some((i, thumb)) = files::poll(&mut self.task.0) {
            if self.loading == Some(i) && i < self.thumbs.len() {
                // Senza immagine si segna lo stesso: un file rovinato non si riprova all'infinito.
                self.thumbs[i] = Some(thumb.unwrap_or_else(|| Image { width: 0, height: 0, pixels: Vec::new(), full: (0, 0) }));
                changed = true;
            }
            self.loading = None;
        }
        if self.task.0.is_none() {
            self.next_thumb();
        }
        changed
    }

    fn next_thumb(&mut self) {
        let (first, last) = self.visible();
        let ahead = (last + COLS * 2).min(self.shots.len());
        let Some(i) = (first..ahead).find(|&i| self.thumbs[i].is_none()) else { return };
        // Troppe in memoria: via quelle lontane da qui.
        if self.thumbs.iter().filter(|t| t.is_some()).count() >= KEEP {
            let (lo, hi) = (first.saturating_sub(COLS * 4), ahead + COLS * 4);
            for (j, t) in self.thumbs.iter_mut().enumerate() {
                if j < lo || j >= hi {
                    *t = None;
                }
            }
        }
        let path = self.shots[i].path(self.kind.folder());
        let video = self.kind == Kind::Video;
        self.loading = Some(i);
        self.task.0 = Some(Box::pin(async move {
            let (w, h) = (TILE_W as u32, TILE_H as u32);
            let pic = if video { store::poster(path, w, h).await } else { store::photo(path, w, h).await };
            (i, pic)
        }));
    }

    pub fn gesture(&mut self, g: Gesture) -> Option<Action> {
        match g {
            Gesture::Down { .. } => {
                (self.held, self.speed) = (true, 0.0);
                None
            }
            Gesture::Drag { dy, .. } => {
                self.scroll = (self.scroll - dy).clamp(0.0, self.most());
                None
            }
            Gesture::Release { vy, .. } => {
                (self.held, self.speed) = (false, vy);
                None
            }
            Gesture::Tap { x, y } | Gesture::DoubleTap { x, y } => {
                self.held = false;
                if ui::near(x, y, BACK, BUTTON_R) {
                    return Some(Action::Back);
                }
                if ui::near(x, y, CAMERA, BUTTON_R) {
                    return Some(Action::Camera);
                }
                if y < TOP - 8 {
                    return None;
                }
                let (first, last) = self.visible();
                (first..last).find(|&i| tile(i, self.scroll).contains(x, y)).map(Action::Open)
            }
            Gesture::Pinch { .. } => None,
        }
    }

    pub fn paint(&self, rows: &mut [u16], y0: usize, base: &[u16]) {
        let n = rows.len() / W;
        rows.copy_from_slice(&base[y0 * W..(y0 + n) * W]);
        let band = (y0 as i32, (y0 + n) as i32);
        let (first, last) = self.visible();
        let video = self.kind == Kind::Video;
        for i in first..last {
            let r = tile(i, self.scroll);
            if r.y + r.h <= band.0 || r.y >= band.1 {
                continue;
            }
            match self.thumbs[i].as_ref().filter(|t| t.width > 0) {
                Some(t) => ui::cover_blit(rows, y0, &t.pixels, t.width, t.height, &r, 10.0),
                None => {
                    // Al suo posto, finché non c'è: un vetro scuro.
                    for y in r.y.max(band.0)..(r.y + r.h).min(band.1) {
                        for x in r.x..r.x + r.w {
                            let d = ui::rounded(x as f32 + 0.5, y as f32 + 0.5, &r, 10.0);
                            let shade = color::rgb(30, 32, 42);
                            ui::ink(rows, (y - band.0) as usize * W + x as usize, d, shade, 1.0);
                        }
                    }
                }
            }
            if video {
                ui::put(rows, y0, &self.badge, (r.x + 26, r.y + r.h - 26));
            }
        }
        // La testata, sopra ciò che scorre.
        if band.0 < TOP {
            // Ciò che scorre sparisce sotto il fondo, con una sfumatura.
            for y in band.0..band.1.min(TOP) {
                let row = &mut rows[(y - band.0) as usize * W..][..W];
                let under = &base[y as usize * W..][..W];
                let fade = TOP - 14;
                if y < fade {
                    row.copy_from_slice(under);
                } else {
                    let a = ((TOP - y) * 32 / 14) as u32;
                    for (p, &b) in row.iter_mut().zip(under) {
                        *p = color::mix(*p, b, a);
                    }
                }
            }
            ui::put(rows, y0, &self.back, BACK);
            ui::put(rows, y0, &self.camera, CAMERA);
            self.title.paint(rows, W, y0, 96, 26, |_| ui::WHITE);
            self.count.paint(rows, W, y0, 98, 64, |_| ui::DIM);
        }
        if self.listed && self.shots.is_empty() {
            let (big, hint, icon) = &self.empty;
            icon.glow(rows, W, y0, (W as i32 - icon.w as i32) / 2, 190, 6);
            big.paint(rows, W, y0, (W as i32 - big.w as i32) / 2, 340, |_| ui::SOFT);
            hint.paint(rows, W, y0, (W as i32 - hint.w as i32) / 2, 384, |_| ui::DIM);
        }
    }
}
