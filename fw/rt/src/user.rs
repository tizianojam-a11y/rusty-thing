//! Il livello utente: un task del kernel ospita un'app, che vede solo la memoria che le si dà.
//!
//! [`run`] entra nell'app e torna quando l'app finisce, sbaglia o qualcuno la chiude ([`kill`]). Intanto il task è un
//! task come gli altri: le interruzioni lo fermano, lo scheduler lo scambia, e le chiamate di sistema girano sulla sua
//! pila del kernel, a interruzioni accese.
//!
//! **La pila dell'app non è affidabile**: può puntare ovunque. Perciò ogni ingresso nel kernel cambia pila prima di
//! salvare qualsiasi cosa. Lo fa `csrrw sp, mscratchcsw, sp` (CSR 0x348, `csr_clic.h` di ESP-IDF): se si arriva dal livello
//! utente scambia `sp` con `mscratch`, dove [`run`] ha messo la pila del kernel; altrimenti non fa niente. Provato sulla
//! scheda, `fw/kernel/src/user.rs`.
//!
//! I gestori delle interruzioni di esp-hal non sanno niente del livello utente. Mentre un'app è ospitata, il suo core usa
//! un'altra tabella ([`Gates`]), che per ognuno cambia pila, fa credere al gestore di avere interrotto il kernel in
//! [`resume`], e da lì torna nell'app. Senza app la tabella è quella di sempre: il sistema fermo non paga niente.
//!
//! Che cosa vede l'app lo decidono due cose del chip:
//! - la PMP, voce per voce, per la memoria (grana 128 byte; una voce non bloccata non vale per il kernel);
//! - le PMS, un bit per periferica: tutte chiuse. Indirizzi da ESP-IDF, `register/hw_ver3/soc/hp_peri_pms_reg.h` e
//!   `hp2lp_peri_pms_reg.h`.

use core::{
    arch::{asm, naked_asm},
    cell::UnsafeCell,
    mem::offset_of,
    sync::atomic::{AtomicU32, Ordering},
};

use crate::{CORES, Task, core, guard, request, switch, with};

/// Che cosa può fare l'app con una regione.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Rights {
    Read = 1,
    ReadWrite = 3,
    ReadExecute = 5,
}

/// Una regione che l'app vede: da `start` a `end`, multipli di [`GRAIN`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Region {
    pub start: usize,
    pub end: usize,
    pub rights: Rights,
}

/// La grana della PMP: 128 byte (`SOC_CPU_PMP_REGION_GRANULARITY`, e misurata).
pub const GRAIN: usize = 128;

/// Le voci della PMP che il programma d'avvio non blocca, in due file di voci consecutive. La 11 chiude la finestra della
/// flash, che la 12, bloccata, lascerebbe leggere; la 26 tutto il resto.
const ROWS: [(usize, usize); 2] = [(4, 10), (14, 25)];
const FLASH_DOOR: usize = 11;
const LAST_DOOR: usize = 26;
const ENTRIES: usize = 27;
/// Quante voci restano per le regioni delle app.
pub const PMP_ROOM: usize = ROWS[0].1 + 1 - ROWS[0].0 + ROWS[1].1 + 1 - ROWS[1].0;

const OFF: u8 = 0;
const TOR: u8 = 1 << 3;
const NAPOT: u8 = 3 << 3;

/// Perché [`Space::new`] o [`run`] dicono di no.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Una regione vuota, non allineata o fuori ordine.
    BadRegion,
    /// Troppe regioni per le voci della PMP.
    TooMany,
    /// Le serrature del chip non sono come le si è chieste: il programma d'avvio è cambiato? Meglio nessuna app che una
    /// app che vede tutto.
    Unlocked,
    /// Un gestore di interruzione sta troppo lontano dalla RAM interna.
    FarHandler(usize),
}

/// Ciò che un'app vede, già tradotto per la PMP.
#[derive(Clone, Copy)]
pub struct Space {
    entries: [(u32, u8); ENTRIES],
    /// Le voci usate dalle regioni.
    used: u8,
}

