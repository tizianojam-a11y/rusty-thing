# ov02c10

`no_std` async driver for the **OmniVision OV02C10**, a 2-megapixel image sensor with a MIPI-CSI output. It talks to the sensor over I2C through [`embedded-hal-async`](https://crates.io/crates/embedded-hal-async), so it works with any HAL that implements it. No allocation, no other dependencies.

The driver handles the sensor's registers:
- it checks the chip id and resets the sensor;
- it loads the mode;
- it starts and stops the frames;
- it sets exposure and gains.

Receiving the frames over MIPI-CSI is the job of your microcontroller's camera interface. On the ESP32-P4 that is the CSI bridge plus the ISP.

## What you get

- **One mode: 1288×728 RAW10 at 30 fps.** It uses one MIPI data lane and a 24 MHz input clock, with GBRG Bayer order on the test board. The register table is Espressif's `ov02c10_input_24M_MIPI_1lane_raw10_1288x728_30fps` from [`esp_cam_sensor`](https://components.espressif.com/components/espressif/esp_cam_sensor) (Apache-2.0). It is identical register for register, checked by script.
- **Exposure in lines.** It goes from 4 to 1156 lines at 30 fps, and up to 2320 lines, about 15 fps, where the driver lengthens the frame. The frame is lengthened *before* a longer exposure and shortened *after* a shorter one, so the exposure always fits.
- **Gains.** Analog gain goes from 1× to 15.5× in sixteenths, digital gain from 1× to almost 16× in 1/1024.
- **A shared bus works.** The driver never owns the I2C bus: every method borrows it. So the sensor can sit on the same bus as a touch controller behind a mutex. If you need to keep each bus lock short, write the table yourself one register at a time with `MODE` and `write_register`.

```rust
use ov02c10::Ov02c10;

// `i2c` implements embedded_hal_async::i2c::I2c, `delay` embedded_hal_async::delay::DelayNs.
let mut sensor = Ov02c10::new();
sensor.start(&mut i2c, &mut delay).await?;      // chip id, reset, 10 ms, mode table
sensor.stream(&mut i2c, true).await?;           // frames start on MIPI-CSI
sensor.set_exposure(&mut i2c, 600).await?;      // lines; takes effect on the next frame
sensor.set_analog_gain(&mut i2c, 2 * ov02c10::ANALOG_GAIN_1X).await?;
```

The sensor needs its 24 MHz clock, its supplies, and its reset/power-down pins released before `start`. How you do that depends on your board.

## Tested on

The test board is a Guition JC1060P470C: an ESP32-P4 rev 3.2, with the OV02C10 on I2C address 0x36 and MIPI-CSI on one lane. Rusty-thing, a bare-metal Rust OS, uses this crate for its camera, in
- live preview;
- photos and video;
- automatic exposure and white balance through the P4's ISP.

Before this crate existed, the same table and register writes ran inside Rusty-thing: about 16.5 fps were measured in dim light, where the auto-exposure lengthens the frame. A 30 fps measurement in good light is still to be done before the first release.

The crate has host tests, with a fake I2C bus, for:
- the start-up sequence;
- the refusal of a wrong chip;
- the ordering of frame length and exposure;
- clamping.

## Limits

- Only the 1-lane 1288×728 mode. Espressif's component also has 2-lane and full-resolution modes; pull requests are welcome.
- No group-hold writes. Exposure and gain take effect from the next frame and are written separately, so for one frame only one of them may have changed.
- No mirror/flip, test pattern or temperature reading yet.

## Sources

- **Register table:** Espressif `esp_cam_sensor`, file `sensors/ov02c10/private_include/ov02c10_settings.h`, © 2024 Espressif Systems, Apache-2.0. It is reproduced in `src/table.rs`, with its notice.
- **Register addresses:** for exposure (0x3501), analog gain (0x3508), digital gain (0x350A–0x350C), frame length (0x380E), stream (0x0100), reset (0x0103) and chip id (0x300A). They come from the same component and were checked on the board.

## AI disclosure

A significant part of this code was written with the help of an AI (Claude Code). It was reviewed and tested on hardware by the author.

## License

Licensed under the [Apache License, Version 2.0](LICENSE-APACHE), because the register table comes from Apache-2.0 code. See [NOTICE](NOTICE).
