//! Un'app è una cartella `nome.app`, non un file solo:
//!
//! ```text
//! orologio.app/
//!   app.toml      la scheda: chi è, che versione, quale programma avviare
//!   icon.bin      64 × 64 pixel, 4 bit di copertura l'uno, due per byte
//!   bin/          uno o più programmi; `main` dice quale parte
//!   lib/          i moduli di cui ha bisogno, suoi e di nessun altro
//!   res/          immagini, suoni, testi
//! ```
//!
//! Obbligatorie sono solo le prime due voci. Più app si raggruppano in una suite, un'altra cartella:
//!
//! ```text
//! ufficio.suite/
//!   suite.toml    la scheda: chi è, e che cosa manca perché funzioni
//!   icon.bin
//!   lib/          i moduli in comune tra le sue app
//!   note.app/  fogli.app/
//! ```
//!
//! Un'app cerca un modulo prima nella sua `lib`, poi in quella della suite. Una suite contiene solo app:
//! con un livello solo, ogni cosa è al massimo a due tocchi.
//!
//! Le schede sono un sottoinsieme di TOML senza virgolette: una `chiave = valore` per riga, `#` per i
//! commenti. Le chiavi sconosciute si saltano, così una scheda scritta per un sistema più nuovo si legge
//! lo stesso.

#![no_std]

/// Lato dell'icona, in pixel.
pub const ICON_SIDE: usize = 64;
pub const ICON_BYTES: usize = ICON_SIDE * ICON_SIDE / 2;

/// Il programma che parte toccando l'icona.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Main<'a> {
    /// Una pagina del sistema, per nome: `main = system:wifi`.
    System(&'a str),
    /// Un file della cartella: `main = bin/orologio`.
    File(&'a str),
}

impl<'a> Main<'a> {
    fn parse(value: &'a str) -> Result<Self, Error> {
        match value.strip_prefix("system:") {
            Some(page) => Ok(Self::System(page)),
            None if inside(value) => Ok(Self::File(value)),
            None => Err(Error::Outside),
        }
    }
}

/// La scheda dell'app.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Manifest<'a> {
    /// Unico tra tutte le app, e sempre lo stesso tra una versione e l'altra.
    pub id: &'a str,
    pub name: &'a str,
    /// Il nome in inglese, se è diverso.
    pub name_en: Option<&'a str>,
    pub version: &'a str,
    pub main: Main<'a>,
    pub quota: Quota,
    pub opens: Opens<'a>,
}

/// `opens = pdf epub`: i tipi di file che l'app sa aprire, come finiscono i loro nomi.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Opens<'a>(pub &'a str);

impl Opens<'_> {
    /// Apre il file con questo nome. Maiuscole e minuscole sono la stessa cosa.
    pub fn file(&self, name: &str) -> bool {
        let kind = name.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map_or("", |(_, kind)| kind);
        !kind.is_empty() && self.0.split_ascii_whitespace().any(|k| k.eq_ignore_ascii_case(kind))
    }
}

