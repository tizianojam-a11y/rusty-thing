# rusty-ppu

A console-style software PPU (picture processing unit) in Rust: 8x8 tile layers with scrolling,
affine "Mode 7" layers, sprites with priority and flips, and one RGB565 palette.
`no_std`, no allocation, no dependencies.

> **ESP32-P4 users:** the optional SIMD path (feature `esp32p4`) needs chip revision **3.0 or
> later**. Earlier revisions (such as 1.3, still found on many boards) encode the PIE
> instructions differently. Without the feature the crate is portable scalar Rust and runs on any
> target, including your PC.

The crate does not depend on esp-hal or any HAL: it only writes pixels into slices you give it.
It is the graphics engine of [Rusty-thing](https://github.com/tizianojam-a11y/rusty-thing), a
bare-metal Rust OS for an ESP32-P4 tablet, where it runs its games and demo scenes.

## What it does

- **Tile layers**: up to 8, each a tilemap of 8x8 tiles with 8 bits per pixel (palette index),
  scrolling with wrap-around, per-tile flip X/Y and priority, and a range of screen rows where
  the layer is drawn.
- **Affine layers (Mode 7)**: any layer can take one affine transform per screen row: rotation,
  zoom, or a floor in perspective (`AffineLine::floor`). Nearest-neighbour sampling, repeating
  or clipped map.
- **Sprites**: 8x8 or 16x16, flip X/Y, priority above the layers' priority tiles, up to 512 per
  frame and 64 per row, like the OAM of a 16-bit console.
- **Palette**: 256 RGB565 colours; index 0 is transparent.
- **Rendering in row bands**: `render_band` composes any group of consecutive rows and touches
  no other state. A 1024-pixel band of 8 rows is 16 KB, so it fits in fast internal RAM while
  the frame lives in slower memory, and two cores can compose different bands at the same time.
- **No allocation**: the application owns tiles, maps and sprites (the OAM) and the PPU only
  reads them. The optional fast-path tables (`DirectTiles`, `PlaneTiles`) are also filled into
  buffers you provide.

Drawing order for every row: backdrop, layer tiles without priority (from the last layer to
`layers[0]`), sprites without priority, layer tiles with priority, sprites with priority.
Among sprites, the first in the slice is in front.

## Example

```rust
use rusty_ppu::{Layer, MAX_LAYERS, MapEntry, Scene, Sprite, TILE_BYTES, Tileset, render, rgb};

// Palette: index 0 is transparent, 1 and 2 are colours.
let mut palette = [0; 256];
palette[1] = rgb(40, 60, 120);
palette[2] = rgb(255, 200, 0);

// Two 8x8 tiles, one palette index per pixel: tile 0 is empty, tile 1 is solid colour 1.
let mut pixels = [0u8; 2 * TILE_BYTES];
pixels[TILE_BYTES..].fill(1);

// A 4x4 checkerboard tilemap, scrolled by 3 pixels. It wraps around.
let map: [MapEntry; 16] = core::array::from_fn(|i| MapEntry::new(((i + i / 4) % 2) as u16));
let mut layer = Layer::new(Tileset::new(&pixels), &map, 4, 4);
layer.scroll_x = 3;
let mut layers = [None; MAX_LAYERS];
layers[0] = Some(layer);

// One 8x8 sprite, tile 0 of its own tileset, solid colour 2.
let sprite_pixels = [2u8; TILE_BYTES];
let sprites = [Sprite { x: 10, y: 4, tile: 0, size: 0, flags: Sprite::VISIBLE }];

let scene = Scene {
    palette: &palette,
    backdrop: rgb(0, 0, 0),
    layers,
    sprites: &sprites,
    sprite_tiles: Tileset::new(&sprite_pixels),
};
let mut fb = [0u16; 32 * 24]; // RGB565, 32x24 pixels
let stats = render(&scene, &mut fb, 32, 24);
assert_eq!(stats.sprites_drawn, 1);
assert_eq!(fb[4 * 32 + 10], rgb(255, 200, 0));
```

Rendering a frame in bands, as Rusty-thing does on the board:

```rust
use rusty_ppu::{Scene, render_band};

const W: usize = 1024;
const H: usize = 600;
const ROWS: usize = 8;

/// One band of rows. The 16-byte alignment lets the fast paths run.
#[repr(C, align(16))]
struct Band([u16; W * ROWS]);

fn frame(scene: &Scene, band: &mut Band, mut send: impl FnMut(usize, &[u16])) {
    for y in (0..H).step_by(ROWS) {
        render_band(scene, &mut band.0, W, y);
        send(y, &band.0); // for example, start a DMA copy to row `y` of the framebuffer
    }
}
```

A complete scene that runs on the PC, three parallax layers and 48 sprites made in code, composed
by two threads in bands and written to a PPM image:

```text
cargo run -p rusty-ppu --example parallax --features std -- parallax.ppm
```

## Fast paths

Converting the tiles once turns the per-pixel palette lookup into plain copies of 8 pixels:

- `DirectTiles::convert` stores tiles already in RGB565 (128 bytes per tile instead of 64). Tile
  layers and sprites use them when the row is 16-byte aligned, its width is a multiple of 8 and at
  most `MAX_ROW` (1024) pixels. In converted tiles pure magenta `0xF81F` means transparent; a
  palette colour equal to it is drawn as `0xF81E`. After changing the palette, convert again.
- `PlaneTiles::convert` turns the map and tiles of a repeating affine layer into `u32` tables
  (a 128x128 map takes 64 KB), so the cost per pixel no longer depends on the transform.

Without conversion, or when a condition is not met, the same scene is drawn by the general path
with the same result. A scalar reference implementation is kept in the crate: the tests compare it
with the fast paths on 4000 random scenes (`cargo test -p rusty-ppu`), and the `selftest` feature
runs the same comparison on the target (`selftest::run`).

## ESP32-P4 SIMD (feature `esp32p4`)

With the `esp32p4` feature, on a RISC-V target, the inner loops use the P4's PIE vector extension
(128-bit registers, 8 pixels per instruction) and its hardware loops. Every core that renders must
first turn the vector unit on, once:

```rust,ignore
// With esp-hal 1.3.0. The PIE encodings are those of chip revision 3.0 and later.
assert!(esp_hal::efuse::chip_revision() >= esp_hal::efuse::ChipRevision::from_combined(300));
// SAFETY: chip revision checked above.
unsafe { rusty_ppu::pie::enable() };
```

Things to know:

- The registers q0-q7 are not saved by interrupts. Do not render from an interrupt handler; a
  preemptive scheduler that switches tasks in the middle of a frame must save q0-q7, SAR,
  SAR_BYTES and the hardware loop registers.
- The instruction encodings are emitted as raw words, because LLVM's upstream assembler does not
  know the PIE instructions. They are xespv 2.2 encodings, checked by unit tests against
  Espressif's LLVM test files.
- `pie::enable` writes `CSR_PIE_STATE_REG` (0x7F2) and `CSR_HWLP_STATE_REG` (0x7F1), as ESP-IDF
  does.

## Performance

Measured in Rusty-thing on 2026-12-15, ESP32-P4 chip revision 3.2 at 400 MHz, esp-hal 1.3.0,
release build of `fw/demo`, 1024x600 RGB565 frame. Bands of 8 rows are composed in internal RAM
and copied to the framebuffer in PSRAM by AXI-GDMA while the next band is composed; the panel is
on at 60 Hz. The time is the wall-clock time to compose a whole frame (esp-hal `Instant`),
copies included, averaged over several frames.

| Scene | PIE, 2 cores | PIE, 1 core | Scalar, 2 cores |
| --- | --- | --- | --- |
| 3 tile layers + 200 sprites 16x16 (parallax) | **5.0 ms** | 9.3 ms | 14.6 ms |
| Sky layer + Mode 7 floor on 378 rows + 9 sprites | **5.4-5.6 ms** | 10.2 ms | 14.8-15.6 ms |
| 8 full-screen layers + 200 sprites | **10.7-10.8 ms** | | |

The scalar column was measured on the same day, before the PIE loops were added.

Re-checked on 2026-12-18 with this exact source, on the same board: the system was loaded into RAM
from microSD (no flash writes), with Wi-Fi off and low backlight. The scene app composes 600 frames
per run, through the system's band compositor on both cores:

| Scene | Runs | Mean per run | Worst frame | Frame pace |
| --- | --- | --- | --- | --- |
| Parallax: 3 layers + 200 sprites | 15 | 4.95 ms (4,951-4,956 µs) | 5.06 ms | 60 fps |
| Mode 7 floor + sprites | 14 | 5.50-5.55 ms | 5.74 ms | 60 fps |

The Mode 7 floor costs about 6.2 cycles per pixel on one core, background included, the same
from a still view to the horizon. On the board, 1000 random scenes rendered with the PIE loops
were identical to the scalar reference.

On a PC (Intel i5-12400F, one thread, scalar code, release) the parallax and Mode 7 scenes take
about 0.72 and 0.71 ms per frame, averaged over 120 frames.

## Limits

- `MAX_LAYERS` = 8 layers; `layers[0]` is in front.
- `MAX_SPRITES` = 512 sprites per frame (the rest are ignored) and `SPRITES_PER_LINE` = 64 per
  row: the extra ones are not drawn on that row and are counted in `FrameStats::sprites_dropped`.
- Sprites are 8x8 (one tile) or 16x16 (four consecutive tiles: top-left, top-right,
  bottom-left, bottom-right).
- Tiles are 8x8 with one byte per pixel (palette index, 0 = transparent), 64 bytes each.
  A map entry (`MapEntry`) holds a 12-bit tile index (4096 tiles), priority (bit 12), flip X
  (bit 14) and flip Y (bit 15). Tile indices beyond the tileset wrap around.
- `MAX_ROW` = 1024 pixels: wider rows are drawn correctly but without the fast paths.
- Affine coordinates are 16.16 fixed point, valid within ±32767 map pixels; beyond that they
  wrap. `PlaneTiles` needs map sides that are powers of two, at most 65,536 entries and at most
  1023 tiles; otherwise the affine layer uses the general path.
- About 10 KB of stack per call on a 32-bit target (tile pointers for up to 8 layers and the list
  of active sprites), about twice that on a 64-bit target.
- One global palette of 256 colours; no blending, no per-layer palettes, no mosaic or windows.

## Sources

- PIE and hardware-loop encodings: `llvm/test/MC/RISCV/xespv2p2-valid.s`,
  `RISCVInstrInfoESPV.td`, `RISCVInstrInfoESPLOOP.td` and `esp32p4-hwlp-valid.s` in the
  `release/esp_22.x` branch of [espressif/llvm-project](https://github.com/espressif/llvm-project).
- CSR numbers to enable PIE and the hardware loops: ESP-IDF
  `components/riscv/include/riscv/csr_pie.h`, `csr_hwlp.h` and `rv_utils.h`.
- Read for how the instructions are used, not copied: [esp-dl](https://github.com/espressif/esp-dl)
  (MIT), [bitbank2/AnimatedGIF](https://github.com/bitbank2/AnimatedGIF) (Apache-2.0),
  [giltal/ESP32_P4_3D_Engine](https://github.com/giltal/ESP32_P4_3D_Engine) (MIT).

## AI assistance

A significant part of this code was written with the help of an AI (Claude Code).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
this crate by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.