impl Space {
    /// Le regioni vanno in ordine di indirizzo. Due attaccate costano una voce in meno.
    pub fn new(regions: &[Region]) -> Result<Self, Error> {
        let mut entries = [(0, OFF); ENTRIES];
        // Tutto il vietato: una voce che combacia e non permette niente.
        entries[LAST_DOOR] = (u32::MAX >> 1, NAPOT);
        entries[FLASH_DOOR] = ((0x4000_0000 + 0x0400_0000 / 2 - 1) >> 2, NAPOT);
        let (mut row, mut at) = (0, ROWS[0].0);
        let (mut end, mut used) = (0, 0);
        for (i, r) in regions.iter().enumerate() {
            if r.start % GRAIN != 0 || r.end % GRAIN != 0 || r.start >= r.end || r.start < end {
                return Err(Error::BadRegion);
            }
            let chained = i > 0 && r.start == end && at > ROWS[row].0;
            let need = if chained { 1 } else { 2 };
            let mut fresh = !chained;
            if at + need > ROWS[row].1 + 1 {
                row += 1;
                at = ROWS.get(row).ok_or(Error::TooMany)?.0;
                fresh = true;
            }
            if fresh {
                entries[at] = ((r.start >> 2) as u32, OFF);
                at += 1;
                used += 1;
            }
            entries[at] = ((r.end >> 2) as u32, TOR | r.rights as u8);
            at += 1;
            used += 1;
            end = r.end;
        }
        Ok(Self { entries, used })
    }

    /// Le voci della PMP che servono: al massimo [`PMP_ROOM`].
    pub fn used(&self) -> usize {
        self.used as usize
    }
}

/// Le voci 0-15 e 16-31 stanno in due file di CSR.
macro_rules! entry {
    ($i:expr, $value:expr, [$($n:literal)*]) => {
        match $i {
            // SAFETY: chi chiama ha controllato che la voce sia nostra; a interruzioni spente.
            $($n => unsafe { asm!("csrw {}, {}", const 0x3B0 + $n, in(reg) $value) },)*
            _ => unreachable!(),
        }
    };
}

macro_rules! config {
    ($i:expr, |$csr:ident| $body:expr) => {
        match $i {
            0 => { const $csr: u32 = 0x3A0; $body }
            1 => { const $csr: u32 = 0x3A1; $body }
            2 => { const $csr: u32 = 0x3A2; $body }
            3 => { const $csr: u32 = 0x3A3; $body }
            4 => { const $csr: u32 = 0x3A4; $body }
            5 => { const $csr: u32 = 0x3A5; $body }
            6 => { const $csr: u32 = 0x3A6; $body }
            _ => unreachable!(),
        }
    };
}

/// Le nostre voci, e nessun'altra: 0-3, 12 e 13 sono del programma d'avvio.
fn ours(i: usize) -> bool {
    matches!(i, 4..=11 | 14..=26)
}

/// Scrive le voci della PMP del core che chiama, e controlla che il chip le abbia prese. A interruzioni spente.
fn guard_memory(space: &Space) -> Result<(), Error> {
    for (i, &(addr, _)) in space.entries.iter().enumerate().filter(|(i, _)| ours(*i)) {
        entry!(i, addr, [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26]);
    }
    let mut good = true;
    for bank in 0..ENTRIES.div_ceil(4) {
        let (mut mask, mut want) = (0u32, 0u32);
        for i in (bank * 4..bank * 4 + 4).filter(|&i| ours(i)) {
            mask |= 0xFF << (i % 4 * 8);
            want |= (space.entries[i].1 as u32) << (i % 4 * 8);
        }
        let got: u32;
        // SAFETY: cambia solo le voci nostre. Non essendo bloccate non valgono per il kernel.
        unsafe {
            config!(bank, |C| {
                asm!("csrc {c}, {m}", "csrs {c}, {w}", "csrr {g}, {c}", c = const C, m = in(reg) mask, w = in(reg) want, g = out(reg) got)
            })
        };
        good &= got & mask == want;
    }
    // SAFETY: i nuovi permessi valgono dalla prossima istruzione.
    unsafe { asm!("fence", "fence.i") };
    if good { Ok(()) } else { Err(Error::Unlocked) }
}

