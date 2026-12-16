//! Ciò che un'app può chiedere, e ciò che può sbagliare.

use rusty_abi::{Error, file::*};
use rusty_files::{
    Ask, Data,
    pc::{Reader, Service},
};

struct Session(Service);

impl Session {
    fn new(reader: &Reader) -> Self {
        Self(Service::start(reader.clone(), || ()))
    }

    fn ask(&self, ask: Ask) -> Result<Answer, Error> {
        let a = self.0.ask(ask);
        Error::check(a.error).map(|_| a)
    }

    fn path(&self, op: u32, path: &str) -> Result<Answer, Error> {
        self.ask(Ask { op, path, ..Ask::default() })
    }

    fn put(&self, path: &str, data: &[u8]) -> Result<Answer, Error> {
        let file = self.ask(Ask { op: CREATE, path, at: data.len() as u64, ..Ask::default() })?.value;
        for piece in data.chunks(10_000) {
            self.ask(Ask { op: WRITE, file, data: Data::From(piece), ..Ask::default() })?;
        }
        self.ask(Ask { op: COMMIT, file, path, ..Ask::default() })
    }

    fn get(&self, path: &str) -> Result<Vec<u8>, Error> {
        let a = self.path(OPEN, path)?;
        let mut all = vec![0; a.size as usize + 100];
        let n = self.ask(Ask { op: READ, file: a.value, data: Data::To(&mut all), ..Ask::default() })?.value as usize;
        self.ask(Ask { op: CLOSE, file: a.value, ..Ask::default() })?;
        all.truncate(n);
        Ok(all)
    }

    /// I nomi, con `/` in fondo alle cartelle. `room`: quanta memoria per volta.
    fn list(&self, path: &str, room: usize) -> Result<Vec<String>, Error> {
        let file = self.path(OPEN, path)?.value;
        let (mut names, mut data) = (vec![], vec![0xAA; room]);
        loop {
            let n = self.ask(Ask { op: NEXT, file, data: Data::To(&mut data), ..Ask::default() })?.value as usize;
            if n == 0 {
                break;
            }
            let mut rest = &data[..n];
            while let Some((head, tail)) = rest.split_first_chunk() {
                let e = Entry::from_bytes(head);
                let folder = if e.flags as u32 & IS_FOLDER != 0 { "/" } else { "" };
                names.push(String::from_utf8(tail[..e.name as usize].to_vec()).unwrap() + folder);
                rest = &rest[Entry::span(e.name as usize)..];
            }
        }
        self.ask(Ask { op: CLOSE, file, ..Ask::default() })?;
        names.sort();
        Ok(names)
    }
}

#[test]
fn a_day_of_work() {
    let reader = Reader::blank(16);
    let s = Session::new(&reader);
    let card = s.path(CARD, "").unwrap();
    assert_eq!((card.flags, card.size), (1, 16 << 20));
    let mut label = [0; 64];
    let v = s.ask(Ask { op: VOLUME, file: 1, data: Data::To(&mut label), ..Ask::default() }).unwrap();
    assert_eq!((&label[..v.value as usize], v.flags), (b"RUSTY".as_slice(), WRITABLE));
    let free = || s.ask(Ask { op: FREE, file: 1, ..Ask::default() }).unwrap().size;
    let before = free();

    s.path(FOLDER, "1/foto").unwrap();
    s.path(FOLDER, "1/foto/mare è bello").unwrap();
    let big: Vec<u8> = (0..300_000u32).map(|i| (i * 7 >> 3) as u8).collect();
    s.put("1/foto/Mare è bello/onda.jpg", &big).unwrap();
    s.put("1/vuoto", b"").unwrap();
    assert_eq!(s.get("/1/FOTO/mare è bello/ONDA.JPG").unwrap(), big);
    for room in [48, 100, 4096] {
        assert_eq!(s.list("1", room).unwrap(), ["foto/", "vuoto"]);
    }
    assert!(free() < before);

    assert_eq!(s.ask(Ask { op: MOVE, path: "1/foto", to: "1/foto/mare è bello/x", ..Ask::default() }), Err(Error::Refused));
    s.ask(Ask { op: MOVE, path: "1/foto/mare è bello", to: "1/estate", ..Ask::default() }).unwrap();
    assert_eq!(s.list("1/estate", 4096).unwrap(), ["onda.jpg"]);
    assert_eq!(s.path(REMOVE, "1/estate"), Err(Error::Refused));
    for gone in ["1/estate/onda.jpg", "1/estate", "1/foto", "1/vuoto"] {
        s.path(REMOVE, gone).unwrap();
    }
    assert_eq!(free(), before);
}

