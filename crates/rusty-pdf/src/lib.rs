//! Le pagine dei PDF, disegnate in RGB565 a pezzi.
//!
//! Chi capisce il formato è `hayro`, in `vendor/`: legge il file, i caratteri, i colori, e dice che cosa disegnare. Qui c'è
//! dove si disegna: `sheet` posa le forme, `cells` e `pen` fanno i contorni, `ink` e `fills` i colori, `image` le immagini.
//! Tutti i conti sui pixel sono interi o in singola precisione: la doppia, il P4 la fa a programma.
//!
//! ```ignore
//! let file = rusty_pdf::open(&rusty_pdf::wrap(bytes), "")?;
//! let mut book = Book::new(&file);
//! let size = book.size(0);
//! book.draw(0, scale, area, &mut pixels, &stop);
//! ```

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod cells;
mod fills;
mod image;
mod ink;
mod pen;
mod sheet;

use alloc::vec::Vec;
pub use image::{Photos, photos_by};
pub use cells::Area;
use core::sync::atomic::AtomicBool;
pub use hayro_interpret::hayro_syntax::{Pdf, PdfData};
use hayro_interpret::{
    Context, Device, InterpreterCache, InterpreterSettings,
    hayro_syntax::{DecryptionError, LoadPdfError},
    interpret_page,
    util::{RectExt, TransformExt},
};
use kurbo::{Affine, Rect};
use sheet::{Sheet, Tools};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// Non è un PDF, o è troppo rovinato.
    Broken,
    /// Vuole una parola d'ordine, o un'altra.
    Locked,
    /// È cifrato in un modo che non si legge.
    Unknown,
    /// Non ha pagine.
    Empty,
}

/// Il contenuto di un file, da dare a [`open`].
pub fn wrap(bytes: Vec<u8>) -> PdfData {
    bytes.into()
}

/// Apre un file. Senza parola d'ordine, `password` è vuota.
pub fn open(data: &PdfData, password: &str) -> Result<Pdf, Trouble> {
    let pdf = Pdf::new_with_password(data.clone(), password).map_err(|e| match e {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => Trouble::Locked,
        LoadPdfError::Decryption(_) => Trouble::Unknown,
        _ => Trouble::Broken,
    })?;
    if pdf.pages().is_empty() { Err(Trouble::Empty) } else { Ok(pdf) }
}

/// Un file aperto, con ciò che conviene ricordare da una pagina all'altra.
pub struct Book<'a> {
    pdf: &'a Pdf,
    cache: InterpreterCache<'a>,
    tools: Tools,
}

impl<'a> Book<'a> {
    pub fn new(pdf: &'a Pdf) -> Self {
        Self { pdf, cache: InterpreterCache::new(), tools: Tools::default() }
    }

    pub fn pages(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Quant'è grande una pagina, in settantaduesimi di pollice, già girata dalla parte giusta.
    pub fn size(&self, page: usize) -> (f32, f32) {
        let (w, h) = self.pdf.pages()[page].render_dimensions();
        (w.clamp(1.0, 20_000.0), h.clamp(1.0, 20_000.0))
    }

    /// Disegna `area` della pagina, ingrandita di `scale`: un pixel per punto a 1. `pixels` ne ha quanti l'area. Se `stop`
    /// diventa vero finisce in fretta, e ciò che c'è non vale. `true`: c'è un'immagine che non si è potuta mostrare.
    pub fn draw(&mut self, page: usize, scale: f32, area: Area, pixels: &mut [u16], stop: &AtomicBool) -> bool {
        pixels.fill(0xFFFF);
        let page = &self.pdf.pages()[page];
        let to = Affine::scale(scale.into()) * page.initial_transform(true).to_kurbo();
        let view = Rect::new(area.x0.into(), area.y0.into(), area.x1.into(), area.y1.into());
        let mut context = Context::new(to, view, &self.cache, page.xref(), InterpreterSettings::default());
        self.tools.missed.set(false);
        let mut sheet = Sheet::new(pixels, area, &self.tools, stop);
        sheet.push_clip_rect(&to.transform_rect_bbox(page.intersected_crop_box().to_kurbo()));
        interpret_page(page, &mut context, &mut sheet);
        self.tools.missed.get()
    }

    /// Butta ciò che si può rifare: serve memoria.
    pub fn forget(&mut self) {
        (self.cache, self.tools) = (InterpreterCache::new(), Tools::default());
    }
}
