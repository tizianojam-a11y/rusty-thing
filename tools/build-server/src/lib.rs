//! L'officina delle app: da un sorgente a una cartella `.app` da copiare sulla microSD, passando da una prova sul PC.
//!
//! ```text
//! officina/                 fuori dal repo: ci sono le app di chi la usa
//!   progetti/orologio/
//!     src/                  l'unica parte che si scrive
//!     name.txt, icon.txt    come si chiama e com'è la sua icona
//!     sdk/, schermo/        ciò che Claude può leggere: copie, e l'ultima prova
//!   banco/orologio/         rifatto a ogni giro: il programma per il tablet e quello per la prova
//!   uscita/orologio.app/    pronta da installare
//!   uscita/orologio-*.png   che cosa si vede
//! ```
//!
//! Chi scrive un'app sceglie solo il sorgente: dipendenze, permessi e opzioni li mette l'officina. Così compilare non esegue mai
//! codice di chi scrive (niente `build.rs`, niente macro sue), e un'app nuova non ha né rete né microSD.

pub mod bench;
pub mod claude;
pub mod job;
pub mod serve;

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Quanto si aspetta cargo: la prima volta compila anche le librerie.
const BUILD_LIMIT: Duration = Duration::from_secs(300);
/// Quanto dura una prova.
const TRIAL: Duration = Duration::from_secs(4);
/// Dopo quanto si ferma una prova che non risponde più.
const TRIAL_LIMIT: Duration = Duration::from_secs(12);
/// Quanto testo si tiene di errori e registro.
const TEXT: usize = 12_000;

/// Ciò che un'app non può scrivere: leggerebbe i file del PC mentre si compila, o uscirebbe dal recinto mentre si prova. È una
/// regola, non un muro: ferma gli sbagli, e sul tablet il muro vero è il livello utente (ADR 0014).
const FORBIDDEN: [&str; 9] = ["std::", "extern crate std", "include!", "include_str!", "include_bytes!", "env!", "#[path", "asm!", "extern \"C\""];

const GUIDE: &str = include_str!("guida.md");
const TEMPLATE: &str = include_str!("template.rs");
/// L'icona finché non ne ha una sua.
const ICON: &[u8] = include_bytes!("../../../apps/sandbox.suite/try.app/icon.bin");

