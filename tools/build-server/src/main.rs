//! ```text
//! officina nuova orologio "Il mio orologio"     un progetto nuovo, con un esempio che funziona
//! officina prova orologio                       controlla, prova sul PC, compila per il tablet, impacchetta
//! officina chiedi "una sveglia con tre allarmi"  Claude scrive un'app nuova, e l'officina la prova
//! officina cambia app1 "più grande"              Claude cambia quella
//! officina ascolta                              aspetta il tablet: mostra l'indirizzo e il codice da scriverci
//! officina codice                               cambia il codice: i tablet di prima restano fuori
//! ```
//! Le app stanno in `officina/`, nella radice del repo ma fuori da git; `OFFICINA` la sposta altrove.

use rusty_build::{Error, Outcome, Workshop, claude, job, serve};
use std::{
    env,
    net::{TcpListener, UdpSocket},
    path::PathBuf,
    process::ExitCode,
    sync::atomic::AtomicBool,
};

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
        ["ascolta"] => return listen(shop),
        ["codice"] => println!("Il codice nuovo: {}", serve::code(&shop, true)?.text()),
        ["chiedi", wish] => return Ok(ask(&shop, None, wish)),
        ["cambia", id, wish] => return Ok(ask(&shop, Some(id), wish)),
        _ => {
            eprintln!("officina nuova <nome-breve> <nome>\nofficina prova <nome-breve>\nofficina chiedi <che cosa>\nofficina cambia <nome-breve> <che cosa>\nofficina ascolta\nofficina codice");
            return Ok(false);
        }
    }
    Ok(true)
}

fn listen(shop: Workshop) -> Result<bool, Error> {
    if let Err(e) = claude::ready(&shop.claude) {
        println!("Attenzione: {e}.\n");
    }
    let code = serve::code(&shop, false)?;
    let door = TcpListener::bind(("0.0.0.0", rusty_link::PORT))?;
    // Non parte niente: serve solo a sapere con quale indirizzo questo PC esce in rete.
    let me = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|()| s.local_addr()));
    println!("L'officina ascolta. Sul tablet, in Progetti, la prima volta si scrivono:\n");
    println!("  indirizzo   {}", me.map_or("quello di questo PC".into(), |a| a.ip().to_string()));
    println!("  codice      {}\n", code.text());
    println!("Per fermarla: Ctrl+C.");
    serve::Desk::new(shop, code).listen(door);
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
