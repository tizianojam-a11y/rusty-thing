//! Il kernel di Rusty-thing sull'ESP32-P4.
//!
//! Le regole (priorità, turni, sveglie) stanno in `rusty_kernel::sched`, provate sul PC. Qui ci sono
//! il cambio di contesto, il timer e i due core. Un task ha la sua pila e gira sempre sullo stesso
//! core; si ferma con [`park`], [`park_until`], [`sleep`] o [`block_on`], e riparte con [`Task::unpark`].
//!
//! ```ignore
//! rusty_rt::start(10);                       // `main` diventa un task del core 0
//! // sul secondo core, come funzione di avvio:  rusty_rt::run_second_core()
//! rusty_rt::spawn("touch", 5, Cpu::ProCpu, STACK.take(), || loop { ... });
//! ```
//!
//! Serve un chip dalla revisione 3.0: [`start`] lo controlla.

#![no_std]

mod guard;
#[cfg(feature = "latency")]
pub mod late;
#[cfg(feature = "samples")]
pub mod samples;
pub mod switch;
pub mod timer;
pub mod user;

use core::{
    cell::UnsafeCell,
    future::Future,
    mem::MaybeUninit,
    pin::pin,
    sync::atomic::{AtomicBool, Ordering},
    task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};
use esp_hal::{
    interrupt::{self, __rtos_implementation as hook},
    system::Cpu,
};
use rusty_kernel::{
    executor::{Executor, Host},
    sched::{CORES, Scheduler, State, TaskId},
    time::{Micros, TimerQueue},
    watch::Watch,
};
use static_cell::ConstStaticCell;

/// Quanti task possono esistere, in tutto.
pub const MAX_TASKS: usize = 32;
/// Parola in fondo a ogni pila: se cambia, il task è andato oltre.
const CANARY: u32 = 0xC0DE_F10D;
/// Riempie le pile nuove: dove si legge ancora, nessuno è mai arrivato.
const PAINT: u32 = 0x5AFE_57AC;
/// Turno tra task di pari priorità: 2 ms.
const SLICE: u64 = 2_000 * timer::TICKS_PER_US;

/// Memoria per la pila di un task. `BYTES` multiplo di 16; oltre a ciò che usa il task servono circa
/// 1,2 KB per le interruzioni e il cambio di contesto.
#[repr(C, align(16))]
pub struct Stack<const BYTES: usize>(UnsafeCell<MaybeUninit<[u8; BYTES]>>);

// SAFETY: il contenuto si raggiunge solo da un `&'static mut`, consegnato a un solo task.
unsafe impl<const BYTES: usize> Sync for Stack<BYTES> {}

impl<const BYTES: usize> Stack<BYTES> {
    pub const fn new() -> Self {
        assert!(BYTES % 16 == 0 && BYTES >= 1024);
        Self(UnsafeCell::new(MaybeUninit::uninit()))
    }
}

impl<const BYTES: usize> Default for Stack<BYTES> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct Info {
    name: &'static str,
    /// Cornice di base del task, quando non sta girando.
    sp: *mut u32,
    /// Fondo della pila; nullo se la pila non è nostra (`main`, avvio del core 1).
    bottom: *mut u32,
    /// Il puntatore di pila non deve scendere sotto questo indirizzo; 0 = non si controlla.
    limit: usize,
    ticks: u64,
    switches: u32,
    /// Quante volte si è fermato ad aspettare.
    parks: u32,
    /// Ospita un'app (`user::run`): può usare la CPU finché vuole senza essere un guasto.
    hosting: bool,
}

const EMPTY: Info = Info { name: "", sp: core::ptr::null_mut(), bottom: core::ptr::null_mut(), limit: 0, ticks: 0, switches: 0, parks: 0, hosting: false };

struct Kernel {
    sched: Scheduler<MAX_TASKS>,
    tasks: [Info; MAX_TASKS],
    /// Chi gira quando un core non ha task pronti: aspetta un'interruzione.
    idle: [Info; CORES],
    /// Da quando gira ciò che gira su ogni core.
    since: [u64; CORES],
    /// Come è programmato il timer di ogni core.
    alarm: [u64; CORES],
}

// SAFETY: i puntatori sono pile di task, toccate solo dal core che le esegue; il resto è protetto
// dalla sezione critica, comune ai due core.
unsafe impl Send for Kernel {}

