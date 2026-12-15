//! rusty-turn: quanto costa ruotare il quadro, per il modo verticale (`docs/impostazioni.md`, S4).
//!
//! Il pannello legge il framebuffer sempre per righe orizzontali: in verticale il disegno va ruotato
//! di 90 gradi prima. Si confrontano la CPU e la PPA, il blocco del P4 che ruota immagini. Il pannello
//! è acceso e legge la PSRAM come nell'uso vero. Non scrive nulla fuori dal framebuffer.

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use esp_backtrace as _;
use esp_hal::{
    delay::Delay,
    main,
    ppa::srm::{Config, Input, Offset, Output, PixelFormat, Rotation, Size, Srm},
    time::Instant,
};
use rusty_hal::Display;
use rusty_bsp::{backlight::Backlight, panel, usb_log};

esp_bootloader_esp_idf::esp_app_desc!();

/// Lo schermo tenuto in verticale.
const W: usize = 600;
const H: usize = 1024;
/// Righe di una fascia verticale: 64 byte di ogni riga del pannello, una riga di cache L2.
const TALL: usize = 32;
const TURNS: u64 = 20;

/// RAM interna per una fascia, allineata alla cache.
#[repr(C, align(128))]
struct Tile(UnsafeCell<[u16; W * TALL]>);
// SAFETY: la usa solo `main`, su un core, e una volta sola.
unsafe impl Sync for Tile {}
static TILE: Tile = Tile(UnsafeCell::new([0; W * TALL]));

fn bytes(px: &[u16]) -> &[u8] {
    // SAFETY: ogni `u16` è fatto di due byte validi, e il prestito resta lo stesso.
    unsafe { core::slice::from_raw_parts(px.as_ptr().cast(), px.len() * 2) }
}

fn bytes_mut(px: &mut [u16]) -> &mut [u8] {
    // SAFETY: come sopra, e qualunque coppia di byte è un `u16` valido.
    unsafe { core::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 2) }
}

/// Un colore diverso quasi ovunque, per accorgersi di un pixel fuori posto.
fn sample(x: usize, y: usize) -> u16 {
    (x * 7 + y * 131) as u16
}

fn time(what: &str, mut f: impl FnMut()) {
    let t = Instant::now();
    for _ in 0..TURNS {
        f();
    }
    log::info!("{what}: {} us", t.elapsed().as_micros() / TURNS);
}

#[main]
fn main() -> ! {
    let p = rusty_bsp::init();
    usb_log::init(p.USB_DEVICE, p.GPIO25, p.GPIO24);
    let mut light = Backlight::new(p.RMT, p.RMT_CH0, p.GPIO23);
    let (mut panel, psram) = panel::init(p.MIPI_DSI, p.VDMA_CH0, p.PSRAM, p.GPIO0);
    let mut srm = Srm::new(p.PPA, p.DMA2D_TX_CH0, p.DMA2D_RX_CH0);
    // SAFETY: unico riferimento, `main` gira una volta sola.
    let tile = unsafe { &mut *TILE.0.get() };
    let skip = psram.as_ptr().align_offset(128);
    let (whole, _) = psram[skip..].split_at_mut(W * H * 2);
    // SAFETY: allineato a 128 byte qui sopra, lungo esattamente W × H pixel, e prestito esclusivo.
    let whole = unsafe { core::slice::from_raw_parts_mut(whole.as_mut_ptr().cast::<u16>(), W * H) };
    for (i, px) in whole.iter_mut().enumerate() {
        *px = sample(i % W, i / W);
    }
    let turned = Config::default().with_rotation(Rotation::Degrees90);
    let run = |srm: &mut Srm<'_, _>, src: &[u16], rows: usize, fb: &mut [u16], x: usize| {
        let data = bytes_mut(fb);
        srm.run(
            Input { data: bytes(src), size: Size { width: W, height: rows }, format: PixelFormat::Rgb565 },
            Output { data, size: Size { width: H, height: W }, format: PixelFormat::Rgb565, offset: Offset { x, y: 0 } },
            turned,
        )
    };
    loop {
        Delay::new().delay_millis(3_000);
        let fb = panel.back_buffer();
        fb.fill(0);
        log::info!("esito: {:?}", run(&mut srm, whole, H, fb, 0));
        // In senso antiorario: la colonna x finisce sulla riga 599 - x, la riga y sulla colonna y.
        let wrong = (0..W * H).filter(|i| fb[(W - 1 - i % W) * H + i / W] != sample(i % W, i / W)).count();
        log::info!("pixel fuori posto: {wrong} su {}", W * H);
        time("PPA, quadro intero da PSRAM", || run(&mut srm, whole, H, fb, 0).expect("PPA"));
        for rows in [8, 16, 32, 64, 128, 256] {
            time(match rows {
                8 => "PPA, 8 righe da PSRAM",
                16 => "PPA, 16 righe da PSRAM",
                32 => "PPA, 32 righe da PSRAM",
                64 => "PPA, 64 righe da PSRAM",
                128 => "PPA, 128 righe da PSRAM",
                _ => "PPA, 256 righe da PSRAM",
            }, || run(&mut srm, &whole[..rows * W], rows, fb, 0).expect("PPA"));
        }
        time("PPA, 32 righe da RAM interna", || run(&mut srm, tile, TALL, fb, 64).expect("PPA"));
        time("PPA, quadro intero a fasce da RAM interna", || {
            for i in 0..H / TALL {
                run(&mut srm, tile, TALL, fb, i * TALL).expect("PPA");
            }
        });
        time("CPU, 32 righe da RAM interna a PSRAM", || {
            for (row, line) in fb.chunks_exact_mut(H).enumerate() {
                let x = W - 1 - row;
                for (y, px) in line[..TALL].iter_mut().enumerate() {
                    *px = tile[y * W + x];
                }
            }
        });
        let _ = run(&mut srm, whole, H, fb, 0);
        let _ = panel.present();
        light.set(30);
    }
}