#[derive(Debug)]
pub enum Error {
    /// Il nome breve non va bene: perché.
    Name(&'static str),
    Missing(String),
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Name(why) => write!(f, "nome non valido: {why}"),
            Self::Missing(id) => write!(f, "il progetto {id} non c'è"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// Com'è andata.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Pronta: la cartella da installare.
    Ready(PathBuf),
    /// C'è scritto qualcosa di vietato: file, riga, che cosa.
    Forbidden(Vec<(String, usize, &'static str)>),
    /// Non si compila: gli errori del compilatore.
    Broken(String),
    /// Si compila, ma nella prova è caduta: che cosa ha detto.
    Fell(String),
    /// Nella prova non ha mai risposto, o non ha disegnato niente.
    Stuck,
}

/// Il resoconto di un giro, per chi ha scritto l'app.
#[derive(Debug)]
pub struct Report {
    pub outcome: Outcome,
    /// Le righe che l'app ha scritto nel registro.
    pub log: String,
    /// Quadri mostrati nella prova.
    pub frames: u32,
    /// Lo schermo prima e dopo i tocchi.
    pub pictures: Vec<PathBuf>,
    /// Byte del programma per il tablet.
    pub size: u64,
    pub took: Duration,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.outcome {
            Outcome::Ready(p) => writeln!(f, "PRONTA: {} ({} KB)", p.display(), self.size / 1024)?,
            Outcome::Forbidden(list) => {
                writeln!(f, "VIETATO: un'app non può usare")?;
                for (file, line, what) in list {
                    writeln!(f, "  {file}:{line}: {what}")?;
                }
            }
            Outcome::Broken(e) => writeln!(f, "NON SI COMPILA:\n{e}")?,
            Outcome::Fell(e) => writeln!(f, "CADUTA NELLA PROVA: {e}")?,
            Outcome::Stuck => writeln!(f, "BLOCCATA: nella prova non ha mostrato niente, o non ha più risposto")?,
        }
        if !self.log.is_empty() {
            writeln!(f, "Registro:\n{}", self.log)?;
        }
        for p in &self.pictures {
            writeln!(f, "Schermo: {}", p.display())?;
        }
        write!(f, "{} quadri, {:.1} s in tutto", self.frames, self.took.as_secs_f32())
    }
}

/// Il nome breve: diventa cartella, crate e identità dell'app.
fn check(id: &str) -> Result<(), Error> {
    if !(2..=24).contains(&id.len()) {
        return Err(Error::Name("da 2 a 24 lettere"));
    }
    if !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) || !id.as_bytes()[0].is_ascii_lowercase() {
        return Err(Error::Name("solo lettere minuscole senza accenti e cifre, e comincia con una lettera"));
    }
    Ok(())
}

/// Il nome per esteso, com'è permesso in una scheda: una riga corta.
fn title(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).take(24).collect();
    clean.trim().to_owned()
}

pub struct Workshop {
    /// Il programma di Claude Code.
    pub claude: PathBuf,
    root: PathBuf,
    repo: PathBuf,
}

/// Dov'è Claude Code. Su Windows `Command` trova solo i `.exe`, e npm mette nel `PATH` un `claude.cmd` che lancia il
/// programma vero dentro `node_modules`: si va a prendere quello.
fn claude_program() -> PathBuf {
    if cfg!(windows) {
        for dir in std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default() {
            for found in [dir.join("claude.exe"), dir.join("node_modules/@anthropic-ai/claude-code/bin/claude.exe")] {
                if found.is_file() {
                    return found;
                }
            }
        }
    }
    "claude".into()
}

impl Workshop {
    /// Apre l'officina in `root`, o la prepara. `repo` è la radice di Rusty-thing.
    pub fn open(root: &Path, repo: &Path) -> Result<Self, Error> {
        for part in ["progetti", "banco", "uscita", ".cargo"] {
            fs::create_dir_all(root.join(part))?;
        }
        let plain = |p: PathBuf| PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/"));
        let w = Self { claude: claude_program(), root: plain(root.canonicalize()?), repo: plain(repo.canonicalize()?) };
        put(&w.root.join(".cargo/config.toml"), &fs::read(w.repo.join("apps/.cargo/config.toml"))?)?;
        put(&w.root.join("leggero.ld"), &fs::read(w.repo.join("apps/leggero.ld"))?)?;
        let manifest = "# La scrive l'officina.\n[workspace]\nresolver = \"2\"\nmembers = [\"progetti/*\", \"banco/*\"]\n\n\
            [profile.release]\nopt-level = 3\nlto = \"fat\"\ncodegen-units = 1\nstrip = true\n\n[profile.dev]\nopt-level = 1\n";
        put(&w.root.join("Cargo.toml"), manifest.as_bytes())?;
        put(&w.guide(), GUIDE.as_bytes())?;
        Ok(w)
    }

    fn project(&self, id: &str) -> PathBuf {
        self.root.join("progetti").join(id)
    }

    /// Dove si scrive il sorgente di `id`.
    pub fn source(&self, id: &str) -> PathBuf {
        self.project(id).join("src")
    }

    /// Dove sta il codice che lega i tablet a questa officina.
    pub fn code_file(&self) -> PathBuf {
        self.root.join("codice.txt")
    }

    /// I file di un'app pronta, da mettere nella sua cartella sul tablet: percorso e contenuto.
    pub fn parcel(&self, id: &str) -> Result<Vec<(String, Vec<u8>)>, Error> {
        check(id)?;
        fn walk(dir: &Path, under: &str, all: &mut Vec<(String, Vec<u8>)>) -> Result<(), Error> {
            for e in fs::read_dir(dir)? {
                let e = e?;
                let name = format!("{under}{}", e.file_name().to_string_lossy());
                if e.file_type()?.is_dir() {
                    walk(&e.path(), &(name + "/"), all)?;
                } else {
                    all.push((name, fs::read(e.path())?));
                }
            }
            Ok(())
        }
        let mut all = Vec::new();
        walk(&self.root.join("uscita").join(format!("{id}.app")), "", &mut all).map_err(|_| Error::Missing(id.into()))?;
        all.sort();
        Ok(all)
    }

