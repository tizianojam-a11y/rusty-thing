//! Prove e misure del kernel sulla scheda: correttezza del cambio di contesto, tempi, turni.

#![no_std]
#![no_main]

mod app;
mod regs;
mod user;

use core::{
    cell::RefCell,
    pin::{Pin, pin},
    sync::atomic::{AtomicBool, AtomicU32, Ordering::*},
};
use critical_section::Mutex;
use esp_backtrace as _;
use esp_hal::{
    interrupt::{DirectBindableCpuInterrupt, Priority, software::SoftwareInterrupt},
    main,
    peripherals::{FROM_CPU_INTR3, Interrupt},
    system::{Cpu, CpuControl},
};
use log::info;
use rusty_bsp::usb_log;
use rusty_kernel::{
    channel::Channel,
    executor::{self, Executor},
    time::TimerQueue,
};
use rusty_rt::{self as rt, Stack, Task};
use static_cell::ConstStaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

static BOOT1: ConstStaticCell<esp_hal::system::Stack<4096>> = ConstStaticCell::new(esp_hal::system::Stack::new());

/// Una pila statica nuova a ogni punto del codice che la chiede.
macro_rules! stack {
    ($bytes:expr) => {{
        static S: ConstStaticCell<Stack<{ $bytes }>> = ConstStaticCell::new(Stack::new());
        S.take()
    }};
}

fn cycles() -> u32 {
    let v: u32;
    // SAFETY: legge il contatore di cicli del core.
    unsafe { core::arch::asm!("csrr {}, mcycle", out(reg) v) };
    v
}

#[main]
fn main() -> ! {
    let p = rusty_bsp::init();
    usb_log::init(p.USB_DEVICE, p.GPIO25, p.GPIO24);
    info!("rusty-thing  |  prove del kernel");
    // La seriale USB riparte col chip: si aspetta che il PC la riapra.
    esp_hal::delay::Delay::new().delay_millis(1500);

    let psram = esp_hal::psram::Psram::new(p.PSRAM, Default::default()).raw_parts().0.cast::<u32>();
    if cfg!(feature = "user") {
        usb_log::direct();
        user::probe(psram);
        loop {
            esp_hal::interrupt::wait_for_interrupt();
        }
    }
    rt::start(20);
    let mut cpu = CpuControl::new(p.CPU_CTRL);
    let _core1 = cpu.start_app_core(BOOT1.take(), || rt::run_second_core()).expect("secondo core");
    rt::spawn("log", 0, Cpu::ProCpu, stack!(3072), || rt::block_on(usb_log::pump()));
    info!("kernel avviato, main e' il task {:?}", Task::current());

    // SAFETY: registri di sola lettura qui, sempre mappati.
    let cache = unsafe { &*esp32p4::CACHE::PTR };
    info!("cache L2: dimensione {:#x}, riga {:#x}", cache.l2_cache_cachesize_conf().read().bits(), cache.l2_cache_blocksize_conf().read().bits());
    app::prove(psram as usize);
    hardware();
    interrupt(p.FROM_CPU_INTR3);
    direct_interrupt();
    same_core();
    cross_core();
    timer();
    shares();
    many_futures();
    integrity();

    rt::usage(|u| info!("  {:>10} core {}: {:>9} us, {:>8} cambi, pila libera {:?}", u.name, u.core, u.micros, u.switches, u.stack_free));
    info!("fine delle prove");
    #[cfg(feature = "overflow")]
    {
        info!("ora un task senza fondo, che non si ferma mai: deve finire in panico col suo nome");
        rt::spawn("senza fondo", 5, Cpu::AppCpu, stack!(2048), || {
            #[allow(unconditional_recursion)]
            fn dig(n: u32) -> u32 {
                let here = core::hint::black_box([n; 8]);
                dig(n + 1) + here[3]
            }
            dig(0);
        });
    }
    loop {
        rt::sleep(1_000_000);
    }
}

/// La CPU segnala davvero quali unità un task ha usato? Tutto il cambio di contesto ci conta.
fn hardware() {
    rt::switch::forget_vectors();
    let before = regs::states();
    let mut seed = 77;
    let bad = regs::round(&mut seed, 10);
    let after = regs::states();
    info!("stato FPU/PIE/cicli: prima {before:?}, dopo l'uso {after:?} (atteso 3, 3, 3); rilettura {bad:#x} (atteso 0)");
}