/// Ciò che serve per far partire un'app.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Launch<'a> {
    pub id: &'a str,
    pub quota: Quota,
    /// La sua cartella sulla microSD, da `1/App`; vuota se il programma è nel sistema.
    pub place: &'a str,
    /// Il programma, nella cartella.
    pub file: &'a str,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Questa chiave vuole un numero intero di KB, da 1 a 32768.
    Number(&'static str),
    /// Questa chiave vuole `yes` o `no`.
    Choice(&'static str),
    /// La riga, contando da 1, non è `chiave = valore`.
    Line(usize),
    /// Manca questa chiave, o è vuota.
    Missing(&'static str),
    /// `main` esce dalla cartella dell'app.
    Outside,
}

/// Le voci di una scheda, ancora da controllare.
#[derive(Default)]
struct Fields<'a> {
    id: Option<&'a str>,
    name: Option<&'a str>,
    name_en: Option<&'a str>,
    version: Option<&'a str>,
    main: Option<&'a str>,
    needs: Option<&'a str>,
    needs_en: Option<&'a str>,
    stack: Option<&'a str>,
    stack_helper: Option<&'a str>,
    memory: Option<&'a str>,
    card: Option<&'a str>,
    camera: Option<&'a str>,
    mic: Option<&'a str>,
    net: Option<&'a str>,
    opens: Option<&'a str>,
}

/// Un permesso: `yes`, o `no` come quando non c'è.
fn permit(key: &'static str, value: Option<&str>) -> Result<bool, Error> {
    match value {
        None | Some("no") => Ok(false),
        Some("yes") => Ok(true),
        Some(_) => Err(Error::Choice(key)),
    }
}

/// Un numero di KB, o `usual` se la chiave non c'è.
fn kilobytes(key: &'static str, value: Option<&str>, usual: u32) -> Result<u32, Error> {
    value.map_or(Ok(usual), |v| v.parse().ok().filter(|n| (1..=32 << 10).contains(n)).ok_or(Error::Number(key)))
}

impl<'a> Fields<'a> {
    fn read(text: &'a str) -> Result<Self, Error> {
        let mut f = Self::default();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or(Error::Line(i + 1))?;
            let value = Some(value.trim()).filter(|v| !v.is_empty());
            match key.trim() {
                "id" => f.id = value,
                "name" => f.name = value,
                "name.en" => f.name_en = value,
                "version" => f.version = value,
                "main" => f.main = value,
                "stack" => f.stack = value,
                "stack.helper" => f.stack_helper = value,
                "memory" => f.memory = value,
                "card" => f.card = value,
                "camera" => f.camera = value,
                "mic" => f.mic = value,
                "net" => f.net = value,
                "opens" => f.opens = value,
                "needs" => f.needs = value,
                "needs.en" => f.needs_en = value,
                _ => {}
            }
        }
        Ok(f)
    }
}

impl<'a> Manifest<'a> {
    pub fn parse(text: &'a str) -> Result<Self, Error> {
        let f = Fields::read(text)?;
        let main = Main::parse(f.main.ok_or(Error::Missing("main"))?)?;
        Ok(Self {
            id: f.id.ok_or(Error::Missing("id"))?,
            name: f.name.ok_or(Error::Missing("name"))?,
            name_en: f.name_en,
            version: f.version.ok_or(Error::Missing("version"))?,
            main,
            opens: Opens(f.opens.unwrap_or_default()),
            quota: {
                let stack = kilobytes("stack", f.stack, Quota::USUAL.stack)?;
                Quota {
                    stack,
                    helper: kilobytes("stack.helper", f.stack_helper, stack)?,
                    memory: kilobytes("memory", f.memory, Quota::USUAL.memory)?,
                    card: permit("card", f.card)?,
                    camera: permit("camera", f.camera)?,
                    mic: permit("mic", f.mic)?,
                    net: permit("net", f.net)?,
                }
            },
        })
    }
}

/// Che cosa vuole un programma dal sistema. Chi non lo scrive ha [`Quota::USUAL`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Quota {
    /// `stack`, in KB: la pila di ognuno dei due fili, nella RAM interna, che è poca: lì ogni funzione tiene i suoi conti.
    pub stack: u32,
    /// `stack.helper`, in KB: la pila del secondo filo, l'aiutante, se gliene basta meno; senza, è `stack`. La RAM interna
    /// risparmiata resta memoria veloce dell'app.
    pub helper: u32,
    /// `memory`, in KB: memoria libera in PSRAM. Si azzera a ogni apertura, 5 ms ogni MB: chiedere ciò che serve.
    pub memory: u32,
    /// `card = yes`: leggere e cambiare tutti i file della microSD.
    pub card: bool,
    /// `camera = yes`: accendere la camera, vederla e scattare. Si accende solo mentre l'app si vede.
    pub camera: bool,
    /// `mic = yes`: ascoltare il microfono. Si spegne da sé quando l'app si chiude.
    pub mic: bool,
    /// Può parlare con internet.
    pub net: bool,
}

