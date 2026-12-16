//! Un lavoro lungo sul secondo filo, mentre il primo continua a disegnare e a sentire le dita.
//!
//! Il secondo filo di solito aiuta a comporre lo schermo. Con [`start`] gli si affida una funzione che dura quanto l'app:
//! aspetta con [`Side::rest`], e intanto aiuta; quando ha da fare chiama [`Side::work`], e lo schermo per quel tempo lo
//! compone il primo filo da solo. Ciò che i due si dicono passa da uno [`Shared`].
//!
//! ```ignore
//! static TALK: Shared<Talk> = Shared::new(Talk::EMPTY);
//! aside::start(|side| loop {
//!     match TALK.with(|t| t.asked.take()) {
//!         Some(n) => {
//!             let answer = side.work(|| conto_lungo(n));
//!             TALK.with(|t| t.answer = Some(answer));
//!             side.ring();
//!         }
//!         None => side.rest(),
//!     }
//! });
//! TALK.with(|t| t.asked = Some(7));
//! aside::ring();
//! ```

use crate::{CREW, Copies, Room, Threads, launch, sys};
use alloc::boxed::Box;
use core::{
    cell::UnsafeCell,
    hint::spin_loop,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
};
use rusty_compose::Floor;

/// Che cosa fa il secondo filo: niente, compone, o lavora per conto suo.
static DOING: AtomicU8 = AtomicU8::new(FREE);
const FREE: u8 = 0;
const COMPOSING: u8 = 1;
const WORKING: u8 = 2;

type Job = Box<dyn FnOnce(&mut Side) + Send>;
static JOB: Shared<Option<Job>> = Shared::new(None);

/// Affida al secondo filo una funzione. Comincia quando quella di prima, se c'era, è finita.
pub fn start(job: impl FnOnce(&mut Side) + Send + 'static) {
    JOB.with(|j| *j = Some(Box::new(job)));
    launch();
    ring();
}

/// Sveglia il secondo filo: c'è qualcosa per lui.
pub fn ring() {
    sys::unpark(1);
}

/// Compone chiedendo aiuto al secondo filo, se è libero.
pub(crate) fn compose(work: impl FnOnce(Option<u32>)) {
    let free = DOING.compare_exchange(FREE, COMPOSING, Ordering::Acquire, Ordering::Relaxed).is_ok();
    work(free.then_some(1));
    if free {
        DOING.store(FREE, Ordering::Release);
    }
}

/// Il secondo filo.
pub struct Side {
    seen: u32,
    room: &'static mut Room,
}

impl Side {
    pub(crate) fn new(room: &'static mut Room) -> Self {
        Self { seen: 0, room }
    }

    pub(crate) fn run(&mut self) -> ! {
        loop {
            if let Some(job) = JOB.with(Option::take) {
                job(self);
            }
            self.rest();
        }
    }

    /// Aiuta a comporre il quadro che c'è, o si ferma finché qualcuno chiama. Può tornare anche senza motivo.
    pub fn rest(&mut self) {
        if !self.help() {
            Threads::park();
        }
    }

    fn help(&mut self) -> bool {
        CREW.help(&mut self.seen, self.room, &mut Copies)
    }

    /// Fa un lavoro lungo.
    pub fn work<R>(&mut self, f: impl FnOnce() -> R) -> R {
        // Se l'altro filo sta componendo conta su di noi: prima quello. È un quadro, pochi millisecondi.
        while DOING.compare_exchange(FREE, WORKING, Ordering::Acquire, Ordering::Relaxed).is_err() {
            if !self.help() {
                spin_loop();
            }
        }
        let done = f();
        DOING.store(FREE, Ordering::Release);
        done
    }

    /// Sveglia il primo filo: c'è una risposta.
    pub fn ring(&self) {
        sys::unpark(0);
    }
}

/// Qualcosa che i due fili si passano. Si tiene per poche istruzioni: chi arriva intanto aspetta girando.
pub struct Shared<T> {
    taken: AtomicBool,
    it: UnsafeCell<T>,
}

// SAFETY: `with` lo dà a un filo per volta.
unsafe impl<T: Send> Sync for Shared<T> {}

impl<T> Shared<T> {
    pub const fn new(it: T) -> Self {
        Self { taken: AtomicBool::new(false), it: UnsafeCell::new(it) }
    }

    /// Usa ciò che c'è dentro. Niente conti lunghi qui, né una `with` dentro l'altra: si fermerebbe tutto.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        while self.taken.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            spin_loop();
        }
        // SAFETY: `taken` era libero e adesso è nostro: nessun altro è qui dentro.
        let done = f(unsafe { &mut *self.it.get() });
        self.taken.store(false, Ordering::Release);
        done
    }
}
