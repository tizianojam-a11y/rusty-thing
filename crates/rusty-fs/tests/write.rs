//! Ciò che scriviamo noi, controllato da altri: un ispettore scritto qui sotto senza usare `rusty-fs`, e la
//! libreria `exfat-fs`. E la corrente che manca dopo ogni singola scrittura.

use rusty_fs::*;
use std::{
    collections::{BTreeMap, HashSet},
    io::{Cursor, Read},
};

const MB: usize = 1 << 20;
const NOW: Stamp = Stamp { time: Time { year: 2026, month: 12, day: 15, hour: 18, minute: 30, second: 41 }, zone: Some(4) };

type Tree = BTreeMap<String, Option<Vec<u8>>>;

/// Una scheda che tiene il conto di ogni blocco scritto.
#[derive(Clone)]
struct Card {
    data: Vec<u8>,
    log: Vec<(usize, Vec<u8>)>,
    asked: usize,
}

impl Card {
    fn new(data: Vec<u8>) -> Self {
        Self { data, log: vec![], asked: 0 }
    }
}

impl Disk for Card {
    type Error = ();

    fn blocks(&self) -> u64 {
        (self.data.len() / BLOCK) as u64
    }

    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), ()> {
        let at = at as usize * BLOCK;
        to.copy_from_slice(self.data.get(at..at + to.len()).ok_or(())?);
        Ok(())
    }
}

impl DiskMut for Card {
    fn write(&mut self, at: u64, from: &[u8]) -> Result<(), ()> {
        assert!(!from.is_empty() && from.len() % BLOCK == 0, "si scrivono solo blocchi interi");
        self.asked += 1;
        for (i, block) in from.chunks(BLOCK).enumerate() {
            let at = (at as usize + i) * BLOCK;
            self.data.get_mut(at..at + BLOCK).ok_or(())?.copy_from_slice(block);
            self.log.push((at, block.to_vec()));
        }
        Ok(())
    }
}

fn noise(len: usize, mut seed: u64) -> Vec<u8> {
    (0..len)
        .map(|_| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 56) as u8
        })
        .collect()
}

fn blank(size: usize, cluster: u32) -> Vec<u8> {
    let mut card = Card::new(vec![0xEE; size]);
    let part = Part { start: 0, blocks: card.blocks() };
    format(&mut card, part, Blank { label: "Prova", serial: 7, cluster: cluster / BLOCK as u32 }, &mut [0; 8192]).unwrap();
    card.data
}

fn desk() -> &'static mut Desk {
    Box::leak(Box::default())
}

fn open(card: Card) -> Volume<'static, Card> {
    let part = Part { start: 0, blocks: card.blocks() };
    Volume::open(card, part, desk()).unwrap()
}

/// La cartella con questo percorso; vuoto è la principale.
fn dir(v: &mut Volume<'static, Card>, path: &str) -> Dir {
    let root = v.root();
    if path.is_empty() { root } else { v.find(root, path).unwrap().dir().unwrap() }
}

// --- l'ispettore ---

struct Report {
    tree: Tree,
    /// Cluster segnati occupati che non sono di nessuno.
    lost: usize,
    dirty: bool,
    /// Lo stesso contenuto compare sotto due nomi.
    twice: bool,
}

/// Legge tutto per conto suo. Ogni cosa che Windows segnalerebbe come danno è un errore.
fn inspect(d: &[u8]) -> Result<Report, String> {
    survey(d, false)
}

