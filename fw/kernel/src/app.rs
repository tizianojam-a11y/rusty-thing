//! Prove del livello utente (`rusty_rt::user`): si entra, si chiama il sistema, si sbaglia apposta, si viene chiusi. E
//! quanto costa.

use core::{
    arch::naked_asm,
    sync::atomic::{AtomicU32, Ordering::*},
};
use esp_hal::system::Cpu;
use log::{error, info};
use rusty_rt::{
    self as rt, Stack,
    user::{self, Exit, GRAIN, Region, Reply, Rights, Space, System},
};
use static_cell::ConstStaticCell;

use crate::{cycles, regs};

/// Pezzetti di codice per l'app. Stanno tutti in una sezione loro, così la regione eseguibile contiene solo questi.
macro_rules! snippet {
    ($name:ident, $($line:expr),* $(; $k:ident = $v:expr)*) => {
        #[unsafe(naked)]
        #[unsafe(link_section = ".rwtext.rusty_app")]
        unsafe extern "C" fn $name() {
            naked_asm!($($line,)* "li a7, 0", "ecall" $(, $k = const $v)*)
        }
    };
}
snippet!(finish, "nop");
snippet!(read, "lw a0, 0(a0)");
snippet!(write, "sw a0, 0(a0)");
snippet!(execute, "jr a0");
snippet!(machine, "csrr a0, mhartid");
snippet!(forever, "1: addi a1, a1, 1", "j 1b");
// Da qui in avanti la pila non vale più niente, e le interruzioni arrivano lo stesso.
snippet!(lost, "li sp, 0x4ff00000", "mv t0, a0", "1: addi t0, t0, -1", "bnez t0, 1b");
snippet!(deep, "1: addi sp, sp, -16", "sw a0, 0(sp)", "j 1b");
// `a0` chiamate di sistema a vuoto.
snippet!(calls, "mv s0, a0", "1: li a7, 1", "ecall", "addi s0, s0, -1", "bnez s0, 1b", "mv a0, s0");
snippet!(wait, "li a7, 2", "ecall");
snippet!(entry_level, "li a7, 3", "ecall");
// Conta mentre le interruzioni passano; alla fine i registri devono essere quelli di prima.
snippet!(steady,
    "li t1, 0x11111111", "li t2, 0x22222222", "li t3, 0x33333333", "li s5, 0x55555555", "li gp, 0x66666666", "li tp, 0x77777777",
    "fmv.w.x f5, t1", "mv s2, sp", "mv t0, a0",
    "1: addi t0, t0, -1", "bnez t0, 1b",
    "li a0, 0",
    "li a1, 0x11111111", "xor a1, a1, t1", "or a0, a0, a1",
    "li a1, 0x22222222", "xor a1, a1, t2", "or a0, a0, a1",
    "li a1, 0x33333333", "xor a1, a1, t3", "or a0, a0, a1",
    "li a1, 0x55555555", "xor a1, a1, s5", "or a0, a0, a1",
    "li a1, 0x66666666", "xor a1, a1, gp", "or a0, a0, a1",
    "li a1, 0x77777777", "xor a1, a1, tp", "or a0, a0, a1",
    "fmv.x.w a1, f5", "xor a1, a1, t1", "or a0, a0, a1",
    "xor a1, sp, s2", "or a0, a0, a1");

unsafe extern "C" {
    static _rwtext_start: u32;
    static _rwtext_end: u32;
}

#[repr(C, align(128))]
struct Data([u32; 512]);
static DATA: ConstStaticCell<Data> = ConstStaticCell::new(Data([0; 512]));

/// 0 = finisci, 1 = niente, 2 = aspetta tanti microsecondi, 3 = le interruzioni sono accese?
struct Answers;
impl System for Answers {
    fn call(&mut self, number: u32, a: [u32; 6]) -> Reply {
        match number {
            0 => Reply::Exit(a[0]),
            1 => Reply::Back(0, 0),
            2 => {
                let until = rt::now() + a[0] as u64;
                while rt::now() < until && !user::doomed() {
                    rt::park_until(until);
                }
                Reply::Back(0, 0)
            }
            _ => {
                let mstatus: u32;
                // SAFETY: una lettura.
                unsafe { core::arch::asm!("csrr {}, mstatus", out(reg) mstatus) };
                Reply::Exit(mstatus >> 3 & 1)
            }
        }
    }
}

