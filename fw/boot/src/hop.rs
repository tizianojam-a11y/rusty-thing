//! Il salto da un programma a un altro: mette i pezzi nella RAM interna, dove sta anche chi salta, e va.
//!
//! Lo stesso codice serve due volte. Qui, per passare al sistema; e in testa all'immagine nella flash
//! (`tools/sdimage.py`), dove la ROM lo copia a 0x4FF82000 e lui mette a posto questo programma. Perciò gira a qualunque
//! indirizzo, e ciò che deve fare sta nella tabella subito dopo.

use rusty_boot::Piece;

/// Dove gira: sopra la RAM di tutti e due i programmi (`rusty_boot::RAM`), sotto la pila di questo.
const PLACE: u32 = rusty_boot::RAM.end;
/// Parole della tabella: partenza, elenco, PSRAM, i pezzi da copiare e uno vuoto.
const TABLE: usize = 3 + 3 * (rusty_boot::MOST + 1);

// `fence.i` da sola non basta: le cache del codice stanno davanti alla RAM interna (TRM, capitolo Cache). Le funzioni
// della ROM sono quelle di `esp32p4/rom/cache.h`: 0x10 è la cache dei dati, 0x3 quelle del codice dei due core.
// I registri LP_STORE12..14 stanno a +0x5C, +0x60 e +0x64 (`lp_system_reg.h`), la parola è `HANDED` di `usb_boot.rs`.
core::arch::global_asm!(
    r#"
    .section .rwtext.hop, "ax"
    .option push
    .option norelax
    .option norvc
    .balign 4
    .global _hop
    .global _hop_table
    _hop:
        csrci mstatus, 8
    0:  auipc s0, %pcrel_hi(_hop_table)
        addi s0, s0, %pcrel_lo(0b)
        lui s1, %hi(Cache_WriteBack_All)
        addi s1, s1, %lo(Cache_WriteBack_All)
        li a0, 0x10
        jalr s1
        lw s2, 0(s0)
        lw s3, 4(s0)
        lw s4, 8(s0)
        addi s0, s0, 12
    1:  lw t0, 0(s0)
        lw t1, 4(s0)
        lw t2, 8(s0)
        beqz t2, 3f
        addi s0, s0, 12
    2:  lw t3, 0(t0)
        sw t3, 0(t1)
        addi t0, t0, 4
        addi t1, t1, 4
        addi t2, t2, -4
        bnez t2, 2b
        j 1b
    3:  li t0, 0x50110000
        li t1, 0x31444E48
        sw s3, 0x60(t0)
        sw s4, 0x64(t0)
        sw t1, 0x5C(t0)
        li a0, 0x10
        jalr s1
        lui s1, %hi(Cache_Invalidate_All)
        addi s1, s1, %lo(Cache_Invalidate_All)
        li a0, 0x3
        jalr s1
        fence
        fence.i
        jr s2
    _hop_table:
    .option pop
    "#
);

unsafe extern "C" {
    static _hop: u32;
    static _hop_table: u32;
    fn Cache_WriteBack_All(map: u32);
    fn Cache_Invalidate_All(map: u32);
}

/// Copia ogni pezzo da dove sta a dove va, e fa partire il programma a `entry`. Gli lascia `list`, i pezzi già in PSRAM.
///
/// # Safety
/// Gira solo il core 0, nessun DMA è al lavoro, e i pezzi sono di [`rusty_boot::Image::parse`]: `from` è memoria letta
/// e controllata. Questo programma finisce qui.
pub unsafe fn hop(entry: u32, list: u32, psram: u32, inside: impl Iterator<Item = (u32, Piece)>) -> ! {
    let mut table = [0u32; TABLE];
    table[..3].copy_from_slice(&[entry, list, psram]);
    for (row, (from, p)) in table[3..].chunks_exact_mut(3).take(rusty_boot::MOST).zip(inside) {
        row.copy_from_slice(&[from, p.to, p.len]);
    }
    let (code, end) = (&raw const _hop, &raw const _hop_table);
    let words = (end as usize - code as usize) / 4;
    let here = &raw const table as u32;
    assert!(here > PLACE + 4096, "la pila è arrivata dove va il salto");
    quiet();
    // SAFETY: `PLACE` è RAM interna che il linker lascia libera (`boot.x`), e la pila sta sopra: controllato.
    // Le funzioni della ROM non toccano memoria di Rust, e l'altro core è spento.
    unsafe {
        let place = PLACE as *mut u32;
        core::ptr::copy_nonoverlapping(code, place, words);
        core::ptr::copy_nonoverlapping(table.as_ptr(), place.add(words), TABLE);
        Cache_WriteBack_All(0x10);
        Cache_Invalidate_All(0x3);
        core::arch::asm!("fence", "fence.i", "jr {0}", in(reg) PLACE, options(noreturn));
    }
}

/// Spegne le interruzioni di questo core una per una: il programma che arriva le riaccende tutte insieme, prima di avere i
/// propri gestori.
fn quiet() {
    // SAFETY: si spegne e basta; `mie` non esiste col CLIC, e le linee stanno nel suo blocco (PAC, `clic::int`).
    unsafe {
        core::arch::asm!("csrci mstatus, 8");
        let clic = &*esp32p4::CLIC::PTR;
        for line in 0..48 {
            clic.int_ie(line).write(|w| w.bits(0));
            clic.int_ip(line).write(|w| w.bits(0));
        }
    }
}
