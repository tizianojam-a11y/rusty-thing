//! ```text
//! officina nuova orologio "Il mio orologio"     un progetto nuovo, con un esempio che funziona
//! officina prova orologio                       controlla, prova sul PC, compila per il tablet, impacchetta
//! officina chiedi "una sveglia con tre allarmi"  Claude scrive un'app nuova, e l'officina la prova
//! officina cambia app1 "più grande"              Claude cambia quella
//! ```
//! Le app stanno in `officina/`, nella radice del repo ma fuori da git; `OFFICINA` la sposta altrove.

use rusty_build::{Error, Outcome, Workshop, job};
use std::{env, path::PathBuf, process::ExitCode, sync::atomic::AtomicBool};

fn go(args: &[&str]) -> Result<bool, Error> {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = env::var_os("OFFICINA").map_or_else(|| repo.join("officina"), PathBuf::from);
    let shop = Workshop::open(&root, &repo)?;
    match args {
        ["nuova", id, name] => println!("Si scrive in {}", shop.create(id, name)?.display()),
        ["prova", id] => {
            let report = shop.build(id)?;
            println!("{report}");
            return Ok(matches!(report.outcome, Outcome::Ready(_)));
        }
        ["chiedi", wish] => return Ok(ask(&shop, None, wish)),
        ["cambia", id, wish] => return Ok(ask(&shop, Some(id), wish)),
        _ => {
            eprintln!("officina nuova <nome-breve> <nome>\nofficina prova <nome-breve>\nofficina chiedi <che cosa>\nofficina cambia <nome-breve> <che cosa>");
            return Ok(false);
        }
    }
    Ok(true)
}

fn ask(shop: &Workshop, id: Option<&str>, wish: &str) -> bool {
    match job::work(shop, id, wish, &AtomicBool::new(false), &mut |s| println!("{s:?}")) {
        Ok(d) => {
            println!("{} ({}): {}\n{}", d.name, d.id, d.text, d.app.display());
            true
        }
        Err(e) => {
            println!("{e}");
            false
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match go(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("officina: {e}");
            ExitCode::FAILURE
        }
    }
}