/// Chiude al livello utente ogni periferica, sui due core. Restano così.
fn guard_devices() -> Result<(), Error> {
    const HP: usize = 0x500A_5000;
    const LP: usize = 0x5012_E800;
    for at in [0x18, 0x1C, 0x20, 0x24, 0x38, 0x3C, 0x40, 0x44].map(|o| HP + o).into_iter().chain([LP + 0x0C, LP + 0x14]) {
        // SAFETY: registri dei permessi del solo livello utente, sempre mappati: il kernel non li sente.
        let left = unsafe {
            (at as *mut u32).write_volatile(0);
            (at as *const u32).read_volatile()
        };
        if left != 0 {
            return Err(Error::Unlocked);
        }
    }
    Ok(())
}

/// Quante interruzioni ha la CPU.
const LINES: usize = 48;
/// Parole di codice di ogni cancello.
const GATE: usize = 9;

/// La tabella delle interruzioni mentre c'è un'app: un cancello per ognuna, scritto da [`Gates::build`].
#[repr(C, align(64))]
struct Gates {
    vectors: [u32; LINES],
    /// Dove andrebbe ogni interruzione senza app: [`from_user`] lo legge da qui.
    targets: [u32; LINES],
    code: [[u32; GATE]; LINES],
}

struct Shared<T>(UnsafeCell<T>);
// SAFETY: ogni core scrive solo il suo elemento, a interruzioni spente e mentre non lo usa.
unsafe impl<T> Sync for Shared<T> {}

static GATES: [Shared<Gates>; CORES] =
    [const { Shared(UnsafeCell::new(Gates { vectors: [0; LINES], targets: [0; LINES], code: [[0; GATE]; LINES] })) }; CORES];

/// `jal x0, to` da `at`. I due devono distare meno di 1 MB.
fn jump(at: usize, to: usize) -> Result<u32, Error> {
    let d = to.wrapping_sub(at) as i32;
    if !(-(1 << 20)..1 << 20).contains(&d) {
        return Err(Error::FarHandler(to));
    }
    let d = d as u32;
    Ok((d >> 20 & 1) << 31 | (d >> 1 & 0x3FF) << 21 | (d >> 11 & 1) << 20 | (d >> 12 & 0xFF) << 12 | 0x6F)
}

impl Gates {
    /// Prepara un cancello davanti a ogni gestore di questo core.
    ///
    /// ```text
    /// csrrw sp, mscratchcsw, sp     dal livello utente: sulla pila del kernel
    /// sw    t0, -4(sp)
    /// csrr  t0, mstatus
    /// slli  t0, t0, 19              il bit alto di MPP diventa il segno
    /// bltz  t0, 1f
    /// li    t0, numero
    /// j     from_user
    /// 1: lw t0, -4(sp)              dal kernel: come se il cancello non ci fosse
    /// j     gestore
    /// ```
    fn build(&mut self, table: *const u32) -> Result<(), Error> {
        for n in 1..LINES {
            // SAFETY: la tabella di esp-hal ha 48 voci (`interrupt/riscv/clic.rs`).
            let to = unsafe { table.add(n).read_volatile() } as usize;
            let at = &raw const self.code[n] as usize;
            self.code[n] = [
                0x3481_1173,
                0xFE51_2E23,
                0x3000_22F3,
                0x0132_9293,
                0x0002_C663,
                (n as u32) << 20 | 0x293,
                jump(at + 24, from_user as *const () as usize)?,
                0xFFC1_2283,
                jump(at + 32, to)?,
            ];
            self.vectors[n] = at as u32;
            self.targets[n] = to as u32;
        }
        // SAFETY: dalla cache dati alla memoria, e via dalle cache delle istruzioni, da cui la CPU legge anche i vettori:
        // come `timer::install`. Le funzioni sono della ROM.
        unsafe {
            unsafe extern "C" {
                fn Cache_WriteBack_Addr(caches: u32, addr: u32, size: u32);
                fn Cache_Invalidate_Addr(caches: u32, addr: u32, size: u32);
            }
            let (at, size) = (&raw const *self as u32, size_of::<Self>() as u32);
            critical_section::with(|_| {
                Cache_WriteBack_Addr(1 << 4, at, size);
                asm!("fence.i");
                Cache_Invalidate_Addr(0b11, at, size);
            });
        }
        Ok(())
    }
}

