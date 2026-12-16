//! Composizione di un quadro su due fili, uno per core.
//!
//! Lo schermo è diviso in fasce di [`BAND`] righe. I due fili se le prendono da un elenco comune, così chi trova righe
//! leggere ne fa di più. Ogni fascia si compone nella RAM interna e va nel framebuffer in PSRAM una volta sola: gli strati
//! sovrapposti non toccano la PSRAM. La copia la fa il DMA, un canale per core, mentre il core compone già la fascia
//! successiva: scritta dalla CPU costerebbe 14 ms a quadro (87 MB/s, docs/bench/bench.md).
//!
//! Cosa disegnare lo dice un [`Picture`]. Come ci si sveglia e come si copia lo dice chi usa questo crate, con [`Floor`] e
//! [`Copier`]: il sistema parla con il kernel e col DMA, un'app fa chiamate di sistema, e il resto è lo stesso codice.

#![cfg_attr(not(test), no_std)]

use core::{
    cell::UnsafeCell,
    marker::PhantomData,
    sync::atomic::{AtomicU32, Ordering},
};

/// Righe per fascia: 16 KB di RAM interna per filo a 1024 pixel di larghezza.
pub const BAND: usize = 8;
pub const BAND_PIXELS: usize = 1024 * BAND;
/// Fasce di uno schermo, al massimo.
pub const MAX_BANDS: usize = 128;

/// Qualcosa che sa disegnare una fascia qualsiasi dello schermo, anche da due core insieme.
pub trait Picture: Sync {
    /// Riempie `rows`, righe intere di `width` pixel, la prima delle quali è la riga `y`.
    fn paint(&self, rows: &mut [u16], width: usize, y: usize);
}

/// La memoria interna di un filo: una fascia in composizione, una in viaggio verso la PSRAM. Allineata alla riga di cache,
/// come vuole il DMA, e alla grana della protezione della memoria, perché il sistema la presta alle app.
#[repr(C, align(128))]
pub struct Room(pub [[u16; BAND_PIXELS]; 2]);