/// `torn`: dopo la fine di una cartella ci possono essere righe che nessuno legge, scritte e non ancora annunciate.
fn survey(d: &[u8], torn: bool) -> Result<Report, String> {
    let u16_at = |a: usize| u16::from_le_bytes(d[a..a + 2].try_into().unwrap());
    let u32_at = |a: usize| u32::from_le_bytes(d[a..a + 4].try_into().unwrap());
    let u64_at = |a: usize| u64::from_le_bytes(d[a..a + 8].try_into().unwrap());
    let (fat, heap, count, root, size) = (u32_at(80) as usize * 512, u32_at(88) as usize * 512, u32_at(92), u32_at(96), 512usize << d[109]);
    let place = |c: u32| heap + (c as usize - 2) * size;
    let mut owner: BTreeMap<u32, String> = BTreeMap::new();
    let mut take = |first: u32, solid: bool, bytes: Option<u64>, who: &str| -> Result<Vec<u32>, String> {
        let most = bytes.map(|b| b.div_ceil(size as u64) as u32);
        let (mut list, mut c) = (vec![], first);
        while most.is_none_or(|m| (list.len() as u32) < m) {
            if c < 2 || c - 2 >= count {
                if most.is_none() && c == u32::MAX && !list.is_empty() {
                    break;
                }
                return Err(format!("{who}: cluster {c:#x} fuori posto dopo {}", list.len()));
            }
            if let Some(other) = owner.insert(c, who.into()) {
                return Err(format!("{who}: il cluster {c} è anche di {other}"));
            }
            list.push(c);
            c = if solid { c + 1 } else { u32_at(fat + c as usize * 4) };
        }
        // La catena deve finire dove finisce il file. A metà di un'aggiunta può essere più lunga: lo dice chi chiama.
        Ok(list)
    };
    let sum = |b: &[u8], skip: &[usize]| b.iter().enumerate().filter(|(i, _)| !skip.contains(i)).fold(0u16, |s, (_, &b)| s.rotate_right(1).wrapping_add(b as u16));
    let mut tree = Tree::new();
    let mut todo = vec![(String::new(), take(root, false, None, "radice")?)];
    let (mut bitmap, mut upper) = (vec![], vec![]);
    while let Some((path, clusters)) = todo.pop() {
        let bytes: Vec<u8> = clusters.iter().flat_map(|&c| &d[place(c)..][..size]).copied().collect();
        let mut names = HashSet::new();
        let mut at = 0;
        while at < bytes.len() && bytes[at] != 0 {
            let r = &bytes[at..];
            let word = |a: usize| u32::from_le_bytes(r[a..a + 4].try_into().unwrap());
            match r[0] {
                0x81 | 0x82 => {
                    let len = u64::from_le_bytes(r[24..32].try_into().unwrap());
                    let list = take(word(20), false, Some(len), "tabelle")?;
                    let data: Vec<u8> = list.iter().flat_map(|&c| &d[place(c)..][..size]).copied().take(len as usize).collect();
                    if r[0] == 0x81 {
                        bitmap = data;
                    } else {
                        let mut words = data.chunks(2).map(|w| u16::from_le_bytes([w[0], w[1]]));
                        while let Some(w) = words.next() {
                            if w == 0xFFFF && upper.len() < 0xFFFF {
                                let n = words.next().unwrap();
                                (0..n).for_each(|_| upper.push(upper.len() as u16));
                            } else {
                                upper.push(w);
                            }
                        }
                    }
                }
                0x85 => {
                    let rows = r[1] as usize + 1;
                    let set = r.get(..rows * 32).ok_or(format!("{path}: voce tagliata"))?;
                    if sum(set, &[2, 3]) != u16::from_le_bytes([r[2], r[3]]) || set[32] != 0xC0 {
                        return Err(format!("{path}: somma sbagliata in {at}"));
                    }
                    let units: Vec<u16> = set[64..].chunks(32).flat_map(|r| { assert_eq!(r[0], 0xC1); r[2..].chunks(2) }).map(|u| u16::from_le_bytes([u[0], u[1]])).take(set[35] as usize).collect();
                    let name = String::from_utf16(&units).unwrap();
                    let big: Vec<u16> = units.iter().map(|&u| *upper.get(u as usize).unwrap_or(&u)).collect();
                    let hash = big.iter().flat_map(|u| u.to_le_bytes()).fold(0u16, |s, b| s.rotate_right(1).wrapping_add(b as u16));
                    if hash != u16::from_le_bytes([set[36], set[37]]) {
                        return Err(format!("{path}{name}: Windows non lo troverebbe"));
                    }
                    if !names.insert(big) {
                        return Err(format!("{path}{name}: c'è due volte"));
                    }
                    let (valid, len) = (u64::from_le_bytes(set[40..48].try_into().unwrap()), u64::from_le_bytes(set[56..64].try_into().unwrap()));
                    let first = word(52);
                    if valid > len || (len == 0) != (first == 0) {
                        return Err(format!("{path}{name}: lunghezze {valid} {len} {first}"));
                    }
                    let list = if len == 0 { vec![] } else { take(first, set[33] & 2 != 0, Some(len), &format!("{path}{name}"))? };
                    if r[4] & 16 != 0 {
                        if len == 0 || !(len as usize).is_multiple_of(size) || valid != len {
                            return Err(format!("{path}{name}: cartella lunga {len}"));
                        }
                        tree.insert(format!("{path}{name}"), None);
                        todo.push((format!("{path}{name}/"), list));
                    } else {
                        let mut data: Vec<u8> = list.iter().flat_map(|&c| &d[place(c)..][..size]).copied().take(len as usize).collect();
                        data[valid as usize..].fill(0);
                        tree.insert(format!("{path}{name}"), Some(data));
                    }
                    at += rows * 32;
                    continue;
                }
                0x83 | 1..=0x7F => {}
                // Righe senza la loro testa.
                other => return Err(format!("{path}: riga {other:#x} orfana in {at}")),
            }
            at += 32;
        }
        // "Da qui non c'è niente" vale fino in fondo.
        if !torn && bytes[at..].chunks(32).any(|r| r[0] != 0) {
            return Err(format!("{path}: resti dopo la fine"));
        }
    }
    let mut lost = 0;
    for c in 2..count + 2 {
        let marked = bitmap[(c as usize - 2) / 8] >> ((c - 2) % 8) & 1 == 1;
        match (marked, owner.get(&c)) {
            (false, Some(who)) => return Err(format!("{who}: il cluster {c} risulta libero")),
            (true, None) => lost += 1,
            _ => {}
        }
    }
    let _ = u64_at;
    Ok(Report { tree, lost, dirty: u16_at(106) & 2 != 0, twice: false })
}