/// Rende eseguibile ciò che si è appena scritto in `code`: lo porta dalla cache dei dati alla memoria, e butta le copie vecchie
/// nelle cache delle istruzioni dei due core. Come [`Gates::build`], a pezzi per non tenere ferme le interruzioni.
pub fn publish(code: &[u8]) {
    unsafe extern "C" {
        // Funzioni della ROM, usate allo stesso modo da esp-hal (`src/soc/esp32p4/mod.rs`).
        fn Cache_WriteBack_Addr(caches: u32, addr: u32, size: u32);
        fn Cache_Invalidate_Addr(caches: u32, addr: u32, size: u32);
    }
    for piece in code.chunks(4096) {
        let (at, size) = (piece.as_ptr() as u32, piece.len() as u32);
        // SAFETY: indirizzi validi; scrivere indietro e rileggere non cambia il contenuto della memoria.
        critical_section::with(|_| unsafe {
            Cache_WriteBack_Addr(1 << 4, at, size);
            asm!("fence.i");
            Cache_Invalidate_Addr(0b11, at, size);
        });
    }
}

/// Com'è finita.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exit {
    /// L'app ha chiesto di finire, con questo numero.
    Done(u32),
    /// L'ha chiusa qualcun altro, con [`kill`].
    Killed,
    Fault(Fault),
}

/// Un'app ha fatto qualcosa che non può.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct Fault {
    /// Il numero della specifica RISC-V: 1 esecuzione, 2 istruzione, 5 lettura, 7 scrittura vietate.
    pub cause: u32,
    /// L'istruzione colpevole.
    pub pc: u32,
    /// L'indirizzo che voleva, o l'istruzione sconosciuta.
    pub value: u32,
    /// La pila dell'app, e da dove era stata chiamata la funzione.
    pub sp: u32,
    pub ra: u32,
}

impl Fault {
    pub fn name(&self) -> &'static str {
        match self.cause {
            0 | 1 => "esecuzione vietata",
            2 => "istruzione non ammessa",
            3 => "punto di arresto",
            4 | 6 => "indirizzo non allineato",
            5 => "lettura vietata",
            7 => "scrittura vietata",
            _ => "errore del processore",
        }
    }
}

/// Che cosa risponde il sistema a una chiamata.
pub enum Reply {
    /// Torna nell'app con due valori, in `a0` e `a1`.
    Back(u32, u32),
    /// L'app finisce qui.
    Exit(u32),
}

/// Chi risponde alle chiamate di un'app. Gira nel task che la ospita: può fermarsi ad aspettare, ma dopo ogni attesa deve
/// guardare [`doomed`] e tornare subito se è vero.
pub trait System {
    fn call(&mut self, number: u32, args: [u32; 6]) -> Reply;
}

/// Lo stato di un'app ospitata, sulla pila di [`run`]. Il codice in assembly conosce i primi campi.
#[repr(C)]
struct Host<'a> {
    /// L'elemento di [`FATE`] di questo core.
    fate: *const AtomicU32,
    /// Il registro della guardia delle pile di questo core, e il limite della pila del kernel di questo task.
    sp_min: *mut u32,
    limit: usize,
    fault: Fault,
    code: u32,
    system: &'a mut dyn System,
}

