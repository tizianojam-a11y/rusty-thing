//! rusty-board-demo: le scene del simulatore sul pannello vero, con il touch.
//!
//! All'avvio misura la PPU in tre modi (diretta in PSRAM, a fasce su un core, a fasce su due),
//! poi gira a schermo alternando le scene. Col dito: otto navicelle ruotano attorno al punto
//! toccato (parallasse) oppure si sterza (Mode 7).

#![no_std]
#![no_main]

extern crate alloc;

mod duo;
#[cfg(feature = "probe")]
mod probe;

use duo::{Lane, LaneMemory};
use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
    main,
    system::{CpuControl, Stack},
    time::Instant,
};
use log::info;
use rusty_bsp::{backlight::Backlight, diag, gt911::Gt911, panel, stack::Watermark, usb_log};
use rusty_demo::{Demo, SceneKind};
use rusty_hal::{Display, Touch};
use static_cell::ConstStaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

/// Secondi per scena quando nessuno tocca lo schermo.
const SCENE_SECONDS: u32 = 10;
const BRIGHTNESS: u8 = 80;

static MEM0: ConstStaticCell<LaneMemory> = ConstStaticCell::new(LaneMemory::new());
static MEM1: ConstStaticCell<LaneMemory> = ConstStaticCell::new(LaneMemory::new());
/// La PPU tiene sulla pila circa 10 KB di elenchi per fascia.
static STACK1: ConstStaticCell<Stack<{ 24 * 1024 }>> = ConstStaticCell::new(Stack::new());

/// Media in microsecondi della composizione di `n` frame.
fn bench(demo: &mut Demo, kind: SceneKind, n: u32, mut draw: impl FnMut(&Demo)) -> u32 {
    let mut us = 0;
    for f in 0..n {
        demo.update(kind, f, None);
        let t = Instant::now();
        draw(demo);
        us += t.elapsed().as_micros();
    }
    (us / n as u64) as u32
}