#[test]
fn nothing_is_replaced_by_mistake() {
    let s = Session::new(&Reader::blank(16));
    s.put("1/a", b"uno").unwrap();
    let file = s.ask(Ask { op: CREATE, path: "1/a", ..Ask::default() }).unwrap().value;
    s.ask(Ask { op: WRITE, file, data: Data::From(b"due"), ..Ask::default() }).unwrap();
    assert_eq!(s.ask(Ask { op: COMMIT, file, path: "1/A", ..Ask::default() }), Err(Error::Exists));
    // Il file in preparazione è ancora lì: basta un altro nome. E la data si può portare da un altro file.
    let when = s.path(OPEN, "1/a").unwrap().changed - (3 << 25);
    s.ask(Ask { op: COMMIT, file, path: "1/b", at: when as u64, ..Ask::default() }).unwrap();
    assert_eq!((s.get("1/a").unwrap(), s.get("1/b").unwrap()), (b"uno".to_vec(), b"due".to_vec()));
    assert_eq!(s.path(OPEN, "1/b").unwrap().changed, when);
}

#[test]
fn a_file_is_replaced_only_by_who_asks() {
    let s = Session::new(&Reader::blank(16));
    s.put("1/a", b"uno").unwrap();
    s.path(FOLDER, "1/cartella").unwrap();
    let draft = |text: &'static [u8]| {
        let file = s.ask(Ask { op: CREATE, path: "1", ..Ask::default() }).unwrap().value;
        s.ask(Ask { op: WRITE, file, data: Data::From(text), ..Ask::default() }).unwrap();
        file
    };
    let file = draft(b"due, e molto di piu");
    assert_eq!(s.ask(Ask { op: REPLACE, file, path: "1/cartella", ..Ask::default() }), Err(Error::Exists));
    s.ask(Ask { op: REPLACE, file, path: "1/A", ..Ask::default() }).unwrap();
    assert_eq!(s.get("1/a").unwrap(), b"due, e molto di piu");
    let file = draft(b"tre");
    s.ask(Ask { op: REPLACE, file, path: "1/nuovo", ..Ask::default() }).unwrap();
    assert_eq!(s.get("1/nuovo").unwrap(), b"tre");
}

