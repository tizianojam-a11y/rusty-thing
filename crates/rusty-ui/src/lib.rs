//! rusty-ui: l'interfaccia a tocco di Rusty-thing.
//!
//! Il disegno segue il modello della PPU sulla scheda: lo schermo si compone a fasce di [`BAND`]
//! righe, in RAM interna, su due core e in qualsiasi ordine. Perciò una schermata si divide in due
//! metà che non si mescolano:
//! - `handle` e i metodi `set_*` cambiano lo stato e segnano le fasce toccate in un [`Bands`];
//! - `paint(&self, ...)` disegna ciò che cade nella fascia del [`Painter`], senza cambiare nulla.
//!
//! Una schermata ferma non segna fasce, quindi non costa nulla. Con più buffer video ognuno è
//! rimasto indietro di un numero diverso di quadri: il conto lo tiene [`Buffers`].
//!
//! ```
//! use rusty_hal::TouchState;
//! use rusty_ui::{BAND, Buffers, Painter, settings::SettingsScreen, strings::Lang, theme::DARK};
//!
//! let mut screen = SettingsScreen::new(Lang::It, 80);
//! let mut buffers = Buffers::<3>::new();
//! let mut band = vec![0u16; 1024 * BAND];
//! # let (touch, now, back) = (TouchState::default(), 0, 0);
//! // A ogni quadro:
//! if let Some(_action) = screen.handle(&touch, now) { /* alla rete, alla luce */ }
//! for b in buffers.plan(screen.take_dirty(), back).iter() {
//!     screen.paint(&mut Painter::new(&mut band, 1024, (b * BAND) as i32, &DARK));
//!     // ...e la fascia `b` va nel buffer video `back`.
//! }
//! ```
//!
//! # Caratteri
//! Inter 4.001, © The Inter Project Authors (<https://github.com/rsms/inter>), licenza SIL Open Font
//! License 1.1: testo in `assets/OFL-Inter.txt`, da distribuire insieme al firmware. Le immagini in
//! `assets/*.bin` sono una versione derivata e restano sotto la stessa licenza. Le produce
//! `tools/fontgen` dal crate `damascene-fonts-inter` 0.1.0 di crates.io; la compilazione non ne ha bisogno.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod bluetooth;
pub mod bolt;
pub mod camera;
pub mod clicks;
pub mod clock;
pub mod font;
pub mod focus;
mod fab;
mod geom;
pub mod home;
pub mod idle;
pub mod input;
pub mod keyboard;
mod orbit;
mod paint;
pub mod settings;
pub mod sound;
pub mod splash;
pub mod spark;
pub mod steer;
pub mod storage;
pub mod strings;
mod tear;
pub mod theme;
pub mod widgets;
pub mod wifi;

pub use font::Icon;
pub use geom::{BAND, BANDS, Bands, Buffers, Rect};
pub use paint::{Align, Circle, Corner, Painter, R4, R8, R12, R16, R20};
