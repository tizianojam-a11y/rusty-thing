//! Schede scritte da altri (exfat-fs, exfat-slim, fatfs, gpt) e rilette da noi: devono tornare identiche.

use rusty_fs::*;
use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Seek, SeekFrom, Write},
    time::SystemTime,
};

const MB: usize = 1 << 20;

/// La scheda, e quante volte le si è chiesto qualcosa.
struct Card {
    data: Vec<u8>,
    asked: usize,
}

impl Card {
    fn new(data: Vec<u8>) -> Self {
        Self { data, asked: 0 }
    }
}

impl Disk for Card {
    type Error = ();

    fn blocks(&self) -> u64 {
        (self.data.len() / BLOCK) as u64
    }

    fn read(&mut self, at: u64, to: &mut [u8]) -> Result<(), ()> {
        assert!(!to.is_empty() && to.len() % BLOCK == 0, "si chiedono solo blocchi interi");
        self.asked += 1;
        let at = at as usize * BLOCK;
        to.copy_from_slice(self.data.get(at..at + to.len()).ok_or(())?);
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

/// Percorsi e contenuti: nomi lunghi, accenti, vuoti, più grandi di un cluster, cartelle annidate, e una
/// con `many` file.
fn files(many: usize) -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    all.insert("LEGGIMI.TXT".into(), b"ciao".to_vec());
    all.insert("vuoto.bin".into(), vec![]);
    all.insert("perché così àèìòù.txt".into(), noise(513, 1));
    all.insert("ΑΒΓ Ж 日本.dat".into(), noise(70_000, 2));
    all.insert(format!("{}.lungo", "nome molto ".repeat(20).trim()), noise(512, 3));
    all.insert("musica/album uno/01 - intro.mp3".into(), noise(3 * MB + 17, 4));
    all.insert("musica/album uno/02.mp3".into(), noise(MB, 5));
    for i in 0..many {
        all.insert(format!("tante/foto numero {i:04}.jpg"), noise(i, i as u64));
    }
    all
}

/// Tutto ciò che c'è, letto da noi.
fn desk() -> &'static mut Desk {
    Box::leak(Box::default())
}

fn tree<D: Disk<Error = ()>>(v: &mut Volume<D>) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut todo = vec![(String::new(), v.root())];
    while let Some((path, mut dir)) = todo.pop() {
        while let Some(e) = v.next(&mut dir).unwrap() {
            let path = format!("{path}{}", e.name);
            if let Some(dir) = e.dir() {
                todo.push((path + "/", dir));
            } else {
                let mut file = e.file().unwrap();
                let mut data = vec![0xEE; file.size() as usize];
                assert_eq!(v.read(&mut file, 0, &mut data), Ok(data.len()));
                found.insert(path, data);
            }
        }
        assert_eq!(dir.broken(), 0);
    }
    found
}

fn same(found: &BTreeMap<String, Vec<u8>>, wanted: &BTreeMap<String, Vec<u8>>) {
    assert_eq!(found.keys().collect::<Vec<_>>(), wanted.keys().collect::<Vec<_>>());
    for (name, data) in wanted {
        assert!(found[name] == *data, "{name} è diverso");
    }
}

// --- exFAT ---

/// Una scheda exFAT: la formatta `exfat-fs`, e i file li mettiamo noi secondo la specifica. `exfat-slim`
/// 0.7.0 li scriverebbe da sé, ma sbaglia le code più lunghe di un cluster.
struct Builder {
    data: Vec<u8>,
    fat: usize,
    heap: usize,
    size: usize,
    bitmap: usize,
    free: u32,
    /// Ogni cluster lontano dal precedente, invece che di seguito.
    scattered: bool,
}