    /// Ciò che si dice a Claude.
    pub fn guide(&self) -> PathBuf {
        self.root.join("guida.md")
    }

    /// Le app che ci sono: nome breve e nome per esteso, dall'ultima toccata.
    pub fn projects(&self) -> Result<Vec<(String, String)>, Error> {
        let mut all = Vec::new();
        for e in fs::read_dir(self.root.join("progetti"))? {
            let id = e?.file_name().to_string_lossy().into_owned();
            if check(&id).is_ok() && self.source(&id).join("lib.rs").exists() {
                all.push((self.stamp(&id).into_iter().map(|f| f.1).max(), id));
            }
        }
        all.sort_by(|a, b| b.cmp(a));
        Ok(all.into_iter().map(|(_, id)| (id.clone(), self.name(&id))).collect())
    }

    /// Il nome per esteso, o quello breve se non c'è.
    pub fn name(&self, id: &str) -> String {
        let name = title(&fs::read_to_string(self.project(id).join("name.txt")).unwrap_or_default());
        if name.is_empty() { id.into() } else { name }
    }

    /// Un progetto nuovo per Claude, col primo nome breve libero.
    fn fresh(&self) -> Result<String, Error> {
        let id = (1..).map(|n| format!("app{n}")).find(|id| !self.project(id).exists()).expect("c'è sempre un numero libero");
        self.create(&id, "App nuova")?;
        Ok(id)
    }

    /// Toglie un progetto appena nato.
    fn forget(&self, id: &str) {
        for part in ["progetti", "banco"] {
            let _ = fs::remove_dir_all(self.root.join(part).join(id));
        }
    }

    /// Il progetto c'è?
    fn build_check(&self, id: &str) -> Result<(), Error> {
        check(id)?;
        if self.source(id).join("lib.rs").exists() { Ok(()) } else { Err(Error::Missing(id.into())) }
    }

    /// Mette nel progetto ciò che Claude può leggere, e restituisce la cartella.
    fn furnish(&self, id: &str) -> Result<PathBuf, Error> {
        let sdk = self.project(id).join("sdk");
        for (from, to) in [("crates/rusty-sdk/src", "rusty-sdk"), ("crates/rusty-ui/src", "rusty-ui"), ("crates/rusty-ppu/src", "rusty-ppu"), ("apps/src/paratrooper/src", "esempio-gioco")] {
            fs::create_dir_all(sdk.join(to))?;
            for e in fs::read_dir(self.repo.join(from))? {
                let e = e?;
                if e.file_type()?.is_file() {
                    put(&sdk.join(to).join(e.file_name()), &fs::read(e.path())?)?;
                }
            }
        }
        fs::create_dir_all(self.project(id).join("schermo"))?;
        Ok(self.project(id))
    }

    /// Mette l'ultima prova dove Claude la può guardare.
    fn show(&self, id: &str, report: &Report) -> Result<(), Error> {
        let to = self.project(id).join("schermo");
        for (name, from) in ["prima.png", "dopo.png"].into_iter().zip(&report.pictures) {
            fs::copy(from, to.join(name))?;
        }
        Ok(fs::write(to.join("registro.txt"), report.to_string())?)
    }

    /// Il discorso con Claude su questa app. Sta fuori dalla cartella dove lui scrive.
    fn session(&self, id: &str) -> Option<String> {
        fs::read_to_string(self.root.join("banco").join(id).join("discorso.txt")).ok().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
    }

    fn remember(&self, id: &str, session: &str) -> Result<(), Error> {
        Ok(fs::write(self.root.join("banco").join(id).join("discorso.txt"), session)?)
    }