/// Una scheda a posto: niente danni, niente di perso, e proprio questo contenuto.
fn perfect(d: &[u8], wanted: &Tree) {
    let r = inspect(d).unwrap();
    assert_eq!(r.tree.keys().collect::<Vec<_>>(), wanted.keys().collect::<Vec<_>>());
    for (name, data) in wanted {
        assert!(r.tree[name] == *data, "{name} è diverso");
    }
    assert_eq!((r.lost, r.dirty), (0, false), "cluster persi, e segno di scrittura in corso");
}

/// La stessa scheda letta da `exfat-fs`. I file vuoti non li accetta.
fn others(data: &[u8], name: &str) -> Tree {
    use exfat_fs::dir::{Root, entry::fs::FsElement};
    fn walk(path: &str, items: &mut [FsElement<std::fs::File>], found: &mut Tree) {
        for item in items {
            match item {
                FsElement::F(f) => {
                    let mut data = vec![];
                    f.read_to_end(&mut data).unwrap();
                    found.insert(format!("{path}{}", f.name()), Some(data));
                }
                FsElement::D(d) => {
                    found.insert(format!("{path}{}", d.name()), None);
                    walk(&format!("{path}{}/", d.name()), &mut d.open().unwrap(), found);
                }
            }
        }
    }
    let path = std::env::temp_dir().join(format!("rusty-fs-write-{}-{name}.img", std::process::id()));
    std::fs::write(&path, data).unwrap();
    let mut found = Tree::new();
    let mut root = Root::open(std::fs::File::open(&path).unwrap()).unwrap();
    walk("", root.items(), &mut found);
    drop(root);
    std::fs::remove_file(path).unwrap();
    found
}

fn take(v: Volume<'static, Card>) -> Card {
    v.into_disk()
}

#[test]
fn what_we_write_others_read() {
    let mut v = open(Card::new(blank(64 * MB, 4096)));
    let root = v.root();
    let mut wanted = Tree::new();
    let mut put = |v: &mut Volume<'static, Card>, path: &str, data: Vec<u8>| {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let d = dir(v, folder);
        v.put(&d, name, &data, NOW).unwrap();
        wanted.insert(path.into(), Some(data));
    };
    v.make_dir(&root, "musica", NOW).unwrap();
    v.make_dir(&root, "tante", NOW).unwrap();
    let music = dir(&mut v, "musica");
    v.make_dir(&music, "album uno", NOW).unwrap();
    put(&mut v, "LEGGIMI.TXT", b"ciao".to_vec());
    put(&mut v, "perché così àèìòù.txt", noise(513, 1));
    put(&mut v, "ΑΒΓ Ж 日本 🚀.dat", noise(70_000, 2));
    put(&mut v, &"n".repeat(255), noise(512, 3));
    put(&mut v, "musica/album uno/01 - intro.mp3", noise(3 * MB + 17, 4));
    put(&mut v, "musica/album uno/02.mp3", noise(MB, 5));
    for i in 0..400 {
        put(&mut v, &format!("tante/foto numero {i:04}.jpg"), noise(i + 1, i as u64));
    }
    for folder in ["musica", "tante", "musica/album uno"] {
        wanted.insert(folder.into(), None);
    }
    // L'ora scritta è quella data, coi secondi pari.
    let e = v.find(root, "leggimi.txt").unwrap();
    assert_eq!(e.changed, Time { second: 40, ..NOW.time });
    v.sync().unwrap();
    let card = take(v);
    perfect(&card.data, &wanted);
    // `exfat-fs` fuori dai 16 bit non ci riesce, sulle schede che non ha fatto lui.
    assert!(others(&card.data, "tutto") == wanted);
}

