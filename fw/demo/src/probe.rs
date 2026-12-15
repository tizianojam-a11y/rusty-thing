//! Misure di base: frequenza vera della CPU e costo degli accessi a ogni memoria.

use core::{arch::asm, hint::black_box};
use esp_hal::time::Instant;

fn cycles() -> u32 {
    let v: u32;
    // SAFETY: legge il contatore di cicli standard RISC-V (mcycle), senza effetti.
    unsafe { asm!("csrr {}, mcycle", out(reg) v) };
    v
}

/// Cicli e microsecondi di `f`.
fn timed(f: impl FnOnce()) -> (u32, u32) {
    let t = Instant::now();
    let c = cycles();
    f();
    (cycles().wrapping_sub(c), t.elapsed().as_micros() as u32)
}

#[inline(never)]
fn spin(n: u32) {
    for i in 0..n {
        black_box(i);
    }
}

/// Tiene occupata la CPU per un po'.
pub fn busy(n: u32) {
    spin(n);
}

#[esp_hal::ram]
fn spin_ram(n: u32) {
    for i in 0..n {
        black_box(i);
    }
}


/// `n` giri di un corpo in assembly: cicli per giro, in centesimi.
macro_rules! asm_loop {
    ($n:expr, $($body:literal),+) => {{
        let mut v = [0u32; 16];
        let (c, _) = timed(|| {
            // SAFETY: il corpo usa solo i registri dichiarati e i 64 byte di `v`.
            unsafe {
                asm!(
                    "2:", $($body),+, "/* {p} */ addi {n}, {n}, -1", "bnez {n}, 2b",
                    n = inout(reg) $n => _, p = in(reg) v.as_mut_ptr(),
                    out("t0") _, out("t1") _, out("t2") _, out("t3") _,
                )
            };
        });
        black_box(v);
        c / ($n / 100)
    }};
}

pub fn cpu() {
    let (hcr, hint, ex): (u32, u32, u32);
    // SAFETY: sole letture di CSR; 0x7c1 è MHCR in ESP-IDF (rv_utils.h), 0x7c5 e 0x7c0 sono
    // MHINT e MXSTATUS nello stesso core.
    unsafe { asm!("csrr {}, 0x7c1", "csrr {}, 0x7c5", "csrr {}, 0x7c0", out(reg) hcr, out(reg) hint, out(reg) ex) };
    log::info!("mhcr={hcr:#x} mhint={hint:#x} mxstatus={ex:#x}");
    let n = 100_000u32;
    log::info!("cicli/giro x100: vuoto {}", asm_loop!(n, "nop"));
    log::info!("  16 addi indipendenti {}", asm_loop!(n, "addi t0,x0,1","addi t1,x0,1","addi t2,x0,1","addi t3,x0,1","addi t0,x0,1","addi t1,x0,1","addi t2,x0,1","addi t3,x0,1","addi t0,x0,1","addi t1,x0,1","addi t2,x0,1","addi t3,x0,1","addi t0,x0,1","addi t1,x0,1","addi t2,x0,1","addi t3,x0,1"));
    log::info!("  8 letture indipendenti {}", asm_loop!(n, "lw t0,0({p})","lw t1,4({p})","lw t2,8({p})","lw t3,12({p})","lw t0,16({p})","lw t1,20({p})","lw t2,24({p})","lw t3,28({p})"));
    log::info!("  8 letture usate subito {}", asm_loop!(n, "lw t0,0({p})","add t1,t0,t0","lw t0,4({p})","add t1,t0,t0","lw t0,8({p})","add t1,t0,t0","lw t0,12({p})","add t1,t0,t0","lw t0,16({p})","add t1,t0,t0","lw t0,20({p})","add t1,t0,t0","lw t0,24({p})","add t1,t0,t0","lw t0,28({p})","add t1,t0,t0"));
    log::info!("  8 scritture sw {}", asm_loop!(n, "sw t0,0({p})","sw t1,4({p})","sw t2,8({p})","sw t3,12({p})","sw t0,16({p})","sw t1,20({p})","sw t2,24({p})","sw t3,28({p})"));
    log::info!("  8 scritture sh {}", asm_loop!(n, "sh t0,0({p})","sh t1,2({p})","sh t2,4({p})","sh t3,6({p})","sh t0,8({p})","sh t1,10({p})","sh t2,12({p})","sh t3,14({p})"));
    log::info!("  4 salti presi {}", asm_loop!(n, "j 3f","nop","3: j 4f","nop","4: j 5f","nop","5: j 6f","nop","6: nop"));
}

