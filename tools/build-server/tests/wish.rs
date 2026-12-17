//! Una richiesta intera, con un finto Claude.

use rusty_build::{
    Workshop,
    claude::Trouble,
    job::{Failure, Stage, work},
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

#[test]
fn dalla_richiesta_all_app() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = repo.join("target/officina-finta");
    for part in ["progetti", "banco", "uscita"] {
        let _ = fs::remove_dir_all(root.join(part));
    }
    let mut shop = Workshop::open(&root, &repo).unwrap();
    shop.claude = env!("CARGO_BIN_EXE_claude-finto").into();
    let go = AtomicBool::new(false);
    let ask = |id: Option<&str>, wish: &str, stop: &AtomicBool| {
        let mut stages = Vec::new();
        let r = work(&shop, id, wish, stop, &mut |s| {
            if stages.last() != Some(&s) {
                stages.push(s);
            }
        });
        (r, stages)
    };
    use Stage::*;

    let (r, stages) = ask(None, "una rotta", &go);
    let d = r.unwrap();
    assert_eq!(stages, [Thinking, Writing, Trying, Fixing, Trying, Looking]);
    assert_eq!((&*d.id, &*d.name, &*d.text), ("app1", "Riquadro", "Un riquadro che segue il dito."));
    let icon = fs::read(d.app.join("icon.bin")).unwrap();
    assert_eq!((icon.len(), icon[0], icon[32 * 32 + 16]), (2048, 0, 0xFF), "l'icona disegnata");

    let (r, stages) = ask(Some("app1"), "più bella", &go);
    assert!(r.is_ok());
    assert_eq!(stages, [Thinking, Writing, Trying, Looking]);
    assert_eq!(shop.projects().unwrap(), [("app1".into(), "Riquadro".into())]);

    assert!(matches!(ask(None, "scaduto", &go).0, Err(Failure::Claude(Trouble::SignedOut))));
    let start = Instant::now();
    let stop = AtomicBool::new(false);
    thread::scope(|s| {
        s.spawn(|| {
            thread::sleep(Duration::from_millis(700));
            stop.store(true, Ordering::Relaxed);
        });
        assert!(matches!(ask(None, "lenta", &stop).0, Err(Failure::Claude(Trouble::Stopped))));
    });
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(shop.projects().unwrap().len(), 1, "di ciò che non è cominciato non resta niente");
    assert!(matches!(ask(Some("../../x"), "ciao", &go).0, Err(Failure::Shop(_))));
}
