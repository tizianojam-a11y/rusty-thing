//! Foto e Video: l'universo delle immagini del tablet, due mondi con lo stesso codice.
//!
//! Ognuno ha tre schermate: la camera ([`capture`]), la galleria delle miniature ([`gallery`]) e la vista a tutto schermo
//! ([`viewer`]), con il lettore per i video. Le foto stanno in `Foto/` e i video in `Video/` sulla microSD (`store`).
#![no_std]
extern crate alloc;

pub mod avi;
mod capture;
mod film;
mod gallery;
mod reel;
mod store;
mod ui;
mod viewer;

use alloc::{boxed::Box, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};
use rusty_fx::{Dirty, Writer};
use rusty_sdk::{App, BAND, Picture, files, input, now, wait_until};
use ui::{Icon, Touch, H};

/// Le foto o i video.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Photo,
    Video,
}

static ENGLISH: AtomicBool = AtomicBool::new(false);

fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

pub struct Words {
    title: &'static str,
    detail: &'static str,
    starting: &'static str,
    missing: &'static str,
    hint: &'static str,
    recording: &'static str,
    saving: &'static str,
    saved: &'static str,
    failed: &'static str,
    one: &'static str,
    many: &'static str,
    empty: &'static str,
    empty_hint: &'static str,
    confirm: &'static str,
}

const FOTO: [Words; 2] = [
    Words {
        title: "Foto",
        detail: "1288 × 728  ·  JPEG",
        starting: "La camera si accende…",
        missing: "La camera non risponde",
        hint: "Tocca il pulsante per scattare",
        recording: "",
        saving: "Si salva…",
        saved: "Salvata nella galleria",
        failed: "Non si è potuto salvare",
        one: "foto",
        many: "foto",
        empty: "Ancora nessuna foto",
        empty_hint: "Tocca la macchina fotografica in alto a destra per scattare",
        confirm: "Tocca di nuovo per eliminare",
    },
    Words {
        title: "Photos",
        detail: "1288 × 728  ·  JPEG",
        starting: "The camera is starting…",
        missing: "The camera does not answer",
        hint: "Tap the button to take a photo",
        recording: "",
        saving: "Saving…",
        saved: "Saved to the gallery",
        failed: "Could not save",
        one: "photo",
        many: "photos",
        empty: "No photos yet",
        empty_hint: "Tap the camera at the top right to take one",
        confirm: "Tap again to delete",
    },
];

const VIDEO: [Words; 2] = [
    Words {
        title: "Video",
        detail: "1288 × 728  ·  MJPEG",
        starting: "La camera si accende…",
        missing: "La camera non risponde",
        hint: "Tocca il pulsante per girare",
        recording: "Si gira: tocca di nuovo per fermare",
        saving: "Si salva…",
        saved: "Salvato nella galleria",
        failed: "Non si è potuto salvare",
        one: "video",
        many: "video",
        empty: "Ancora nessun video",
        empty_hint: "Tocca la cinepresa in alto a destra per girarne uno",
        confirm: "Tocca di nuovo per eliminare",
    },
    Words {
        title: "Video",
        detail: "1288 × 728  ·  MJPEG",
        starting: "The camera is starting…",
        missing: "The camera does not answer",
        hint: "Tap the button to record",
        recording: "Recording: tap again to stop",
        saving: "Saving…",
        saved: "Saved to the gallery",
        failed: "Could not save",
        one: "video",
        many: "videos",
        empty: "No videos yet",
        empty_hint: "Tap the camera at the top right to record one",
        confirm: "Tap again to delete",
    },
];

impl Kind {
    pub fn words(self) -> &'static Words {
        let en = ENGLISH.load(Ordering::Relaxed) as usize;
        match self {
            Kind::Photo => &FOTO[en],
            Kind::Video => &VIDEO[en],
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Kind::Photo => store::PHOTOS,
            Kind::Video => store::VIDEOS,
        }
    }

    fn exts(self) -> &'static [&'static str] {
        match self {
            Kind::Photo => &[".jpg", ".jpeg"],
            Kind::Video => &[".avi", store::FILMS[0], store::FILMS[1], store::FILMS[2]],
        }
    }

    fn icon(self) -> Icon {
        match self {
            Kind::Photo => Icon::Camera,
            Kind::Video => Icon::Film,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Camera,
    Gallery,
    View,
}

struct Frame<'a> {
    screen: Screen,
    capture: &'a capture::Capture,
    gallery: &'a gallery::Gallery,
    viewer: &'a viewer::Viewer,
    base: &'a [u16],
}

impl Picture for Frame<'_> {
    fn paint(&self, rows: &mut [u16], _width: usize, y0: usize) {
        match self.screen {
            Screen::Camera => self.capture.paint(rows, y0, self.gallery.thumb(0)),
            Screen::Gallery => self.gallery.paint(rows, y0, self.base),
            Screen::View => self.viewer.paint(rows, y0),
        }
    }
}

/// Il mondo Foto.
pub fn photo(app: App) {
    run(app, Kind::Photo);
}

/// Il mondo Video.
pub fn video(app: App) {
    run(app, Kind::Video);
}