fn cause(e: Exit) -> u32 {
    match e {
        Exit::Fault(f) => f.cause,
        Exit::Done(n) => 1000 + n,
        Exit::Killed => 2000,
    }
}

/// Tutte le prove sul core che chiama. Restituisce quante sono andate male.
fn suite(data: &'static mut Data, psram: usize) -> u32 {
    let base = data.0.as_mut_ptr() as usize;
    // Il codice: si prende tutto `.rwtext` arrotondato in dentro; i pezzetti sono lì. In sola esecuzione, quindi innocuo.
    let code = Region {
        start: (&raw const _rwtext_start as usize).next_multiple_of(GRAIN),
        end: &raw const _rwtext_end as usize & !(GRAIN - 1),
        rights: Rights::ReadExecute,
    };
    // Dei 2 KB, l'app ne vede 1 in mezzo: pila in fondo, dati in cima.
    let (low, high) = (base + 512, base + 1536);
    let space = Space::new(&[code, Region { start: low, end: high, rights: Rights::ReadWrite }]).unwrap();
    let mut wrong = 0;
    let mut go = |what: &str, f: unsafe extern "C" fn(), arg: usize, want: u32| {
        let got = user::run(&space, f as *const () as usize, high, arg, &mut Answers);
        let right = got.is_ok_and(|e| cause(e) == want);
        wrong += !right as u32;
        if right { info!("  {what}: bene, {got:x?}") } else { error!("  {what}: MALE, {got:x?}, atteso {want}") }
    };
    let here = rt::now as *const () as usize;
    go("finisce da sola", finish, 7, 1007);
    go("legge la sua memoria", read, low + 64, 1000);
    go("legge una parola oltre la fine", read, high, 5);
    go("legge una parola prima dell'inizio", read, low - 4, 5);
    go("scrive una parola oltre la fine", write, high, 7);
    go("scrive nel suo codice", write, code.start, 7);
    go("esegue i suoi dati", execute, low + 64, 1);
    go("salta nel kernel", execute, here, 1);
    go("legge la PSRAM", read, psram, 5);
    go("legge la flash", read, 0x4000_0000, 5);
    go("legge un GPIO", read, 0x500E_003C, 5);
    go("scrive i permessi", write, 0x500A_5018, 7);
    go("scrive un'interruzione", write, 0x2080_1000, 7);
    go("scrive il watchdog", write, 0x5011_6000, 7);
    go("legge la RAM veloce del chip", read, 0x3010_0000, 5);
    go("usa un registro del kernel", machine, 0, 2);
    go("punta la pila al vuoto, 20 ms", lost, 4_000_000, 4_001_000);
    go("consuma tutta la pila", deep, 0, 7);
    go("dorme 3 ms", wait, 3_000, 1000);
    go("chiamata a interruzioni accese", entry_level, 0, 1001);
    go("registri intatti per 50 ms", steady, 10_000_000, 1000);
    wrong
}

static KILL: AtomicU32 = AtomicU32::new(0);

