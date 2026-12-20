//! Ciò che le app d'ufficio hanno in comune.
//!
//! Un'app è una [`Scene`]: sente le dita, fa passare il tempo, e dà una [`Face`] da disegnare. [`run`] le tiene insieme, e
//! quando non succede niente non consuma niente.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

#[cfg(feature = "pictures")]
pub mod album;
pub mod pick;
pub mod recent;
pub mod shell;
pub mod slide;

use alloc::{format, string::String, vec::Vec};
use rusty_hal::TouchState;
use rusty_sdk::{
    App, Picture, abi,
    files::{self, Buffer, Error},
    input, now, sound, wait_until,
};
use rusty_type::Type;
use rusty_ui::{
    Bands, Buffers, Painter, Rect,
    input::{Gesture, Pointer},
    strings::Lang,
    theme::{Color, DARK, Ramp, Theme},
};

/// Ciò che serve a ogni schermata.
pub struct Desk {
    pub lang: Lang,
    pub t: Type,
    pub dirty: Bands,
}

impl Desk {
    pub fn new(app: &App) -> Self {
        Self { lang: Lang::from_code(app.language), t: Type::new(), dirty: Bands::ALL }
    }

    /// Come [`Desk::new`], senza corsivo: [`Type::upright`].
    pub fn upright(app: &App) -> Self {
        Self { lang: Lang::from_code(app.language), t: Type::upright(), dirty: Bands::ALL }
    }

    pub fn redraw(&mut self) {
        self.dirty = Bands::ALL;
    }
}

/// I numeri degli inchiostri nei testi impaginati.
pub struct Ink;

impl Ink {
    pub const TEXT: u8 = 0;
    pub const DIM: u8 = 1;
    pub const ACCENT: u8 = 2;
    pub const LINK: u8 = 3;
    pub const ERROR: u8 = 4;
}

/// Le sfumature degli inchiostri su un fondo.
pub fn ramps<'a>(theme: &'a Theme, under: Color) -> impl Fn(u8) -> &'a Ramp {
    move |ink| {
        let color = match ink {
            Ink::TEXT => Color::Text,
            Ink::DIM => Color::Dim,
            Ink::ERROR => Color::Error,
            _ => Color::Accent,
        };
        theme.ramp(under, color)
    }
}

/// Le scritte di un'app nelle due lingue: `words! { Open: "Apri", "Open"; }` fa un `enum Word` col suo `get`.
#[macro_export]
macro_rules! words {
    ($($key:ident: $it:literal, $en:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Word { $($key),* }

        impl Word {
            #[cfg(test)]
            pub const ALL: &[Self] = &[$(Self::$key),*];

            pub const fn get(self, lang: rusty_ui::strings::Lang) -> &'static str {
                match (self, lang.words()) {
                    $((Self::$key, rusty_ui::strings::Lang::It) => $it, (Self::$key, _) => $en,)*
                }
            }
        }
    };
}

/// Come Windows: 1 MB sono 1024 KB.
pub fn size(bytes: u32, lang: Lang) -> String {
    let comma = if lang.comma() { ',' } else { '.' };
    match bytes {
        0..1024 => format!("{bytes} byte"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{}{comma}{} MB", bytes >> 20, (bytes >> 10 & 1023) * 10 / 1024),
    }
}

/// Il nome di un file, dal suo percorso, e la cartella che lo contiene.
pub fn split(path: &str) -> (&str, &str) {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    (name, folder.rsplit_once('/').map_or(if folder.len() > 1 { folder } else { "" }, |f| f.1))
}

/// Un file intero in memoria. Se supera `most` byte, o non c'è posto, [`Error::Full`].
pub async fn load(path: &str, most: usize) -> Result<Vec<u8>, Error> {
    let file = files::open(path).await?;
    let size = usize::try_from(file.size).ok().filter(|s| *s <= most).ok_or(Error::Full)?;
    let mut all = Vec::new();
    all.try_reserve_exact(size).map_err(|_| Error::Full)?;
    let mut room = Buffer::new(Buffer::MOST.min(size.max(1)));
    while all.len() < size {
        let n;
        (room, n) = file.read(all.len() as u64, room).await?;
        if n == 0 {
            return Err(Error::Broken);
        }
        all.extend_from_slice(&room[..n.min(size - all.len())]);
    }
    Ok(all)
}

/// Solo ciò che si disegna: lo fanno due fili insieme.
pub trait Face: Sync {
    fn paint(&self, p: &mut Painter);
}

pub trait Scene {
    fn desk(&mut self) -> &mut Desk;
    /// Un gesto. `false`: si esce dall'app.
    fn touch(&mut self, g: Gesture, t: u64) -> bool;
    /// Due dita o più. `false`: non interessano, vale il primo.
    fn pinch(&mut self, _fingers: &TouchState, _t: u64) -> bool {
        false
    }
    /// Si sta scrivendo: un secondo dito è un'altra lettera.
    fn typing(&self) -> bool {
        false
    }
    /// Fa passare il tempo, e dice quando richiamarlo se non succede altro.
    fn tick(&mut self, t: u64) -> u64;
    /// È finita: si esce senza che nessuno tocchi niente.
    fn over(&self) -> bool {
        false
    }
    fn face(&self) -> impl Face;
}

struct Show<F>(F);

impl<F: Face> Picture for Show<F> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        let p = &mut Painter::new(rows, width, y as i32, &DARK);
        p.fill(Rect::new(0, 0, 1024, 600), Color::Screen);
        self.0.paint(p);
    }
}