impl Room {
    pub const fn new() -> Self {
        Self([[0; BAND_PIXELS]; 2])
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

/// Come i fili si aspettano.
pub trait Floor {
    type Thread: Copy;
    fn me() -> Self::Thread;
    /// Si ferma finché qualcuno lo sveglia. Una sveglia arrivata prima non si perde, e può svegliarsi senza motivo.
    fn park();
    fn unpark(thread: Self::Thread);
}

/// Copia una fascia alla volta, mentre il filo fa altro.
pub trait Copier {
    /// Comincia a copiare `len` byte. Prima aspetta la copia precedente.
    ///
    /// # Safety
    /// `to` e `from` sono allineati a 64, validi per `len` byte, multiplo di 64, e fino al prossimo [`finish`](Self::finish)
    /// o `start` nessuno scrive `from` né tocca `to`.
    unsafe fn start(&mut self, to: *mut u8, from: *const u8, len: usize);
    fn finish(&mut self);
}

/// Un quadro da comporre.
#[derive(Clone, Copy)]
struct Job<T> {
    picture: *const (dyn Picture + 'static),
    fb: *mut u16,
    width: usize,
    /// Le fasce da comporre, in ordine.
    bands: [u8; MAX_BANDS],
    count: u32,
    /// Il filo da svegliare a quadro finito.
    owner: Option<T>,
}

struct Nothing;

impl Picture for Nothing {
    fn paint(&self, _: &mut [u16], _: usize, _: usize) {}
}

/// Ciò che i due fili si dividono: uno solo, in una variabile statica.
pub struct Crew<F: Floor> {
    job: UnsafeCell<Job<F::Thread>>,
    /// Prossima voce di `bands` da comporre.
    next: AtomicU32,
    /// Numero d'ordine dell'ultimo quadro richiesto.
    posted: AtomicU32,
    /// Ultimo quadro che l'aiutante ha finito di toccare.
    finished: AtomicU32,
    floor: PhantomData<fn() -> F>,
}

// SAFETY: `job` lo scrive solo `compose`, quando l'aiutante non sta lavorando (`finished` vale `posted`); lui lo legge solo
// tra la pubblicazione di `posted` e quella di `finished`.
unsafe impl<F: Floor<Thread: Send>> Sync for Crew<F> {}

impl<F: Floor> Default for Crew<F> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: Floor> Crew<F> {
    pub const fn new() -> Self {
        Self {
            job: UnsafeCell::new(Job { picture: &Nothing, fb: core::ptr::null_mut(), width: 0, bands: [0; MAX_BANDS], count: 0, owner: None }),
            next: AtomicU32::new(0),
            posted: AtomicU32::new(0),
            finished: AtomicU32::new(0),
            floor: PhantomData,
        }
    }

    /// Compone fasce finché ce ne sono.
    ///
    /// # Safety
    /// `picture` deve essere viva; `fb` deve contenere tutte le fasce elencate, senza ripetizioni, ed essere scritto solo da
    /// chi partecipa a questo quadro, finché tutti non sono usciti da qui.
    unsafe fn work(&self, job: &Job<F::Thread>, room: &mut Room, copier: &mut impl Copier) {
        // SAFETY: viva per il contratto di questa funzione.
        let picture = unsafe { &*job.picture };
        let n = job.width * BAND;
        let [front, back] = &mut room.0;
        let (mut front, mut back) = (&mut front[..n], &mut back[..n]);
        while let Some(&b) = job.bands[..job.count as usize].get(self.next.fetch_add(1, Ordering::Relaxed) as usize) {
            let b = b as usize;
            // `front` è libera: l'ultima copia partita viene da `back`.
            picture.paint(front, job.width, b * BAND);
            // SAFETY: l'elenco consegna ogni fascia a un solo filo, quindi le destinazioni non si sovrappongono; stanno nel
            // framebuffer per il contratto di questa funzione. `start` aspetta la copia di `back`, che torna libera, e
            // `front` non si tocca fino al giro dopo il prossimo `start`.
            unsafe { copier.start(job.fb.add(b * n).cast(), front.as_ptr().cast(), n * 2) };
            core::mem::swap(&mut front, &mut back);
        }
        copier.finish();
    }

    /// Aiuta a comporre un quadro, se ce n'è uno nuovo: altrimenti restituisce falso, e il filo può fermarsi.
    ///
    /// `seen` è di chi chiama, e parte da zero. Un solo filo fa da aiutante.
    pub fn help(&self, seen: &mut u32, room: &mut Room, copier: &mut impl Copier) -> bool {
        let posted = self.posted.load(Ordering::Acquire);
        if posted == *seen {
            return false;
        }
        *seen = posted;
        // SAFETY: `compose` ha scritto il lavoro prima di `posted` e non lo tocca, né ritorna, finché `finished` non vale
        // `posted`: tutto resta vivo e fermo.
        let job = unsafe { &*self.job.get() };
        let owner = job.owner;
        // SAFETY: come sopra; le fasce le ha controllate `compose`.
        unsafe { self.work(job, room, copier) };
        // Da qui immagine e framebuffer possono sparire.
        self.finished.store(posted, Ordering::Release);
        if let Some(owner) = owner {
            F::unpark(owner);
        }
        true
    }

    /// Compone in `fb` le fasce `bands` di `picture`, in ordine crescente e senza ripetizioni. Con `helper`, il filo che
    /// chiama [`help`](Self::help), partecipa anche il secondo core.
    ///
    /// Un solo filo può chiamarla: il lavoro da dividere è uno.
    ///
    /// # Panics
    /// Se una fascia non sta in `fb`, o si ripete.
    #[allow(clippy::too_many_arguments)]
    pub fn compose(
        &self,
        picture: &dyn Picture,
        fb: &mut [u16],
        width: usize,
        bands: impl Iterator<Item = usize>,
        room: &mut Room,
        copier: &mut impl Copier,
        helper: Option<F::Thread>,
    ) {
        assert!(width * BAND <= BAND_PIXELS);
        let total = fb.len() / (width * BAND);
        // SAFETY: cambia solo la durata dichiarata: `picture` si usa solo prima di ritornare.
        let picture: *const (dyn Picture + 'static) = unsafe { core::mem::transmute(picture as *const dyn Picture) };
        let mut job = Job { picture, fb: fb.as_mut_ptr(), width, bands: [0; MAX_BANDS], count: 0, owner: Some(F::me()) };
        let mut above = None;
        for b in bands {
            assert!(b < total && above.is_none_or(|a| a < b), "fascia fuori dallo schermo o ripetuta");
            (job.bands[job.count as usize], above) = (b as u8, Some(b));
            job.count += 1;
        }
        // Per una fascia sola svegliare l'altro core costa più che comporla.
        let helper = helper.filter(|_| job.count > 1);
        self.next.store(0, Ordering::Relaxed);
        let id = self.posted.load(Ordering::Relaxed).wrapping_add(1);
        if let Some(helper) = helper {
            // SAFETY: l'aiutante ha finito il quadro precedente, altrimenti `compose` non sarebbe tornata, e non guarda questo
            // finché non si pubblica `posted`.
            unsafe { *self.job.get() = job };
            self.posted.store(id, Ordering::Release);
            F::unpark(helper);
        }
        // SAFETY: `fb` è in prestito per tutta la funzione e contiene le fasce, controllate sopra; l'altro core ne esce prima
        // del ritorno, per l'attesa qui sotto.
        unsafe { self.work(&job, room, copier) };
        if helper.is_some() {
            while self.finished.load(Ordering::Acquire) != id {
                F::park();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::atomic::AtomicBool, thread};

    struct Pc;
    impl Floor for Pc {
        type Thread = ();
        fn me() {}
        fn park() {
            thread::yield_now();
        }
        fn unpark(_: ()) {}
    }

    /// Copia tardi, come il DMA: se qualcuno scrive troppo presto la fascia in viaggio, si vede.
    struct Late(Option<(*mut u8, *const u8, usize)>);
    impl Copier for Late {
        unsafe fn start(&mut self, to: *mut u8, from: *const u8, len: usize) {
            self.finish();
            self.0 = Some((to, from, len));
        }
        fn finish(&mut self) {
            if let Some((to, from, len)) = self.0.take() {
                // SAFETY: chi ha chiamato `start` l'ha promesso.
                unsafe { to.copy_from_nonoverlapping(from, len) };
            }
        }
    }

    struct Rows(u32);
    impl Picture for Rows {
        fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
            for (i, px) in rows.iter_mut().enumerate() {
                *px = (self.0 as usize * 7 + y * width + i) as u16;
            }
        }
    }

    #[test]
    fn two_threads_paint_every_band_once() {
        const W: usize = 1024;
        const H: usize = 600;
        static CREW: Crew<Pc> = Crew::new();
        static STOP: AtomicBool = AtomicBool::new(false);
        let helper = thread::spawn(|| {
            let (mut seen, mut room, mut copier) = (0, Box::new(Room::new()), Late(None));
            while !STOP.load(Ordering::Relaxed) {
                if !CREW.help(&mut seen, &mut room, &mut copier) {
                    thread::yield_now();
                }
            }
        });
        let (mut room, mut copier) = (Box::new(Room::new()), Late(None));
        for frame in 0..300 {
            let mut fb = vec![0xFFFF; W * H];
            let bands = (0..H / BAND).filter(|b| frame % 3 == 0 || b % 3 != 1);
            CREW.compose(&Rows(frame), &mut fb, W, bands, &mut room, &mut copier, (frame % 4 != 0).then_some(()));
            for (i, px) in fb.iter().enumerate() {
                let b = i / W / BAND;
                let want = if frame % 3 == 0 || b % 3 != 1 { (frame as usize * 7 + i) as u16 } else { 0xFFFF };
                assert_eq!(*px, want, "quadro {frame}, pixel {i}");
            }
        }
        STOP.store(true, Ordering::Relaxed);
        helper.join().unwrap();
    }
}