/// Lo stato del kernel e il suo lock, che vale tra i due core.
struct Shared {
    locked: AtomicBool,
    kernel: UnsafeCell<Kernel>,
}

// SAFETY: a `kernel` si arriva solo da `with`, che tiene il lock.
unsafe impl Sync for Shared {}

static KERNEL: Shared = Shared {
    locked: AtomicBool::new(false),
    kernel: UnsafeCell::new(Kernel {
        sched: Scheduler::new(SLICE),
        tasks: [EMPTY; MAX_TASKS],
        idle: [Info { name: "riposo 0", ..EMPTY }, Info { name: "riposo 1", ..EMPTY }],
        since: [0; CORES],
        alarm: [timer::NEVER; CORES],
    }),
};

/// Esegue `f` sullo stato del kernel, a interruzioni spente e con l'altro core fuori. `f` deve
/// essere breve e non richiamare `with`: si bloccherebbe per sempre.
#[inline(always)]
fn with<R>(f: impl FnOnce(&mut Kernel) -> R) -> R {
    let mstatus: usize;
    // SAFETY: spegne le interruzioni (MIE, bit 3) e ricorda com'erano.
    unsafe { core::arch::asm!("csrrci {}, mstatus, 8", out(reg) mstatus) };
    while KERNEL.locked.swap(true, Ordering::Acquire) {
        while KERNEL.locked.load(Ordering::Relaxed) {
            core::hint::spin_loop();
        }
    }
    // SAFETY: il lock esclude l'altro core, le interruzioni spente questo; `f` non annida.
    let r = f(unsafe { &mut *KERNEL.kernel.get() });
    KERNEL.locked.store(false, Ordering::Release);
    // SAFETY: riaccende le interruzioni solo se lo erano.
    unsafe { core::arch::asm!("csrs mstatus, {}", in(reg) mstatus & 8) };
    r
}

#[inline(always)]
fn core() -> usize {
    Cpu::current() as usize
}

fn cpu(core: usize) -> Cpu {
    if core == 0 { Cpu::ProCpu } else { Cpu::AppCpu }
}

/// Microsecondi dall'accensione della scheda.
#[inline]
pub fn now() -> Micros {
    timer::ticks() / timer::TICKS_PER_US
}

/// Chi deve girare: la sua cornice, e il limite della sua pila per la guardia.
#[repr(C)]
struct Next {
    frame: *mut u32,
    limit: usize,
}

/// Il cuore del cambio: riceve la cornice del task interrotto e il punto più basso della sua pila,
/// restituisce chi deve girare. La chiama [`switch::handler`], a interruzioni e guardia spente.
#[esp_hal::ram]
extern "C" fn switch(frame: *mut u32, lowest: *mut u32) -> Next {
    let core = core();
    let next = with(|k| {
        let now = timer::ticks();
        let spent = now - core::mem::replace(&mut k.since[core], now);
        let old = match k.sched.current(core) {
            Some(id) => &mut k.tasks[id as usize],
            None => &mut k.idle[core],
        };
        old.sp = frame;
        old.ticks += spent;
        // SAFETY: `frame` è la cornice appena scritta da `switch::handler`: `ra` a 4, `mepc` a 128. Fermo in `resume`, `ra`
        // è ancora quello dell'app: `user::from_user` non lo tocca.
        #[cfg(feature = "samples")]
        samples::note(core, unsafe { frame.add(32).read() }, unsafe { frame.add(1).read() });
        // La guardia vede ogni sforamento, ma a interruzioni spente la sua chiamata aspetta: qui si
        // prende chi è arrivato al cambio prima. La parola in fondo è una seconda difesa.
        // SAFETY: `bottom` non nullo è la prima parola di una pila statica.
        if (lowest as usize) < old.limit || (!old.bottom.is_null() && unsafe { old.bottom.read() } != CANARY) {
            return None;
        }
        if k.alarm[core] <= now {
            // SAFETY: `frame` è la cornice appena scritta da `switch::handler`: `ra` a 4, `mepc` a 128.
            #[cfg(feature = "latency")]
            late::note(core, now - k.alarm[core], unsafe { [frame.add(32).read(), frame.add(1).read()] });
            k.sched.expire(core, now);
        }
        let next = k.sched.pick(core, now);
        let alarm = k.sched.next_alarm(core);
        // Campionando, il timer scatta anche se nessuno lo aspetta.
        #[cfg(feature = "samples")]
        let alarm = if samples::on() { alarm.min(now + samples::PERIOD_US * timer::TICKS_PER_US) } else { alarm };
        if alarm != k.alarm[core] {
            k.alarm[core] = alarm;
            timer::set(alarm);
        }
        let new = match next {
            Some(id) => &mut k.tasks[id as usize],
            None => &mut k.idle[core],
        };
        new.switches += (new.sp != frame) as u32;
        Some(Next { frame: new.sp, limit: new.limit })
    });
    match next {
        Some(next) => next,
        // SAFETY: è la fine: nessuno rimpiange la pila che si lascia.
        None => unsafe { guard::rescue() },
    }
}

