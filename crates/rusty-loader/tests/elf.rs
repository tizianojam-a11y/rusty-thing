//! Il caricatore con file veri: un'app e un modulo costruiti qui per il processore della scheda.

use rusty_loader::{Elf, Error, GRAIN, Loaded, Rights};
use std::{path::Path, process::Command, sync::OnceLock};

/// Come si collega ciò che il sistema carica. Uguale per le app vere: `apps/.cargo/config.toml`.
const COMMON: &str = "-Crelocation-model=pic -Clink-arg=--hash-style=sysv -Clink-arg=--no-dynamic-linker -Clink-arg=--no-rosegment \
    -Clink-arg=-znorelro -Clink-arg=-zmax-page-size=128";

fn build(name: &str, flags: &str) -> Vec<u8> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture");
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let done = Command::new(env!("CARGO"))
        .args(["build", "--release", "--target", "riscv32imafc-unknown-none-elf", "-p", name, "--target-dir"])
        .arg(&target)
        .current_dir(&here)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env("RUSTFLAGS", format!("{COMMON} {flags}"))
        .status()
        .unwrap();
    assert!(done.success());
    std::fs::read(target.join("riscv32imafc-unknown-none-elf/release").join(name)).unwrap()
}

fn files() -> &'static (Vec<u8>, Vec<u8>) {
    static FILES: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    FILES.get_or_init(|| {
        let module = build("fixture-module", "-Clink-arg=-shared -Clink-arg=--soname=prova.so");
        let so = Path::new(env!("CARGO_TARGET_TMPDIR")).join("prova.so");
        std::fs::write(&so, &module).unwrap();
        let app = build("fixture-app", &format!("-Clink-arg=-pie -Clink-arg={}", so.display()));
        (app, module)
    })
}

const APP: u32 = 0x4860_0000;
const MODULE: u32 = 0x4870_0000;

fn word(m: &[u8], at: u32) -> u32 {
    u32::from_le_bytes(m[at as usize..][..4].try_into().unwrap())
}

#[test]
fn loads_an_app_and_its_module() {
    let (app, module) = files();
    let (app, module) = (Elf::parse(app).unwrap(), Elf::parse(module).unwrap());
    assert_eq!(app.needed().collect::<Vec<_>>(), ["prova.so"]);
    assert_eq!(module.needed().count(), 0);
    let mut room = vec![0xAA; module.size() as usize];
    let module = module.load(MODULE, &mut room, &[]).unwrap();
    let mut memory = vec![0xAA; app.size() as usize];
    let loaded = app.load(APP, &mut memory, &[module]).unwrap();

    // Due segmenti: codice e dati, attaccati ma mai nella stessa grana.
    let regions: Vec<_> = loaded.regions().collect();
    assert_eq!(regions.iter().map(|r| r.2).collect::<Vec<_>>(), [Rights::ReadExecute, Rights::ReadWrite]);
    assert!(regions[0].1 <= regions[1].0 && regions.iter().all(|r| r.0 % GRAIN == 0 && r.1 % GRAIN == 0));
    assert_eq!((regions[0].0, regions[1].1), (APP, APP + app.size()));
    let entry = loaded.entry().unwrap();
    assert!(entry >= regions[0].0 && entry < regions[0].1);

    // Nei dati ci sono gli indirizzi delle due funzioni del modulo, e puntatori al proprio codice.
    let data = (regions[1].0 - APP..regions[1].1 - APP).step_by(4).map(|at| word(&memory, at)).collect::<Vec<_>>();
    for name in ["module_count", "module_word"] {
        let at = module.find(name).unwrap();
        assert!(at > MODULE && data.contains(&at), "{name}");
    }
    assert!(data.iter().filter(|w| (regions[0].0..regions[0].1).contains(w)).count() >= 2);
    // Ciò che il file non dà è zero, non ciò che c'era.
    assert!(data[data.len() - 100..].iter().all(|w| *w == 0));
    assert_eq!(module.find("module_coun"), None);
    assert_eq!(module.find(""), None);
}

#[test]
fn says_what_is_missing() {
    let (app, _) = files();
    let elf = Elf::parse(app).unwrap();
    let mut memory = vec![0; elf.size() as usize];
    assert!(matches!(elf.load(APP, &mut memory, &[]), Err(Error::Missing("module_count" | "module_word"))));
    assert_eq!(elf.load(APP, &mut memory[1..], &[]).unwrap_err(), Error::Memory);
    assert_eq!(elf.load(APP + 4, &mut memory, &[]).unwrap_err(), Error::Memory);
    assert_eq!(Elf::parse(b"").unwrap_err(), Error::Format);
    assert_eq!(Elf::parse(&std::fs::read(std::env::current_exe().unwrap()).unwrap()).unwrap_err(), Error::Format);
}

/// File rovinati apposta: si accettano solo errori, o un'app che sta tutta nella sua memoria.
#[test]
fn survives_broken_files() {
    let (app, module) = files();
    let mut seed = 0x2545_F491u32;
    let mut dice = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % n
    };
    let (mut good, mut bad) = (0, 0);
    for round in 0..60_000 {
        let mut a = if round % 2 == 0 { app.clone() } else { module.clone() };
        // La testa, e le tabelle: lì ogni byte conta.
        let table = Elf::parse(&a).unwrap().segments()[1];
        for _ in 0..1 + dice(4) {
            let i = match dice(4) {
                0 => dice(52),
                1 => 52 + dice(300),
                2 => dice(0x400),
                _ => dice(table.start as usize + 0x200),
            };
            let i = i.min(a.len() - 4);
            let odd = [0, 1, 0x7F, 0x80, 0xFF, dice(256) as u8][dice(6)];
            if dice(4) == 0 { a[i..i + 4].fill(odd) } else { a[i] = odd }
        }
        if dice(20) == 0 {
            a.truncate(dice(a.len()));
        }
        let Ok(elf) = Elf::parse(&a) else {
            bad += 1;
            continue;
        };
        assert!(elf.needed().count() < 1000);
        if elf.size() > 1 << 22 {
            continue;
        }
        let mut memory = vec![0; elf.size() as usize];
        match elf.load(APP, &mut memory, &[]).and_then(|l: Loaded| Ok((l, l.regions().all(|r| r.0 >= APP && r.1 <= APP + elf.size())))) {
            Ok((l, inside)) => {
                assert!(inside);
                let _ = (l.find("module_count"), l.find("nessuno"));
                good += 1;
            }
            Err(_) => bad += 1,
        }
    }
    assert!(good > 1000 && bad > 1000, "{good} {bad}");
}