/// Che cosa ne è dell'app di ogni core.
static FATE: [AtomicU32; CORES] = [const { AtomicU32::new(ALIVE) }; CORES];
const ALIVE: u32 = 0;
const KILLED: u32 = 1;
const DONE: u32 = 2;
const FAULT: u32 = 3;
/// Chi ospita l'app di ogni core: il suo numero più uno.
static HOSTS: [AtomicU32; CORES] = [const { AtomicU32::new(0) }; CORES];

/// Esegue un'app nel task che chiama, finché non finisce: parte da `entry(arg)`, con la pila che comincia a `sp`, e vede
/// solo `space`. Le chiamate di sistema vanno a `system`.
///
/// Uno per core alla volta: lo garantisce la priorità più alta, o chi chiama.
pub fn run(space: &Space, entry: usize, sp: usize, arg: usize, system: &mut dyn System) -> Result<Exit, Error> {
    unsafe extern "C" {
        static _mtvt_table: [u32; LINES];
        static _mtvt_table2: [u32; LINES];
    }
    let me = Task::current();
    let core = core();
    assert_eq!(HOSTS[core].swap(me.id() as u32 + 1, Ordering::AcqRel), 0, "su questo core c'è già un'app");
    FATE[core].store(ALIVE, Ordering::Release);
    let limit = with(|k| {
        let info = &mut k.tasks[me.id() as usize];
        info.hosting = true;
        info.limit
    });
    let mut host = Host {
        fate: &FATE[core],
        sp_min: (guard::SP_MIN + core * guard::NEXT_CORE) as *mut u32,
        limit,
        fault: Fault { cause: 0, pc: 0, value: 0, sp: 0, ra: 0 },
        code: 0,
        system,
    };
    let table = [&raw const _mtvt_table, &raw const _mtvt_table2][core].cast::<u32>();
    let gates = GATES[core].0.get();
    // SAFETY: elemento di questo core, e nessuno lo usa: la tabella in servizio è quella di esp-hal.
    let built = unsafe { (*gates).build(table) }.and_then(|()| guard_devices());
    let mstatus: usize;
    // SAFETY: a interruzioni spente, così nessuna arriva mentre le due tabelle cambiano. Si torna alle vecchie qui sotto.
    unsafe { asm!("csrrci {}, mstatus, 8", out(reg) mstatus) };
    let built = built.and_then(|()| guard_memory(space));
    let result = built.map(|()| {
        let (old_vectors, old_trap): (usize, usize);
        // SAFETY: `gates` ha l'allineamento che vuole `mtvt` (CSR 0x307), e `trap` quello di `mtvec` in modalità CLIC (i
        // due bit bassi a 1). `enter` torna con le interruzioni accese e i registri del chiamante com'erano.
        unsafe {
            asm!("csrrw {}, 0x307, {}", out(reg) old_vectors, in(reg) gates);
            asm!("csrrw {}, mtvec, {}", out(reg) old_trap, in(reg) trap as *const () as usize | 3);
            enter(entry, arg, sp, &mut host);
            asm!("csrci mstatus, 8");
            asm!("csrw 0x307, {}", "csrw mtvec, {}", in(reg) old_vectors, in(reg) old_trap);
        }
        switch::forget_vectors();
        match FATE[core].load(Ordering::Acquire) {
            DONE => Exit::Done(host.code),
            FAULT => Exit::Fault(host.fault),
            _ => Exit::Killed,
        }
    });
    // SAFETY: com'erano.
    unsafe { asm!("csrs mstatus, {}", in(reg) mstatus & 8) };
    with(|k| k.tasks[me.id() as usize].hosting = false);
    HOSTS[core].store(0, Ordering::Release);
    result
}