/// Ferma tutto col nome del colpevole. Gira sulla pila di emergenza: quella del task è finita, e
/// scrivere il messaggio lì sporcherebbe la memoria dei vicini mentre l'altro core la usa ancora
/// (successo davvero, col task del log).
extern "C" fn report_overflow(sp: usize) -> ! {
    let core = core();
    let Info { name, limit, .. } = with(|k| match k.sched.current(core) {
        Some(id) => k.tasks[id as usize],
        None => k.idle[core],
    });
    let beyond = (limit - guard::MARGIN).saturating_sub(sp);
    panic!("la pila del task '{name}' è finita (istruzione {:#x}, {beyond} byte oltre il fondo)", guard::culprit(core));
}

/// Avvia il kernel: chi chiama diventa il task "main", con priorità `prio`, sul core 0.
///
/// # Panics
/// Fuori dal core 0, alla seconda chiamata, o su un chip precedente alla revisione 3.0.
pub fn start(prio: u8) {
    static IDLE: ConstStaticCell<Stack<2048>> = ConstStaticCell::new(Stack::new());
    assert_eq!(core(), 0);
    let rev = esp_hal::efuse::chip_revision();
    assert!(rev >= esp_hal::efuse::ChipRevision::from_combined(300), "serve un ESP32-P4 v3.0 o successivo");
    let (frame, bottom) = prepare(IDLE.take(), || idle());
    switch::forget_vectors();
    with(|k| {
        k.idle[0] = Info { sp: frame, bottom, limit: limit(bottom), ..k.idle[0] };
        let id = k.sched.adopt(prio, 0, timer::ticks()).expect("primo task");
        // La pila di `main` la dispone il linker: sotto `_stack_end` ci sono le variabili statiche.
        let main = limit((&raw const _stack_end_cpu0).cast_mut());
        k.tasks[id as usize] = Info { name: "main", limit: main, ..EMPTY };
        k.since[0] = timer::ticks();
    });
    // SAFETY: gestore grezzo, scritto per questo; il core 1 parte solo dopo.
    unsafe { timer::install(switch::timer_handler) };
    // SAFETY: il gestore rispetta il contratto: rende `t0` da `mscratch`, salva ogni registro che
    // tocca e torna con `mret`. I task non cambiano core, quindi la pila di chi esce non serve a
    // nessun altro finché questo core non l'ha lasciata.
    unsafe { hook::set_context_switch_handler(Cpu::ProCpu, switch::handler) };
    join(0);
}

/// Il secondo core entra nel kernel. Da chiamare come funzione di avvio, dopo [`start`]: la pila di
/// avvio diventa quella del suo riposo.
pub fn run_second_core() -> ! {
    assert_eq!(core(), 1);
    switch::forget_vectors();
    with(|k| k.since[1] = timer::ticks());
    // SAFETY: come in `start`.
    unsafe { hook::set_context_switch_handler(Cpu::AppCpu, switch::handler) };
    join(1);
    idle()
}

unsafe extern "C" {
    /// Fondo e cima della pila di `main`, dal linker di esp-hal 1.3.0.
    static _stack_end_cpu0: u32;
    static _stack_start_cpu0: u32;
}