#[main]
fn main() -> ! {
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    usb_log::init(p.USB_DEVICE, p.GPIO25, p.GPIO24);
    esp_alloc::heap_allocator!(size: 208 * 1024);
    info!("rusty-thing  |  ESP32-P4 a {} MHz  |  PPU sul pannello", esp_hal::clock::cpu_clock().as_mhz());

    duo::enable_vectors();
    let mut light = Backlight::new(p.RMT, p.RMT_CH0, p.GPIO23);
    let (mut panel, _psram) = panel::init(p.MIPI_DSI, p.VDMA_CH0, p.PSRAM, p.GPIO0);
    let mut touch = match Gt911::new(p.I2C0, p.GPIO7, p.GPIO8, p.GPIO21, p.GPIO22) {
        Ok(t) => Some(t),
        Err(e) => {
            info!("touch assente: {e:?}");
            None
        }
    };

    let mut lane0 = Lane::new(MEM0.take(), p.DMA_AXI_CH0).expect("DMA del core 0");
    let lane1 = Lane::new(MEM1.take(), p.DMA_AXI_CH1).expect("DMA del core 1");
    #[cfg(feature = "probe")]
    {
        // Il percorso veloce contro quello di riferimento, sulla CPU vera.
        match rusty_ppu::selftest::run(0..1000) {
            Ok(()) => info!("autotest PPU: 1000 scene casuali identiche al riferimento"),
            Err(e) => info!("autotest PPU FALLITO: {e:?}"),
        }
        probe::light(&mut light);
        probe::cpu();
        probe::run(lane0.scratch(), panel.back_buffer());
    }
    let stack1 = STACK1.take();
    // SAFETY: memoria statica, e il secondo core parte solo più sotto.
    let free1 = unsafe { Watermark::paint(stack1.bottom(), stack1.len() / 4) };
    let free0 = Watermark::paint_main();
    let mut cpu = CpuControl::new(p.CPU_CTRL);
    let _core1 = cpu
        .start_app_core(stack1, move || duo::worker(lane1))
        .expect("secondo core già avviato");

    let (w, h) = panel.size();
    let mut demo = Demo::new(w, h);
    for kind in SceneKind::ALL {
        #[cfg(feature = "probe")]
        {
            demo.update(kind, 0, None);
            probe::parts(kind.name(), &demo.scene(), lane0.scratch(), w, h);
            if kind == SceneKind::Mode7 {
                probe::affine(&demo.scene(), lane0.scratch(), w);
            }
        }
        let direct = bench(&mut demo, kind, 10, |d| {
            rusty_ppu::render(&d.scene(), panel.back_buffer(), w, h);
        });
        let one = bench(&mut demo, kind, 10, |d| {
            duo::render(&d.scene(), panel.back_buffer(), w, &mut lane0, false);
        });
        let two = bench(&mut demo, kind, 10, |d| {
            duo::render(&d.scene(), panel.back_buffer(), w, &mut lane0, true);
        });
        // Ciò che il DMA ha scritto deve essere identico a ciò che scrive la CPU.
        demo.update(kind, 7, None);
        let scene = demo.scene();
        duo::render(&scene, panel.back_buffer(), w, &mut lane0, true);
        let mut wrong = 0;
        for (y, row) in panel.back_buffer().chunks_exact(w).enumerate() {
            let want = &mut lane0.scratch()[..w];
            rusty_ppu::render_band(&scene, want, w, y);
            wrong += row.iter().zip(want.iter()).filter(|(a, b)| a != b).count();
        }
        info!("controllo {}: {wrong} pixel sbagliati nel framebuffer", kind.name());
        info!("bench {}: diretta {direct} us, fasce 1 core {one} us, fasce 2 core {two} us", kind.name());
    }

    #[cfg(feature = "probe")]
    {
        // Il carico massimo che la PPU accetta: otto layer a tutto schermo, nessuno opaco, più gli sprite.
        demo.update(SceneKind::Parallax, 0, None);
        let mut scene = demo.scene();
        let sky = scene.layers[2];
        for (i, slot) in scene.layers.iter_mut().enumerate() {
            *slot = sky.map(|mut l| {
                (l.scroll_x, l.scroll_y) = (i as i32 * 13, i as i32 * 29);
                l
            });
        }
        let t = Instant::now();
        for _ in 0..10 {
            duo::render(&scene, panel.back_buffer(), w, &mut lane0, true);
        }
        info!("carico massimo, 8 layer pieni + 200 sprite: {} us a quadro", t.elapsed().as_micros() / 10);
    }

    let mut kind = SceneKind::Parallax;
    let mut frame = 0u32;
    let (mut frames, mut ppu_us, mut ppu_max, mut dropped, mut touch_err) = (0u32, 0u64, 0u64, 0u32, 0u32);
    let (mut seconds, mut idle) = (0u32, 0u32);
    let mut touched = false;
    let mut t0 = Instant::now();
    let mut cost = [0u64; 3];
    loop {
        let t = Instant::now();
        let state = match touch.as_mut().map(|t| t.read()) {
            Some(Ok(s)) => s,
            Some(Err(_)) => {
                touch_err += 1;
                Default::default()
            }
            None => Default::default(),
        };
        touched |= state.count > 0;

        cost[0] += t.elapsed().as_micros();
        let t = Instant::now();
        demo.update(kind, frame, state.primary());
        cost[1] += t.elapsed().as_micros();
        let t = Instant::now();
        dropped += duo::render(&demo.scene(), panel.back_buffer(), w, &mut lane0, true);
        let us = t.elapsed().as_micros();
        ppu_us += us;
        ppu_max = ppu_max.max(us);
        let t = Instant::now();
        if panel.present().is_err() {
            info!("ATTENZIONE: il DMA del display non avanza");
        }
        cost[2] += t.elapsed().as_micros();
        // La luce sale in circa un secondo, dopo che il primo frame vero è a schermo.
        light.set(BRIGHTNESS.min((frame / 2).min(100) as u8 * 3));
        frame = frame.wrapping_add(1);
        frames += 1;

        if t0.elapsed().as_millis() >= 1000 {
            t0 = Instant::now();
            seconds += 1;
            info!(
                "{}: {frames} quadri/s, PPU media {} us, massimo {ppu_max} us, sprite scartati {dropped}, errori touch {touch_err}",
                kind.name(),
                ppu_us / frames as u64
            );
            let per_frame = cost.map(|c| c / frames as u64);
            info!("  fuori dalla PPU: touch {} us, scena {} us, consegna {} us (compresa l'attesa del vsync)", per_frame[0], per_frame[1], per_frame[2]);
            cost = [0; 3];
            if let Some(p) = state.primary() {
                let max = touch.as_ref().map_or((0, 0), |t| t.raw_max);
                info!("dita {}, primo a ({}, {}); massimo grezzo finora {max:?}", state.count, p.x, p.y);
            }
            (frames, ppu_us, ppu_max, dropped) = (0, 0, 0, 0);
            if seconds % 10 == 1 {
                diag::log_status("video");
                info!("pila mai usata: core 0 {} byte, core 1 {} byte", free0.free(), free1.free());
            }
            // Si cambia scena solo se nessuno sta giocando.
            idle = if touched { 0 } else { idle + 1 };
            touched = false;
            if idle >= SCENE_SECONDS {
                idle = 0;
                kind = if kind == SceneKind::Parallax { SceneKind::Mode7 } else { SceneKind::Parallax };
            }
        }
    }
}
