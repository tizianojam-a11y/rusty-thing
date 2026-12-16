//! Compila i programmi delle app, in `apps/`, e dice al firmware dove sono: `env!("APPS")`.

use std::{env, path::Path, process::Command};

fn main() {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let apps = root.join("apps");
    let mut cargo = Command::new(env::var("CARGO").unwrap());
    cargo.args(["build", "--release"]).current_dir(&apps);
    // Le opzioni di questo firmware non sono le loro: le loro stanno in `apps/.cargo/config.toml`.
    for (name, _) in env::vars() {
        if name.starts_with("CARGO_") && name != "CARGO_HOME" || name.starts_with("ESP_") || matches!(name.as_str(), "RUSTFLAGS" | "TARGET" | "RUSTC" | "RUSTDOC") {
            cargo.env_remove(name);
        }
    }
    assert!(cargo.status().expect("cargo").success(), "le app non si compilano");
    println!("cargo:rustc-env=APPS={}", apps.join("target/riscv32imafc-unknown-none-elf/release").canonicalize().unwrap().display());
    let script = if env::var_os("CARGO_FEATURE_USB_BOOT").is_some() { "apps-usb.x" } else { "apps.x" };
    println!("cargo:rustc-link-arg=-T{}", root.join("fw/system").join(script).canonicalize().unwrap().display());
    println!("cargo:rerun-if-changed={script}");
    for part in ["apps/src", "apps/Cargo.toml", "apps/Cargo.lock", "apps/.cargo/config.toml", "crates", "vendor"] {
        println!("cargo:rerun-if-changed={}", root.join(part).display());
    }
}