impl Quota {
    pub const USUAL: Self = Self { stack: 16, helper: 16, memory: 2 << 10, card: false, camera: false, mic: false, net: false };
}

/// La scheda di una suite.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SuiteManifest<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub name_en: Option<&'a str>,
    /// Che cosa manca perché le sue app partano, in una riga. `None` se è pronta.
    pub needs: Option<&'a str>,
    pub needs_en: Option<&'a str>,
    /// Che cosa parte toccando la suite. `None`: l'app che ha nel fuoco.
    pub main: Option<Main<'a>>,
}

impl<'a> SuiteManifest<'a> {
    pub fn parse(text: &'a str) -> Result<Self, Error> {
        let f = Fields::read(text)?;
        Ok(Self { id: f.id.ok_or(Error::Missing("id"))?, name: f.name.ok_or(Error::Missing("name"))?, name_en: f.name_en, needs: f.needs, needs_en: f.needs_en, main: f.main.map(Main::parse).transpose()? })
    }
}

/// Un percorso relativo che non può uscire dalla cartella, nemmeno scritto alla maniera di Windows.
fn inside(path: &str) -> bool {
    !path.contains(['\\', ':']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// Un file della cartella.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct File<'a> {
    pub path: &'a str,
    pub bytes: u32,
}

/// Una cartella `.app` già trovata: da dove viene (flash, microSD, rete) non conta.
#[derive(Clone, Copy, Debug)]
pub struct Package<'a> {
    /// Il nome della cartella.
    pub folder: &'a str,
    pub manifest: &'a str,
    pub icon: &'a [u8; ICON_BYTES],
    pub files: &'a [File<'a>],
    /// Dove sta sulla microSD, da `1/App`; vuoto se fa parte del sistema.
    pub place: &'a str,
    /// Perché non può partire, se non può.
    pub flaw: Option<Flaw>,
}

/// Che cosa non va in una cartella copiata sulla microSD.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flaw {
    /// Manca `app.toml`.
    NoCard,
    /// `app.toml` non si legge.
    Card,
    /// Il programma di cui parla la scheda non c'è.
    NoProgram,
    /// Un'altra app ha lo stesso `id`.
    Twin,
}

impl Package<'_> {
    /// Quanto occupa la cartella.
    pub fn bytes(&self) -> u32 {
        self.files.iter().map(|f| f.bytes).sum()
    }
}

/// Una cartella `.suite`.
#[derive(Clone, Copy, Debug)]
pub struct Suite<'a> {
    pub folder: &'a str,
    pub manifest: &'a str,
    pub icon: &'a [u8; ICON_BYTES],
    /// La scheda, l'icona e i moduli in comune, senza i file delle app.
    pub files: &'a [File<'a>],
    pub apps: &'a [Package<'a>],
}