fn run(mut app: App, kind: Kind) {
    ENGLISH.store(app.english, Ordering::Relaxed);
    let mut writer = Writer::new();
    let mut capture = Box::new(capture::Capture::new(kind, &mut writer));
    let mut gallery = Box::new(gallery::Gallery::new(kind, &mut writer));
    let mut viewer = Box::new(viewer::Viewer::new(kind, core::mem::take(&mut app.fast)));
    // Il fondo della galleria: come quello della camera, si fa la prima volta che si vede.
    let mut base = Vec::new();
    capture.set_count(0, &mut writer);
    // Aperta per un file: si vede subito quello, coi suoi vicini di cartella, e indietro vuol dire fuori.
    let direct = app.document.is_some();
    let mut listing: Option<files::Task<(Vec<store::Shot>, usize)>> = Some(match app.document {
        Some(path) => Box::pin(store::around(path, kind.exts())),
        None => Box::pin(async move { (store::shots(kind.folder(), kind.exts()).await, 0) }),
    });
    let mut screen = if direct { Screen::View } else { Screen::Camera };
    // L'ultimo quadro l'ha disegnato un film.
    let mut filmed = false;
    let mut touch = Touch::default();
    let mut gestures = Vec::with_capacity(8);
    let mut dirty = Dirty::new(H / BAND, BAND);
    loop {
        let (state, _) = input();
        gestures.clear();
        touch.read(&state, &mut gestures);
        let mut changed = !gestures.is_empty();
        let mut next = screen;
        let mut leave = false;
        for &g in &gestures {
            match screen {
                Screen::Camera => match capture.gesture(g, &mut writer) {
                    Some(capture::Event::Gallery) => next = Screen::Gallery,
                    Some(capture::Event::Back) => leave = true,
                    _ => {}
                },
                Screen::Gallery => match gallery.gesture(g) {
                    Some(gallery::Action::Open(i)) => {
                        viewer.open(i, &gallery.shots, &mut writer);
                        next = Screen::View;
                    }
                    Some(gallery::Action::Camera) => next = Screen::Camera,
                    Some(gallery::Action::Back) => leave = true,
                    None => {}
                },
                Screen::View => {
                    if let Some(viewer::Action::Close) = viewer.gesture(g, &gallery.shots) {
                        next = Screen::Gallery;
                        leave = direct;
                    }
                }
            }
            if next != screen || leave {
                break;
            }
        }
        if leave {
            capture.leave();
            return;
        }
        if let Some((shots, at)) = files::poll(&mut listing) {
            capture.set_count(shots.len(), &mut writer);
            gallery.set(shots, &mut writer);
            if direct {
                viewer.open(at, &gallery.shots, &mut writer);
                viewer.start(&gallery.shots);
            }
            changed = true;
        }
        // Le miniature aspettano: a un film servono la microSD e i due core, e chi apre un file solo non le vede.
        if !direct && !viewer.busy() {
            changed |= gallery.step() && screen != Screen::View;
        }
        match screen {
            Screen::Camera => {
                if let Some(capture::Event::Saved(shot, thumb)) = capture.step(&mut writer, &mut changed, &mut dirty) {
                    gallery.add(shot, thumb, &mut writer);
                    capture.set_count(gallery.shots.len(), &mut writer);
                }
            }
            Screen::View => {
                if viewer.busy() {
                    capture.dress(false);
                    base = Vec::new();
                }
                if viewer.tight() {
                    gallery.forget();
                }
                let (c, action) = viewer.step(&gallery.shots, &mut writer);
                changed |= c;
                if let Some(viewer::Action::Removed(i)) = action {
                    gallery.remove(i, &mut writer);
                    capture.set_count(gallery.shots.len(), &mut writer);
                    if direct {
                        return;
                    }
                    if gallery.shots.is_empty() {
                        next = Screen::Gallery;
                    } else {
                        viewer.open(i.min(gallery.shots.len() - 1), &gallery.shots, &mut writer);
                    }
                }
            }
            Screen::Gallery => {}
        }
        if next != screen {
            if screen == Screen::Camera {
                capture.leave();
            }
            // Il dito che ha cambiato schermata non vale per quella nuova finché non si stacca.
            touch.reset();
            screen = next;
            changed = true;
        }
        if screen == Screen::View && viewer.filming() {
            filmed = true;
            wait_until(viewer.present(&mut app.screen, changed).min(now() + 12_000));
            continue;
        }
        if changed || core::mem::take(&mut filmed) {
            dirty.all();
        }
        let back = app.screen.back_index();
        let drew = !dirty.clean(back);
        if drew {
            match screen {
                Screen::Camera => capture.dress(true),
                Screen::Gallery if base.is_empty() => base = ui::backdrop(),
                _ => {}
            }
            let frame = Frame { screen, capture: &capture, gallery: &gallery, viewer: &viewer, base: &base };
            let bands: Vec<usize> = dirty.take(back).collect();
            app.screen.draw(&frame, bands.into_iter());
        }
        // Sulla camera si mostra sempre, anche senza niente di nuovo: è lì che il sistema mette l'anteprima.
        if drew || screen == Screen::Camera && capture.eye == capture::Eye::Live {
            app.screen.show();
        } else {
            wait_until(viewer.due.min(now() + 12_000));
        }
    }
}
