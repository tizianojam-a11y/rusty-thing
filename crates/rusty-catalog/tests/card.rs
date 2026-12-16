//! Cartelle copiate su una scheda finta, e che cosa ne capisce il sistema.

use rusty_bundle::{Flaw, ICON_BYTES, Item, Main, Manifest, SuiteManifest};
use rusty_catalog::{Arena, Catalog, FOLDER, Halt, MOST, scan};
use rusty_fs::{BLOCK, Blank, Desk, Dir, Disk, DiskMut, Stamp, Time, Volume, renew};

struct Ram {
    data: Vec<u8>,
    /// Letture che restano prima che la scheda sparisca.
    left: usize,
}

impl Disk for Ram {
    type Error = ();
    fn blocks(&self) -> u64 {
        (self.data.len() / BLOCK) as u64
    }
    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), ()> {
        self.left = self.left.checked_sub(1).ok_or(())?;
        to.copy_from_slice(&self.data[at as usize * BLOCK..][..to.len()]);
        Ok(())
    }
}

impl DiskMut for Ram {
    fn write(&mut self, at: u64, from: &[u8]) -> Result<(), ()> {
        self.data[at as usize * BLOCK..][..from.len()].copy_from_slice(from);
        Ok(())
    }
}

const NOW: Stamp = Stamp { time: Time { year: 2026, month: 12, day: 16, hour: 10, minute: 0, second: 0 }, zone: None };

struct Card<'d>(Volume<'d, Ram>);

impl Card<'_> {
    fn dir(&mut self, path: &str) -> Dir {
        let root = self.0.root();
        if path.is_empty() { root } else { self.0.find(root, path).unwrap().dir().unwrap() }
    }

    /// Crea le cartelle che mancano.
    fn put(&mut self, path: &str, data: &[u8]) {
        let (folder, name) = path.rsplit_once('/').unwrap();
        let mut at = String::new();
        for part in folder.split('/') {
            let dir = self.dir(&at);
            if self.0.find(dir, part).is_err() {
                self.0.make_dir(&dir, part, NOW).unwrap();
            }
            at = if at.is_empty() { part.into() } else { format!("{at}/{part}") };
        }
        let dir = self.dir(&at);
        self.0.put(&dir, name, data, NOW).unwrap();
    }

    fn app(&mut self, at: &str, id: &str) {
        self.put(&format!("App/{at}/app.toml"), format!("id = {id}\r\nname = {id}\r\nversion = 1\r\nmain = bin/x\r\nopens = txt\r\n").as_bytes());
        self.put(&format!("App/{at}/icon.bin"), &[7; ICON_BYTES]);
        self.put(&format!("App/{at}/bin/x"), b"programma");
    }
}

fn with(f: impl FnOnce(&mut Card)) {
    let mut ram = Ram { data: vec![0; 32 << 20], left: usize::MAX };
    let part = renew(&mut ram, Blank { label: "", serial: 1, cluster: 0 }, &mut [0; 8192]).unwrap();
    let mut desk = Box::new(Desk::new());
    f(&mut Card(Volume::open(ram, part, &mut desk).unwrap()));
}

fn look<'a>(card: &mut Card, room: &'a mut [u8]) -> Catalog<'a> {
    scan(&mut card.0, 1, FOLDER, &mut Arena::new(room), &|id| id == "rusty.sd.files").unwrap()
}

