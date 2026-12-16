//! ```text
//! officina nuova orologio "Il mio orologio"     un progetto nuovo, con un esempio che funziona
//! officina prova orologio                       controlla, prova sul PC, compila per il tablet, impacchetta
//! ```
//! Le app stanno in `officina/`, nella radice del repo ma fuori da git; `OFFICINA` la sposta altrove.

use rusty_build::{Error, Outcome, Workshop};
use std::{env, path::PathBuf, process::ExitCode};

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
        _ => {
            eprintln!("officina nuova <nome-breve> <nome>\nofficina prova <nome-breve>");
            return Ok(false);
        }
    }
    Ok(true)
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
