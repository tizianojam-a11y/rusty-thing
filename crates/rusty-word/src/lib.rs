//! I documenti di testo: `.docx` e testo semplice.
//!
//! Un documento è una fila di paragrafi ([`Para`]); quelli nelle tabelle sanno in quale cella stanno. Ciò che nel file sta fra un
//! paragrafo e l'altro non si tocca mai, e un paragrafo che nessuno ha cambiato si riscrive byte per byte com'era: così salvare
//! non rovina ciò che questo programma non conosce.
//!
//! Ogni modifica è «questi paragrafi diventano questi altri» ([`Doc::undo`] fa il contrario).
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod docx;
mod edit;
mod lists;
pub mod look;
mod package;
pub mod para;
pub mod plain;

use alloc::{boxed::Box, format, string::String, vec::Vec};
pub use edit::{Change, Reach, Spot};
use look::{Face, Form, FormPatch, Patch};
pub use para::{Cell, Para, Pin, Run, Sign};
pub use rusty_zip::Trouble;

/// Gli stili che si possono scegliere.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Title,
    Head1,
    Head2,
    Head3,
    Quote,
}

impl Kind {
    pub const ALL: [Self; 6] = [Self::Text, Self::Title, Self::Head1, Self::Head2, Self::Head3, Self::Quote];

    /// Come si chiama nel formato, uguale in tutte le lingue.
    fn name(self) -> &'static str {
        match self {
            Self::Text => "normal",
            Self::Title => "title",
            Self::Head1 => "heading 1",
            Self::Head2 => "heading 2",
            Self::Head3 => "heading 3",
            Self::Quote => "quote",
        }
    }
}

/// Uno stile di paragrafo o di carattere, già sommato a quelli su cui si basa.
#[derive(Clone, Debug, Default)]
pub(crate) struct Style {
    pub id: String,
    /// Minuscolo.
    pub name: String,
    pub letters: bool,
    pub run: Patch,
    pub form: FormPatch,
}

/// Un aspetto di lettere: l'XML com'è, e ciò che ne sappiamo leggere.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Ink {
    pub raw: String,
    pub patch: Patch,
}

/// Le colonne di una tabella, in ventesimi di punto.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub columns: Vec<u32>,
    pub lines: bool,
}

/// Un'immagine: la parte dell'archivio che la contiene, e quanto è grande sulla pagina, in ventesimi di punto.
#[derive(Clone, PartialEq, Debug)]
pub struct Picture {
    pub part: String,
    pub width: u32,
    pub height: u32,
}

pub(crate) enum Origin {
    Docx(Box<package::Package>),
    Text(plain::Writing),
}

pub struct Doc {
    pub paras: Vec<Para>,
    pub tables: Vec<Table>,
    pub pictures: Vec<Picture>,
    pub(crate) inks: Vec<Ink>,
    pub(crate) shapes: Vec<para::Shape>,
    /// Il primo è quello normale.
    pub(crate) styles: Vec<Style>,
    /// I tag `<w:hyperlink ...>`. Il primo è vuoto.
    pub(crate) links: Vec<String>,
    /// Qualche paragrafo ha il suo numero o il suo punto.
    pub(crate) labels: bool,
    pub(crate) lists: Vec<lists::List>,
    pub(crate) origin: Origin,
    pub(crate) history: edit::History,
}

