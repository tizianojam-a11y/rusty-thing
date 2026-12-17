//! Un finto `claude`, per provare l'officina senza consumare l'abbonamento di nessuno: risponde come quello vero, e scrive un'app prevedibile.
//!
//! La richiesta decide che cosa succede: «rotta» la sbaglia una volta e poi la sistema, «scaduto» è come se nessuno fosse entrato, «lenta» non
//! finisce mai.

use serde_json::json;
use std::{env, fs, io::Read, thread, time::Duration};

const GOOD: &str = include_str!("../../src/template.rs");

fn end(error: bool, text: &str) {
    println!("{}", json!({"type": "result", "subtype": "success", "is_error": error, "result": text, "session_id": "finto-1"}));
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    assert!(has("-p") && has("--restricted") && has("--strict-mcp-config") && !has("Bash"), "{args:?}");
    assert!(env::vars().all(|(n, _)| !n.starts_with("ANTHROPIC_")), "una chiave è arrivata fin qui");
    let mut wish = String::new();
    std::io::stdin().read_to_string(&mut wish).unwrap();
    let resumed = has("--resume");
    // Chi prova l'officina può guardare che cosa le è arrivato.
    fs::write("ultima-richiesta.txt", &wish).unwrap();
    let mut all = fs::read_to_string("richieste.log").unwrap_or_default();
    all += &wish;
    fs::write("richieste.log", all + "\n---\n").unwrap();
    let write = |name: &str, text: &str| {
        println!("{}", json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Write", "input": {"file_path": name}}]}}));
        fs::write(name, text).unwrap();
    };
    if wish.contains("scaduto") {
        return end(true, "Not logged in · Please run /login");
    }
    if wish.contains("lenta") {
        thread::sleep(Duration::from_secs(600));
    }
    if wish.contains("L'officina ha provato") {
        assert!(resumed && wish.contains("lib.rs"), "{wish}");
        write("src/lib.rs", &GOOD.replace("App nuova", "Sistemata"));
        return end(false, "L'ho sistemata.");
    }
    if wish.contains("schermo/prima.png") {
        assert!(resumed && fs::metadata("schermo/prima.png").unwrap().len() > 1000);
        return end(false, "Un riquadro che segue il dito.");
    }
    assert!(fs::metadata("sdk/rusty-sdk/lib.rs").is_ok() && fs::metadata("sdk/esempio-gioco/game.rs").is_ok());
    write("name.txt", "Riquadro\n");
    write("icon.txt", &(".".repeat(8) + &"f".repeat(16) + &".".repeat(8) + "\n").repeat(32));
    write("src/lib.rs", &if wish.contains("rotta") { GOOD.replace("(512, 340)", "512") } else { GOOD.replace("App nuova", "Cambiata") });
    end(false, "Fatto.");
}