/// Quanto passa dalla richiesta di un'interruzione alla prima riga del suo gestore.
fn interrupt(source: FROM_CPU_INTR3<'static>) {
    static AT: AtomicU32 = AtomicU32::new(0);
    static LINE: Mutex<RefCell<Option<SoftwareInterrupt<'static, 3>>>> = Mutex::new(RefCell::new(None));
    #[esp_hal::handler(priority = Priority::max())]
    fn arrived() {
        AT.store(cycles(), Relaxed);
        critical_section::with(|cs| LINE.borrow_ref(cs).as_ref().unwrap().reset());
    }
    let mut line = SoftwareInterrupt::new(source);
    line.set_interrupt_handler(arrived);
    critical_section::with(|cs| LINE.borrow_ref_mut(cs).replace(line));
    // SAFETY: registro sempre mappato.
    let request = unsafe { &*esp32p4::HP_SYS::PTR }.cpu_intr_from_cpu(3).as_ptr();
    let (mut sum, mut max) = (0, 0);
    for _ in 0..1_000 {
        AT.store(0, Relaxed);
        let t = cycles();
        // SAFETY: alza la richiesta. Non si usa `raise`, che aspetta a interruzioni spente.
        unsafe { request.write_volatile(1) };
        while AT.load(Relaxed) == 0 {}
        let d = AT.load(Relaxed).wrapping_sub(t);
        (sum, max) = (sum + d, max.max(d));
    }
    info!("latenza di un'interruzione: media {} ns, massimo {} ns", sum / 1_000 * 5 / 2, max * 5 / 2);
}

/// Come [`interrupt`], ma con il gestore agganciato alla CPU senza passare dallo smistatore di esp-hal.
fn direct_interrupt() {
    static AT: AtomicU32 = AtomicU32::new(0);
    static CLEAR: AtomicU32 = AtomicU32::new(0);
    /// Segna l'ora, spegne la richiesta e torna. `t0` sta in `mscratch`, `t1` sulla pila.
    ///
    /// # Safety
    /// Solo per il vettore delle interruzioni: finisce con `mret`. Rimette a posto i due registri che usa, e la pila che
    /// presta 16 byte è quella del core interrotto, sempre valida.
    #[unsafe(naked)]
    #[unsafe(link_section = ".rwtext")]
    unsafe extern "C" fn arrived() {
        core::arch::naked_asm!(
            "csrw mscratch, t0", "csrr t0, mcycle", "addi sp, sp, -16", "sw t1, 0(sp)",
            "la t1, {at}", "sw t0, 0(t1)",
            "la t1, {clear}", "lw t1, 0(t1)", "sw zero, 0(t1)", "lw t0, 0(t1)",
            "lw t1, 0(sp)", "addi sp, sp, 16", "csrr t0, mscratch", "mret",
            at = sym AT, clear = sym CLEAR,
        )
    }
    // SAFETY: FROM_CPU_INTR2 non è usata da nessun altro; il registro è sempre mappato.
    let request = unsafe { &*esp32p4::HP_SYS::PTR }.cpu_intr_from_cpu(2).as_ptr();
    CLEAR.store(request as u32, Relaxed);
    esp_hal::interrupt::enable_direct(Interrupt::FROM_CPU_INTR2, Priority::max(), DirectBindableCpuInterrupt::Interrupt0, arrived);
    let (mut sum, mut max) = (0, 0);
    for _ in 0..1_000 {
        AT.store(0, Relaxed);
        let t = cycles();
        // SAFETY: alza la richiesta della stessa linea.
        unsafe { request.write_volatile(1) };
        while AT.load(Relaxed) == 0 {}
        let d = AT.load(Relaxed).wrapping_sub(t);
        (sum, max) = (sum + d, max.max(d));
    }
    info!("latenza con aggancio diretto: media {} ns, massimo {} ns", sum / 1_000 * 5 / 2, max * 5 / 2);
}

