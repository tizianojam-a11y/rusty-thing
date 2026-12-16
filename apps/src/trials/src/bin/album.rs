//! Sfoglia sulla microSD vera, senza dita: quanto ci mettono le anteprime, l'elenco, le copie. Usa solo la cartella
//! `rusty-prova`, e alla fine la toglie.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::{format, rc::Rc, string::String, vec::Vec};
use files::{
    face::{Face, ROOM, Row, Slot},
    preview::{Preview, look},
    work::{Item, Progress, copy, erase},
};
use rusty_sdk::{
    App, Picture, Screen,
    files::{self as card, Buffer, Entry, Error, When},
    log, now,
};
use rusty_ui::{Painter, strings::Lang, theme::DARK};
use trials::FOLDER;

rusty_sdk::app!(main);

/// 4000 × 128 punti, con un segno di ripartenza ogni 16 righe: ripetuta, diventa una foto da 12 megapixel.
const STRIP: &[u8] = include_bytes!("../../data/striscia.jpg");
const PASSES: &[u8] = include_bytes!("../../../../../crates/rusty-image/tests/data/passate.jpg");
const PNG: &[u8] = include_bytes!("../../data/sfumata.png");
const TIMES: u16 = 24;

/// La foto grande: l'intestazione con l'altezza nuova, poi tante volte le stesse righe.
fn big() -> Vec<u8> {
    let find = |kind: u8| STRIP.windows(2).position(|w| w == [0xFF, kind]).unwrap_or(0);
    let (frame, scan) = (find(0xC0), find(0xDA));
    let start = scan + 2 + usize::from(STRIP[scan + 3]);
    let mut out = Vec::with_capacity((STRIP.len() + 2) * TIMES as usize);
    out.extend(&STRIP[..start]);
    out[frame + 5..frame + 7].copy_from_slice(&(128 * TIMES).to_be_bytes());
    for n in 0..TIMES {
        if n > 0 {
            out.extend([0xFF, 0xD7]);
        }
        out.extend(&STRIP[start..STRIP.len() - 2]);
    }
    out.extend([0xFF, 0xD9]);
    out
}

async fn put(path: &str, data: &[u8]) -> Result<(), Error> {
    let mut draft = card::create(path, data.len() as u64).await?;
    let mut room = Buffer::new(Buffer::MOST);
    for piece in data.chunks(Buffer::MOST) {
        room[..piece.len()].copy_from_slice(piece);
        room = draft.write(room, piece.len()).await?;
    }
    draft.save(path, None).await
}

struct View<'a>(&'a Face);
impl Picture for View<'_> {
    fn paint(&self, rows: &mut [u16], width: usize, y: usize) {
        self.0.paint(&mut Painter::new(rows, width, y as i32, &DARK));
    }
}

fn main(app: App) {
    if let Err(e) = card::wait(work(app.screen)) {
        log!("album: {e:?}");
        rusty_sdk::exit(1);
    }
}

fn entry(name: String) -> Entry {
    Entry { name, size: 12345, changed: When((46 << 25) | (12 << 21) | (16 << 16)), folder: false, hidden: false }
}

async fn work(mut screen: Screen) -> Result<(), Error> {
    trials::clean().await?;
    card::make_folder(FOLDER).await?;
    let mut face = Face::new(Lang::It);
    face.set_slot(Slot::In);

    let t = now();
    let rows: Vec<Row> = (0..2000).map(|n| Row::new(entry(format!("IMG_20261216_{n:06}_vacanze.jpg")), false)).collect();
    let made = now() - t;
    face.show(Vec::from(["RUSTY".into(), "Foto".into(), "Mare".into()]), rows, 0, 0, (true, true));
    face.choose(Some(1));
    log!("album: 2000 righe pronte in {} us", made);

    for (name, data) in [("grande.jpg", &big()[..]), ("passate.jpg", PASSES), ("sfumata.png", PNG)] {
        let path = format!("{FOLDER}/{name}");
        put(&path, data).await?;
        let t = now();
        let seen = look(path, ROOM).await;
        let took = now() - t;
        match seen {
            Preview::Picture(p) => {
                log!("album: {name}, {} KB, {} x {} in {} us", data.len() >> 10, p.full.0, p.full.1, took);
                face.set_preview(Preview::Picture(p));
            }
            _ => return Err(Error::Broken),
        }
    }
    let t = now();
    for _ in 0..20 {
        screen.draw(&View(&face), 0..75);
    }
    log!("album: schermata intera in {} us", (now() - t) / 20);
    screen.show();

    card::make_folder(&format!("{FOLDER}/a")).await?;
    let item = |name: &str, size| Item { path: format!("{FOLDER}/{name}"), folder: size == 0, size, changed: When(0) };
    let t = now();
    let halt = |h| match h {
        files::work::Halt::Error(e) => e,
        files::work::Halt::Stopped => Error::Busy,
    };
    let one = copy(item("grande.jpg", 1), format!("{FOLDER}/a"), Rc::<Progress>::default()).await.map_err(halt)?;
    log!("album: copiata la grande in {} ms", (now() - t) / 1000);
    let t = now();
    let all = copy(item("a", 0), FOLDER.into(), Rc::<Progress>::default()).await.map_err(halt)?;
    log!("album: copiata la cartella in {} ms, {}", (now() - t) / 1000, (all.ends_with("a (2)") && one.ends_with("a/grande.jpg")) as u8);
    let t = now();
    erase(Item { path: all, ..item("", 0) }, Rc::<Progress>::default()).await.map_err(halt)?;
    log!("album: eliminata in {} ms", (now() - t) / 1000);
    trials::clean().await
}