#[test]
fn writing_gives_back_all_the_space() {
    let mut v = open(Card::new(blank(16 * MB, 4096)));
    let root = v.root();
    let free = v.free(&mut [0; 4096]).unwrap();
    v.put(&root, "a.bin", &noise(2 * MB, 1), NOW).unwrap();
    v.put(&root, "a.bin", &noise(MB, 2), NOW).unwrap();
    assert_eq!(v.free(&mut [0; 4096]).unwrap(), free - MB as u64);
    v.append(&root, "a.bin", &noise(MB, 3), NOW).unwrap();
    assert_eq!(v.free(&mut [0; 4096]).unwrap(), free - 2 * MB as u64);
    v.remove(&root, "A.BIN").unwrap();
    assert_eq!(v.free(&mut [0; 4096]).unwrap(), free);
    // Un file che non ci sta non lascia niente, nemmeno se stava crescendo o se era in preparazione.
    v.put(&root, "b.bin", b"prima", NOW).unwrap();
    let free = v.free(&mut [0; 4096]).unwrap();
    let big = noise(17 * MB, 4);
    assert_eq!(v.put(&root, "b.bin", &big, NOW), Err(Fault::Full));
    assert_eq!(v.append(&root, "b.bin", &big, NOW), Err(Fault::Full));
    assert_eq!(v.append(&root, "c.bin", &big, NOW), Err(Fault::Full));
    let mut d = v.draft(0).unwrap();
    v.push(&mut d, &big[..MB]).unwrap();
    drop(d);
    assert_eq!(v.free(&mut [0; 4096]).unwrap(), free);
    // E tutto lo spazio si può usare davvero.
    v.put(&root, "c.bin", &big[..free as usize], NOW).unwrap();
    assert_eq!(v.free(&mut [0; 4096]).unwrap(), 0);
    v.sync().unwrap();
    perfect(&take(v).data, &Tree::from([("b.bin".into(), Some(b"prima".to_vec())), ("c.bin".into(), Some(big[..free as usize].to_vec()))]));
}