/// Cento attese a tempo e un canale tra i due core, tutti dentro un task solo.
fn many_futures() {
    static EXEC: Executor<101, rt::TaskHost> = Executor::new();
    static TIMERS: TimerQueue<100> = TimerQueue::new();
    static CHANNEL: Channel<u32, 4> = Channel::new();
    static SUM: AtomicU32 = AtomicU32::new(0);
    static LATE: AtomicU32 = AtomicU32::new(0);
    let host = rt::spawn("cento attese", 12, Cpu::ProCpu, stack!(24 * 1024), || {
        let sleeper = |i: u64| async move {
            for k in 1..=10 {
                let at = rt::now() + 1_000 + i * 37 % 500 * k;
                TIMERS.sleep_until(at).await;
                LATE.fetch_max((rt::now() - at) as u32, Relaxed);
            }
        };
        let mut sleepers: [_; 100] = core::array::from_fn(|i| sleeper(i as u64));
        let receiver = pin!(async {
            for _ in 0..1_000 {
                SUM.fetch_add(CHANNEL.recv().await, Relaxed);
            }
        });
        let mut tasks: heapless::Vec<executor::Task, 101> = heapless::Vec::new();
        for s in &mut sleepers {
            // SAFETY: `sleepers` non si sposta più fino alla fine di questo blocco.
            tasks.push(executor::Task::new(3, unsafe { Pin::new_unchecked(s) })).ok().unwrap();
        }
        tasks.push(executor::Task::new(9, receiver)).ok().unwrap();
        rt::run_executor(&EXEC, &mut tasks, &TIMERS);
    });
    let sender = rt::spawn("mittente", 12, Cpu::AppCpu, stack!(3072), || {
        for i in 0..1_000 {
            rt::block_on(CHANNEL.send(i));
        }
    });
    while !(host.is_done() && sender.is_done()) {
        rt::sleep(1_000);
    }
    info!("cento attese in un task: ritardo massimo {} us; somma dal canale tra core {} (atteso 499500)", LATE.load(Relaxed), SUM.load(Relaxed));
}

/// Due task pari grado sullo stesso core si passano il turno.
fn same_core() {
    const N: u32 = 10_000;
    static DONE: AtomicU32 = AtomicU32::new(0);
    static CYCLES: AtomicU32 = AtomicU32::new(0);
    let body = || {
        let c = cycles();
        for _ in 0..N {
            rt::yield_now();
        }
        CYCLES.store(cycles().wrapping_sub(c), Relaxed);
        DONE.fetch_add(1, Release);
    };
    let a = rt::spawn("turno a", 25, Cpu::AppCpu, stack!(2048), body);
    let b = rt::spawn("turno b", 25, Cpu::AppCpu, stack!(2048), body);
    while !(a.is_done() && b.is_done()) {
        rt::sleep(1_000);
    }
    let c = CYCLES.load(Relaxed) / (2 * N);
    info!("cambio di contesto: {c} cicli = {} ns (yield, stesso core, {} giri)", c * 5 / 2, 2 * N);
}

/// Un task per core, si svegliano a vicenda.
fn cross_core() {
    const N: u32 = 10_000;
    static TURN: AtomicU32 = AtomicU32::new(0);
    let me = Task::current();
    let other = rt::spawn("eco", 25, Cpu::AppCpu, stack!(2048), move || {
        for i in 0..N {
            while TURN.load(Acquire) != 2 * i + 1 {
                rt::park();
            }
            TURN.store(2 * i + 2, Release);
            me.unpark();
        }
    });
    let c = cycles();
    for i in 0..N {
        TURN.store(2 * i + 1, Release);
        other.unpark();
        while TURN.load(Acquire) != 2 * i + 2 {
            rt::park();
        }
    }
    let c = cycles().wrapping_sub(c) / N / 2;
    info!("sveglia sull'altro core: {c} cicli = {} ns (meta' di andata e ritorno, {N} giri)", c * 5 / 2);
}

/// Quanto tardi parte un task a tempo, con il core occupato da uno meno urgente.
fn timer() {
    static STOP: AtomicBool = AtomicBool::new(false);
    static LATE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
    let load = rt::spawn("carico", 1, Cpu::AppCpu, stack!(2048), || {
        let mut seed = 5;
        while !STOP.load(Relaxed) {
            assert_eq!(regs::round(&mut seed, 3), 0);
        }
    });
    let t = rt::spawn("puntuale", 30, Cpu::AppCpu, stack!(2048), || {
        let mut at = rt::now() + 500;
        for _ in 0..2_000 {
            rt::sleep_until(at);
            let late = (rt::timer::ticks() - at * rt::timer::TICKS_PER_US) as u32;
            LATE[0].fetch_add(late, Relaxed);
            LATE[1].fetch_max(late, Relaxed);
            at += 250;
        }
    });
    while !t.is_done() {
        rt::sleep(1_000);
    }
    STOP.store(true, Relaxed);
    while !load.is_done() {
        rt::sleep(1_000);
    }
    let ns = |ticks: u32| ticks as u64 * 5 / 2;
    info!("ritardo di un task a tempo su core occupato: media {} ns, massimo {} ns (2000 sveglie)", ns(LATE[0].load(Relaxed)) / 2_000, ns(LATE[1].load(Relaxed)));
}