/// Accorcia la pila di `main` a `keep` byte e restituisce tutto ciò che c'era sotto: il linker le dà tutta la RAM interna che
/// avanza. Da qui in poi la guardia e la misura della pila libera valgono anche per lei.
///
/// # Panics
/// Se non la chiama `main`, dopo [`start`], una volta sola e con almeno 1 KB ancora libero in ciò che le resta.
pub fn spare(keep: usize) -> &'static mut [u8] {
    static DONE: AtomicBool = AtomicBool::new(false);
    assert!(core() == 0 && Task::current().id() == 0 && !DONE.swap(true, Ordering::AcqRel));
    let (low, top) = (&raw const _stack_end_cpu0 as usize, &raw const _stack_start_cpu0 as usize);
    let bottom = (top - keep).next_multiple_of(user::GRAIN);
    assert!(bottom > low);
    with(|k| {
        let sp: usize;
        // SAFETY: legge un registro.
        unsafe { core::arch::asm!("mv {}, sp", out(reg) sp) };
        assert!(sp > bottom + 1024, "a `main` servono già {} byte di pila", top - sp);
        let word = bottom as *mut u32;
        // SAFETY: pila di `main` non ancora usata: sta sotto `sp`, con 256 byte di margine per questa funzione, e a
        // interruzioni spente nessuno ci scrive.
        unsafe {
            word.write(CANARY);
            for i in 1..(sp - 256 - bottom) / 4 {
                word.add(i).write(PAINT);
            }
            // Il limite vale da subito, non dal prossimo cambio.
            (guard::SP_MIN as *mut u32).write_volatile(limit(word) as u32);
        }
        let main = &mut k.tasks[0];
        (main.bottom, main.limit) = (word, limit(word));
    });
    // SAFETY: sotto la pila di `main`, che da ora si ferma a `bottom`, non c'è niente di nessuno: lo dice il linker. Una volta
    // sola, per `DONE`.
    unsafe { core::slice::from_raw_parts_mut(low as *mut u8, bottom - low) }
}

/// Il limite di guardia di una pila che finisce a `bottom`.
fn limit(bottom: *mut u32) -> usize {
    bottom as usize + guard::MARGIN
}

fn idle() -> ! {
    loop {
        interrupt::wait_for_interrupt();
    }
}

/// Prepara una pila perché il primo cambio esegua `f`. Restituisce la prima cornice e il fondo.
fn prepare<const BYTES: usize, F: FnOnce() + Send + 'static>(stack: &'static mut Stack<BYTES>, f: F) -> (*mut u32, *mut u32) {
    /// # Safety
    /// `f` punta a una `F` valida che nessun altro leggerà: la si porta via da lì. Lo garantisce [`prepare`].
    unsafe extern "C" fn entry<F: FnOnce()>(f: *mut ()) -> ! {
        // SAFETY: `f` è la funzione scritta qui sotto; questo ingresso si esegue una volta sola.
        let f = unsafe { f.cast::<F>().read() };
        f();
        exit()
    }
    let bottom = stack.0.get().cast::<u32>();
    let align = align_of::<F>().max(16);
    assert!(size_of::<F>() + align + switch::MAX_FRAME + 256 <= BYTES, "pila troppo piccola");
    // SAFETY: la pila è in prestito esclusivo per sempre; la funzione sta in cima, allineata, e la
    // prima cornice subito sotto. L'`assert` garantisce lo spazio.
    unsafe {
        for i in 1..BYTES / 4 {
            bottom.add(i).write(PAINT);
        }
        bottom.write(CANARY);
        let top = (bottom as usize + BYTES - size_of::<F>()) & !(align - 1);
        let slot = top as *mut F;
        slot.write(f);
        (switch::first_frame(top as *mut u32, entry::<F>, slot.cast()), bottom)
    }
}

/// Crea un task su `core`. Priorità 0-31, 31 la più urgente. Parte appena tocca a lui, anche subito.
///
/// # Panics
/// Se i posti sono finiti ([`MAX_TASKS`]) o la pila è troppo piccola.
pub fn spawn<const BYTES: usize>(
    name: &'static str,
    prio: u8,
    core: Cpu,
    stack: &'static mut Stack<BYTES>,
    f: impl FnOnce() + Send + 'static,
) -> Task {
    let (sp, bottom) = prepare(stack, f);
    let id = with(|k| {
        let id = k.sched.add(prio, core as usize).expect("troppi task");
        k.tasks[id as usize] = Info { name, sp, bottom, limit: limit(bottom), ..EMPTY };
        id
    });
    request(core as usize);
    Task(id)
}

/// I core già entrati nel kernel: agli altri non si può chiedere un cambio.
static JOINED: [AtomicBool; CORES] = [const { AtomicBool::new(false) }; CORES];

/// Chiede un cambio su `core`. Se non è ancora nel kernel lo farà entrando.
#[inline]
fn request(core: usize) {
    if JOINED[core].load(Ordering::Acquire) {
        hook::request_context_switch(cpu(core));
    }
}