impl Doc {
    /// Apre un documento, riconoscendolo da com'è fatto.
    pub fn open(bytes: Vec<u8>) -> Result<Self, Trouble> {
        if bytes.starts_with(b"PK") || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return docx::open(bytes);
        }
        plain::open(&bytes)
    }

    /// Un `.docx` vuoto.
    pub fn new() -> Self {
        docx::open(docx::blank()).expect("quello vuoto è nostro")
    }

    /// Se ha solo testo: niente grassetti né titoli.
    pub fn plain(&self) -> bool {
        matches!(self.origin, Origin::Text(_))
    }

    /// Viene da un modello: si salva altrove.
    pub fn template(&self) -> bool {
        matches!(&self.origin, Origin::Docx(p) if p.template())
    }

    /// I byte del file.
    pub fn save(&self) -> Vec<u8> {
        match &self.origin {
            Origin::Docx(p) => p.save(self),
            Origin::Text(w) => plain::save(self, w),
        }
    }

    /// Un'immagine del documento, com'è nel file.
    pub fn picture(&self, n: u16, most: usize) -> Option<Vec<u8>> {
        let (Origin::Docx(p), Some(it)) = (&self.origin, self.pictures.get(n as usize)) else { return None };
        p.archive.read(&it.part, most)?.ok()
    }

    /// Le lettere di un paragrafo quando nessuno dice altro.
    pub fn base(&self, para: &Para) -> Face {
        self.style(para).run.on(Face::PLAIN)
    }

    pub fn face(&self, base: Face, kind: u16) -> Face {
        self.inks.get(kind as usize).map_or(base, |i| i.patch.on(base))
    }

    pub(crate) fn shape(&self, para: &Para) -> &para::Shape {
        &self.shapes[para.form as usize]
    }

    fn style(&self, para: &Para) -> &Style {
        &self.styles[self.shape(para).style as usize]
    }

    pub fn form(&self, para: &Para) -> Form {
        let (style, own) = (&self.style(para).form, &self.shape(para).patch);
        // I rientri di un elenco contano più di quelli dello stile, e meno di quelli del paragrafo.
        let mut all = style.with(own);
        if let Some((list, deep)) = all.form().list
            && let Some(level) = self.level(list, deep)
        {
            let from = FormPatch { left: Some(level.left), first: Some(level.first), ..FormPatch::default() };
            let style = if own.list.is_some() { style.with(&from) } else { from.with(style) };
            all = style.with(own);
        }
        all.form()
    }

    /// Uno dopo l'altro con lo stesso stile, che chiede di stare stretto: niente spazio in mezzo.
    pub fn close(&self, a: &Para, b: &Para) -> bool {
        self.shape(a).style == self.shape(b).style && self.form(a).tight && self.form(b).tight
    }

    /// Lo stile di un paragrafo, se è uno di quelli da scegliere.
    pub fn kind(&self, para: &Para) -> Option<Kind> {
        let name = &self.style(para).name;
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }

    /// Dove porta un collegamento, se è fuori dal documento.
    pub fn link(&self, n: u16) -> Option<String> {
        let Origin::Docx(p) = &self.origin else { return None };
        p.target(self.links.get(n as usize)?)
    }

    /// Il numero di un aspetto di lettere, aggiungendolo se è nuovo.
    pub(crate) fn ink(&mut self, raw: &str) -> u16 {
        if let Some(i) = self.inks.iter().position(|k| k.raw == raw) {
            return i as u16;
        }
        // Più di così non ne ha nessuno: da lì in poi si perde l'aspetto, non il testo.
        if self.inks.len() >= u16::MAX as usize {
            return 0;
        }
        let (own, style) = look::read_run(raw);
        let under = style.and_then(|id| self.styles.iter().find(|s| s.letters && s.id == id)).map_or(Patch::default(), |s| s.run);
        self.inks.push(Ink { raw: raw.into(), patch: under.with(&own) });
        self.inks.len() as u16 - 1
    }

    /// Il numero di una forma di paragrafo, aggiungendola se è nuova.
    pub(crate) fn mold(&mut self, raw: &str) -> u16 {
        if let Some(i) = self.shapes.iter().position(|k| k.raw == raw) {
            return i as u16;
        }
        if self.shapes.len() >= u16::MAX as usize {
            return 0;
        }
        let (patch, style) = look::read_form(raw);
        let style = style.and_then(|id| self.styles.iter().position(|s| !s.letters && s.id == id)).unwrap_or(0) as u16;
        self.shapes.push(para::Shape { raw: raw.into(), patch, style });
        self.shapes.len() as u16 - 1
    }

    /// Caratteri e parole, per dirlo a chi scrive.
    pub fn count(&self) -> (usize, usize) {
        self.paras.iter().fold((0, 0), |(c, w), p| (c + p.text.chars().count(), w + p.text.split_whitespace().count()))
    }

    /// Le prime parole: un nome per il file, quando non ne ha.
    pub fn first_words(&self) -> String {
        let line = self.paras.iter().map(|p| p.text.trim()).find(|t| !t.is_empty()).unwrap_or_default();
        let mut out = String::new();
        for w in line.split_whitespace() {
            if out.chars().count() + w.chars().count() > 40 {
                break;
            }
            out = if out.is_empty() { w.into() } else { format!("{out} {w}") };
        }
        out.retain(|c| !"\\/:*?\"<>|".contains(c) && !c.is_control());
        out.trim_matches(|c: char| c == '.' || c == ',' || c.is_whitespace()).into()
    }
}

impl Default for Doc {
    fn default() -> Self {
        Self::new()
    }
}