#[test]
fn mistakes_have_a_name() {
    let s = Session::new(&Reader::blank(16));
    s.put("1/a", b"uno").unwrap();
    let a = s.path(OPEN, "1/a").unwrap().value;
    let root = s.path(OPEN, "1").unwrap().value;
    for (wrong, ask) in [
        (Error::NotFound, Ask { op: OPEN, path: "2/a", ..Ask::default() }),
        (Error::NotFound, Ask { op: OPEN, path: "a", ..Ask::default() }),
        (Error::NotFound, Ask { op: OPEN, path: "0", ..Ask::default() }),
        (Error::NotFound, Ask { op: OPEN, path: "", ..Ask::default() }),
        (Error::NotFound, Ask { op: OPEN, path: "1/a/b", ..Ask::default() }),
        (Error::NotFound, Ask { op: FREE, file: 9, ..Ask::default() }),
        (Error::NotFound, Ask { op: READ, file: a + 8, ..Ask::default() }),
        (Error::NotFound, Ask { op: CLOSE, file: u32::MAX, ..Ask::default() }),
        (Error::Value, Ask { op: READ, file: a, ..Ask::default() }),
        (Error::Value, Ask { op: READ, file: a, data: Data::From(b"x"), ..Ask::default() }),
        (Error::Value, Ask { op: READ, file: root, data: Data::To(&mut [0; 64]), ..Ask::default() }),
        (Error::Value, Ask { op: NEXT, file: a, data: Data::To(&mut [0; 64]), ..Ask::default() }),
        (Error::Value, Ask { op: NEXT, file: root, data: Data::To(&mut [0; 8]), ..Ask::default() }),
        (Error::Value, Ask { op: WRITE, file: a, data: Data::From(b"x"), ..Ask::default() }),
        (Error::Value, Ask { op: COMMIT, file: a, path: "1/c", ..Ask::default() }),
        (Error::Refused, Ask { op: COMMIT, file: a, path: "2/c", ..Ask::default() }),
        (Error::Refused, Ask { op: MOVE, path: "1/a", to: "2/a", ..Ask::default() }),
        (Error::Name, Ask { op: FOLDER, path: "1/che?", ..Ask::default() }),
        (Error::Name, Ask { op: FOLDER, path: "1", ..Ask::default() }),
        (Error::Exists, Ask { op: FOLDER, path: "1/A", ..Ask::default() }),
        (Error::Unknown, Ask { op: 77, ..Ask::default() }),
    ] {
        let what = (ask.op, ask.file, ask.path.to_string());
        assert_eq!(s.ask(ask), Err(wrong), "{what:?}");
    }
    // Un numero chiuso non si riusa per un altro file.
    s.ask(Ask { op: CLOSE, file: a, ..Ask::default() }).unwrap();
    let again = s.path(OPEN, "1/a").unwrap().value;
    assert_ne!(a, again);
    assert_eq!(s.ask(Ask { op: READ, file: a, data: Data::To(&mut [0; 64]), ..Ask::default() }), Err(Error::NotFound));
    // Più di tanti non si aprono.
    let open = (0..20).take_while(|_| s.path(OPEN, "1/a").is_ok()).count();
    assert_eq!(open, OPEN_MOST - 2);
    assert_eq!(s.path(OPEN, "1/a"), Err(Error::Busy));
}

#[test]
fn the_card_can_leave_at_any_moment() {
    let reader = Reader::blank(16);
    let s = Session::new(&reader);
    s.put("1/a", b"uno").unwrap();
    let a = s.path(OPEN, "1/a").unwrap().value;
    let id = s.path(CARD, "").unwrap().value;
    let card = reader.insert(None);
    assert_eq!(s.path(CARD, ""), Err(Error::Gone));
    assert_eq!(s.path(OPEN, "1/a"), Err(Error::Gone));
    reader.insert(card);
    assert_ne!(s.path(CARD, "").unwrap().value, id, "è un'altra storia, e si vede");
    assert_eq!(s.ask(Ask { op: READ, file: a, data: Data::To(&mut [0; 64]), ..Ask::default() }), Err(Error::NotFound));
    assert_eq!(s.get("1/a").unwrap(), b"uno");
}

#[test]
fn two_volumes_take_turns() {
    // Una tabella MBR con due volumi da 8 MB.
    let mut card = vec![0u8; 20 << 20];
    for (i, start) in [2048u32, 2048 + 16384].into_iter().enumerate() {
        let inside = Reader::blank(8).insert(None).unwrap();
        // Il volume dentro quella scheda: si copia senza la sua tabella.
        let at = u32::from_le_bytes(inside[454..458].try_into().unwrap()) as usize * 512;
        let len = inside.len() - at;
        card[start as usize * 512..][..len].copy_from_slice(&inside[at..]);
        let row = &mut card[446 + 16 * i..][..16];
        row[4] = 7;
        row[8..12].copy_from_slice(&start.to_le_bytes());
        row[12..].copy_from_slice(&(len as u32 / 512).to_le_bytes());
    }
    card[510..512].copy_from_slice(&[0x55, 0xAA]);
    let reader = Reader::default();
    reader.insert(Some(card));
    let s = Session::new(&reader);
    assert_eq!(s.path(CARD, "").unwrap().flags, 2);
    s.put("1/a", b"nel primo").unwrap();
    s.put("2/a", b"nel secondo").unwrap();
    let (one, two) = (s.path(OPEN, "1/a").unwrap().value, s.path(OPEN, "2/a").unwrap().value);
    for _ in 0..3 {
        for (file, text) in [(one, "nel primo"), (two, "nel secondo")] {
            let mut data = [0; 64];
            let n = s.ask(Ask { op: READ, file, data: Data::To(&mut data), ..Ask::default() }).unwrap().value as usize;
            assert_eq!(&data[..n], text.as_bytes());
        }
    }
    // Chi prepara un file nell'uno e intanto legge dall'altro non perde niente.
    let draft = s.ask(Ask { op: CREATE, path: "2/copia", ..Ask::default() }).unwrap().value;
    for n in 0..40 {
        let mut data = [0; 10];
        s.ask(Ask { op: READ, file: one, data: Data::To(&mut data), ..Ask::default() }).unwrap();
        s.ask(Ask { op: WRITE, file: draft, data: Data::From(&data), ..Ask::default() }).unwrap();
        s.path(FOLDER, &format!("1/{n}")).unwrap();
        s.path(FOLDER, &format!("2/{n}")).unwrap();
    }
    s.ask(Ask { op: COMMIT, file: draft, path: "2/copia", ..Ask::default() }).unwrap();
    assert_eq!(s.get("2/copia").unwrap(), b"nel primo\0".repeat(40));
    assert_eq!(s.get("1/a").unwrap(), b"nel primo");
}