/// Il core che chiama ha installato il gestore e il timer.
fn join(core: usize) {
    timer::init();
    guard::init(core);
    JOINED[core].store(true, Ordering::Release);
    // Serve ai task creati prima per questo core.
    request(core);
}

/// Un task, per svegliarlo da altrove (anche da un'interruzione o dall'altro core).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Task(TaskId);

impl Task {
    /// Il task che sta girando.
    pub fn current() -> Self {
        Task(with(|k| k.sched.current(core())).expect("fuori da un task"))
    }

    /// Il suo numero, per tenerlo in un atomico.
    pub fn id(self) -> TaskId {
        self.0
    }

    /// Il task con quel numero. Un numero sbagliato sveglia un altro o nessuno: innocuo, perché
    /// chi si ferma ricontrolla sempre ciò che aspettava.
    pub fn from_id(id: TaskId) -> Self {
        assert!((id as usize) < MAX_TASKS);
        Task(id)
    }

    /// Lo fa ripartire dal suo `park`; se non è fermo, il prossimo `park` non si fermerà.
    #[inline]
    pub fn unpark(self) {
        if let Some(core) = with(|k| k.sched.unpark(self.0)) {
            request(core);
        }
    }

    pub fn is_done(self) -> bool {
        with(|k| k.sched.state(self.0)) == State::Done
    }

    /// Sveglia per le future attese da questo task con [`block_on`].
    pub fn waker(self) -> Waker {
        // SAFETY: il dato è un numero, non un puntatore: copiarlo e buttarlo non richiede nulla.
        unsafe { Waker::from_raw(RawWaker::new(self.0 as usize as *const (), &WAKER)) }
    }
}

static WAKER: RawWakerVTable = RawWakerVTable::new(
    |p| RawWaker::new(p, &WAKER),
    |p| Task(p as usize as TaskId).unpark(),
    |p| Task(p as usize as TaskId).unpark(),
    |_| {},
);

/// Ferma il task finché qualcuno non chiama [`Task::unpark`].
#[inline]
pub fn park() {
    park_impl(timer::NEVER);
}

/// Come [`park`], ma riparte comunque all'istante `deadline`.
#[inline]
pub fn park_until(deadline: Micros) {
    park_impl(to_ticks(deadline));
}

/// Istante in scatti; i valori enormi vogliono dire "mai".
fn to_ticks(deadline: Micros) -> u64 {
    deadline.saturating_mul(timer::TICKS_PER_US)
}

fn park_impl(deadline: u64) {
    assert_preemptible();
    switch::forget_vectors();
    let (core, id, stop) = with(|k| {
        let core = core();
        let id = k.sched.current(core).expect("solo un task può fermarsi");
        let parks = &mut k.tasks[id as usize].parks;
        *parks = parks.wrapping_add(1);
        (core, id, k.sched.park(core, deadline))
    });
    if stop {
        request(core);
        // L'interruzione arriva entro poche istruzioni: di qui si passa solo da svegli.
        while with(|k| k.sched.state(id)) != State::Running {}
    }
}

fn assert_preemptible() {
    let mstatus: usize;
    // SAFETY: legge un registro di stato.
    unsafe { core::arch::asm!("csrr {}, mstatus", out(reg) mstatus, options(nomem, nostack)) };
    assert!(mstatus & 1 << 3 != 0, "non ci si può fermare con le interruzioni spente");
}

/// Dorme per almeno `micros` microsecondi, qualunque sveglia arrivi nel frattempo.
pub fn sleep(micros: Micros) {
    sleep_until(now() + micros);
}

pub fn sleep_until(deadline: Micros) {
    let deadline = to_ticks(deadline);
    while timer::ticks() < deadline {
        park_impl(deadline);
    }
}

/// Lascia il posto agli altri task pronti della stessa priorità, se ce ne sono.
pub fn yield_now() {
    assert_preemptible();
    switch::forget_vectors();
    let core = core();
    if with(|k| k.sched.yield_now(core)) {
        request(core);
    }
}

/// Cambia la priorità del task che gira, e restituisce quella di prima. Se adesso un altro pronto è più urgente, gli
/// lascia subito il core.
pub fn set_priority(prio: u8) -> u8 {
    assert_preemptible();
    switch::forget_vectors();
    let core = core();
    let (was, switch) = with(|k| k.sched.set_prio(core, prio));
    if switch {
        request(core);
    }
    was
}