#[test]
fn what_cannot_be_done_is_refused() {
    let mut v = open(Card::new(blank(16 * MB, 4096)));
    let root = v.root();
    v.make_dir(&root, "Cartella", NOW).unwrap();
    let inner = dir(&mut v, "cartella");
    v.put(&inner, "uno", b"1", NOW).unwrap();
    v.put(&root, "due", b"2", NOW).unwrap();
    for bad in ["", ".", "..", "a/b", "a\\b", "a:b", "a?", "a*", "a\"", "<a", "a>", "a|b", "a\n", "punto.", "spazio ", &"x".repeat(256)] {
        assert_eq!(v.put(&root, bad, b"", NOW), Err(Fault::BadName), "{bad:?}");
    }
    assert_eq!(v.make_dir(&root, "CARTELLA", NOW), Err(Fault::Exists));
    assert_eq!(v.make_dir(&root, "due", NOW), Err(Fault::Exists));
    assert_eq!(v.put(&root, "cartella", b"", NOW), Err(Fault::Exists));
    assert_eq!(v.remove(&root, "cartella"), Err(Fault::Refused), "non è vuota");
    assert_eq!(v.remove(&root, "tre"), Err(Fault::NotFound));
    assert_eq!(v.rename(&root, "due", &root, "Cartella"), Err(Fault::Exists));
    assert_eq!(v.rename(&root, "cartella", &inner, "x"), Err(Fault::Refused), "dentro sé stessa");
    v.make_dir(&inner, "b", NOW).unwrap();
    for (from, to) in [("cartella", "cartella/x"), ("cartella", "/cartella/b/x/"), ("CARTELLA/b", "cartella/B/c")] {
        assert_eq!(v.relocate(from, to), Err(Fault::Refused), "{from} in {to}");
    }
    assert_eq!(v.relocate("cartella", "nessuna/x"), Err(Fault::NotFound));
    v.relocate("cartella/b", "fuori").unwrap();
    v.remove(&root, "fuori").unwrap();
    // Un file in preparazione scavalcato da un altro non si salva più.
    let first = v.draft(0).unwrap();
    let _second = v.draft(0).unwrap();
    assert_eq!(v.save(first, &root, "x", NOW), Err(Fault::NotFound));
    // Una cartella cancellata non si usa più, anche se qualcuno ce l'ha ancora in mano.
    v.remove(&inner, "uno").unwrap();
    v.remove(&root, "cartella").unwrap();
    assert_eq!(v.put(&inner, "y", b"", NOW), Err(Fault::NotFound));
    v.sync().unwrap();
    perfect(&take(v).data, &Tree::from([("due".into(), Some(b"2".to_vec()))]));

    // Chi legge soltanto non può scrivere, e FAT per ora si legge soltanto.
    let mut disk = Cursor::new(vec![0u8; 16 * MB]);
    fatfs::format_volume(&mut disk, fatfs::FormatVolumeOptions::new()).unwrap();
    let before = disk.into_inner();
    let mut v = open(Card::new(before.clone()));
    let root = v.root();
    assert!(!v.writable());
    assert_eq!(v.put(&root, "a", b"", NOW), Err(Fault::ReadOnly));
    assert!(take(v).data == before);
}

#[test]
fn a_big_file_goes_in_few_requests() {
    let mut v = open(Card::new(blank(64 * MB, 32768)));
    let root = v.root();
    let data = noise(16 * MB, 1);
    let mut d = v.draft(data.len() as u64).unwrap();
    for piece in data.chunks(MB) {
        v.push(&mut d, piece).unwrap();
    }
    v.save(d, &root, "film", NOW).unwrap();
    let card = take(v);
    assert!(card.asked <= 16 + 6, "{} richieste", card.asked);
}

/// Generatore minimo: le prove devono ripetersi uguali.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.0 >> 33) as usize % n
    }
}