pub fn run(sram: &mut [u16], psram: &mut [u16]) {
    let (c, us) = timed(|| spin(1_000_000));
    log::info!("cpu: {} MHz reali; ciclo vuoto da flash {}.{:02} cicli/giro", c / us, c / 1_000_000, c / 10_000 % 100);
    let (c, _) = timed(|| spin_ram(1_000_000));
    log::info!("ciclo vuoto da RAM {}.{:02} cicli/giro", c / 1_000_000, c / 10_000 % 100);
    for (name, buf) in [("SRAM", &mut *sram), ("PSRAM", &mut *psram)] {
        let kb = buf.len() as u32 * 2 / 1024;
        // SAFETY: stesso intervallo di `buf`, allineato a 4 (i buffer sono allineati ad almeno 4).
        let w = unsafe { core::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u32>(), buf.len() / 2) };
        for pass in 0..2 {
            let (cw, uw) = timed(|| for x in w.iter_mut() { unsafe { (x as *mut u32).write_volatile(0x1234) } });
            let (cr, ur) = timed(|| for x in w.iter() { unsafe { (x as *const u32).read_volatile() }; });
            let n = w.len() as u32;
            log::info!("{name} {kb} KB giro {pass}: scrittura {}.{} cicli/parola ({} MB/s), lettura {}.{} ({} MB/s)",
                cw / n, cw * 10 / n % 10, n * 4 / uw.max(1), cr / n, cr * 10 / n % 10, n * 4 / ur.max(1));
        }
    }
    let n = sram.len();
    let (_, us) = timed(|| for d in psram.chunks_exact_mut(n) { d.copy_from_slice(sram) });
    log::info!("copia SRAM -> PSRAM: {} MB/s", psram.len() as u32 * 2 / us);
}

/// Tempo di composizione per parti della scena, tutto in RAM interna (nessuna copia in PSRAM).
pub fn parts(name: &str, scene: &rusty_ppu::Scene, buf: &mut [u16], w: usize, h: usize) {
    let mut go = |what: &str, s: &rusty_ppu::Scene| {
        let rows = buf.len() / w;
        let (c, us) = timed(|| for y in (0..h).step_by(rows) { rusty_ppu::render_band(s, buf, w, y); });
        log::info!("parti {name}: {what} {us} us, {} cicli/riga", c / h as u32);
    };
    let pick = |keep: usize, sprites: bool| {
        let mut layers = [None; rusty_ppu::MAX_LAYERS];
        if keep < layers.len() { layers[keep] = scene.layers[keep]; }
        rusty_ppu::Scene { palette: scene.palette, backdrop: scene.backdrop, layers,
            sprites: if sprites { scene.sprites } else { &[] }, sprite_tiles: scene.sprite_tiles }
    };
    go("solo sfondo", &pick(99, false));
    for i in 0..3 { go(["layer 0", "layer 1", "layer 2"][i], &pick(i, false)); }
    go("sprite", &pick(99, true));
    go("tutto", scene);
}

/// Costo del ciclo affine con passi scelti a mano: separa il calcolo dalle attese della memoria.
pub fn affine(scene: &rusty_ppu::Scene, buf: &mut [u16], w: usize) {
    use rusty_ppu::{Affine, AffineLine, FP_ONE};
    for (what, du, dv) in [("fermo", 0, 0), ("1/4 px", FP_ONE / 4, 0), ("1 px", FP_ONE, 0), ("1 px obliquo", FP_ONE * 7 / 10, FP_ONE * 7 / 10),
        ("2 px", FP_ONE * 2, 0), ("8 px", FP_ONE * 8, 0), ("8 px verticale", 0, FP_ONE * 8)] {
        let lines = [AffineLine { u0: 100 * FP_ONE, v0: 100 * FP_ONE, du, dv }; 8];
        let mut layers = [None; rusty_ppu::MAX_LAYERS];
        layers[0] = scene.layers[0].map(|mut l| { let plane = l.affine.and_then(|a| a.plane); l.affine = Some(Affine { lines: &lines, y0: 0, wrap: true, plane }); l });
        let s = rusty_ppu::Scene { palette: scene.palette, backdrop: 0, layers, sprites: &[], sprite_tiles: scene.sprite_tiles };
        let px = (w * 8) as u32;
        let (c1, _) = timed(|| { rusty_ppu::render_band(&s, &mut buf[..w * 8], w, 0); });
        let (c2, _) = timed(|| { rusty_ppu::render_band(&s, &mut buf[..w * 8], w, 0); });
        log::info!("affine {what}: {}.{:02} cicli/px, ripetuto {}.{:02}", c1 / px, c1 * 100 / px % 100, c2 / px, c2 * 100 / px % 100);
    }
    let l = scene.layers[0].as_ref().unwrap();
    log::info!("dati: mappa {:p} ({} voci), tile {:p} ({} B), palette {:p}, buffer {:p}", l.map.as_ptr(), l.map.len(), l.tiles.pixels.as_ptr(), l.tiles.pixels.len(), scene.palette.as_ptr(), buf.as_ptr());
}

/// Luce dello sfondo: quanto tempo il piedino resta alto, letto dal piedino stesso.
pub fn light(light: &mut rusty_bsp::backlight::Backlight) {
    use esp_hal::peripherals::{GPIO, IO_MUX};
    // Il registro IO_MUX del piedino abilita anche l'ingresso: si legge ciò che RMT mette in uscita.
    IO_MUX::regs().gpio(23).modify(|_, w| w.fun_ie().set_bit());
    for percent in [0u8, 5, 20, 50, 80, 100] {
        light.set(percent);
        let t = Instant::now();
        while t.elapsed().as_millis() < 20 {}
        let (mut high, mut edges, mut last) = (0u32, 0u32, false);
        let (mut n, t) = (0u32, Instant::now());
        while t.elapsed().as_millis() < 50 {
            let level = GPIO::regs().in_().read().bits() >> 23 & 1 == 1;
            high += level as u32;
            edges += (level && !last) as u32;
            last = level;
            n += 1;
        }
        log::info!("luce {percent}%: piedino alto {}.{}% del tempo, {} impulsi/s", high * 100 / n, high * 1000 / n % 10, edges * 20);
    }
    light.set(0);
}