    /// Che cosa c'è di scritto, per sapere se è cambiato: file e data.
    fn stamp(&self, id: &str) -> Vec<(PathBuf, std::time::SystemTime)> {
        fn walk(path: &Path, all: &mut Vec<(PathBuf, std::time::SystemTime)>) {
            for e in fs::read_dir(path).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), all);
                } else if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                    all.push((e.path(), t));
                }
            }
        }
        let mut all = Vec::new();
        walk(&self.source(id), &mut all);
        for name in ["name.txt", "icon.txt"] {
            let p = self.project(id).join(name);
            if let Ok(t) = fs::metadata(&p).and_then(|m| m.modified()) {
                all.push((p, t));
            }
        }
        all.sort();
        all
    }

    /// Un progetto nuovo, con dentro un esempio che funziona. Se c'è già, cambia solo il nome per esteso.
    pub fn create(&self, id: &str, name: &str) -> Result<PathBuf, Error> {
        check(id)?;
        let name = title(name);
        if name.is_empty() {
            return Err(Error::Name("il nome per esteso è vuoto"));
        }
        let src = self.source(id);
        fs::create_dir_all(&src)?;
        fs::write(self.project(id).join("name.txt"), &name)?;
        if !src.join("lib.rs").exists() {
            fs::write(src.join("lib.rs"), TEMPLATE)?;
        }
        self.frame(id)?;
        Ok(src)
    }

    /// Riscrive ciò che non è di chi programma: dipendenze e programma.
    fn frame(&self, id: &str) -> Result<(), Error> {
        let repo = self.repo.display();
        let project = format!(
            "# La scrive l'officina.\n[package]\nname = \"app-{id}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\nbuild = false\n\n\
             [lints.rust]\nunsafe_code = \"forbid\"\n\n[dependencies]\n\
             rusty-sdk = {{ path = \"{repo}/crates/rusty-sdk\", features = [\"alloc\"] }}\n\
             rusty-ppu = {{ path = \"{repo}/crates/rusty-ppu\" }}\nrusty-ui = {{ path = \"{repo}/crates/rusty-ui\" }}\nlibm = \"0.2\"\n"
        );
        put(&self.project(id).join("Cargo.toml"), project.as_bytes())?;
        let bench = self.root.join("banco").join(id);
        fs::create_dir_all(bench.join("src"))?;
        let manifest = format!(
            "# La scrive l'officina.\n[package]\nname = \"banco-{id}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n\
             [dependencies]\napp-{id} = {{ path = \"../../progetti/{id}\" }}\n\
             rusty-sdk = {{ path = \"{repo}/crates/rusty-sdk\", features = [\"alloc\"] }}\n\n\
             [target.'cfg(target_os = \"none\")'.dependencies]\nrusty-ppu = {{ path = \"{repo}/crates/rusty-ppu\", features = [\"esp32p4\"] }}\n\n\
             [target.'cfg(not(target_os = \"none\"))'.dependencies]\nrusty-build = {{ path = \"{repo}/tools/build-server\" }}\n"
        );
        put(&bench.join("Cargo.toml"), manifest.as_bytes())?;
        let main = format!(
            "// La scrive l'officina.\n#![cfg_attr(target_os = \"none\", no_std, no_main)]\n\n\
             #[cfg(target_os = \"none\")]\nrusty_sdk::app!(app_{id}::main);\n\n\
             #[cfg(not(target_os = \"none\"))]\nfn main() {{\n    rusty_build::bench::run(app_{id}::main)\n}}\n"
        );
        put(&bench.join("src/main.rs"), main.as_bytes())
    }

    /// Un giro intero: controlla, prova sul PC, compila per il tablet, impacchetta.
    pub fn build(&self, id: &str) -> Result<Report, Error> {
        self.build_check(id)?;
        let started = Instant::now();
        let src = self.source(id);
        let mut report = Report { outcome: Outcome::Stuck, log: String::new(), frames: 0, pictures: Vec::new(), size: 0, took: Duration::ZERO };
        report.outcome = self.turn(id, &src, &mut report)?;
        report.took = started.elapsed();
        Ok(report)
    }

    fn turn(&self, id: &str, src: &Path, report: &mut Report) -> Result<Outcome, Error> {
        let mut bad = Vec::new();
        forbidden(src, src, &mut bad)?;
        if !bad.is_empty() {
            return Ok(Outcome::Forbidden(bad));
        }
        self.frame(id)?;
        let package = format!("banco-{id}");
        const PC: &str = "x86_64-pc-windows-msvc";
        if let Some(errors) = self.cargo(&["build", "-p", &package, "--target", PC])? {
            return Ok(Outcome::Broken(errors));
        }

        let out = self.root.join("uscita");
        let pictures = ["prima", "dopo"].map(|w| out.join(format!("{id}-{w}.png")));
        for p in &pictures {
            let _ = fs::remove_file(p);
        }
        let mut trial = Command::new(self.root.join("target").join(PC).join("debug").join(format!("{package}.exe")));
        trial.args(&pictures).arg(TRIAL.as_millis().to_string()).current_dir(&out);
        let ran = run(trial, TRIAL_LIMIT)?;
        let (marks, log): (Vec<&str>, Vec<&str>) = ran.out.lines().partition(|l| l.starts_with(bench::MARK));
        report.log = cut(&log.join("\n"));
        report.pictures = pictures.into_iter().filter(|p| p.exists()).collect();
        report.frames = marks.iter().filter_map(|l| l[bench::MARK.len()..].trim().parse().ok()).next_back().unwrap_or(0);
        match ran.code {
            None => return Ok(Outcome::Stuck),
            Some(0) if report.frames == 0 => return Ok(Outcome::Stuck),
            Some(0) => {}
            Some(_) => return Ok(Outcome::Fell(cut(ran.err.trim()))),
        }

        if let Some(errors) = self.cargo(&["build", "--release", "-p", &package])? {
            return Ok(Outcome::Broken(errors));
        }
        let program = fs::read(self.root.join("target/riscv32imafc-unknown-none-elf/release").join(&package))?;
        report.size = program.len() as u64;
        let name = self.name(id);
        let app = out.join(format!("{id}.app"));
        fs::create_dir_all(app.join("bin"))?;
        let card = format!("id = officina.{id}\nname = {name}\nversion = 0.1.0\nmain = bin/app\nstack = 24\nmemory = 4096\n");
        fs::write(app.join("app.toml"), card)?;
        let drawn = fs::read_to_string(self.project(id).join("icon.txt")).ok().and_then(|t| icon(&t));
        fs::write(app.join("icon.bin"), drawn.as_deref().unwrap_or(ICON))?;
        fs::write(app.join("bin/app"), program)?;
        Ok(Outcome::Ready(app))
    }

    /// Gli errori di cargo, se ce ne sono.
    fn cargo(&self, args: &[&str]) -> Result<Option<String>, Error> {
        let mut c = Command::new("cargo");
        c.args(args).args(["-q", "--color", "never"]).current_dir(&self.root);
        // Se l'officina parte da `cargo run`, le opzioni di quel giro non sono le sue.
        for (name, _) in std::env::vars() {
            if name.starts_with("CARGO_") && name != "CARGO_HOME" || matches!(name.as_str(), "RUSTFLAGS" | "RUSTC" | "RUSTDOC") {
                c.env_remove(name);
            }
        }
        let ran = run(c, BUILD_LIMIT)?;
        Ok(match ran.code {
            Some(0) => None,
            Some(_) => Some(cut(ran.err.trim())),
            None => Some("il compilatore non ha finito in cinque minuti".into()),
        })
    }
}

