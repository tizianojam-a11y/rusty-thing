//! Le foto JPEG, sciolte dal chip e rimpicciolite qui.
//!
//! ```ignore
//! let foto = jpeg::decode(&file, want)?;                  // il chip se può, altrimenti il programma
//! ```

use crate::sys;
use alloc::{alloc::alloc, boxed::Box};
use core::{alloc::Layout, marker::PhantomData, ptr::NonNull};
use rusty_abi::{Error, Span, jpeg::Plan};
pub use rusty_image::{Picture, Strips, Want, plan::{Ready, Refusal}};

/// Righe di una fascia: tante da non chiamare il sistema di continuo, poche da restare nella cache.
const ROWS: u32 = 32;

/// Memoria che scrive il chip, a righe di cache intere.
struct Bands(NonNull<u8>, Layout);

impl Bands {
    fn new(bytes: usize) -> Option<Self> {
        let layout = Layout::from_size_align(bytes.next_multiple_of(128), 128).ok().filter(|l| l.size() > 0)?;
        // SAFETY: non è vuota.
        NonNull::new(unsafe { alloc(layout) }).map(|at| Self(at, layout))
    }
}

impl Drop for Bands {
    fn drop(&mut self) {
        // SAFETY: presa in `new` con la stessa forma.
        unsafe { alloc::alloc::dealloc(self.0.as_ptr(), self.1) };
    }
}

/// Una foto che il chip sta sciogliendo, una fascia alla volta.
pub struct Photo<'a> {
    bands: Bands,
    step: usize,
    line: usize,
    /// Fasce già viste.
    seen: usize,
    _data: PhantomData<&'a [u8]>,
}

impl<'a> Photo<'a> {
    /// `data` è il file intero, e `ready` ciò che se ne è letto.
    pub fn open(data: &'a [u8], ready: &Ready) -> Result<Self, Error> {
        let mut plan: Box<Plan> = Box::new(ready.plan);
        let line = plan.line() as usize;
        let bands = Bands::new(2 * (line * ROWS as usize).next_multiple_of(128)).ok_or(Error::Full)?;
        let scan = data.get(ready.scan..).ok_or(Error::Value)?;
        plan.data = Span { start: scan.as_ptr() as usize as u32, len: scan.len() as u32 };
        plan.bands = Span { start: bands.0.as_ptr() as usize as u32, len: bands.1.size() as u32 };
        // SAFETY: `data` è in prestito e `bands` è nostra finché c'è `Photo`, che quando finisce ferma il chip.
        let (_, step) = unsafe { sys::jpeg(Some(&plan)) }?;
        Ok(Self { bands, step: step as usize, line, seen: 0, _data: PhantomData })
    }

    /// Le prossime righe, intere anche oltre il bordo. `None`: sono finite.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<&[u8]>, Error> {
        let rows = sys::band()? as usize;
        if rows == 0 {
            return Ok(None);
        }
        let at = self.seen % 2 * self.step;
        self.seen += 1;
        // SAFETY: il sistema dice che il chip ha scritto queste righe e che non le tocca fino alla prossima chiamata, che non
        // si può fare finché il prestito dura. Stanno in `bands`, perché `step` e `rows` sono ricavati dalla sua lunghezza.
        Ok(Some(unsafe { core::slice::from_raw_parts(self.bands.0.as_ptr().add(at), rows * self.line) }))
    }
}

impl Drop for Photo<'_> {
    fn drop(&mut self) {
        // SAFETY: smette e basta. Deve succedere prima che `bands` torni libera, e i campi si lasciano dopo.
        let _ = unsafe { sys::jpeg(None) };
    }
}

/// La foto, sciolta dal chip e grande quanto serve. `None`: non la sa leggere, o il file è rovinato.
pub fn chip(data: &[u8], want: Want) -> Option<Picture> {
    let ready = Ready::new(data).ok()?;
    let mut photo = Photo::open(data, &ready).ok()?;
    let mut strips = Strips::of(&ready, &want);
    while let Some(rows) = photo.next().ok()? {
        strips.push(rows);
    }
    Some(strips.finish())
}

/// Una foto di qualunque genere: dal chip se può, altrimenti dal programma.
pub fn decode(data: &[u8], want: Want) -> Option<Picture> {
    chip(data, want).or_else(|| rusty_image::decode(data, want).ok())
}
