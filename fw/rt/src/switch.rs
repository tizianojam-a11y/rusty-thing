//! Il cambio di contesto.
//!
//! esp-hal lo fa partire dall'interruzione software della CPU (CLINT, priorità minima): arriva
//! quindi dopo ogni altro gestore, e non interrompe mai un'interruzione. Tutto lo stato del task
//! finisce sulla sua pila; della pila il kernel tiene solo il puntatore. Anche il timer del kernel
//! entra da qui ([`timer_handler`]): una scadenza è un cambio come gli altri.
//!
//! Stato salvato: registri interi, `mepc`, `mstatus`, `mcause` sempre. FPU, vettoriale (PIE) e cicli
//! hardware solo se il task li ha toccati: la CPU tiene per ciascuno uno stato (0 spento, 1 iniziale,
//! 2 pulito, 3 modificato; CSR 0x7F1 e 0x7F2 da `csr_hwlp.h` e `csr_pie.h` di ESP-IDF, campo FS di
//! `mstatus` per la FPU). Al rientro un task che non li ha mai usati li ritrova "iniziali".
//!
//! **Non si salvano** i registri PIE `UA_STATE`, `CFG` e `FFT_BIT_WIDTH`: nessun nostro codice li usa
//! e non ne abbiamo le codifiche. Chi scrive il mixer audio o una FFT deve prima aggiungerli qui.

use core::arch::naked_asm;

const A0: u32 = 10;
/// Registro a cinque bit nel campo `rs1` ristretto di PIE (x8-x15 qui bastano).
const RS1_A0: u32 = (A0 & 7) << 15;

// Codifiche xespv 2.2 (chip dalla revisione 3.0). `vld`/`vst` come in `rusty_ppu::pie`; le altre da
// `llvm/test/MC/RISCV/esp-xespv2p2-state-operand-decode.s`, ramo `release/esp_22.x` di
// github.com/espressif/llvm-project: là il registro è a1 (campo = 3), qui è a0 (campo = 2).
/// `esp.vld.128.ip q, (a0), 16`
const fn vld(q: u32) -> u32 {
    0x0310_001F | q << 10 | RS1_A0 | 1 << 7
}
/// `esp.vst.128.ip q, (a0), 16`
const fn vst(q: u32) -> u32 {
    0x8310_001F | q << 10 | RS1_A0 | 1 << 7
}
const fn with_a0(example: u32) -> u32 {
    assert!(example >> 15 & 7 == 3, "l'esempio deve usare a1");
    example & !(7 << 15) | RS1_A0
}
/// `esp.ld.qacc.{l.l,l.h,h.l,h.h}.128.ip (a0), 16`
const LD_QACC: [u32; 4] = [with_a0(0x0011_821F), with_a0(0x0001_821F), with_a0(0x0811_821F), with_a0(0x0801_821F)];
/// `esp.st.qacc.{l.l,l.h,h.l,h.h}.128.ip (a0), 16`
const ST_QACC: [u32; 4] = [with_a0(0x1011_821F), with_a0(0x1001_821F), with_a0(0x1811_821F), with_a0(0x1801_821F)];
/// `esp.st.u.xacc.ip (a0), 8` e `esp.ld.xacc.ip (a0), 8`
const ST_XACC: u32 = with_a0(0x0011_859F);
const LD_XACC: u32 = with_a0(0x0011_8B1F);
/// `esp.movx.r.sar.bytes a2` / `esp.movx.w.sar.bytes a2`, dagli esempi.
const RD_SAR_BYTES: u32 = 0x88C0_221B;
const WR_SAR_BYTES: u32 = 0x98C2_201B;
/// `esp.movx.r.sar a2` / `esp.movx.w.sar a2`. La scrittura è quella di `rusty_ppu::pie`; la lettura
/// non compare negli esempi: è dedotta da `sar.bytes` (stesso scarto) e provata da `fw/kernel`.
const RD_SAR: u32 = 0x80C0_221B;
const WR_SAR: u32 = 0x90C2_201B;

/// Byte della cornice di base.
pub const FRAME: usize = 144;
const FP_FRAME: usize = 144;
const PIE_FRAME: usize = 224;
const LOOP_FRAME: usize = 32;
/// Spazio che un cambio di contesto può chiedere alla pila di un task.
pub const MAX_FRAME: usize = FRAME + FP_FRAME + PIE_FRAME + LOOP_FRAME;