/// Chiude le app di tutti i core: escono alla prossima interruzione, che qui si provoca, o alla fine della chiamata di
/// sistema in corso. Si può chiamare da ovunque.
pub fn kill() {
    for core in 0..CORES {
        let host = HOSTS[core].load(Ordering::Acquire);
        if host != 0 && FATE[core].compare_exchange(ALIVE, KILLED, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            Task::from_id((host - 1) as _).unpark();
            request(core);
        }
    }
}

/// Vero se l'app di questo task è stata chiusa: una chiamata di sistema che aspetta deve smettere.
pub fn doomed() -> bool {
    FATE[core()].load(Ordering::Acquire) != ALIVE
}

/// Riceve le chiamate di sistema, a interruzioni accese e sulla pila del kernel.
extern "C" fn syscall(a0: u32, a1: u32, a2: u32, a3: u32, a4: u32, a5: u32, host: &mut Host, number: u32) -> u64 {
    match host.system.call(number, [a0, a1, a2, a3, a4, a5]) {
        Reply::Back(a, b) => a as u64 | (b as u64) << 32,
        Reply::Exit(code) => {
            host.code = code;
            // Se intanto qualcuno l'ha chiusa, vale quello.
            // SAFETY: punta a una variabile statica.
            let _ = unsafe { &*host.fate }.compare_exchange(ALIVE, DONE, Ordering::AcqRel, Ordering::Relaxed);
            0
        }
    }
}

/// Byte che [`enter`] occupa sulla pila: i registri del chiamante, e in fondo il puntatore a [`Host`].
const SAVED: usize = 128;
/// `mcause` per tornare nell'app: livello utente (MPP = 0), interruzioni accese dopo `mret` (MPIE), e nessun livello di
/// interruzione in corso. Nel CLIC quei bit sono gli stessi di `mstatus`. Il bit 31 serve: vedi `switch::first_frame`.
const TO_USER: u32 = 1 << 31 | 1 << 27;
/// `mcause` per chiudere un'eccezione restando nel kernel, a interruzioni accese. Senza il bit 31.
///
/// **Un'eccezione si chiude solo con `mret`.** Finché non arriva, il chip tiene acceso un segno (bit 5 di `mexstatus`, CSR
/// 0x7E1, che non si può scrivere), e un'altra eccezione blocca il core per sempre, senza un messaggio. Visto sulla scheda.
const TO_KERNEL: u32 = 3 << 28 | 1 << 27;

/// Entra nell'app. Torna, per chi la chiama, quando un altro pezzo di questo file salta a [`leave`].
///
/// La pila del kernel comincia, per ogni ingresso dall'app, dal valore di `sp` qui in fondo: lo tiene `mscratch`, e in
/// cima c'è il puntatore a `Host`.
///
/// # Safety
/// A interruzioni spente, con le tabelle e la PMP pronte.
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
unsafe extern "C" fn enter(entry: usize, arg: usize, user_sp: usize, host: *mut Host) {
    naked_asm!(
        "
        addi sp, sp, -{SAVED}
        sw   a3, 0(sp)
        sw   ra, 4(sp)
        sw   s0, 8(sp)
        sw   s1, 12(sp)
        .irp n, 18,19,20,21,22,23,24,25,26,27
        sw   x\\n, 4*\\n-56(sp)
        .endr
        sw   gp, 56(sp)
        sw   tp, 60(sp)
        .irp n, 8,9
        fsw  f\\n, 4*\\n+32(sp)
        .endr
        .irp n, 18,19,20,21,22,23,24,25,26,27
        fsw  f\\n, 4*\\n(sp)
        .endr
        frcsr t0
        sw   t0, 112(sp)

        lw   t0, {sp_min}(a3)
        sw   zero, 0(t0)
        csrw mscratch, sp
        csrw mepc, a0
        li   t0, {TO_USER}
        csrw mcause, t0
        mv   a0, a1
        mv   sp, a2
        # L'app non trova in giro i conti del kernel.
        .irp n, 1,5,6,7,8,9,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
        mv   x\\n, zero
        .endr
        mret
        ",
        SAVED = const SAVED, TO_USER = const TO_USER, sp_min = const offset_of!(Host, sp_min),
    )
}

