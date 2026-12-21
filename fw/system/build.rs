//! Compila i programmi delle app, in `apps/`, e dice al firmware dove sono: `env!("APPS")`.

use std::{env, fs, path::{Path, PathBuf}, process::Command};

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
    // I caratteri delle app, una volta sola: le quattro facce in fila, ognuna allineata alla grana della PMP (128 byte).
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let (mut shelf, mut faces) = (Vec::new(), Vec::new());
    for face in ["regular", "bold", "italic", "bold-italic"] {
        let data = fs::read(root.join("crates/rusty-type/assets").join(format!("{face}.ttf"))).expect("le facce di rusty-type");
        faces.push((shelf.len(), data.len()));
        shelf.extend(&data);
        shelf.resize(shelf.len().next_multiple_of(128), 0);
    }
    fs::write(out.join("fonts.bin"), &shelf).unwrap();
    fs::write(out.join("fonts.rs"), format!("/// Dove comincia ogni faccia, e quanto è lunga.\npub const FACES: [(usize, usize); 4] = {faces:?};\n")).unwrap();
    let programs = apps.join("target/riscv32imafc-unknown-none-elf/release").canonicalize().unwrap();
    println!("cargo:rustc-env=APPS={}", programs.display());
    let usb = env::var_os("CARGO_FEATURE_USB_BOOT").is_some();
    println!("cargo:rustc-env=PACKED={}", if usb { pack(&programs, &out).display().to_string() } else { programs.display().to_string() });
    let script = if usb { "apps-usb.x" } else { "apps.x" };
    println!("cargo:rustc-link-arg=-T{}", root.join("fw/system").join(script).canonicalize().unwrap().display());
    println!("cargo:rerun-if-changed={script}");
    for part in ["apps/src", "apps/Cargo.toml", "apps/Cargo.lock", "apps/.cargo/config.toml", "crates", "vendor"] {
        println!("cargo:rerun-if-changed={}", root.join(part).display());
    }
}

/// I programmi grandi (`big_program!` in `src/main.rs`): con l'avvio dal PC il sistema li copia sulla microSD, e lì li
/// legge. Nell'immagine viaggiano compressi; li scioglie la copia (`programs::card`).
const BIG: [&str; 7] = ["mail", "pdf", "word", "xcel", "prez", "tube", "house"];

/// Ogni programma grande compresso: `RZ1\0`, la lunghezza sciolta (32 bit, little endian), l'impronta SHA-256 del
/// programma sciolto, e il flusso deflate senza intestazione. Torna la cartella.
fn pack(programs: &Path, out: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let to = out.join("packed");
    fs::create_dir_all(&to).unwrap();
    for name in BIG {
        let data = fs::read(programs.join(name)).expect("un programma grande");
        let mut file = b"RZ1\0".to_vec();
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(Sha256::digest(&data));
        file.extend(miniz_oxide::deflate::compress_to_vec(&data, 9));
        let path = to.join(name);
        // Solo se è cambiato: cargo rilancia questo script a ogni modifica delle app.
        if fs::read(&path).ok().as_deref() != Some(&file[..]) {
            fs::write(&path, &file).unwrap();
        }
    }
    to
}