impl Builder {
    fn new(size: usize, scattered: bool) -> Self {
        use exfat_fs::{Label, format::{Exfat, FormatVolumeOptionsBuilder}};
        let options = FormatVolumeOptionsBuilder::default()
            .pack_bitmap(false)
            .full_format(false)
            .dev_size(size as u64)
            .label(Label::new("Prova".to_string()).unwrap())
            .bytes_per_sector(512)
            .build()
            .unwrap();
        let mut disk = Cursor::new(vec![0u8; size]);
        Exfat::try_from::<SystemTime>(options).unwrap().write::<SystemTime, _>(&mut disk).unwrap();
        let data = disk.into_inner();
        let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
        let (fat, heap, root, size) = (word(80) as usize * 512, word(88) as usize * 512, word(96), 512 << data[109]);
        let mut b = Self { data, fat, heap, size, bitmap: 0, free: root + 1, scattered };
        let at = b.place(root);
        let row = (0..).map(|i| at + i * 32).find(|&r| b.data[r] == 0x81).unwrap();
        b.bitmap = b.place(u32::from_le_bytes(b.data[row + 20..row + 24].try_into().unwrap()));
        b
    }

    fn place(&self, cluster: u32) -> usize {
        self.heap + (cluster as usize - 2) * self.size
    }

    fn link(&mut self, from: u32, to: u32) {
        self.data[self.fat + from as usize * 4..][..4].copy_from_slice(&to.to_le_bytes());
    }

    /// Scrive in cluster nuovi. Se sono sparsi, o se prolungano `after`, li lega nella tabella.
    fn store(&mut self, bytes: &[u8], mut after: Option<u32>) -> u32 {
        let chained = self.scattered || after.is_some();
        let mut first = 0;
        for piece in bytes.chunks(self.size) {
            let c = self.free;
            self.free += if self.scattered { 3 } else { 1 };
            self.data[self.bitmap + (c as usize - 2) / 8] |= 1 << ((c - 2) % 8);
            let at = self.place(c);
            self.data[at..][..piece.len()].copy_from_slice(piece);
            if chained {
                self.link(c, u32::MAX);
                if let Some(last) = after {
                    self.link(last, c);
                }
                after = Some(c);
            }
            first = if first == 0 { c } else { first };
        }
        first
    }

    /// Il gruppo di voci di un file o di una cartella.
    fn entry(&self, name: &str, folder: bool, first: u32, size: usize) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut set = vec![0u8; 64];
        (set[0], set[1], set[4]) = (0x85, 1 + units.len().div_ceil(15) as u8, if folder { 16 } else { 32 });
        // 15 dicembre 2026, 16:42:30.
        set[12..16].copy_from_slice(&(46u32 << 25 | 12 << 21 | 15 << 16 | 16 << 11 | 42 << 5 | 15).to_le_bytes());
        (set[32], set[33], set[35]) = (0xC0, if size == 0 { 1 } else if self.scattered { 1 } else { 3 }, units.len() as u8);
        let hash = name.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes).fold(0u16, |h, b| h.rotate_right(1).wrapping_add(b as u16));
        set[36..38].copy_from_slice(&hash.to_le_bytes());
        set[40..48].copy_from_slice(&(size as u64).to_le_bytes());
        set[52..56].copy_from_slice(&first.to_le_bytes());
        set[56..64].copy_from_slice(&(size as u64).to_le_bytes());
        for piece in units.chunks(15) {
            let mut row = [0u8; 32];
            row[0] = 0xC1;
            piece.iter().enumerate().for_each(|(i, u)| row[2 + i * 2..][..2].copy_from_slice(&u.to_le_bytes()));
            set.extend(row);
        }
        let sum = set.iter().enumerate().filter(|(i, _)| ![2, 3].contains(i)).fold(0u16, |s, (_, &b)| s.rotate_right(1).wrapping_add(b as u16));
        set[2..4].copy_from_slice(&sum.to_le_bytes());
        set
    }

    fn folder(&mut self, wanted: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
        let mut rows = vec![];
        let mut inner: BTreeMap<&str, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
        for (path, data) in wanted {
            match path.split_once('/') {
                Some((dir, rest)) => _ = inner.entry(dir).or_default().insert(rest.into(), data.clone()),
                None => {
                    let first = self.store(data, None);
                    rows.extend(self.entry(path, false, first, data.len()));
                }
            }
        }
        for (name, wanted) in inner {
            let mut inside = self.folder(&wanted);
            inside.resize(inside.len().next_multiple_of(self.size), 0);
            let first = self.store(&inside, None);
            rows.extend(self.entry(name, true, first, inside.len()));
        }
        rows
    }

    fn fill(mut self, wanted: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
        let rows = self.folder(wanted);
        let root = u32::from_le_bytes(self.data[96..100].try_into().unwrap());
        // La principale continua dopo le voci che ci ha già messo chi ha formattato.
        let at = self.place(root);
        let used = self.data[at..][..self.size].chunks(32).take_while(|r| r[0] != 0).count() * 32;
        let (here, more) = rows.split_at(rows.len().min(self.size - used));
        self.data[at + used..][..here.len()].copy_from_slice(here);
        if !more.is_empty() {
            self.store(more, Some(root));
        }
        self.data
    }
}