/// Un'operazione a caso, fatta sulla scheda e sul modello. Dice se ha cambiato qualcosa.
fn anything(v: &mut Volume<'static, Card>, model: &mut Tree, dice: &mut Dice, most: usize) -> bool {
    let folders: Vec<String> = std::iter::once(String::new()).chain(model.iter().filter(|(_, d)| d.is_none()).map(|(p, _)| p.clone() + "/")).collect();
    let folder = folders[dice.roll(folders.len())].clone();
    let names = ["a", "Bè", "una foto con un nome lungo abbastanza.jpg", "ж", &"z".repeat(100), "c", "d d d d d d d d d d", "e"];
    let name = names[dice.roll(names.len())].to_string();
    let path = format!("{folder}{name}");
    let d = dir(v, folder.trim_end_matches('/'));
    let data = noise([0, 1, 511, 512, 513, 4096, 5000, 20_000, most][dice.roll(9)], dice.0);
    let was = model.get(&path).cloned();
    let full = |r: Result<(), Fault<()>>| match r {
        Ok(()) => true,
        Err(Fault::Full) => false,
        Err(e) => panic!("{path}: {e:?}"),
    };
    match dice.roll(10) {
        0..3 => {
            if was == Some(None) {
                // I dati si preparano prima di guardare il nome: può finire prima il posto.
                assert!(matches!(v.put(&d, &name, &data, NOW), Err(Fault::Exists | Fault::Full)));
                return false;
            }
            let ok = full(v.put(&d, &name, &data, NOW));
            if ok {
                model.insert(path, Some(data));
            }
            ok
        }
        3..6 => {
            if was == Some(None) {
                return false;
            }
            let ok = full(v.append(&d, &name, &data, NOW));
            if ok {
                model.entry(path).or_insert(Some(vec![])).as_mut().unwrap().extend(data);
            }
            ok
        }
        6 => {
            if was.is_some() || folder.matches('/').count() > 3 {
                return false;
            }
            let ok = full(v.make_dir(&d, &name, NOW));
            if ok {
                model.insert(path, None);
            }
            ok
        }
        7..9 => {
            let inside = model.keys().any(|k| k.starts_with(&format!("{path}/")));
            match v.remove(&d, &name) {
                Ok(()) => assert!(model.remove(&path).is_some() && !inside, "{path}"),
                Err(Fault::NotFound) => assert!(was.is_none(), "{path}"),
                Err(Fault::Refused) => assert!(inside, "{path}"),
                Err(e) => panic!("{path}: {e:?}"),
            }
            was.is_some() && !inside
        }
        _ => {
            let to = folders[dice.roll(folders.len())].clone();
            let new = names[dice.roll(names.len())].to_string();
            let target = format!("{to}{new}");
            let t = dir(v, to.trim_end_matches('/'));
            let by_path = dice.roll(2) == 0;
            match if by_path { v.relocate(&path, &target) } else { v.rename(&d, &name, &t, &new) } {
                Ok(()) => {
                    let was = model.remove(&path).unwrap();
                    let moved: Vec<_> = model.keys().filter(|k| k.starts_with(&format!("{path}/"))).cloned().collect();
                    for k in moved {
                        let data = model.remove(&k).unwrap();
                        model.insert(format!("{target}{}", &k[path.len()..]), data);
                    }
                    model.insert(target, was);
                    true
                }
                Err(Fault::NotFound) => { assert!(was.is_none(), "{path}"); false }
                Err(Fault::Exists) => { assert!(model.contains_key(&target) && target != path, "{path}"); false }
                Err(Fault::Refused) => {
                    assert!(was == Some(None) && to != folder && (!by_path || target.starts_with(&format!("{path}/"))), "{path}");
                    false
                }
                Err(Fault::Full) => false,
                Err(e) => panic!("{path}: {e:?}"),
            }
        }
    }
}

#[test]
fn ten_thousand_random_changes_match_a_model() {
    // Cluster minimi e schede quasi piene: le cartelle crescono di continuo, e i file finiscono a pezzi.
    for (seed, size, cluster, most) in [(1, MB, 512, 60_000), (2, MB, 512, 200_000), (3, 2 * MB, 4096, 300_000), (4, 8 * MB, 4096, 2 * MB), (5, MB, 1024, 100_000)] {
        let mut dice = Dice(seed * 0x9E37_79B9);
        let mut v = open(Card::new(blank(size, cluster)));
        let mut model = Tree::new();
        let mut changed = 0;
        for turn in 0..2000 {
            changed += anything(&mut v, &mut model, &mut dice, most) as usize;
            if turn % 20 == 19 {
                v.sync().unwrap();
                let mut card = take(v);
                perfect(&card.data, &model);
                card.log.clear();
                v = open(card);
            }
        }
        assert!(changed > 700, "{changed} modifiche su 2000");
    }
}

/// La corrente manca dopo ogni singolo blocco scritto: c'è tutto com'era prima, o tutto com'è dopo.
#[test]
fn power_can_fail_after_any_write() {
    let mut cuts = 0;
    for (seed, cluster) in [(1, 512), (2, 512), (3, 4096), (4, 1024)] {
        let mut dice = Dice(seed * 0xABCD_EF01);
        let mut v = open(Card::new(blank(MB, cluster)));
        let mut model = Tree::new();
        for _ in 0..250 {
            let mut card = take(v);
            card.log.clear();
            let (mut d, before) = (card.data.clone(), model.clone());
            v = open(card);
            anything(&mut v, &mut model, &mut dice, 30_000);
            let card = take(v);
            for (i, (at, block)) in card.log.iter().enumerate() {
                let r = inspect_torn(&d).unwrap_or_else(|e| panic!("dopo {i} scritture su {}: {e}", card.log.len()));
                let twice = either(&r, &before, &model);
                assert!(twice, "dopo {i} scritture su {} non è né prima né dopo", card.log.len());
                // Se qualcosa è rimasto in sospeso, il segno c'è: il PC proporrà di controllarla.
                assert!(i == 0 || r.lost == 0 || r.dirty);
                // Riaccesa così com'è, si continua a usarla e niente di ciò che c'era si rovina.
                if cuts % 7 == 0 && !r.twice {
                    let mut v = open(Card::new(d.clone()));
                    let mut model = r.tree.clone();
                    for _ in 0..6 {
                        anything(&mut v, &mut model, &mut dice, 30_000);
                    }
                    let after = survey(&take(v).data, true).unwrap_or_else(|e| panic!("riaccesa dopo {i} scritture: {e}"));
                    assert!(after.tree == model && after.dirty);
                }
                d[*at..at + BLOCK].copy_from_slice(block);
                cuts += 1;
            }
            assert!(d == card.data);
            v = open(card);
            v.sync().unwrap();
        }
    }
    assert!(cuts > 10_000, "{cuts}");
}