/// Aspetta una future fermando il task quando non può avanzare.
pub fn block_on<F: Future>(f: F) -> F::Output {
    let waker = Task::current().waker();
    let mut cx = Context::from_waker(&waker);
    let mut f = pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        park();
    }
}

/// Come [`block_on`], ma rinuncia all'istante `deadline`.
pub fn block_on_until<F: Future>(f: F, deadline: Micros) -> Option<F::Output> {
    let waker = Task::current().waker();
    let mut cx = Context::from_waker(&waker);
    let mut f = pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return Some(v);
        }
        if now() >= deadline {
            return None;
        }
        park_until(deadline);
    }
}

/// Chi ospita un [`Executor`] è il task che chiama [`run_executor`].
pub struct TaskHost;

impl Host for TaskHost {
    fn wake(host: usize) {
        Task(host as TaskId).unpark();
    }
}

/// Esegue molte future dentro questo task, fino in fondo a tutte. Le attese a tempo vanno su
/// `timers`, che deve servire solo a questo executor.
pub fn run_executor<const N: usize, const T: usize>(
    exec: &'static Executor<N, TaskHost>,
    tasks: &mut [rusty_kernel::executor::Task<'_>],
    timers: &TimerQueue<T>,
) {
    exec.set_host(Task::current().0 as usize);
    loop {
        timers.advance_to(now());
        if exec.run_until_stalled(tasks) == 0 {
            return;
        }
        park_impl(timers.next_deadline().map_or(timer::NEVER, to_ticks));
    }
}

fn exit() -> ! {
    let core = core();
    with(|k| k.sched.exit(core));
    request(core);
    loop {
        core::hint::spin_loop();
    }
}

/// Quanto ha lavorato un task dall'avvio.
#[derive(Clone, Copy)]
pub struct Usage {
    pub name: &'static str,
    pub core: usize,
    /// Microsecondi di CPU, comprese le interruzioni arrivate mentre girava.
    pub micros: Micros,
    pub switches: u32,
    /// Byte di pila mai toccati; `None` se la pila non è del kernel.
    pub stack_free: Option<usize>,
}

/// Il nome di un task che consuma CPU da troppo tempo senza mai fermarsi, se ce n'è uno. Vede anche chi gira
/// sull'altro core a interruzioni spente.
pub fn stuck(watch: &mut Watch<MAX_TASKS>) -> Option<&'static str> {
    (0..MAX_TASKS).find_map(|i| {
        let seen = with(|k| {
            let state = k.sched.state(i as TaskId);
            if !matches!(state, State::Ready | State::Running) {
                return None;
            }
            let (info, core) = (&k.tasks[i], k.sched.core_of(i as TaskId));
            if info.hosting {
                return None;
            }
            // I consumi si aggiornano a ogni cambio: di chi sta girando manca l'ultimo pezzo.
            let running = if state == State::Running { timer::ticks().saturating_sub(k.since[core]) } else { 0 };
            Some((info.name, info.parks, info.ticks + running))
        });
        match seen {
            Some((name, parks, spent)) => watch.check(i, parks, spent).then_some(name),
            None => {
                watch.forget(i);
                None
            }
        }
    })
}

/// Per [`stuck`]: oltre `micros` di CPU senza una pausa un task è bloccato.
pub const fn watch(micros: Micros) -> Watch<MAX_TASKS> {
    Watch::new(micros * timer::TICKS_PER_US)
}

/// Passa a `f` i consumi di ogni task, e per ultimo il riposo dei due core.
pub fn usage(mut f: impl FnMut(Usage)) {
    for i in 0..MAX_TASKS + CORES {
        let u = with(|k| {
            let (info, core) = match i.checked_sub(MAX_TASKS) {
                Some(c) => (&k.idle[c], c),
                None if k.sched.state(i as TaskId) == State::Free => return None,
                None => (&k.tasks[i], k.sched.core_of(i as TaskId)),
            };
            let u = Usage { name: info.name, core, micros: info.ticks / timer::TICKS_PER_US, switches: info.switches, stack_free: None };
            Some((u, info.bottom as *const u32))
        });
        let Some((mut u, bottom)) = u else { continue };
        if !bottom.is_null() {
            // SAFETY: pila statica; si legge anche mentre il task la usa, quindi senza farne
            // riferimenti. Ci si ferma al primo valore scritto da lui, al più tardi la sua prima cornice.
            u.stack_free = Some((1..).take_while(|&i| unsafe { bottom.add(i).read_volatile() } == PAINT).count() * 4);
        }
        f(u);
    }
}