/// Un'icona scritta con le lettere, 32 × 32, portata a 64 × 64 sfumando: due pixel per byte. `None` se non è un'icona.
fn icon(text: &str) -> Option<Vec<u8>> {
    const N: usize = 32;
    let rows: Vec<Vec<u32>> = text.lines().map(|l| l.trim().chars().map(|c| if c == '.' { 0 } else { c.to_digit(16).unwrap_or(0) }).collect()).filter(|r: &Vec<u32>| !r.is_empty()).collect();
    if rows.len() != N || rows.iter().any(|r| r.len() != N) || rows.iter().flatten().all(|&v| v == 0) {
        return None;
    }
    // Ogni punto nuovo sta a un quarto del vecchio: pesa tre contro uno sui due assi.
    let axis = |i: usize| (i / 2, (i / 2 + i % 2 * 2).checked_sub(1).filter(|&k| k < N));
    let at = |y: Option<usize>, x: Option<usize>| y.zip(x).map_or(0, |(y, x)| rows[y][x]);
    let point = |y: usize, x: usize| {
        let ((y, y2), (x, x2)) = (axis(y), axis(x));
        (9 * rows[y][x] + 3 * at(y2, Some(x)) + 3 * at(Some(y), x2) + at(y2, x2) + 8) / 16
    };
    Some((0..4 * N * N).step_by(2).map(|i| (point(i / 64, i % 64) << 4 | point(i / 64, i % 64 + 1)) as u8).collect())
}

