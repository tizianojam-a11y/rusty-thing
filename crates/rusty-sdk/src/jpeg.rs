//! Le foto JPEG, sciolte dal chip e rimpicciolite qui.
//!
//! ```ignore
//! let foto = jpeg::decode(&file, want)?;                  // il chip se può, altrimenti il programma
//! ```

use crate::sys;
use alloc::{alloc::alloc, boxed::Box};
use core::{alloc::Layout, marker::PhantomData, ptr::NonNull};
use rusty_abi::{Error, Span, jpeg::{GRAY, Plan, unit}};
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

/// Un'immagine intera in punti RGB565, grande com'è scritta: la scioglie il chip in un colpo, e la CPU non la tocca. La mette
/// a schermo il PPA ([`video::show`](crate::video::show) con [`POINTS`](crate::video::POINTS)). Per i video fatti di JPEG:
/// la memoria si riusa da un quadro all'altro.
#[derive(Default)]
pub struct Sheet {
    room: Option<Bands>,
    size: (usize, usize),
    whole: (usize, usize),
}

/// Perché un [`Sheet`] resta vuoto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blank {
    /// Non ci sta in memoria.
    Memory,
    /// Il file è rovinato, o non è un JPEG che si sappia leggere.
    Broken,
}

impl Sheet {
    /// I punti veri.
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// I punti in memoria: le righe sono larghe un numero intero di quadretti, e più di quelle vere.
    pub fn whole(&self) -> (usize, usize) {
        self.whole
    }

    /// Per il PPA. Righe di `whole().0` punti.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: la memoria di `Bands` è lunga così, ed è stata scritta tutta da `Sheet::room`.
        self.room.as_ref().map_or(&[], |b| unsafe { core::slice::from_raw_parts(b.0.as_ptr(), b.1.size()) })
    }

    /// Prende la memoria per `points` punti, se quella che c'è non basta.
    fn room(&mut self, points: (usize, usize), size: (usize, usize)) -> Result<NonNull<u8>, Blank> {
        let bytes = points.0 * points.1 * 2;
        if self.room.as_ref().is_none_or(|b| b.1.size() < bytes) {
            // Prima si lascia quella vecchia: tutte e due insieme potrebbero non starci.
            self.room = None;
            let new = Bands::new(bytes).ok_or(Blank::Memory)?;
            // SAFETY: appena presa, lunga così. Una volta sola: poi si riusa.
            unsafe { new.0.as_ptr().write_bytes(0, new.1.size()) };
            self.room = Some(new);
        }
        (self.size, self.whole) = (size, points);
        self.room.as_ref().map(|b| b.0).ok_or(Blank::Memory)
    }

    /// Ci scioglie `data`: il chip se può, altrimenti il programma.
    pub fn read(&mut self, data: &[u8]) -> Result<(), Blank> {
        match self.chip(data) {
            Err(Blank::Broken) => self.program(data),
            done => done,
        }
    }

    fn chip(&mut self, data: &[u8]) -> Result<(), Blank> {
        /// Ferma il chip prima che la memoria serva ad altro.
        struct Stop;
        impl Drop for Stop {
            fn drop(&mut self) {
                // SAFETY: smette e basta.
                let _ = unsafe { sys::jpeg(None) };
            }
        }
        let ready = Ready::new(data).ok().filter(|r| r.plan.sampling != GRAY).ok_or(Blank::Broken)?;
        let mut plan: Box<Plan> = Box::new(ready.plan);
        let scan = data.get(ready.scan..).ok_or(Blank::Broken)?;
        // Il chip scrive due fasce: grandi metà immagine l'una, e una dietro l'altra, la fanno intera.
        let ((w, h), (_, high)) = (plan.whole(), unit(plan.sampling));
        let half = (h / high).div_ceil(2) * high;
        let bytes = 2 * half * plan.line();
        let at = self.room((w as usize, 2 * half as usize), (plan.width as usize, plan.height as usize))?;
        plan.data = Span { start: scan.as_ptr() as usize as u32, len: scan.len() as u32 };
        plan.bands = Span { start: at.as_ptr() as usize as u32, len: bytes };
        let _stop = Stop;
        // SAFETY: `data` è in prestito, la memoria è nostra e nessuno la guarda finché c'è `self` in prestito esclusivo; il chip
        // si ferma prima di tornare.
        let (rows, step) = unsafe { sys::jpeg(Some(&plan)) }.map_err(|_| Blank::Broken)?;
        if step != half * plan.line() || rows != half.min(h) {
            return Err(Blank::Broken);
        }
        while sys::band().map_err(|_| Blank::Broken)? > 0 {}
        Ok(())
    }

    fn program(&mut self, data: &[u8]) -> Result<(), Blank> {
        const MOST: u32 = rusty_abi::jpeg::MOST;
        let p = rusty_image::decode(data, Want { width: MOST, height: MOST, under: [0; 3], as_is: true }).map_err(|_| Blank::Broken)?;
        let line = p.width.next_multiple_of(2);
        let at = self.room((line, p.height.next_multiple_of(2)), (p.width, p.height))?;
        // SAFETY: allineata a 128, presa in `room` per tutti questi punti e scritta tutta; il prestito di `self` è esclusivo.
        let out = unsafe { core::slice::from_raw_parts_mut(at.as_ptr().cast::<u16>(), line * p.height) };
        for (to, from) in out.chunks_exact_mut(line).zip(p.pixels.chunks_exact(p.width)) {
            to[..p.width].copy_from_slice(from);
        }
        Ok(())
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