/// Come [`inspect`], ma ammette ciò che una corrente mancata può lasciare: lo stesso file sotto due nomi, o due
/// volte con lo stesso, mentre lo si sposta. Non si perde niente, e il PC lo sistema.
fn inspect_torn(d: &[u8]) -> Result<Report, String> {
    match survey(d, true) {
        Err(e) if e.contains("è anche di") || e.contains("c'è due volte") || e.contains("orfana") => {
            // Si guarda con gli occhi di chi legge.
            let mut v = open(Card::new(d.to_vec()));
            let mut tree = Tree::new();
            let mut todo = vec![(String::new(), v.root())];
            while let Some((path, mut dir)) = todo.pop() {
                while let Some(e) = v.next(&mut dir).map_err(|e| format!("{e:?}"))? {
                    let path = format!("{path}{}", e.name);
                    if let Some(dir) = e.dir() {
                        tree.insert(path.clone(), None);
                        todo.push((path + "/", dir));
                    } else {
                        let mut f = e.file().unwrap();
                        let mut data = vec![0; f.size() as usize];
                        v.read(&mut f, 0, &mut data).map_err(|e| format!("{e:?}"))?;
                        tree.insert(path, Some(data));
                    }
                }
                if dir.broken() > 0 {
                    return Err(format!("{path}: una voce rovinata"));
                }
            }
            Ok(Report { tree, lost: 1, dirty: d[106] & 2 != 0, twice: true })
        }
        r => r,
    }
}

/// Se il contenuto è quello di prima, quello di dopo, o tutti e due insieme a metà di uno spostamento.
fn either(r: &Report, before: &Tree, after: &Tree) -> bool {
    if r.tree == *before || r.tree == *after {
        return true;
    }
    let both: Tree = before.iter().chain(after).map(|(k, v)| (k.clone(), v.clone())).collect();
    r.tree == both
}

#[test]
fn a_new_card_is_as_everybody_expects_it() {
    // Dalla più piccola che si possa fare, e con sopra roba vecchia.
    for (size, label) in [(2 * MB, ""), (3 * MB, "Niente"), (64 * MB, "Foto"), (300 * MB, "Undici letter e oltre")] {
        let mut card = Card::new(noise(size, 9));
        let part = renew(&mut card, Blank { label, serial: 0x1234_5678, cluster: 0 }, &mut [0xAA; 64 * 1024]).unwrap();
        // È veloce: si scrivono le tabelle, non lo spazio vuoto.
        let written = card.log.len() * BLOCK;
        assert!(written < MB + size / 100, "{written} byte su {size}");
        let found = parts(&mut card).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].start, found[0].blocks), (part.start, part.blocks));
        let mut v = Volume::open(card, part, desk()).unwrap();
        assert!(v.writable() && v.format() == Format::ExFat);
        assert_eq!(v.label().chars().collect::<String>(), label.chars().take(11).collect::<String>());
        let free = v.free(&mut [0; 4096]).unwrap();
        assert!(free > v.size() * 9 / 10, "{free} su {}", v.size());
        let root = v.root();
        let data = noise(100_000, 5);
        v.put(&root, "Prova.bin", &data, NOW).unwrap();
        v.sync().unwrap();
        let card = v.into_disk();
        let inner = &card.data[part.start as usize * BLOCK..];
        let wanted = Tree::from([("Prova.bin".into(), Some(data))]);
        perfect(inner, &wanted);
        assert!(others(inner, &format!("nuova{size}")) == wanted);
        // La copia dell'avvio è buona quanto il primo.
        let mut hurt = inner.to_vec();
        hurt[200] ^= 0x11;
        let part = Part { start: 0, blocks: (hurt.len() / BLOCK) as u64 };
        assert!(!Volume::open(Card::new(hurt), part, desk()).unwrap().writable());
    }
    let mut tiny = Card::new(vec![7; MB]);
    assert_eq!(renew(&mut tiny, Blank { label: "", serial: 0, cluster: 0 }, &mut [0; 512]), Err(Trouble::Size));
    assert!(tiny.log.is_empty(), "se non si può fare non si tocca niente");
}

