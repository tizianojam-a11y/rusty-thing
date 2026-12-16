//! Un giro vero dell'officina, con cargo e col banco: un'app buona, e tutti i modi di sbagliarne una.

use rusty_build::{Outcome, Workshop};
use std::{fs, path::PathBuf};

#[test]
fn un_app_buona_e_quattro_sbagliate() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = repo.join("target/officina-prova");
    let shop = Workshop::open(&root, &repo).unwrap();
    let src = shop.create("riquadro", "Il riquadro").unwrap().join("lib.rs");
    let good = include_str!("../src/template.rs");
    fs::write(&src, good).unwrap();

    let r = shop.build("riquadro").unwrap();
    println!("{r}");
    let Outcome::Ready(app) = &r.outcome else { panic!("{r}") };
    assert!(r.log.contains("si parte") && r.frames > 5 && r.pictures.len() == 2 && r.size > 10_000);
    assert_ne!(fs::read(&r.pictures[0]).unwrap(), fs::read(&r.pictures[1]).unwrap(), "il dito ha spostato il riquadro");
    assert!(fs::read_to_string(app.join("app.toml")).unwrap().contains("name = Il riquadro\n"));
    assert_eq!(&fs::read(app.join("bin/app")).unwrap()[..4], b"\x7FELF");

    let wrong = |from: &str, to: &str| {
        assert!(good.contains(from));
        fs::write(&src, good.replacen(from, to, 1)).unwrap();
        let r = shop.build("riquadro").unwrap();
        println!("{r}\n");
        r.outcome
    };
    let loop_start = "    log!(\"si parte\");\n";
    assert!(matches!(wrong("at: (512, 340)", "at: 512"), Outcome::Broken(e) if e.contains("lib.rs")));
    assert!(matches!(wrong(loop_start, "    unsafe { core::hint::unreachable_unchecked() }\n"), Outcome::Broken(e) if e.contains("unsafe")));
    assert!(matches!(wrong(loop_start, "    panic!(\"finito il caffè\");\n"), Outcome::Fell(e) if e.contains("finito il caffè")));
    assert_eq!(wrong(loop_start, "    while height > 0 {}\n"), Outcome::Stuck);
    let secret = "    log!(\"{}\", include_str!(\"C:/Windows/win.ini\"));\n";
    assert!(matches!(wrong(loop_start, secret), Outcome::Forbidden(v) if v[0].2 == "include_str!"));
}