fn exfat(size: usize, wanted: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    Builder::new(size, false).fill(wanted)
}

/// La stessa scheda letta da `exfat-fs`.
fn others(data: Vec<u8>) -> BTreeMap<String, Vec<u8>> {
    use exfat_fs::dir::{Root, entry::fs::FsElement};
    type Element = FsElement<std::fs::File>;
    fn walk(path: &str, items: &mut [Element], found: &mut BTreeMap<String, Vec<u8>>) {
        for item in items {
            match item {
                FsElement::F(f) => {
                    let mut data = vec![];
                    if !f.is_empty() {
                        f.read_to_end(&mut data).unwrap();
                    }
                    found.insert(format!("{path}{}", f.name()), data);
                }
                FsElement::D(d) => walk(&format!("{path}{}/", d.name()), &mut d.open().unwrap(), found),
            }
        }
    }
    static TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let turn = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("rusty-fs-{}-{turn}.img", std::process::id()));
    std::fs::write(&path, data).unwrap();
    let mut found = BTreeMap::new();
    let mut root = Root::open(std::fs::File::open(&path).unwrap()).unwrap();
    walk("", root.items(), &mut found);
    drop(root);
    std::fs::remove_file(path).unwrap();
    found
}

#[test]
fn exfat_comes_back_whole() {
    // Anche fuori dai 16 bit: con FAT la libreria di controllo non ci riesce.
    let mut wanted = files(300);
    wanted.insert("razzo 🚀.dat".into(), noise(700, 8));
    for i in 0..60 {
        wanted.insert(format!("la principale non sta in un cluster solo {i}"), noise(i, 1));
    }
    for scattered in [false, true] {
        // La scheda è fatta bene: la legge anche un altro. I file vuoti no, lui non li accetta.
        let mut solid = wanted.clone();
        solid.retain(|_, d| !d.is_empty());
        same(&others(Builder::new(64 * MB, scattered).fill(&solid)), &solid);

        let data = Builder::new(64 * MB, scattered).fill(&wanted);
        let mut card = Card::new(data);
        let found = parts(&mut card).unwrap();
        assert_eq!(found.len(), 1, "senza tabella, il volume è tutta la scheda");
        let mut v = Volume::open(&mut card, found[0], desk()).unwrap();
        assert_eq!((v.format(), v.label().to_string().as_str()), (Format::ExFat, "Prova"));
        same(&tree(&mut v), &wanted);
        let root = v.root();
        let time = v.find(root, "leggimi.txt").unwrap().changed;
        assert_eq!(time, Time { year: 2026, month: 12, day: 15, hour: 16, minute: 42, second: 30 });
    }
}

// --- FAT ---

fn fat(size: usize, kind: fatfs::FatType, wanted: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut disk = Cursor::new(vec![0u8; size]);
    let options = fatfs::FormatVolumeOptions::new().fat_type(kind).bytes_per_cluster(if kind == fatfs::FatType::Fat32 { 512 } else { 4096 }).volume_label(*b"PROVA FAT  ");
    fatfs::format_volume(&mut disk, options).unwrap();
    {
        let fs = fatfs::FileSystem::new(&mut disk, fatfs::FsOptions::new()).unwrap();
        let root = fs.root_dir();
        for (path, data) in wanted {
            let mut at = String::new();
            for step in path.split('/').take(path.matches('/').count()) {
                at = format!("{at}{step}/");
                root.create_dir(at.trim_end_matches('/')).unwrap();
            }
            root.create_file(path).unwrap().write_all(data).unwrap();
        }
    }
    disk.into_inner()
}

