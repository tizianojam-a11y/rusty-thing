//! rusty-board-demo: le scene del simulatore sul pannello vero, con il touch.
//!
//! All'avvio misura la PPU in tre modi (diretta in PSRAM, a fasce su un core, a fasce su due),
//! poi gira a schermo alternando le scene. Col dito: otto navicelle ruotano attorno al punto
//! toccato (parallasse) oppure si sterza (Mode 7).
//!
//! Gira sul kernel (`fw/rt`): il quadro si compone in un task per core ad alta priorità, che tra un
//! quadro e l'altro dormono fino al vsync; touch e log sono task loro. Con `probe` due task "carico"
//! usano tutta la CPU che avanza, e i 60 quadri/s non devono risentirne.

#![no_std]
#![no_main]

extern crate alloc;

#[cfg(feature = "probe")]
mod probe;

use core::{
    cell::Cell,
    sync::atomic::{AtomicU32, Ordering},
};
use critical_section::Mutex;
use esp_backtrace as _;
use esp_hal::{
    dma::Mem2MemEngine,
    main,
    system::{Cpu, CpuControl},
    time::Instant,
};
use log::info;
use rusty_bsp::{backlight::Backlight, diag, gt911::Gt911, i2c, panel, usb_log};
use rusty_demo::{Demo, SceneKind};
use rusty_gfx::{self as gfx, Lane, LaneMemory, Room};
use rusty_hal::{Display, TouchState};
use rusty_ppu::Scene;
use rusty_rt::{self as rt, Stack};
use static_cell::ConstStaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

/// Secondi per scena quando nessuno tocca lo schermo.
const SCENE_SECONDS: u32 = 10;
const BRIGHTNESS: u8 = 80;

static ROOM0: ConstStaticCell<Room> = ConstStaticCell::new(Room::new());
static ROOM1: ConstStaticCell<Room> = ConstStaticCell::new(Room::new());
static MEM0: ConstStaticCell<LaneMemory> = ConstStaticCell::new(LaneMemory::new());
static MEM1: ConstStaticCell<LaneMemory> = ConstStaticCell::new(LaneMemory::new());
static BOOT1: ConstStaticCell<esp_hal::system::Stack<4096>> = ConstStaticCell::new(esp_hal::system::Stack::new());
/// La PPU tiene sulla pila circa 10 KB di elenchi per fascia.
static WORKER: ConstStaticCell<Stack<{ 24 * 1024 }>> = ConstStaticCell::new(Stack::new());
static TOUCH: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());
static LOG: ConstStaticCell<Stack<3072>> = ConstStaticCell::new(Stack::new());

/// Priorità dei task: la grafica prima di tutto, il log per ultimo.
const PRIO_FRAME: u8 = 20;
const PRIO_TOUCH: u8 = 15;
const PRIO_LOG: u8 = 2;

/// Ultimo stato del touch, errori di lettura e massimo grezzo: li scrive il task "touch".
static FINGERS: Mutex<Cell<(TouchState, u32, (u16, u16))>> =
    Mutex::new(Cell::new((TouchState { points: [rusty_hal::TouchPoint { id: 0, x: 0, y: 0 }; rusty_hal::MAX_TOUCHES], count: 0 }, 0, (0, 0))));
/// Il chip produce dati a 100 Hz: leggerlo più spesso non serve.
const TOUCH_PERIOD_US: u64 = 10_000;

fn touch_task(mut touch: Gt911) {
    let mut errors = 0;
    let mut at = rt::now();
    loop {
        let state = rt::block_on(touch.read()).unwrap_or_else(|_| {
            errors += 1;
            TouchState::default()
        });
        critical_section::with(|cs| FINGERS.borrow(cs).set((state, errors, touch.raw_max)));
        at += TOUCH_PERIOD_US;
        rt::sleep_until(at);
    }
}

/// Una scena della PPU, e gli sprite che non ci sono stati.
struct Frame<'a> {
    scene: &'a Scene<'a>,
    dropped: AtomicU32,
}