#[test]
fn a_copied_folder_becomes_an_app() {
    with(|c| {
        let mut room = vec![0; 1 << 18];
        assert!(look(c, &mut room).suites.is_empty(), "una scheda vuota non ha app");
        c.app("note.app", "it.note");
        c.app("Ufficio.SUITE/Fogli.App", "it.fogli");
        c.app("Ufficio.SUITE/Lettere.app", "it.lettere");
        c.put("App/Ufficio.SUITE/suite.toml", "\u{FEFF}id = it.ufficio\nname = Ufficio".as_bytes());
        c.put("App/leggimi.txt", b"ciao");
        let found = look(c, &mut room);
        let [note] = found.loose else { panic!("{:?}", found.loose) };
        let m = Manifest::parse(note.manifest).unwrap();
        assert_eq!((m.id, m.main, note.place, note.flaw), ("it.note", Main::File("bin/x"), "1/App/note.app", None));
        assert!(m.opens.file("1/a.TXT"));
        assert_eq!(note.icon, &[7; ICON_BYTES]);
        let mut files: Vec<_> = note.files.iter().map(|f| (f.path, f.bytes)).collect();
        files.sort();
        assert_eq!(files[1..], [("bin/x", 9), ("icon.bin", 2048)]);
        let [Item::Suite(s)] = found.suites else { panic!() };
        assert_eq!(SuiteManifest::parse(s.manifest).unwrap().name, "Ufficio");
        assert_eq!(s.apps.iter().map(|a| a.place).collect::<Vec<_>>(), ["1/App/Ufficio.SUITE/Fogli.App", "1/App/Ufficio.SUITE/Lettere.app"]);
    });
}

#[test]
fn what_is_wrong_is_said() {
    with(|c| {
        c.app("a.app", "a");
        c.app("b.app", "a");
        c.app("c.app", "rusty.sd.files");
        c.put("App/d.app/leggimi.txt", b"");
        c.put("App/e.app/app.toml", b"\xFF\xFE\0");
        c.put("App/f.app/app.toml", b"id = f\nname = f\nversion = 1\nmain = system:wifi");
        c.put("App/g.app/app.toml", b"id = g\nname = g\nversion = 1\nmain = bin/manca");
        c.put("App/h.app/app.toml", &[b'#'; 5000]);
        c.put("App/i.app/app.toml", b"id = i\nname = i\nversion = 1\nmain = ../a.app/bin/x");
        c.put("App/j.app/app.toml", b"id = j\nname = j\nversion = 1\nmain = app.toml");
        c.put("App/j.app/icon.bin", b"corta");
        let mut room = vec![0; 1 << 18];
        let found = look(c, &mut room);
        let flaws: Vec<_> = found.loose.iter().map(|p| (p.folder, p.flaw)).collect();
        use Flaw::*;
        assert_eq!(
            flaws,
            [("a.app", None), ("b.app", Some(Twin)), ("c.app", Some(Twin)), ("d.app", Some(NoCard)), ("e.app", Some(NoCard)), ("f.app", Some(Card)), ("g.app", Some(NoProgram)), ("h.app", Some(NoCard)), ("i.app", Some(Card)), ("j.app", None)]
        );
        for p in found.loose {
            assert!(Manifest::parse(p.manifest).is_ok(), "{} si deve poter mostrare", p.folder);
        }
        assert!(found.loose[9].icon.iter().all(|&b| b == 0));
    });
}

#[test]
fn too_much_does_no_harm() {
    with(|c| {
        for n in 0..15 {
            c.app(&format!("app {n:02}.app"), &format!("id{n}"));
        }
        for n in 0..4 {
            c.app(&format!("s{n}.suite/x.app"), &format!("s{n}"));
        }
        let mut room = vec![0; 1 << 18];
        let found = look(c, &mut room);
        assert_eq!((found.loose.len(), found.suites.len()), (MOST, 4));
        // Con poca memoria se ne vedono meno, e basta.
        let mut most = 0;
        for kb in 0..64 {
            let mut room = vec![0; kb << 10];
            match scan(&mut c.0, 1, FOLDER, &mut Arena::new(&mut room), &|_| false) {
                Ok(found) => most = most.max(found.loose.len() + found.suites.len()),
                Err(Halt::Full) => {}
                Err(Halt::Disk(())) => panic!(),
            }
        }
        assert_eq!(most, MOST + 4);
    });
}

#[test]
fn a_card_pulled_out_is_told_from_an_empty_one() {
    with(|c| {
        c.app("a.app", "a");
        for left in 0..3 {
            c.0.disk().left = left;
            let mut room = vec![0; 1 << 16];
            assert!(matches!(scan(&mut c.0, 1, FOLDER, &mut Arena::new(&mut room), &|_| false), Err(Halt::Disk(()))), "dopo {left} letture");
        }
    });
}