#[test]
fn fat_comes_back_whole() {
    let wanted = files(300);
    for (kind, ours) in [(fatfs::FatType::Fat16, Format::Fat16), (fatfs::FatType::Fat32, Format::Fat32)] {
        let mut card = Card::new(fat(64 * MB, kind, &wanted));
        let part = parts(&mut card).unwrap()[0];
        let mut v = Volume::open(&mut card, part, desk()).unwrap();
        assert_eq!((v.format(), v.label().to_string().as_str()), (ours, "PROVA FAT"));
        same(&tree(&mut v), &wanted);
    }
}

#[test]
fn free_space_agrees_with_the_others() {
    let mut room = [0; 4096];
    for kind in [fatfs::FatType::Fat16, fatfs::FatType::Fat32] {
        let mut data = fat(64 * MB, kind, &files(300));
        let theirs = {
            let fs = fatfs::FileSystem::new(Cursor::new(&mut data), fatfs::FsOptions::new()).unwrap();
            let s = fs.stats().unwrap();
            s.free_clusters() as u64 * s.cluster_size() as u64
        };
        let part = Part { start: 0, blocks: (data.len() / BLOCK) as u64 };
        assert_eq!(Volume::open(Card::new(data), part, desk()).unwrap().free(&mut room), Ok(theirs));
    }
    // Su exFAT nessuno lo dice: si scrive un file e si guarda di quanto cala.
    let mut free = |wanted: &BTreeMap<String, Vec<u8>>| {
        let data = exfat(32 * MB, wanted);
        let part = Part { start: 0, blocks: (data.len() / BLOCK) as u64 };
        let mut v = Volume::open(Card::new(data), part, desk()).unwrap();
        (v.free(&mut room).unwrap(), v.cluster(), v.size())
    };
    let (empty, cluster, size) = free(&BTreeMap::new());
    let (after, ..) = free(&BTreeMap::from([("grande".to_string(), noise(5 * MB + 1, 1))]));
    assert!(empty < size && size - empty <= 4 * cluster + 8 * 1024, "{size} {empty}");
    assert_eq!(empty - after, (5 * MB as u64 + 1).div_ceil(cluster) * cluster);
}

#[test]
fn names_do_not_care_about_case() {
    let mut card = Card::new(exfat(64 * MB, &files(30)));
    let part = parts(&mut card).unwrap()[0];
    let mut v = Volume::open(&mut card, part, desk()).unwrap();
    let root = v.root();
    assert_eq!(v.find(root, "MUSICA/Album UNO/01 - INTRO.mp3").unwrap().size(), 3 * MB as u64 + 17);
    assert_eq!(v.find(root, "PERCHÉ COSÌ ÀÈÌÒÙ.TXT").unwrap().size(), 513);
    assert!(v.find(root, "/musica/").unwrap().is_dir());
    assert!(matches!(v.find(root, "musica/niente"), Err(Fault::NotFound)));
    assert!(matches!(v.find(root, "leggimi.txt/dentro"), Err(Fault::NotFound)));
}

#[test]
fn reading_in_pieces_is_the_same_and_whole_is_one_request() {
    let wanted = files(30);
    let name = "musica/album uno/01 - intro.mp3";
    for data in [exfat(64 * MB, &wanted), fat(64 * MB, fatfs::FatType::Fat16, &wanted)] {
        let part = Part { start: 0, blocks: (data.len() / BLOCK) as u64 };
        let mut v = Volume::open(Card::new(data), part, desk()).unwrap();
        let root = v.root();
        let mut file = v.find(root, name).unwrap().file().unwrap();
        let all = &wanted[name];
        // Pezzi di ogni misura, anche all'indietro e oltre la fine.
        for (i, size) in [1, 511, 512, 513, 4096, 100_000, 7].into_iter().cycle().take(60).enumerate() {
            let at = (i * 1_234_567) % (all.len() + 1000);
            let mut piece = vec![0; size];
            let n = v.read(&mut file, at as u64, &mut piece).unwrap();
            let end = (at + size).min(all.len());
            assert_eq!(piece[..n], all[at.min(end)..end], "{at} {size}");
        }
    }
}

