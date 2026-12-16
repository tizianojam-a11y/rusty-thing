//! I file visti da un'app: più lavori insieme, lavori abbandonati, la scheda sfilata.

use rusty_sdk::{
    App,
    abi::Input,
    files::{self, Buffer, Error, Task},
    pc::{self, Reader},
};
use std::sync::OnceLock;

static READER: OnceLock<Reader> = OnceLock::new();

struct Fake;
impl pc::Board for Fake {
    fn show(&mut self, _: &[u16]) -> bool {
        true
    }
    fn input(&mut self) -> Input {
        Input::default()
    }
    fn reader(&mut self) -> Option<Reader> {
        READER.get().cloned()
    }
}

async fn put(path: String, data: Vec<u8>) -> Result<(), Error> {
    let mut draft = files::create(&path, data.len() as u64).await?;
    let mut room = Buffer::new(4096);
    for piece in data.chunks(4096) {
        room[..piece.len()].copy_from_slice(piece);
        room = draft.write(room, piece.len()).await?;
    }
    draft.save(&path, None).await
}

async fn get(path: String) -> Result<Vec<u8>, Error> {
    let file = files::open(&path).await?;
    let (mut all, mut room) = (vec![], Buffer::new(4096));
    loop {
        let (back, n) = file.read(all.len() as u64, room).await?;
        all.extend(&back[..n]);
        if n < back.len() {
            return Ok(all);
        }
        room = back;
    }
}

fn main(_: App) {
    let data = |n: u32| (0..50_000 + n).map(|i| (i * n >> 5) as u8).collect::<Vec<_>>();
    let card = files::wait(files::card()).unwrap();
    assert_eq!((card.volumes, card.size), (1, 16 << 20));
    let v = files::wait(files::volume(1)).unwrap();
    assert_eq!((v.label.as_str(), v.writable), ("RUSTY", true));
    for n in 0..5 {
        files::wait(put(format!("1/{n}.bin"), data(n))).unwrap();
    }
    assert_eq!(files::wait(files::open("1")).err(), Some(Error::Value), "è una cartella");
    assert_eq!(files::wait(files::folder("1/0.bin")).err(), Some(Error::Value), "è un file");

    // Cinque letture insieme: si danno il cambio, e ognuna riceve il suo.
    let mut tasks: Vec<Option<Task<_>>> = (0..5).map(|n| Some(Box::pin(get(format!("1/{n}.bin"))) as Task<Result<Vec<u8>, Error>>)).collect();
    let mut left = tasks.len();
    while left > 0 {
        for (n, task) in tasks.iter_mut().enumerate() {
            if let Some(got) = files::poll(task) {
                assert!(got.unwrap() == data(n as u32), "{n}");
                left -= 1;
            }
        }
        rusty_sdk::wait_until(u64::MAX);
    }

    // Lavori abbandonati a ogni punto: i file aperti si chiudono da soli, altrimenti ne finirebbero i posti.
    for polls in 0..60 {
        let mut task: Option<Task<_>> = Some(Box::pin(get("1/4.bin".into())));
        for _ in 0..polls % 12 {
            if files::poll(&mut task).is_none() && polls % 2 == 0 {
                rusty_sdk::wait_until(rusty_sdk::now() + 300);
            }
        }
    }
    let mut writing: Option<Task<_>> = Some(Box::pin(put("1/mai.bin".into(), data(9))));
    for _ in 0..4 {
        files::poll(&mut writing);
        rusty_sdk::wait_until(rusty_sdk::now() + 2_000);
    }
    drop(writing);

    files::wait(async {
        files::make_folder("1/x").await?;
        files::rename("1/0.bin", "1/x/zero.bin").await?;
        files::remove("1/1.bin").await
    })
    .unwrap();
    let mut names: Vec<_> = files::wait(files::list("1")).unwrap().into_iter().map(|e| (e.name, e.size, e.folder, e.changed.year(), e.changed.month(), e.changed.day())).collect();
    names.sort();
    let want = |n: &str, size, folder| (n.to_string(), size, folder, 2026, 12, 16);
    assert_eq!(names, [want("2.bin", 50_002, false), want("3.bin", 50_003, false), want("4.bin", 50_004, false), want("x", 0, true)]);

    READER.get().unwrap().insert(None);
    assert_eq!(files::wait(files::list("1")).err(), Some(Error::Gone));
    rusty_sdk::exit(7);
}

#[test]
fn files_come_and_go() {
    READER.set(Reader::blank(16)).ok().unwrap();
    assert_eq!(pc::run(main, false, Box::new(Fake)), 7);
}