#[test]
fn any_request_gets_an_answer() {
    let reader = Reader::blank(8);
    let s = Session::new(&reader);
    let mut x = 88_172_645_463_325_252u64;
    let mut roll = |n: u64| {
        (x ^= x << 13, x ^= x >> 7, x ^= x << 17);
        x % n
    };
    let names = ["1", "1/a", "1/b", "1/a/b", "1/a/b/c", "", "/", "1//a", "2/a", "1/..", "1/a/../b", "é", "1/\u{0}", "1/lungo lungo lungo lungo lungo"];
    let mut known = vec![0; 8];
    let mut good = 0;
    for turn in 0..20_000 {
        let (mut to, from) = (vec![0; roll(3000) as usize], vec![7; roll(3000) as usize]);
        let file = if roll(4) == 0 { roll(1 << 33) as u32 } else { known[roll(8) as usize] };
        let ask = Ask {
            op: roll(14) as u32,
            file,
            path: names[roll(names.len() as u64) as usize],
            to: names[roll(names.len() as u64) as usize],
            data: match roll(3) {
                0 => Data::None,
                1 => Data::To(&mut to),
                _ => Data::From(&from),
            },
            at: [0, 1, 4096, 1 << 40, u64::MAX][roll(5) as usize],
        };
        let op = ask.op;
        if let Ok(a) = s.ask(ask) {
            good += 1;
            if matches!(op, OPEN | CREATE) {
                known[turn % 8] = a.value;
            }
        }
    }
    assert!(good > 2000, "{good}");
    assert!(s.list("1", 4096).is_ok() || s.path(OPEN, "1") == Err(Error::Busy));
}

#[test]
fn the_system_folder_is_only_read() {
    let s = Session::new(&Reader::blank(16));
    s.put("1/nota", b"ciao").unwrap();
    s.path(FOLDER, "1/mia").unwrap();
    for path in ["1/rusty-thing", "/1//Rusty-Thing", "1/rusty-thing/sistema.bin", "1/rusty-thing./x"] {
        assert_eq!(s.path(FOLDER, path).unwrap_err(), Error::Refused, "{path}");
        assert_eq!(s.path(REMOVE, path).unwrap_err(), Error::Refused, "{path}");
        assert_eq!(s.put(path, b"x").unwrap_err(), Error::Refused, "{path}");
        assert_eq!(s.ask(Ask { op: MOVE, path: "1/nota", to: path, ..Ask::default() }).unwrap_err(), Error::Refused, "{path}");
        assert_eq!(s.ask(Ask { op: MOVE, path, to: "1/altro", ..Ask::default() }).unwrap_err(), Error::Refused, "{path}");
    }
    let file = s.ask(Ask { op: CREATE, path: "1/nuovo", at: 1, ..Ask::default() }).unwrap().value;
    assert_eq!(s.ask(Ask { op: COMMIT, file, path: "1/rusty-thing/x", ..Ask::default() }).unwrap_err(), Error::Refused);
    // Lo stesso nome altrove è dell'utente.
    s.path(FOLDER, "1/mia/rusty-thing").unwrap();
    s.path(FOLDER, "1/rusty-thing 2").unwrap();
    assert_eq!(s.get("1/nota").unwrap(), b"ciao");
}