#[test]
fn a_file_in_one_piece_costs_few_requests() {
    let wanted = BTreeMap::from([("film.mp4".to_string(), noise(8 * MB, 9))]);
    let mut card = Card::new(exfat(64 * MB, &wanted));
    let part = parts(&mut card).unwrap()[0];
    let mut v = Volume::open(&mut card, part, desk()).unwrap();
    let root = v.root();
    let mut file = v.find(root, "film.mp4").unwrap().file().unwrap();
    let mut data = vec![0; 8 * MB];
    drop(v);
    card.asked = 0;
    let mut v = Volume::open(&mut card, part, desk()).unwrap();
    v.read(&mut file, 0, &mut data).unwrap();
    drop(v);
    // L'apertura ne fa una quindicina; gli 8 MB devono essere una, o poco più se serve la tabella.
    assert!(card.asked < 60, "{} richieste", card.asked);
    assert!(data == wanted["film.mp4"]);
}

// --- tabelle ---

fn at(mut disk: Vec<u8>, start: usize, volume: &[u8]) -> Vec<u8> {
    disk[start * BLOCK..][..volume.len()].copy_from_slice(volume);
    disk
}

#[test]
fn mbr_with_logical_volumes() {
    let small = BTreeMap::from([("a.txt".to_string(), b"uno".to_vec())]);
    let volume = fat(20 * MB, fatfs::FatType::Fat16, &small);
    let blocks = (volume.len() / BLOCK) as u32;
    let mut disk = vec![0; 70 * MB];
    let row = |disk: &mut Vec<u8>, block: usize, i: usize, kind: u8, start: u32, count: u32| {
        let r = &mut disk[block * BLOCK + 446 + i * 16..][..16];
        r[4] = kind;
        r[8..12].copy_from_slice(&start.to_le_bytes());
        r[12..16].copy_from_slice(&count.to_le_bytes());
        disk[block * BLOCK + 510..][..2].copy_from_slice(&[0x55, 0xAA]);
    };
    let base = 2048 + blocks;
    row(&mut disk, 0, 0, 6, 2048, blocks);
    row(&mut disk, 0, 1, 0x0F, base, 2 * (blocks + 2048));
    row(&mut disk, base as usize, 0, 6, 2048, blocks);
    row(&mut disk, base as usize, 1, 5, 2048 + blocks, blocks + 2048);
    row(&mut disk, (base + 2048 + blocks) as usize, 0, 6, 2048, blocks);
    let starts = [2048, base + 2048, base + 2048 + blocks + 2048];
    for s in starts {
        disk = at(disk, s as usize, &volume);
    }
    let mut card = Card::new(disk);
    let found = parts(&mut card).unwrap();
    assert_eq!(found.iter().map(|p| p.start as u32).collect::<Vec<_>>(), starts);
    for &p in found.iter() {
        same(&tree(&mut Volume::open(&mut card, p, desk()).unwrap()), &small);
    }
}

#[test]
fn gpt_and_its_second_copy() {
    let small = BTreeMap::from([("b.txt".to_string(), b"due".to_vec())]);
    let volume = exfat(16 * MB, &small);
    let mut disk = Cursor::new(vec![0u8; 24 * MB]);
    gpt::mbr::ProtectiveMBR::with_lb_size((24 * MB / BLOCK - 1) as u32).overwrite_lba0(&mut disk).unwrap();
    let mut table = gpt::GptConfig::new().writable(true).logical_block_size(gpt::disk::LogicalBlockSize::Lb512).create_from_device(disk, None).unwrap();
    table.update_partitions(Default::default()).unwrap();
    table.add_partition("dati", volume.len() as u64, gpt::partition_types::BASIC, 0, None).unwrap();
    let start = table.partitions()[&1].first_lba as usize;
    let mut disk = table.write().unwrap();
    let mut data = vec![];
    disk.seek(SeekFrom::Start(0)).unwrap();
    disk.read_to_end(&mut data).unwrap();
    let data = at(data, start, &volume);
    for broken in [false, true] {
        let mut data = data.clone();
        if broken {
            data[BLOCK + 60] ^= 1;
        }
        let mut card = Card::new(data);
        let found = parts(&mut card).unwrap();
        assert_eq!((found.len(), found[0].start, found[0].blocks), (1, start as u64, (volume.len() / BLOCK) as u64));
        same(&tree(&mut Volume::open(&mut card, found[0], desk()).unwrap()), &small);
    }
}