/// Tre task pari grado si dividono il core; uno meno urgente non gira mai.
fn shares() {
    static COUNT: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
    static STOP: AtomicBool = AtomicBool::new(false);
    let body = |i: usize| {
        move || {
            while !STOP.load(Relaxed) {
                COUNT[i].fetch_add(1, Relaxed);
            }
        }
    };
    let tasks = [
        rt::spawn("pari 0", 7, Cpu::AppCpu, stack!(2048), body(0)),
        rt::spawn("pari 1", 7, Cpu::AppCpu, stack!(2048), body(1)),
        rt::spawn("pari 2", 7, Cpu::AppCpu, stack!(2048), body(2)),
        rt::spawn("ultimo", 2, Cpu::AppCpu, stack!(2048), body(3)),
    ];
    rt::sleep(300_000);
    let c = [0, 1, 2, 3].map(|i| COUNT[i].load(Relaxed));
    STOP.store(true, Relaxed);
    let total: u32 = c[..3].iter().sum();
    info!("tre task pari: {}% {}% {}%; il meno urgente ha girato {} volte", c[0] * 100 / total, c[1] * 100 / total, c[2] * 100 / total, c[3]);
    while tasks.iter().any(|t| !t.is_done()) {
        rt::sleep(1_000);
    }
}

/// Su ogni core tre task con i registri pieni di valori propri e un disturbatore che li interrompe
/// in punti a caso. Nessun valore deve cambiare.
fn integrity() {
    static STOP: AtomicBool = AtomicBool::new(false);
    static ROUNDS: AtomicU32 = AtomicU32::new(0);
    static WRONG: AtomicU32 = AtomicU32::new(0);
    let body = |mut seed: u32| {
        move || {
            while !STOP.load(Relaxed) {
                let spins = 20 + seed % 64;
                let bad = regs::round(&mut seed, spins);
                if bad != 0 && WRONG.fetch_or(bad, Relaxed) == 0 {
                    info!("registri corrotti: {bad:#x}");
                }
                ROUNDS.fetch_add(1, Relaxed);
            }
        }
    };
    let disturb = |mut seed: u32| {
        move || {
            while !STOP.load(Relaxed) {
                assert_eq!(regs::round(&mut seed, 1), 0);
                rt::park_until(rt::now() + 5 + (seed % 60) as u64);
            }
        }
    };
    let tasks = [
        rt::spawn("reg 0a", 5, Cpu::ProCpu, stack!(3072), body(11)),
        rt::spawn("reg 0b", 5, Cpu::ProCpu, stack!(3072), body(12)),
        rt::spawn("reg 0c", 5, Cpu::ProCpu, stack!(3072), body(13)),
        rt::spawn("reg 1a", 5, Cpu::AppCpu, stack!(3072), body(14)),
        rt::spawn("reg 1b", 5, Cpu::AppCpu, stack!(3072), body(15)),
        rt::spawn("reg 1c", 5, Cpu::AppCpu, stack!(3072), body(16)),
        rt::spawn("disturbo 0", 15, Cpu::ProCpu, stack!(3072), disturb(17)),
        rt::spawn("disturbo 1", 15, Cpu::AppCpu, stack!(3072), disturb(18)),
    ];
    for _ in 0..10 {
        rt::sleep(1_000_000);
        info!("  ... {} controlli", ROUNDS.load(Relaxed));
    }
    STOP.store(true, Relaxed);
    while tasks.iter().any(|t| !t.is_done()) {
        rt::sleep(1_000);
    }
    let mut switches = 0;
    rt::usage(|u| switches += u.switches);
    info!("registri: {} controlli in 10 s, errori {:#x}, {switches} cambi di contesto finora", ROUNDS.load(Relaxed), WRONG.load(Relaxed));
}
