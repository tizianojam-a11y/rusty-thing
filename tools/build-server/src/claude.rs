//! Claude Code, lanciato come programma: scrive nella cartella di un progetto e non può fare altro.
//!
//! Usa l'accesso di chi ha il PC, quello fatto una volta con `claude`. Le chiavi API che ci fossero nell'ambiente si tolgono: l'officina
//! promette di non spendere altro che l'abbonamento.

use serde_json::Value;
use std::{
    env, fmt,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Oltre, qualcosa si è incantato.
const LIMIT: Duration = Duration::from_secs(20 * 60);
/// Leggere e scrivere file: niente comandi, niente rete.
const TOOLS: &str = "Read,Edit,Write,Glob,Grep";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// `claude` non c'è.
    Missing,
    /// C'è, ma nessuno ci è entrato.
    SignedOut,
    /// L'abbonamento ha finito ciò che poteva usare: che cosa dice Claude.
    Limit(String),
    Stopped,
    Late,
    Other(String),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "Claude Code non è installato su questo PC"),
            Self::SignedOut => write!(f, "Claude Code non è collegato: sul PC apri un terminale, scrivi claude ed entra col tuo account"),
            Self::Limit(why) => write!(f, "L'abbonamento è al limite: {why}"),
            Self::Stopped => write!(f, "Fermato"),
            Self::Late => write!(f, "Claude non ha finito in venti minuti"),
            Self::Other(why) => write!(f, "Claude si è fermato: {why}"),
        }
    }
}

/// C'è, e qualcuno ci è entrato?
pub fn ready(program: &Path) -> Result<(), Trouble> {
    let mut c = Command::new(program);
    clean(&mut c);
    let out = c.args(["auth", "status"]).stdin(Stdio::null()).output().map_err(|_| Trouble::Missing)?;
    let status: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    if status["loggedIn"] == true { Ok(()) } else { Err(Trouble::SignedOut) }
}

/// Toglie ciò che farebbe usare a Claude Code un altro accesso: chiavi API, o quello di un programma che ci ha lanciati.
fn clean(c: &mut Command) {
    for (name, _) in env::vars() {
        if name.starts_with("ANTHROPIC_") || name.starts_with("CLAUDE") && name != "CLAUDE_CONFIG_DIR" {
            c.env_remove(name);
        }
    }
}

/// Com'è andata a finire una richiesta.
#[derive(Debug, PartialEq, Eq)]
pub struct Reply {
    /// Per continuare lo stesso discorso.
    pub session: String,
    pub text: String,
}