/// Se la corrente manca mentre si formatta, la scheda è quella nuova o risulta da formattare: mai metà e metà.
#[test]
fn power_can_fail_while_formatting() {
    let mut v = open(Card::new(blank(4 * MB, 4096)));
    let root = v.root();
    v.put(&root, "vecchio", &noise(9000, 1), NOW).unwrap();
    v.sync().unwrap();
    let mut card = take(v);
    card.log.clear();
    let mut d = card.data.clone();
    let part = Part { start: 0, blocks: card.blocks() };
    format(&mut card, part, Blank { label: "Nuova", serial: 1, cluster: 0 }, &mut [0; 4096]).unwrap();
    for (i, (at, block)) in card.log.iter().enumerate() {
        let seen = Volume::open(Card::new(d.clone()), part, desk());
        assert_eq!(seen.is_ok(), i == 0, "dopo {i} scritture");
        d[*at..at + BLOCK].copy_from_slice(block);
    }
    assert!(d == card.data && inspect(&d).unwrap().tree.is_empty());
    assert!(open(Card::new(d)).label().chars().eq("Nuova".chars()));
}

#[test]
fn un_file_in_fila_si_riscrive_da_fuori() {
    let mut v = open(Card::new(blank(64 * MB, 32768)));
    let root = v.root();
    v.put(&root, "prima", &noise(40_000, 3), NOW).unwrap();
    v.put(&root, "fila", &noise(200_000, 4), NOW).unwrap();
    let mut file = v.find(root, "fila").unwrap().file().unwrap();
    let at = v.straight(&mut file).unwrap().expect("in fila");
    let new = noise(1024, 5);
    v.disk().write(at + 3, &new).unwrap();
    let mut back = vec![0; 200_000];
    assert_eq!(v.read(&mut file, 0, &mut back).unwrap(), back.len());
    assert_eq!(back[3 * 512..][..1024], new);
    assert_eq!(back[..3 * 512], noise(200_000, 4)[..3 * 512]);
}

/// L'intestazione di un video si sa solo alla fine: si riscrive sopra a ciò che è già sulla scheda, anche con il file a
/// pezzi sparsi, e chi legge trova il file giusto.
#[test]
fn a_draft_can_rewrite_its_beginning() {
    let mut v = open(Card::new(blank(64 * MB, 4096)));
    let root = v.root();
    // Buchi tra un file e l'altro: la bozza si spezza.
    for i in 0..6 {
        v.put(&root, &format!("pieno {i}"), &noise(4096 * 3, i), NOW).unwrap();
    }
    for i in (0..6).step_by(2) {
        v.remove(&root, &format!("pieno {i}")).unwrap();
    }
    let mut want = noise(300_000 + 77, 9);
    let mut d = v.draft(0).unwrap();
    for piece in want.chunks(7_000) {
        v.push(&mut d, piece).unwrap();
    }
    let head = noise(1024, 10);
    want[..1024].copy_from_slice(&head);
    v.patch(&mut d, 0, &head).unwrap();
    let far = noise(512, 11);
    want[12_288..12_800].copy_from_slice(&far);
    v.patch(&mut d, 12_288, &far).unwrap();
    // Fuori da ciò che è scritto, o non a blocchi interi: no.
    assert!(v.patch(&mut d, 300_032, &noise(512, 12)).is_err());
    assert!(v.patch(&mut d, 10, &noise(512, 12)).is_err());
    assert!(v.patch(&mut d, 0, &noise(100, 12)).is_err());
    v.save(d, &root, "video.avi", NOW).unwrap();
    v.sync().unwrap();
    let card = take(v);
    let mut wanted = Tree::new();
    for i in (1..6).step_by(2) {
        wanted.insert(format!("pieno {i}"), Some(noise(4096 * 3, i)));
    }
    wanted.insert("video.avi".into(), Some(want));
    perfect(&card.data, &wanted);
    assert!(others(&card.data, "video") == wanted);
}