pub fn prove(psram: usize) {
    static OTHER: ConstStaticCell<Stack<6144>> = ConstStaticCell::new(Stack::new());
    static KILLER: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());
    static BUSY: [ConstStaticCell<Stack<3072>>; 2] = [const { ConstStaticCell::new(Stack::new()) }; 2];
    static SECOND: ConstStaticCell<Data> = ConstStaticCell::new(Data([0; 512]));
    static LEFT: AtomicU32 = AtomicU32::new(u32::MAX);
    info!("livello utente, core 0");
    let (free, _) = space_of_nothing();
    let mine = suite(DATA.take(), psram);
    info!("livello utente, core 1");
    let main = rt::Task::current();
    rt::spawn("ospite", 5, Cpu::AppCpu, OTHER.take(), move || {
        LEFT.store(suite(SECOND.take(), psram), Release);
        main.unpark();
    });
    while LEFT.load(Acquire) == u32::MAX {
        rt::park();
    }
    info!("prove sbagliate: {mine} sul core 0, {} sul core 1", LEFT.load(Relaxed));

    // Intanto che l'app gira, altri due task usano tutti i registri e le interruzioni piovono.
    static BAD: AtomicU32 = AtomicU32::new(0);
    static ROUNDS: AtomicU32 = AtomicU32::new(0);
    static STOP: AtomicU32 = AtomicU32::new(0);
    for (i, s) in BUSY.iter().enumerate() {
        rt::spawn("registri", 21 + i as u8, Cpu::ProCpu, s.take(), move || {
            let mut seed = 99 + i as u32;
            while STOP.load(Relaxed) == 0 {
                BAD.fetch_or(regs::round(&mut seed, 200), Relaxed);
                ROUNDS.fetch_add(1, Relaxed);
                rt::sleep(150 + 37 * i as u64);
            }
        });
    }
    let again = |f: unsafe extern "C" fn(), arg| user::run(&free, f as *const () as usize, stack_top(), arg, &mut Answers);
    let e = again(steady, 400_000_000);
    STOP.store(1, Relaxed);
    info!("2 s di app con i registri degli altri: {e:?} (atteso Done(0)), {} giri, differenze {:#x}", ROUNDS.load(Relaxed), BAD.load(Relaxed));

    rt::spawn("boia", 25, Cpu::AppCpu, KILLER.take(), || {
        loop {
            while KILL.load(Acquire) == 0 {
                rt::sleep(1_000);
            }
            rt::sleep(20_000);
            KILL.store(cycles(), Release);
            let t = rt::now();
            user::kill();
            KILL.store(0, Release);
            DEAD.store(t as u32, Release);
        }
    });
    static DEAD: AtomicU32 = AtomicU32::new(0);
    for (what, f) in [("gira per sempre", forever as unsafe extern "C" fn()), ("dorme per sempre", wait)] {
        KILL.store(1, Release);
        rt::sleep(100);
        let e = again(f, usize::MAX);
        let t = rt::now() as u32;
        rt::sleep(1_000);
        info!("app che {what}, chiusa: {e:?}, in {} us", t.wrapping_sub(DEAD.load(Acquire)));
    }

    // I tempi.
    let t = cycles();
    let _ = again(finish, 0);
    let first = cycles().wrapping_sub(t);
    let t = cycles();
    let _ = again(finish, 0);
    info!("entrare e uscire: {first} cicli, poi {}", cycles().wrapping_sub(t));
    let _ = again(calls, 1_000);
    let t = cycles();
    let _ = again(calls, 1_000);
    let thousand = cycles().wrapping_sub(t);
    let t = cycles();
    let _ = again(calls, 11_000);
    let d = (cycles().wrapping_sub(t) - thousand) / 1_000;
    info!("una chiamata di sistema: {},{} cicli, {} ns", d / 10, d % 10, d / 4);
}

#[repr(C, align(128))]
struct Corner(core::cell::UnsafeCell<[u32; 256]>);
// SAFETY: la usa solo l'app, dal livello utente.
unsafe impl Sync for Corner {}
static CORNER: Corner = Corner(core::cell::UnsafeCell::new([0; 256]));

fn stack_top() -> usize {
    CORNER.0.get() as usize + 1024
}

fn space_of_nothing() -> (Space, usize) {
    let code = Region {
        start: (&raw const _rwtext_start as usize).next_multiple_of(GRAIN),
        end: &raw const _rwtext_end as usize & !(GRAIN - 1),
        rights: Rights::ReadExecute,
    };
    let at = CORNER.0.get() as usize;
    (Space::new(&[code, Region { start: at, end: at + 1024, rights: Rights::ReadWrite }]).unwrap(), at)
}