impl gfx::Picture for Frame<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        let stats = rusty_ppu::render_band(self.scene, rows, width, y);
        if stats.sprites_dropped > 0 {
            self.dropped.fetch_add(stats.sprites_dropped, Ordering::Relaxed);
        }
    }
}

/// Compone la scena intera in `fb`. Restituisce gli sprite scartati.
fn render<E: Mem2MemEngine>(scene: &Scene, fb: &mut [u16], width: usize, lane: &mut Lane<E>, helper: Option<rt::Task>) -> u32 {
    let frame = Frame { scene, dropped: AtomicU32::new(0) };
    let bands = fb.len() / (width * gfx::BAND);
    gfx::compose(&frame, fb, width, 0..bands, lane, helper);
    frame.dropped.into_inner()
}

/// Accende le istruzioni vettoriali usate dalla PPU. Ogni core la chiama prima di comporre.
fn enable_vectors() {
    let rev = esp_hal::efuse::chip_revision();
    assert!(rev >= esp_hal::efuse::ChipRevision::from_combined(300), "la PPU vettoriale vuole un ESP32-P4 v3.0 o successivo");
    // SAFETY: revisione del chip appena verificata.
    unsafe { rusty_ppu::pie::enable() };
}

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
    let p = rusty_bsp::init();
    usb_log::init(p.USB_DEVICE, p.GPIO25, p.GPIO24);
    esp_alloc::heap_allocator!(size: 208 * 1024);
    info!("rusty-thing  |  ESP32-P4 a {} MHz  |  PPU sul pannello", esp_hal::clock::cpu_clock().as_mhz());

    enable_vectors();
    let mut light = Backlight::new(p.RMT, p.RMT_CH0, p.GPIO23);
    let (mut panel, _psram) = panel::init(p.MIPI_DSI, p.VDMA_CH0, p.PSRAM, p.GPIO0);
    let touch = match Gt911::new(i2c::bus(p.I2C0, p.GPIO7, p.GPIO8), p.GPIO21, p.GPIO22) {
        Ok(t) => Some(t),
        Err(e) => {
            info!("touch assente: {e:?}");
            None
        }
    };

    let mut lane0 = Lane::new(ROOM0.take(), MEM0.take(), p.DMA_AXI_CH0).expect("DMA del core 0");
    let lane1 = Lane::new(ROOM1.take(), MEM1.take(), p.DMA_AXI_CH1).expect("DMA del core 1");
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
    rt::start(PRIO_FRAME);
    let mut cpu = CpuControl::new(p.CPU_CTRL);
    let _core1 = cpu.start_app_core(BOOT1.take(), || rt::run_second_core()).expect("secondo core già avviato");
    rt::spawn("log", PRIO_LOG, Cpu::ProCpu, LOG.take(), || rt::block_on(usb_log::pump()));
    let helper = Some(rt::spawn("ppu", PRIO_FRAME, Cpu::AppCpu, WORKER.take(), move || {
        enable_vectors();
        gfx::worker(lane1, |_| false)
    }));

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
            render(&d.scene(), panel.back_buffer(), w, &mut lane0, None);
        });
        let two = bench(&mut demo, kind, 10, |d| {
            render(&d.scene(), panel.back_buffer(), w, &mut lane0, helper);
        });
        // Ciò che il DMA ha scritto deve essere identico a ciò che scrive la CPU.
        demo.update(kind, 7, None);
        let scene = demo.scene();
        render(&scene, panel.back_buffer(), w, &mut lane0, helper);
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
            render(&scene, panel.back_buffer(), w, &mut lane0, helper);
        }
        info!("carico massimo, 8 layer pieni + 200 sprite: {} us a quadro", t.elapsed().as_micros() / 10);
    }

    if let Some(touch) = touch {
        rt::spawn("touch", PRIO_TOUCH, Cpu::ProCpu, TOUCH.take(), || touch_task(touch));
    }
    #[cfg(feature = "probe")]
    {
        static LOAD: [ConstStaticCell<Stack<2048>>; 2] = [const { ConstStaticCell::new(Stack::new()) }; 2];
        for (i, core) in [Cpu::ProCpu, Cpu::AppCpu].into_iter().enumerate() {
            rt::spawn(["carico 0", "carico 1"][i], 0, core, LOAD[i].take(), move || loop {
                probe::busy(1_000);
            });
        }
    }

    let mut kind = SceneKind::Parallax;
    let mut frame = 0u32;
    let (mut frames, mut ppu_us, mut ppu_max, mut dropped) = (0u32, 0u64, 0u64, 0u32);
    let (mut seconds, mut idle) = (0u32, 0u32);
    let mut touched = false;
    let mut t0 = Instant::now();
    let mut cost = [0u64; 3];
    let mut last = Instant::now();
    // Consumo di ogni task alla misura precedente.
    let mut used = [0; rt::MAX_TASKS + 2];
    let mut measured = rt::now();
    let mut start = used.iter_mut();
    rt::usage(|u| {
        if let Some(b) = start.next() {
            *b = u.micros;
        }
    });
    let (mut shortest, mut longest) = (u64::MAX, 0);
    loop {
        let (state, errors, raw_max) = critical_section::with(|cs| FINGERS.borrow(cs).get());
        touched |= state.count > 0;
        let t = Instant::now();
        demo.update(kind, frame, state.primary());
        cost[1] += t.elapsed().as_micros();
        let t = Instant::now();
        dropped += render(&demo.scene(), panel.back_buffer(), w, &mut lane0, helper);
        let us = t.elapsed().as_micros();
        ppu_us += us;
        ppu_max = ppu_max.max(us);
        let t = Instant::now();
        // Fino al quadro successivo il core è libero per gli altri.
        if rt::block_on_until(panel.shown(), rt::now() + 100_000).is_none() || panel.present().is_err() {
            info!("ATTENZIONE: il DMA del display non avanza");
        }
        cost[2] += t.elapsed().as_micros();
        // Di quanto il quadro si scosta dal passo regolare.
        let shown = Instant::now();
        let step = (shown - last).as_micros();
        last = shown;
        (shortest, longest) = (shortest.min(step), longest.max(step));
        // La luce sale in circa un secondo, dopo che il primo frame vero è a schermo.
        light.set(BRIGHTNESS.min((frame / 2).min(100) as u8 * 3));
        frame = frame.wrapping_add(1);
        frames += 1;

        if t0.elapsed().as_millis() >= 1000 {
            t0 = Instant::now();
            seconds += 1;
            info!(
                "{}: {frames} quadri/s, PPU media {} us, massimo {ppu_max} us, passo {shortest}-{longest} us, sprite scartati {dropped}, errori touch {errors}",
                kind.name(),
                ppu_us / frames as u64
            );
            let per_frame = cost.map(|c| c / frames as u64);
            info!("  fuori dalla PPU: scena {} us, riposo fino al vsync {} us", per_frame[1], per_frame[2]);
            cost = [0; 3];
            if let Some(p) = state.primary() {
                info!("dita {}, primo a ({}, {}); massimo grezzo finora {raw_max:?}", state.count, p.x, p.y);
            }
            (frames, ppu_us, ppu_max, dropped) = (0, 0, 0, 0);
            (shortest, longest) = (u64::MAX, 0);
            if seconds % 10 == 1 {
                diag::log_status("video");
                let elapsed = rt::now() - core::mem::replace(&mut measured, rt::now());
                let mut before = used.iter_mut();
                rt::usage(|u| {
                    let spent = u.micros - before.next().map_or(0, |b| core::mem::replace(b, u.micros));
                    let free = u.stack_free.map_or(-1, |b| b as i32);
                    info!("  {:>9} core {}: {:>5}/1000 della CPU, {} cambi, pila libera {free}", u.name, u.core, spent * 1000 / elapsed, u.switches);
                });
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