/// Un dito che si stacca entro tanto, e senza essersi mosso più di [`STILL`] punti, è un tocco.
const TAP_US: u64 = 450_000;
const STILL: i32 = 24;

/// Il suono di un gesto: un tasto premuto mentre si scrive, un tocco che ha cambiato qualcosa sullo schermo. Lo sa senza
/// che le app dicano niente: guarda se il gesto ha sporcato delle fasce. Un trascinamento, o un tocco nel vuoto, tace.
#[derive(Default)]
struct Ear {
    down: Option<(i32, i32, u64)>,
    moved: bool,
}

impl Ear {
    fn hear(&mut self, g: Gesture, t: u64, typing: bool, changed: bool) {
        match g {
            Gesture::Down { x, y } => {
                (self.down, self.moved) = (Some((x, y, t)), false);
                if typing && changed {
                    sound::cue(sound::Cue::Key);
                }
            }
            Gesture::Move { x, y } => {
                if let Some((x0, y0, _)) = self.down {
                    self.moved |= (x - x0).abs().max((y - y0).abs()) > STILL;
                }
            }
            Gesture::Up => {
                if let Some((_, _, t0)) = self.down.take()
                    && !typing
                    && !self.moved
                    && t - t0 < TAP_US
                    && changed
                {
                    sound::cue(sound::Cue::Tap);
                }
            }
        }
    }
}

/// Fa vivere un'app finché non si esce.
pub fn run(mut app: App, mut scene: impl Scene) {
    let (mut pointer, mut buffers) = (Pointer::new(), Buffers::<{ abi::FRAMES }>::new());
    // Il dito che ha aperto l'app non tocca niente di ciò che c'è dentro.
    pointer.ignore(&input().0);
    let mut pinching = false;
    let mut ear = Ear::default();
    loop {
        let (t, fingers) = (now(), input().0);
        if (fingers.count > 1 || pinching) && !scene.typing() && scene.pinch(&fingers, t) {
            // Finché non si alzano tutte, quelle dita non fanno altro.
            pinching = fingers.count > 0;
            pointer.ignore(&fingers);
        } else {
            pinching = false;
            for g in pointer.update(&fingers, scene.typing()).into_iter().flatten() {
                let (typing, before) = (scene.typing(), scene.desk().dirty);
                if !scene.touch(g, t) {
                    return;
                }
                ear.hear(g, t, typing, scene.desk().dirty != before);
            }
        }
        let next = scene.tick(t);
        if scene.over() {
            return;
        }
        let bands = buffers.plan(scene.desk().dirty.take(), app.screen.back_index());
        if !bands.is_empty() {
            app.screen.draw(&Show(scene.face()), bands.iter());
            app.screen.show();
        } else {
            wait_until(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_names() {
        assert_eq!((size(1_700_000, Lang::It).as_str(), size(900, Lang::It).as_str()), ("1,6 MB", "900 byte"));
        assert_eq!(split("1/Documenti/Casa/bolletta.pdf"), ("bolletta.pdf", "Casa"));
        assert_eq!(split("1/bolletta.pdf"), ("bolletta.pdf", ""));
    }
}