/// Scrive solo se è cambiato: cargo guarda le date, e rifarebbe tutto.
fn put(path: &Path, data: &[u8]) -> Result<(), Error> {
    if fs::read(path).ok().as_deref() != Some(data) {
        fs::write(path, data)?;
    }
    Ok(())
}

/// L'inizio, se è troppo lungo: il primo errore è quello che conta.
fn cut(s: &str) -> String {
    let mut end = s.len().min(TEXT);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    if end == s.len() { s.into() } else { format!("{}\n[…]", &s[..end]) }
}

fn forbidden(root: &Path, dir: &Path, bad: &mut Vec<(String, usize, &'static str)>) -> Result<(), Error> {
    for e in fs::read_dir(dir)? {
        let path = e?.path();
        if path.is_dir() {
            forbidden(root, &path, bad)?;
        } else if path.extension().is_some_and(|x| x == "rs") {
            let file = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let text = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                bad.extend(FORBIDDEN.iter().filter(|f| code.contains(*f)).map(|f| (file.clone(), n + 1, *f)));
            }
        }
    }
    Ok(())
}

struct Ran {
    /// `None`: fermato perché non finiva.
    code: Option<i32>,
    out: String,
    err: String,
}

fn run(mut c: Command, limit: Duration) -> Result<Ran, Error> {
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    fn read(mut from: impl io::Read + Send + 'static) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let mut all = Vec::new();
            let _ = from.read_to_end(&mut all);
            String::from_utf8_lossy(&all).into_owned()
        })
    }
    let (out, err) = (read(child.stdout.take().unwrap()), read(child.stderr.take().unwrap()));
    let start = Instant::now();
    let code = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status.code().unwrap_or(-1));
        }
        if start.elapsed() > limit {
            child.kill()?;
            child.wait()?;
            break None;
        }
        thread::sleep(Duration::from_millis(10));
    };
    Ok(Ran { code, out: out.join().unwrap_or_default(), err: err.join().unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i_nomi_brevi() {
        for good in ["orologio", "gioco2"] {
            assert!(check(good).is_ok());
        }
        for bad in ["", "a", "../fuori", "Orologio", "due parole", "2gioco", "è", "unnomemoltopiulungodiventiquattro"] {
            assert!(check(bad).is_err(), "{bad}");
        }
        assert_eq!(title(" Gioco\nnuovo\tbello "), "Gioconuovobello");
    }

    #[test]
    fn un_icona_scritta_a_lettere() {
        let mut lines = vec![".".repeat(32); 32];
        lines[0] = "f".to_owned() + &".".repeat(31);
        let i = icon(&lines.join("\r\n")).unwrap();
        assert_eq!(i.len(), ICON.len());
        // L'angolo in alto a sinistra, sfumato verso il basso e verso destra.
        assert_eq!((i[0], i[1], i[32], i[64]), (0x88, 0x30, 0x88, 0x33));
        assert!(icon("ciao").is_none() && icon(&vec![".".repeat(32); 32].join("\n")).is_none());
    }

    #[test]
    fn il_testo_lungo_si_taglia_senza_rompere_le_lettere() {
        let long = "è".repeat(TEXT);
        assert!(cut(&long).starts_with("èè") && cut(&long).len() < TEXT + 10);
        assert_eq!(cut("breve"), "breve");
    }
}
