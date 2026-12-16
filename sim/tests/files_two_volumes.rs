//! I lavori di Sfoglia, guardati nei file e non a schermo: nomi già presi, lavori fermati, due volumi. Poi la schermata
//! in inglese.

mod robot;

use ::files::{
    work::{Halt, Item, Progress, carry, copy, erase, rename},
};
use robot::{Robot, put, ready};
use rusty_sdk::{
    App,
    files::{self, Buffer, Error, When},
    pc::Reader,
};
use std::{future::poll_fn, pin::pin, rc::Rc, thread, time::Duration};

/// Una scheda con due volumi, i primi due della sua tabella.
fn two_volumes(mb: usize) -> Reader {
    let mut card = vec![0u8; (2 * mb + 4) << 20];
    for i in 0..2 {
        let start = 2048 + i * (mb << 11);
        let inside = Reader::blank(mb).insert(None).unwrap();
        let at = u32::from_le_bytes(inside[454..458].try_into().unwrap()) as usize * 512;
        let len = inside.len() - at;
        card[start * 512..][..len].copy_from_slice(&inside[at..]);
        let row = &mut card[446 + 16 * i..][..16];
        row[4] = 7;
        row[8..12].copy_from_slice(&(start as u32).to_le_bytes());
        row[12..].copy_from_slice(&(len as u32 / 512).to_le_bytes());
    }
    card[510..512].copy_from_slice(&[0x55, 0xAA]);
    let reader = Reader::default();
    reader.insert(Some(card));
    reader
}

async fn item(path: &str) -> Item {
    let (folder, name) = path.rsplit_once('/').unwrap();
    let list = files::list(folder).await.unwrap();
    Item::new(folder, list.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("{path} non c'è")))
}

async fn names(path: &str) -> Vec<String> {
    let mut all: Vec<String> = files::list(path).await.unwrap().into_iter().map(|e| e.name).collect();
    all.sort();
    all
}

async fn get(path: &str) -> Vec<u8> {
    let file = files::open(path).await.unwrap();
    let (mut out, mut room) = (Vec::new(), Buffer::new(Buffer::MOST));
    loop {
        let (back, n) = file.read(out.len() as u64, room).await.unwrap();
        out.extend_from_slice(&back[..n]);
        room = back;
        if out.len() as u64 == file.size {
            return out;
        }
    }
}

/// Porta avanti un lavoro, e lo ferma quando è arrivato a `at` centesimi.
async fn stopped<T>(work: impl Future<Output = T>, p: Rc<Progress>, at: u32) -> T {
    let mut work = pin!(work);
    poll_fn(|cx| {
        let done = work.as_mut().poll(cx);
        if done.is_pending() && p.percent().is_some_and(|n| n >= at) {
            p.stop();
        }
        done
    })
    .await
}

fn new() -> Rc<Progress> {
    Rc::default()
}

async fn jobs() -> Result<(), Error> {
    let big: Vec<u8> = (0..3_000_001u32).map(|n| (n * 7 >> 3) as u8).collect();
    for f in ["1/a", "1/a/dentro", "1/a/vuota", "1/b", "2/c"] {
        files::make_folder(f).await?;
    }
    put("1/a/uno.txt", b"uno").await?;
    put("1/a/niente", b"").await?;
    put("1/a/dentro/grande.bin", &big).await?;

    // Una cartella intera, accanto a sé stessa e due volte: i nomi si fanno posto da soli.
    assert_eq!(copy(item("1/a").await, "1".into(), new()).await, Ok("1/a (2)".into()));
    assert_eq!(copy(item("1/a").await, "1".into(), new()).await, Ok("1/a (3)".into()));
    assert_eq!(names("1/a (3)").await, names("1/a").await);
    assert!(get("1/a (3)/dentro/grande.bin").await == big);
    assert_eq!(get("1/a (3)/niente").await, b"");
    assert_eq!(item("1/a (3)/uno.txt").await.changed, item("1/a/uno.txt").await.changed, "la copia tiene la sua data");

    // Un file dove il nome è preso: mai sopra un altro.
    put("1/b/uno.txt", b"un altro").await?;
    assert_eq!(copy(item("1/a/uno.txt").await, "1/b".into(), new()).await, Ok("1/b/uno (2).txt".into()));
    assert_eq!(carry(item("1/a (2)/uno.txt").await, "1/b".into(), new()).await, Ok("1/b/uno (3).txt".into()));
    assert_eq!(get("1/b/uno.txt").await, b"un altro");
    assert_eq!(names("1/a (2)").await, ["dentro", "niente", "vuota"]);

    // Fermata a metà: non resta niente, e l'originale è intero.
    let before = files::free(1).await?;
    for what in ["1/a", "1/a/dentro/grande.bin"] {
        let p = new();
        let end = stopped(copy(item(what).await, "1/b".into(), p.clone()), p.clone(), 20).await;
        assert_eq!(end, Err(Halt::Stopped), "{what}");
        assert_eq!(names("1/b").await, ["uno (2).txt", "uno (3).txt", "uno.txt"], "{what}");
    }
    assert_eq!(files::free(1).await?, before);
    assert!(get("1/a/dentro/grande.bin").await == big);

    // Da un volume all'altro si copia, e poi si toglie.
    assert_eq!(carry(item("1/a").await, "2/c".into(), new()).await, Ok("2/c/a".into()));
    assert!(get("2/c/a/dentro/grande.bin").await == big);
    assert!(!names("1").await.contains(&"a".into()));
    // Fermata mentre copiava: è ancora tutta di là, e solo di là.
    let p = new();
    assert_eq!(stopped(carry(item("2/c/a").await, "1".into(), p.clone()), p.clone(), 20).await, Err(Halt::Stopped));
    assert!(get("2/c/a/dentro/grande.bin").await == big);
    assert!(!names("1").await.contains(&"a".into()));

    // Cambiare solo una maiuscola è un nome nuovo; prendere quello di un altro no.
    assert_eq!(rename(item("1/b/uno.txt").await, "UNO.txt".into()).await, Ok("1/b/UNO.txt".into()));
    assert_eq!(rename(item("1/b/UNO.txt").await, "uno (2).TXT".into()).await, Err(Halt::Error(Error::Exists)));
    assert_eq!(rename(item("1/b/UNO.txt").await, "a:b".into()).await, Err(Halt::Error(Error::Name)));
    assert_eq!(names("1/b").await, ["UNO.txt", "uno (2).txt", "uno (3).txt"]);

    for n in ["1/a (2)", "1/a (3)"] {
        assert_eq!(erase(item(n).await, new()).await, Ok(n.into()));
    }
    assert_eq!(names("1").await, ["b"]);
    let gone = Item { path: "1/a (2)".into(), folder: true, size: 0, changed: When(0) };
    assert_eq!(copy(gone, "2".into(), new()).await, Err(Halt::Error(Error::NotFound)));
    Ok(())
}

fn main(app: App) {
    files::wait(jobs()).unwrap();
    ready();
    ::files::main(app);
}

#[test]
fn nothing_is_ever_lost() {
    let (robot, app) = Robot::start(two_volumes(24), true, main);
    let r = &robot;
    // I due volumi, poi il secondo, e dentro.
    r.save("en-volumes");
    r.tap(820, 90);
    r.tap(820, 30);
    r.hold(820, 30);
    r.save("en-choose");
    r.tap(530, 360);
    r.save("en-sure");
    r.tap(328, 478);
    for _ in 0..3 {
        r.tap(48, 48);
    }
    thread::sleep(Duration::from_millis(300));
    assert!(app.is_finished());
    assert_eq!(app.join().unwrap(), 0);
}