/// Chiede una cosa a Claude, che lavora in `folder` e ha letto `guide`. `seen` riceve il nome di ogni file che scrive.
pub fn ask(program: &Path, (folder, guide): (&Path, &Path), session: Option<&str>, text: &str, stop: &AtomicBool, seen: &mut dyn FnMut(&str)) -> Result<Reply, Trouble> {
    let mut c = Command::new(program);
    c.args(["-p", "--restricted", "--strict-mcp-config", "--disable-slash-commands", "--no-chrome", "--permission-mode", "acceptEdits", "--permission-prompts", "none"]);
    c.args(["--tools", TOOLS, "--output-format", "stream-json", "--verbose", "--append-system-prompt-file"]).arg(guide);
    if let Some(s) = session {
        c.args(["--resume", s]);
    }
    clean(&mut c);
    let mut child = c.current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|_| Trouble::Missing)?;
    // La richiesta passa di qui e non fra gli argomenti: non è mai una riga di comando.
    let mut to = child.stdin.take().expect("stdin");
    let text = text.to_owned();
    thread::spawn(move || to.write_all(text.as_bytes()));
    let mut err = child.stderr.take().expect("stderr");
    let complaint = thread::spawn(move || {
        let mut s = Vec::new();
        let _ = err.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let lines = BufReader::new(child.stdout.take().expect("stdout"));

    // Leggere aspetta: chi ferma il processo è un altro filo.
    let child = Arc::new(Mutex::new(child));
    let (over, late) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut last = None;
    thread::scope(|s| {
        s.spawn(|| {
            let start = Instant::now();
            while !over.load(Ordering::Relaxed) {
                let out = start.elapsed() > LIMIT;
                if out || stop.load(Ordering::Relaxed) {
                    late.store(out, Ordering::Relaxed);
                    let _ = child.lock().unwrap().kill();
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
        });
        for line in lines.lines() {
            let Ok(line) = line else { break };
            let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
            written(&event).for_each(&mut *seen);
            if event["type"] == "result" {
                last = Some(event);
            }
        }
        over.store(true, Ordering::Relaxed);
    });
    let _ = child.lock().unwrap().wait();
    if late.load(Ordering::Relaxed) {
        return Err(Trouble::Late);
    }
    if stop.load(Ordering::Relaxed) {
        return Err(Trouble::Stopped);
    }
    let complaint = complaint.join().unwrap_or_default();
    ending(last.as_ref(), complaint.trim())
}

/// I file che questo messaggio dice di scrivere, senza la cartella.
fn written(event: &Value) -> impl Iterator<Item = &str> {
    let parts = event["message"]["content"].as_array().filter(|_| event["type"] == "assistant");
    parts.into_iter().flatten().filter(|p| p["type"] == "tool_use" && (p["name"] == "Write" || p["name"] == "Edit")).filter_map(|p| p["input"]["file_path"].as_str()?.rsplit(['/', '\\']).next())
}

fn ending(result: Option<&Value>, complaint: &str) -> Result<Reply, Trouble> {
    let text = result.and_then(|r| r["result"].as_str()).unwrap_or(complaint).trim();
    let good = result.filter(|r| r["is_error"] == false && r["subtype"] == "success");
    if let Some(session) = good.and_then(|r| r["session_id"].as_str()) {
        return Ok(Reply { session: session.into(), text: text.into() });
    }
    let low = text.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    Err(if has(&["/login", "not logged in", "authenticat", "oauth"]) {
        Trouble::SignedOut
    } else if has(&["limit"]) {
        Trouble::Limit(text.into())
    } else if text.is_empty() {
        Trouble::Other(result.and_then(|r| r["subtype"].as_str()).unwrap_or("nessuna risposta").into())
    } else {
        Trouble::Other(text.chars().take(300).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn si_capisce_com_e_finita() {
        let good = json!({"type": "result", "subtype": "success", "is_error": false, "result": " Fatto. ", "session_id": "a-b"});
        assert_eq!(ending(Some(&good), ""), Ok(Reply { session: "a-b".into(), text: "Fatto.".into() }));
        let bad = |text: &str| ending(Some(&json!({"type": "result", "subtype": "success", "is_error": true, "result": text, "session_id": "a"})), "").unwrap_err();
        assert_eq!(bad("Not logged in · Please run /login"), Trouble::SignedOut);
        assert!(matches!(bad("You've hit your session limit · resets 3pm"), Trouble::Limit(_)));
        assert!(matches!(bad("API Error: 500"), Trouble::Other(_)));
        assert_eq!(ending(None, ""), Err(Trouble::Other("nessuna risposta".into())));
    }

    #[test]
    fn si_vede_che_cosa_scrive() {
        let e = json!({"type": "assistant", "message": {"content": [
            {"type": "text", "text": "ecco"},
            {"type": "tool_use", "name": "Read", "input": {"file_path": "C:\\x\\sdk\\a.rs"}},
            {"type": "tool_use", "name": "Write", "input": {"file_path": "C:\\x\\src\\lib.rs"}},
        ]}});
        assert_eq!(written(&e).collect::<Vec<_>>(), ["lib.rs"]);
        assert_eq!(written(&json!({"type": "system"})).count(), 0);
    }
}
