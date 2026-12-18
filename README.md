# Rusty-thing — a bare-metal Rust tablet OS for the ESP32-P4

**Rusty-thing** is a complete operating system for a 7" ESP32-P4 touch tablet, written from scratch in **Rust, `no_std`, with no ESP-IDF and no FreeRTOS**. It has its own dual-core kernel and a hardware-accelerated graphics pipeline. Apps run isolated in user mode. It ships an office suite, a camera app, and games running at 60 fps on a microcontroller.

Target board: **Guition JC1060P470C** (ESP32-P4 + ESP32-C6, 1024×600 MIPI-DSI display, GT911 touch, OV02C10 camera, 32 MB PSRAM).

> 🇮🇹 Il progetto nasce in italiano: codice, commenti e documentazione tecnica sono in italiano. Leggi il [README in italiano](README.it.md).

![Rusty-thing home screen: worlds on the left orbit, apps on the right](docs/img/home.png)

## Why it is interesting

- **Pure Rust, bare metal, on the ESP32-P4.** The kernel, drivers and UI are all in Rust. It uses [esp-hal](https://github.com/esp-rs/esp-hal) with a few documented fixes, and no C SDK. It runs on the RISC-V dual-core at 400 MHz.
- **A real kernel.** It has its own async executor with priorities on two cores, a preemptive scheduler, timers and channels.
  - Context switch in **1.55 µs**.
  - Interrupt latency of about 110 ns on average.
  - All values are measured on the board; see [the benchmarks](docs/bench/bench.md).
- **Apps are isolated.** Every app is a separate RISC-V program loaded from a folder. It runs in user mode behind the RISC-V PMP, with its own memory quota and stack. It talks to the system through a small, versioned ABI ([`rusty-abi`](crates/rusty-abi), [`rusty-sdk`](crates/rusty-sdk)). A crashing app dies alone.
- **A console-style PPU.** [`rusty-ppu`](crates/rusty-ppu) is a software PPU with tile layers, affine "Mode 7" layers, sprites and palettes.
  - It is vectorized with the ESP32-P4 **PIE SIMD** extension.
  - It renders 3 parallax layers plus 200 sprites in **5 ms per frame**, rendering in bands on both cores, and keeps **60 fps** even with 8 full-screen layers.
- **Hardware engines driven from Rust:**
  - the JPEG codec: a 12 MP photo decodes in 107 ms;
  - PPA scaling and rotation, 2D-DMA, and the MIPI-CSI camera with ISP;
  - Wi-Fi and Bluetooth LE through the ESP32-C6 over SDIO (ESP-Hosted).
  - Wi-Fi throughput is **33.6 Mbit/s TCP**.
- **Its own file system, formats and network stack on top of pure-Rust crypto.**
  - [`rusty-tls`](crates/rusty-tls): TLS 1.2/1.3 for apps, built on rustls and RustCrypto, verified against the Mozilla roots.
  - [`rusty-fs`](crates/rusty-fs): FAT32 and exFAT, read and write.
  - [`rusty-pdf`](crates/rusty-pdf): PDF rendering.
  - [`rusty-word`](crates/rusty-word) and [`rusty-calc`](crates/rusty-calc): DOCX and XLSX, with a formula engine.
  - [`rusty-zip`](crates/rusty-zip), and [`rusty-type`](crates/rusty-type) for anti-aliased text with the Inter typeface.
  - [`rusty-web`](crates/rusty-web): the apps' HTTP/1.1 client (redirects, chunked, gzip, ETag), and [`rusty-feed`](crates/rusty-feed): RSS 2.0, Atom and RSS 1.0, YouTube channel fields included; [`rusty-tube`](crates/rusty-tube): YouTube search and channels without an account.
- **Runs on your PC.** The same apps and UI run in a desktop simulator (`sim/`). It is used by more than 20 automated UI tests that tap the screen with a scripted finger and save screenshots.

## Apps

| World | Apps |
| --- | --- |
| **Office** | **Rusty-M4il** (IMAP/SMTP over TLS; Gmail with app passwords, Outlook/Hotmail via the OAuth2 device flow) · **Rusty-PDF** · **Rusty-W0rd** (DOCX) · **Rusty-Xc3l** (XLSX with formulas) · **Rusty-Pr3z** (slides) |
| **Photos** | **Foto**: camera with live preview, self-timer, gallery, pinch-zoom viewer · **Video**: MJPEG recording to microSD, player with seek bar |
| **Games** | **Rusty-troopers** (arcade shooter) · **Rustis** (falling blocks) · **Rusty-Cat** (hand-drawn cartoon runner with parallax) |
| **SD** | **Files**: browse, copy, move, rename and delete on microSD (FAT32/exFAT) |
| **Settings** | Wi-Fi, Bluetooth LE gamepads, screen, language (IT/EN), camera tuning, storage, system |

The home screen is a "two orbits" launcher: worlds on the left thumb, apps on the right thumb.

| | |
| --- | --- |
| ![Rusty-Cat](docs/img/rusty-cat.png) | ![Rustis](docs/img/rustis.png) |
| ![Photo gallery](docs/img/foto-gallery.png) | ![Video player](docs/img/video-player.png) |
| ![Rusty-troopers](docs/img/troopers.png) | ![Rusty-Cat crash](docs/img/rusty-cat-crash.png) |
| ![Rusty-Xc3l spreadsheet](docs/img/xcel.png) | ![Rusty-W0rd document](docs/img/word.png) |

*Screenshots come from the desktop simulator, which runs the same code as the tablet.*

## Hardware

| Part | Chip | Status |
| --- | --- | --- |
| SoC | ESP32-P4 v3.2, dual-core RISC-V 400 MHz, 32 MB PSRAM | ✅ |
| Display | 7" 1024×600, JD9165, MIPI-DSI 2 lanes | ✅ 60 fps |
| Touch | GT911, I²C | ✅ |
| Radio | ESP32-C6 over SDIO, ESP-Hosted firmware | ✅ Wi-Fi, BLE |
| Camera | OV02C10 2 MP, MIPI-CSI | ✅ preview, photos, video |
| microSD | SDMMC 4-bit | ✅ read/write, boot from SD |
| Audio | ES8311 codec | 🔶 codec answers; no speaker fitted on the test board |
| Ethernet | IP101 | ⬜ |

The full inventory is in [docs/hardware.md](docs/hardware.md).

## Quick start

### 1. Try it on your PC (no hardware needed)

```sh
rustup toolchain install stable
cargo run --release -p rusty-sim -- --ui      # home screen and settings, mouse = finger
cargo run --release -p rusty-sim               # PPU demo scenes: [1] parallax, [2] Mode 7
cargo test                                     # host tests for every crate
cd sim && cargo test --release --test rustis   # an app driven by a scripted finger; screenshots in target/sim
```

### 2. Run it on the board

```sh
rustup target add riscv32imafc-unknown-none-elf
cargo install espflash
cd fw/system
cargo run --release          # builds every app, links the system, flashes and opens the log
```

The development board used for this project has a damaged flash chip. For that reason the project can also boot the whole system from the **microSD card** or straight **over USB into RAM**; see [docs/avvio-sd.md](docs/avvio-sd.md) and [docs/avvio-usb.md](docs/avvio-usb.md). These paths work on healthy boards too.

### 3. Write an app

An app is a folder with a manifest (`app.toml`), a 64×64 icon and a RISC-V binary built with [`rusty-sdk`](crates/rusty-sdk):

```rust
#![no_std]
#![no_main]
rusty_sdk::app!(main);

fn main(app: rusty_sdk::App) {
    // draw with the PPU or straight into the framebuffer, read touch and gamepad,
    // open files, sockets, the camera... everything goes through the ABI.
}
```

Look at [`apps/src`](apps/src) for complete examples, from the games to the PDF reader. Apps are copied to `App/` on the microSD and appear on the home screen.

## Reusable crates

Parts of Rusty-thing are published as standalone crates that work in any project, with or without esp-hal:

| Crate | What it does | Status |
| --- | --- | --- |
| [`rusty-ppu`](https://crates.io/crates/rusty-ppu) | Console-style software PPU: tile layers, Mode 7, sprites, RGB565; optional ESP32-P4 PIE SIMD | ✅ [0.1.0](https://crates.io/crates/rusty-ppu) |
| ESP32-P4 JPEG banded decoding | Decode big photos in bands: a 12 MP photo takes two bands of about 250 KB | proposed as a follow-up to [esp-hal #7010](https://github.com/esp-rs/esp-hal/pull/7010) |
| [`esp32p4-isp`](https://crates.io/crates/esp32p4-isp), [`ov02c10`](https://crates.io/crates/ov02c10) | Colour camera pipeline (ISP) and OV02C10 sensor driver | ✅ [0.1.0](https://crates.io/crates/esp32p4-isp), board-tested at 30 fps ([source](drivers/)) |
| ESP32-P4 PPA (async) | Rotate, scale and copy while the CPU sleeps | planned |

The plan is in [docs/driver.md](docs/driver.md).

## Repository layout

```
crates/   portable libraries: kernel, PPU, UI, file systems, TLS, PDF, DOCX, XLSX, mail, SDK, ABI…
fw/       firmware for the board: system, boot loader, drivers (bsp), hardware tests and benchmarks
apps/     the system apps (one folder per app) and their sources in apps/src
sim/      desktop simulator and the scripted UI tests
tools/    font and icon generators, SD image, USB boot, stack analysis, the Claude Code app workshop
vendor/   third-party crates with small documented fixes (see vendor/README.md)
docs/     architecture decisions (ADR), plan, hardware inventory, benchmarks, development diary
```

## Documentation

- [docs/README.md](docs/README.md): index of all documents.
- [Architecture decision records](docs/adr/): 26 ADRs explaining every major design choice, from the vector PPU to user-mode apps.
- [Benchmarks](docs/bench/bench.md): every number measured on the real board, with conditions.
- [Development plan](docs/piano.md) and [diary](docs/log.md).

The documentation is written in Italian. Code identifiers and this README are in English.

## Status

Rusty-thing is an **experimental hobby OS**, developed in the open. On real hardware it boots, joins Wi-Fi, reads mail and PDFs, takes photos and runs the games. Some parts are not done yet: audio output, Ethernet, signed updates and power management. Expect rough edges.

## Contributing

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md). If you own a Guition JC1060P470C or another ESP32-P4 board, reports from your hardware are especially valuable.

## License

Dual-licensed under **MIT** ([LICENSE-MIT](LICENSE-MIT)) or **Apache-2.0** ([LICENSE-APACHE](LICENSE-APACHE)), at your option. Third-party code in `vendor/` keeps its own licenses. The Inter typeface is under the SIL Open Font License ([OFL](crates/rusty-type/assets/OFL-Inter.txt)); so is the Bangers typeface used by the games ([OFL](crates/rusty-fx/assets/OFL-Bangers.txt)).

## Author

Created and developed by [@tizianojam-a11y](https://github.com/tizianojam-a11y), with [Claude Code](https://claude.com/claude-code) as a pair programmer.

---

<sub>Keywords: ESP32-P4 Rust OS, bare-metal Rust operating system, no_std tablet, embedded Rust GUI, RISC-V hobby OS, ESP32-P4 display MIPI-DSI Rust, Guition JC1060P470C firmware, JC1060P470 Rust, ESP32-C6 ESP-Hosted Rust, esp-hal tablet, ESP32 PDF reader, ESP32 email client, ESP32 camera app, ESP32 games 60 fps, software PPU Mode 7, embedded office suite.</sub>