/// Fine dell'app, da qualunque parte si arrivi: `sp` è quello di `mscratch`, `t0` punta a `Host`, interruzioni spente.
///
/// # Safety
/// Ci saltano solo [`resume`] e [`trap`].
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
unsafe extern "C" fn leave() {
    naked_asm!(
        "
        lw   t1, {sp_min}(t0)
        lw   t2, {limit}(t0)
        sw   t2, 0(t1)
        lw   ra, 4(sp)
        lw   s0, 8(sp)
        lw   s1, 12(sp)
        .irp n, 18,19,20,21,22,23,24,25,26,27
        lw   x\\n, 4*\\n-56(sp)
        .endr
        lw   gp, 56(sp)
        lw   tp, 60(sp)
        .irp n, 8,9
        flw  f\\n, 4*\\n+32(sp)
        .endr
        .irp n, 18,19,20,21,22,23,24,25,26,27
        flw  f\\n, 4*\\n(sp)
        .endr
        lw   t0, 112(sp)
        fscsr t0
        addi sp, sp, {SAVED}
        csrw mepc, ra
        li   t0, {TO_KERNEL}
        csrw mcause, t0
        mret
        ",
        SAVED = const SAVED, TO_KERNEL = const TO_KERNEL, sp_min = const offset_of!(Host, sp_min), limit = const offset_of!(Host, limit),
    )
}

/// Per core, l'istruzione dell'app all'ultima interruzione: il profilatore (`samples`) la legge quando il cambio di
/// contesto trova il task fermo in [`resume`]. Costa sei istruzioni a interruzione.
pub(crate) static USER_PC: [core::sync::atomic::AtomicU32; 2] = [const { core::sync::atomic::AtomicU32::new(0) }; 2];

/// Dove si ferma il task di un'app interrotta (vedi [`from_user`]).
#[cfg(feature = "samples")]
pub(crate) fn resume_address() -> u32 {
    resume as *const () as usize as u32
}

/// Un'interruzione ha fermato l'app. `t0` = quale; il suo `t0` è a -4(sp); `mscratch` = la sua pila.
///
/// Mette da parte ciò che il gestore non salverebbe e lo fa partire come se avesse interrotto [`resume`]. Se il gestore è
/// quello del cambio di contesto, il task si ferma lì, e riparte da lì.
///
/// # Safety
/// Ci saltano solo i cancelli di [`Gates`].
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
unsafe extern "C" fn from_user() {
    naked_asm!(
        "
        addi sp, sp, -32
        sw   t1, 24(sp)
        sw   t2, 20(sp)
        csrr t1, mscratch
        csrr t2, mepc
        sw   t1, 16(sp)
        sw   t2, 12(sp)
        csrr t1, mhartid
        slli t1, t1, 2
        la   t2, {user_pc}
        add  t1, t1, t2
        lw   t2, 12(sp)
        sw   t2, 0(t1)
        la   t1, {resume}
        csrw mepc, t1
        li   t1, 3 << 11
        csrs mstatus, t1
        li   t1, 1 << 7
        csrc mstatus, t1
        csrr t1, mhartid
        li   t2, {SIZE}
        mul  t1, t1, t2
        la   t2, {gates} + {targets}
        add  t1, t1, t2
        slli t0, t0, 2
        add  t1, t1, t0
        lw   t1, 0(t1)
        jr   t1
        ",
        resume = sym resume, user_pc = sym USER_PC, gates = sym GATES, SIZE = const size_of::<Gates>(), targets = const offset_of!(Gates, targets),
    )
}