#[test]
fn what_we_do_not_read_has_a_name() {
    let part = Part { start: 0, blocks: 2048 };
    let blank = || vec![0u8; MB];
    let kind = |data| match Volume::open(Card::new(data), part, desk()) {
        Err(Fault::Unknown(f)) => f,
        _ => panic!("non si doveva aprire"),
    };
    let mut ntfs = blank();
    ntfs[3..11].copy_from_slice(b"NTFS    ");
    ntfs[510..512].copy_from_slice(&[0x55, 0xAA]);
    let mut ext = blank();
    ext[1024 + 56..][..2].copy_from_slice(&[0x53, 0xEF]);
    let mut apfs = blank();
    apfs[32..36].copy_from_slice(b"NXSB");
    let mut hfs = blank();
    hfs[1024..1026].copy_from_slice(b"H+");
    assert_eq!([kind(ntfs), kind(ext), kind(apfs), kind(hfs), kind(blank())], [Format::Ntfs, Format::Ext, Format::Apple, Format::Apple, Format::Other]);
    assert_eq!(parts(&mut Card::new(blank())).unwrap().len(), 0);
}

#[test]
fn the_second_boot_copy_saves_an_exfat_card() {
    let small = BTreeMap::from([("c.txt".to_string(), b"tre".to_vec())]);
    let mut data = exfat(16 * MB, &small);
    // Un bit nel numero di cluster: il primo avvio non torna più con la sua somma.
    data[93] ^= 4;
    let part = Part { start: 0, blocks: (data.len() / BLOCK) as u64 };
    same(&tree(&mut Volume::open(Card::new(data), part, desk()).unwrap()), &small);
}

#[test]
fn a_ruined_card_never_panics_nor_hangs() {
    let mut wanted = files(30);
    wanted.retain(|_, d| d.len() < 100_000);
    let cards = [exfat(16 * MB, &wanted), fat(16 * MB, fatfs::FatType::Fat16, &wanted), fat(40 * MB, fatfs::FatType::Fat32, &wanted)];
    let mut seed = 99u64;
    let mut dice = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n
    };
    for data in cards {
        // Si rovina dove ci sono le strutture: i primi blocchi scritti.
        let used: Vec<usize> = (0..data.len() / BLOCK).filter(|b| data[b * BLOCK..][..BLOCK].iter().any(|&x| x != 0)).take(400).collect();
        for _ in 0..1500 {
            let mut data = data.clone();
            for _ in 0..1 + dice(30) {
                let at = used[dice(used.len())] * BLOCK + dice(BLOCK);
                data[at] = [0, 0xFF, dice(256) as u8][dice(3)];
            }
            let mut card = Card::new(data);
            let Ok(found) = parts(&mut card) else { continue };
            for &p in found.iter() {
                let Ok(mut v) = Volume::open(&mut card, p, desk()) else { continue };
                _ = v.free(&mut [0; 4096]);
                let mut todo = vec![v.root()];
                let mut seen = 0;
                while let Some(mut dir) = todo.pop() {
                    while let Ok(Some(e)) = v.next(&mut dir) {
                        seen += 1;
                        // Una cartella può contenere sé stessa: qui ci si ferma, chi sfoglia lo fa a mano.
                        if seen > 3000 {
                            break;
                        }
                        todo.extend(e.dir());
                        if let Some(mut f) = e.file() {
                            _ = v.read(&mut f, 0, &mut [0; 2048]);
                            let half = f.size() / 2;
                            _ = v.read(&mut f, half, &mut [0; 700]);
                        }
                    }
                    if seen > 3000 {
                        break;
                    }
                }
            }
        }
    }
}
