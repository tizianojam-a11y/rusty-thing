# Contributing to Rusty-thing

Thanks for your interest! Rusty-thing is a hobby OS. Contributions of any size are welcome: bug reports from real hardware, fixes, new apps, translations and documentation.

## Before you start

- **Read the ADRs** in [`docs/adr/`](docs/adr/). Most design choices are written down there. If your change goes against one, open an issue first.
- **Write in English**: new code comments, docs, commit messages, issues and pull requests. Older comments and the design docs in `docs/` are still in Italian. They are being translated group by group, following [`docs/driver.md`](docs/driver.md); translation-only changes go in their own commits.

## Checks before a pull request

```sh
cargo fmt --all
cargo clippy --workspace
cargo test                                   # host tests
cd apps && cargo build --release             # every app builds for the board
cd ../sim && cargo test --release            # scripted UI tests, screenshots in target/sim
```

For changes to firmware, also build `fw/system` (`cargo build --release`). If you have the board, include the numbers from the log in your pull request: frame times, memory, timing. New measurements go in [`docs/bench/bench.md`](docs/bench/bench.md) with their conditions.

## Rules of the house

- `no_std` everywhere that runs on the board. No allocation in hot paths of the PPU and the kernel.
- **Every `unsafe` block carries a `// SAFETY:` comment.**
- Apps talk to the system only through `rusty-sdk` and the ABI. Never reach into the system from an app.
- Changes to third-party code go in `vendor/` and are marked with `rusty-thing:` and listed in [`vendor/README.md`](vendor/README.md).
- **Original content only.** Games may share a genre with existing games, but not their names, characters, art, music or levels.

## Reporting a bug

Say which board and revision you have and how you booted: flash, microSD or USB. Include the serial log around the problem. The system logs every app start and end, with its memory and how long it ran.

## License

By contributing, you agree that your contributions are dual-licensed under MIT or Apache-2.0, like the rest of the project.