/// Dopo l'interruzione: torna nell'app, se è ancora viva. A interruzioni spente, sulla cornice di [`from_user`].
///
/// # Safety
/// Ci arriva solo il `mret` di un gestore partito da [`from_user`].
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
unsafe extern "C" fn resume() {
    naked_asm!(
        "
        lw   t0, 32(sp)
        lw   t1, {fate}(t0)
        lw   t1, 0(t1)
        bnez t1, 1f
        lw   t1, {sp_min}(t0)
        sw   zero, 0(t1)
        lw   t1, 12(sp)
        csrw mepc, t1
        li   t1, {TO_USER}
        csrw mcause, t1
        addi t0, sp, 32
        csrw mscratch, t0
        lw   t2, 20(sp)
        lw   t1, 24(sp)
        lw   t0, 28(sp)
        lw   sp, 16(sp)
        mret
    1:  addi sp, sp, 32
        j    {leave}
        ",
        fate = const offset_of!(Host, fate), sp_min = const offset_of!(Host, sp_min), TO_USER = const TO_USER, leave = sym leave,
    )
}

// Le eccezioni mentre c'è un'app: chiamata di sistema o errore suo. Quelle del kernel vanno dove sono sempre andate.
// In `global_asm!` e non in una funzione: `mtvec` la vuole allineata a 64.
core::arch::global_asm!(
        "
        .section .rwtext.rusty_user_trap, \"ax\"
        .balign 64
        .global rusty_user_trap
    rusty_user_trap:
        csrrw sp, 0x348, sp
        sw   t0, -4(sp)
        csrr t0, mstatus
        slli t0, t0, 19
        bgez t0, 1f
        lw   t0, -4(sp)
        j    _start_trap

    1:  csrr t0, mcause
        andi t0, t0, 0x7FF
        addi t0, t0, -8
        bnez t0, 2f

        # Chiamata di sistema: per l'app è una chiamata di funzione, quindi si salvano solo pila, `ra` e ritorno.
        addi sp, sp, -16
        csrr t0, mscratch
        csrr t1, mepc
        addi t1, t1, 4
        sw   t0, 12(sp)
        sw   t1, 8(sp)
        sw   ra, 4(sp)
        lw   a6, 16(sp)
        lw   t0, {sp_min}(a6)
        lw   t1, {limit}(a6)
        sw   t1, 0(t0)
        # Si esce subito dall'eccezione, restando nel kernel: `mret` accende anche le interruzioni.
        li   t0, 3 << 11
        csrs mstatus, t0
        la   t0, 4f
        csrw mepc, t0
        mret
    4:  call {syscall}
        csrci mstatus, 8
        lw   t0, 16(sp)
        lw   t1, {fate}(t0)
        lw   t1, 0(t1)
        bnez t1, 3f
        lw   t1, {sp_min}(t0)
        sw   zero, 0(t1)
        lw   t1, 8(sp)
        csrw mepc, t1
        li   t1, {TO_USER}
        csrw mcause, t1
        lw   ra, 4(sp)
        addi t0, sp, 16
        csrw mscratch, t0
        lw   sp, 12(sp)
        mret
    3:  addi sp, sp, 16
        j    {leave}

        # L'app ha sbagliato: si segna che cosa, e si esce.
    2:  lw   t0, 0(sp)
        csrr t1, mcause
        andi t1, t1, 0x7FF
        sw   t1, {fault}+0(t0)
        csrr t1, mepc
        sw   t1, {fault}+4(t0)
        csrr t1, mtval
        sw   t1, {fault}+8(t0)
        csrr t1, mscratch
        sw   t1, {fault}+12(t0)
        sw   ra, {fault}+16(t0)
        lw   t1, {fate}(t0)
        li   t2, {FAULT}
        sw   t2, 0(t1)
        j    {leave}
        ",
        fate = const offset_of!(Host, fate), sp_min = const offset_of!(Host, sp_min), limit = const offset_of!(Host, limit),
        fault = const offset_of!(Host, fault), FAULT = const FAULT, TO_USER = const TO_USER,
        syscall = sym syscall, leave = sym leave,
);

unsafe extern "C" {
    #[link_name = "rusty_user_trap"]
    fn trap();
}
