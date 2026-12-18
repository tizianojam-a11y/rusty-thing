# esp32p4-isp

`no_std` driver for the **image signal processor (ISP)** of the Espressif **ESP32-P4**. The ISP turns the RAW Bayer frames of a MIPI-CSI camera sensor into colour, in hardware, while they arrive. No CPU time per pixel.

The crate configures the ISP and reads its statistics. It does not capture frames: the MIPI-CSI host, D-PHY, CSI bridge and DMA into memory are another driver's job. For esp-hal that work is in progress ([esp-hal#6911](https://github.com/esp-rs/esp-hal/pull/6911) and the follow-ups of [#6739](https://github.com/esp-rs/esp-hal/pull/6739)), with the ISP in bypass.

## What it does

The ISP's stages, in hardware order:

| Stage | API |
| --- | --- |
| Black level, re-stretched so white stays white | `Isp::prepare(black, ..)` |
| White-balance gains per channel | `Isp::set_colors(gains, ..)` |
| Demosaic (BGGR, GBRG, GRBG, RGGB) | `Config::bayer` |
| 3×3 signed colour matrix | `Isp::set_colors(.., matrix)` |
| 16-point gamma curve, checked at compile time | `Curve::new`, `Isp::prepare` |
| Contrast and saturation | `Isp::set_strength` |
| Output RGB565 | fixed |

The ISP also measures every frame, for your own auto-exposure and auto-white-balance loop (`Isp::measure`, `Isp::stats`):
- mean brightness of 5×5 windows;
- count and colour sums of the pixels that fall inside a "could be grey" box (`GreyBox`).

Settings are latched together at the start of the next frame, so a frame never mixes old and new gains. `Isp::frame().await` waits for the end of a frame. Call `esp32p4_isp::on_interrupt()` from your `ISP` interrupt handler.

```rust
use esp32p4_isp::{Bayer, Config, Curve, GreyBox, Isp};

const GAMMA: Curve = Curve::LINEAR;
const GREY: GreyBox = GreyBox { luminance: (60, 700), red: (150, 280), blue: (50, 200) };

// The CSI host must already be clocked: the ISP registers run on its clock.
let mut isp = Isp::new(unsafe { esp32p4::ISP::steal() }, Config { width: 1288, height: 728, bayer: Bayer::Gbrg });
isp.prepare(16, &GAMMA, &GREY);
isp.set_colors([400, 256, 380], &[[256, 0, 0], [0, 256, 0], [0, 0, 256]]);
isp.enable(true);
loop {
    isp.measure();
    isp.frame().await;
    let stats = isp.stats(); // feed your AE/AWB, then set_colors / sensor exposure
}
```

## Tested on

The test board is a Guition JC1060P470C: an ESP32-P4 chip rev 3.2, with an OV02C10 sensor on one MIPI lane, RAW10 1288×728. [Rusty-thing](https://github.com/tizianojam-a11y/rusty-thing) uses this crate for its camera preview, photos and video, with:
- 11 tuned light sources for the white balance;
- exposure, gain and white balance run on the ISP statistics.

## Limits

- Input RAW10 from MIPI-CSI only; output RGB565 only. RAW8/RAW12 and YUV output exist in the hardware but are not wired up or tested.
- No sharpening, denoise (BF), lens shading or DVP input yet.
- It takes the PAC's `ISP` because esp-hal has no ISP peripheral type yet.

## Sources

The register usage follows ESP-IDF, master branch, read on 2026-12-15:
- `components/esp_hal_cam/esp32p4/include/hal/isp_ll.h`;
- `isp_hal.c`;
- `esp_driver_isp/src/isp_core.c`.

Field widths come from the `esp32p4` PAC 0.5. The end-of-frame interrupt bit was measured on the board.

## AI disclosure

A significant part of this code was written with the help of an AI (Claude Code). It was reviewed and tested on hardware by the author.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