/// Prepara la pila di un task nuovo: al primo cambio partirà `entry(arg)`.
///
/// # Safety
/// `top` allineato a 16, con almeno [`FRAME`] byte liberi sotto.
pub unsafe fn first_frame(top: *mut u32, entry: unsafe extern "C" fn(*mut ()) -> !, arg: *mut ()) -> *mut u32 {
    // SAFETY: si scrive solo nella cornice, dentro lo spazio garantito da chi chiama.
    unsafe {
        let sp = top.byte_sub(FRAME);
        sp.write_bytes(0, FRAME / 4);
        sp.add(A0 as usize).write(arg as u32);
        sp.add(32).write(entry as usize as u32);
        // Livello macchina anche dopo `mret`, interruzioni accese, FPU allo stato iniziale.
        sp.add(33).write(3 << 11 | 1 << 7 | 1 << 13);
        // In modalità CLIC `mcause` ripete MPP e MPIE; livello di interruzione precedente = 0. Il
        // bit 31 serve: senza, `mret` non abbassa il livello e il task nasce con le interruzioni di
        // priorità minima mascherate, compresa quella del cambio (misurato: mintstatus 0x1f000000).
        sp.add(34).write(1 << 31 | 3 << 28 | 1 << 27);
        sp
    }
}

/// Il gestore che si registra in esp-hal. Entra con `t0` in `mscratch` e le interruzioni spente.
///
/// Cornice di base: il registro xN sta a `4 * N`; poi `mepc`, `mstatus`, `mcause` e, a 140, quali
/// cornici aggiuntive la seguono più in basso (1 FPU, 2 PIE, 4 cicli hardware).
///
/// # Safety
/// Solo per il vettore delle interruzioni, a interruzioni spente e con `t0` in `mscratch`. `sp` è la pila del task
/// interrotto, con almeno `MAX_FRAME` byte liberi: li riservano la guardia e [`crate::prepare`].
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
pub unsafe extern "C" fn handler() {
    naked_asm!(
        "
        .option push
        .option norelax
        addi sp, sp, -{FRAME}
        sw   ra, 4(sp)
        .irp n, 6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
        sw   x\\n, 4*\\n(sp)
        .endr
        csrr t0, mscratch
        csrr t1, mepc
        csrr t2, mstatus
        csrr t3, mcause
        sw   t0, 20(sp)
        sw   t1, 128(sp)
        sw   t2, 132(sp)
        sw   t3, 136(sp)

        mv   s1, sp
        srli s0, t2, 14
        andi s0, s0, 1
        beqz s0, 1f
        addi sp, sp, -{FP_FRAME}
        .irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
        fsw  f\\n, 4*\\n(sp)
        .endr
        frcsr t0
        sw   t0, 128(sp)
    1:
        csrr t0, 0x7F2
        andi t0, t0, 2
        beqz t0, 2f
        or   s0, s0, t0
        addi sp, sp, -{PIE_FRAME}
        mv   a0, sp
        .4byte {sq0}, {sq1}, {sq2}, {sq3}, {sq4}, {sq5}, {sq6}, {sq7}
        .4byte {sa0}, {sa1}, {sa2}, {sa3}
        .4byte {sx}
        .4byte {rsar}
        sw   a2, 0(a0)
        .4byte {rsarb}
        sw   a2, 4(a0)
    2:
        csrr t0, 0x7F1
        andi t0, t0, 2
        beqz t0, 3f
        slli t0, t0, 1
        or   s0, s0, t0
        addi sp, sp, -{LOOP_FRAME}
        csrr t0, 0x7C6
        csrr t1, 0x7C7
        csrr t2, 0x7C8
        csrr t3, 0x7C9
        csrr t4, 0x7CA
        csrr t5, 0x7CB
        sw   t0, 0(sp)
        sw   t1, 4(sp)
        sw   t2, 8(sp)
        sw   t3, 12(sp)
        sw   t4, 16(sp)
        sw   t5, 20(sp)
    3:
        sw   s0, 140(s1)
        # La guardia si spegne adesso e si riaccende sulla pila nuova: la scrittura arriva al
        # registro dopo qualche ciclo, molto prima che la pila cambi.
        csrr s2, mhartid
        slli s2, s2, 7
        li   t0, {sp_min}
        add  s2, s2, t0
        mv   a0, s1
        mv   a1, sp
        sw   zero, 0(s2)
        call {switch}

        # a0 = cornice di base del prossimo task: le altre stanno sotto, in ordine noto.
        mv   s1, a0
        mv   sp, a0
        sw   a1, 0(s2)
        lw   s0, 140(s1)
        andi t0, s0, 1
        beqz t0, 1f
        addi sp, sp, -{FP_FRAME}
        li   t0, 0x2000
        csrs mstatus, t0
        .irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
        flw  f\\n, 4*\\n(sp)
        .endr
        lw   t0, 128(sp)
        fscsr t0
    1:
        csrwi 0x7F2, 1
        andi t0, s0, 2
        beqz t0, 2f
        addi sp, sp, -{PIE_FRAME}
        mv   a0, sp
        .4byte {lq0}, {lq1}, {lq2}, {lq3}, {lq4}, {lq5}, {lq6}, {lq7}
        .4byte {la0}, {la1}, {la2}, {la3}
        .4byte {lx}
        lw   a2, 0(a0)
        .4byte {wsar}
        lw   a2, 4(a0)
        .4byte {wsarb}
        csrwi 0x7F2, 2
    2:
        csrwi 0x7F1, 1
        andi t0, s0, 4
        beqz t0, 3f
        addi sp, sp, -{LOOP_FRAME}
        lw   t0, 0(sp)
        lw   t1, 4(sp)
        lw   t2, 8(sp)
        lw   t3, 12(sp)
        lw   t4, 16(sp)
        lw   t5, 20(sp)
        csrw 0x7C6, t0
        csrw 0x7C7, t1
        csrw 0x7C8, t2
        csrw 0x7C9, t3
        csrw 0x7CA, t4
        csrw 0x7CB, t5
        csrwi 0x7F1, 2
    3:
        mv   sp, s1
        lw   t1, 128(sp)
        lw   t2, 132(sp)
        lw   t3, 136(sp)
        csrw mepc, t1
        csrw mcause, t3
        csrw mstatus, t2
        lw   ra, 4(sp)
        .irp n, 5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
        lw   x\\n, 4*\\n(sp)
        .endr
        addi sp, sp, {FRAME}
        mret
        .option pop
        ",
        FRAME = const FRAME, FP_FRAME = const FP_FRAME, PIE_FRAME = const PIE_FRAME, LOOP_FRAME = const LOOP_FRAME,
        sq0 = const vst(0), sq1 = const vst(1), sq2 = const vst(2), sq3 = const vst(3),
        sq4 = const vst(4), sq5 = const vst(5), sq6 = const vst(6), sq7 = const vst(7),
        lq0 = const vld(0), lq1 = const vld(1), lq2 = const vld(2), lq3 = const vld(3),
        lq4 = const vld(4), lq5 = const vld(5), lq6 = const vld(6), lq7 = const vld(7),
        sa0 = const ST_QACC[0], sa1 = const ST_QACC[1], sa2 = const ST_QACC[2], sa3 = const ST_QACC[3],
        la0 = const LD_QACC[0], la1 = const LD_QACC[1], la2 = const LD_QACC[2], la3 = const LD_QACC[3],
        sx = const ST_XACC, lx = const LD_XACC,
        rsar = const RD_SAR, wsar = const WR_SAR, rsarb = const RD_SAR_BYTES, wsarb = const WR_SAR_BYTES,
        switch = sym crate::switch, sp_min = const crate::guard::SP_MIN,
    )
}

/// Il gestore dell'interruzione del timer: prepara ciò che [`handler`] si aspetta da esp-hal. La
/// richiesta si spegne quando il cambio riprogramma il comparatore.
///
/// # Safety
/// Come [`handler`], a cui passa subito la mano: solo per il vettore delle interruzioni.
#[unsafe(naked)]
#[unsafe(link_section = ".rwtext")]
pub unsafe extern "C" fn timer_handler() {
    naked_asm!("csrw mscratch, t0", "j {handler}", handler = sym handler)
}

/// Dichiara che il task non ha più nulla nei registri vettoriali né nei cicli hardware: il prossimo
/// cambio non li salverà. Vero in ogni punto in cui il task chiama una funzione, perché nessun
/// blocco `asm!` li lascia in eredità al successivo.
#[inline(always)]
pub fn forget_vectors() {
    // SAFETY: cambia solo lo stato dichiarato delle due unità, che restano accese.
    unsafe { core::arch::asm!("csrwi 0x7F2, 1", "csrwi 0x7F1, 1", options(nomem, nostack)) };
}