/// Ciò che può stare sulla schermata iniziale.
#[derive(Clone, Copy, Debug)]
pub enum Item<'a> {
    App(Package<'a>),
    Suite(Suite<'a>),
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    const GOOD: &str = "# prova\r\nid = it.prova\r\n\r\nname=Orologio\nname.en = Clock\nversion = 1.2.0\nmain = bin/orologio\nfuturo = boh\n";

    #[test]
    fn a_manifest_is_read_whole() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m, Manifest { id: "it.prova", name: "Orologio", name_en: Some("Clock"), version: "1.2.0", main: Main::File("bin/orologio"), quota: Quota::USUAL, opens: Opens("") });
        assert_eq!(Manifest::parse("id=a\nname=b\nversion=1\nmain=system:wifi").unwrap().main, Main::System("wifi"));
    }

    #[test]
    fn an_app_says_how_much_memory_it_wants() {
        let quota = |more: &str| Manifest::parse(&["id = a\nname = b\nversion = 1\nmain = x\n", more].concat()).map(|m| m.quota);
        assert_eq!(quota("stack = 48"), Ok(Quota { stack: 48, helper: 48, ..Quota::USUAL }));
        assert_eq!(quota("stack = 48\nstack.helper = 8"), Ok(Quota { stack: 48, helper: 8, ..Quota::USUAL }));
        assert_eq!(quota("memory = 8192"), Ok(Quota { memory: 8192, ..Quota::USUAL }));
        for bad in ["stack = 0", "stack = -1", "stack = tanta", "stack = 99999999999"] {
            assert_eq!(quota(bad), Err(Error::Number("stack")), "{bad}");
        }
    }

    #[test]
    fn the_card_must_be_asked_for() {
        let card = |more: &str| Manifest::parse(&["id = a\nname = b\nversion = 1\nmain = x\n", more].concat()).map(|m| m.quota.card);
        assert_eq!((card(""), card("card = no"), card("card = yes")), (Ok(false), Ok(false), Ok(true)));
        assert_eq!(card("card = forse"), Err(Error::Choice("card")));
        let camera = |more: &str| Manifest::parse(&["id = a\nname = b\nversion = 1\nmain = x\n", more].concat()).map(|m| m.quota.camera);
        assert_eq!((camera(""), camera("camera = yes")), (Ok(false), Ok(true)));
        let mic = |more: &str| Manifest::parse(&["id = a\nname = b\nversion = 1\nmain = x\n", more].concat()).map(|m| m.quota.mic);
        assert_eq!((mic(""), mic("mic = yes"), mic("mic = no")), (Ok(false), Ok(true), Ok(false)));
        assert_eq!(mic("mic = sì"), Err(Error::Choice("mic")));
    }

    #[test]
    fn an_app_says_which_files_it_opens() {
        let m = Manifest::parse("id = a\nname = b\nversion = 1\nmain = x\nopens = pdf  epub").unwrap();
        for good in ["1/Libri/a.PDF", "b.epub", "c.tar.pdf", ".pdf"] {
            assert!(m.opens.file(good), "{good}");
        }
        for bad in ["pdf", "a.pdfx", "a.", "1/x.pdf/a", "", "a.pdf epub"] {
            assert!(!m.opens.file(bad), "{bad}");
        }
        assert!(!Opens("").file("a."));
    }

    #[test]
    fn a_suite_needs_only_to_say_who_it_is() {
        assert_eq!(SuiteManifest::parse("id = a\nname = Ufficio\nneeds = carta"), Ok(SuiteManifest { id: "a", name: "Ufficio", name_en: None, needs: Some("carta"), needs_en: None, main: None }));
        assert_eq!(SuiteManifest::parse("id = a\nname = b\nmain = system:menu").map(|m| m.main), Ok(Some(Main::System("menu"))));
        assert_eq!(SuiteManifest::parse("id = a\nname = b\nmain = ../x"), Err(Error::Outside));
        assert_eq!(SuiteManifest::parse("name = Ufficio"), Err(Error::Missing("id")));
    }

    #[test]
    fn mistakes_are_named() {
        assert_eq!(Manifest::parse("id = a\nboh"), Err(Error::Line(2)));
        assert_eq!(Manifest::parse(""), Err(Error::Missing("main")));
        assert_eq!(Manifest::parse("id = a\nname =\nversion = 1\nmain = x"), Err(Error::Missing("name")));
    }

    #[test]
    fn the_program_stays_in_its_folder() {
        for bad in ["../altra.app/bin/x", "/bin/x", "bin/../../x", "bin//x", "C:/x", "bin\\..\\x", "./x", "bin/"] {
            let text = ["id = a", "name = b", "version = 1"].join("\n") + "\nmain = " + bad;
            assert_eq!(Manifest::parse(&text), Err(Error::Outside), "{bad}");
        }
    }
}
