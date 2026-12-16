//! Il torchio: sul secondo filo, apre il PDF e ne stampa le tessere che gli si chiedono.
//!
//! Le pagine le conosce solo lui. Con chi disegna lo schermo si parla da [`TALK`]: ordini e richieste in un senso, tessere e
//! misure nell'altro.

use alloc::{string::String, vec, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};
use rusty_pdf::{Area, Book, Trouble, open, wrap};
use rusty_sdk::aside::{self, Shared, Side};

/// Un pezzo di pagina a un certo ingrandimento.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Key {
    pub page: usize,
    /// Pixel per punto.
    pub scale: f32,
    pub area: Area,
}

impl Key {
    pub fn bytes(&self) -> usize {
        self.area.width() * self.area.height() * 2
    }
}

pub struct Tile {
    pub key: Key,
    /// Vuoto se non c'era memoria.
    pub dots: Vec<u16>,
}

pub enum Order {
    Open(Vec<u8>),
    Password(String),
    Close,
}

struct Talk {
    orders: Vec<Order>,
    /// Com'è andata l'apertura: le misure delle pagine, o che cosa non va.
    opened: Option<Result<Vec<(f32, f32)>, Trouble>>,
    wanted: Vec<Key>,
    doing: Option<Key>,
    done: Vec<Tile>,
}

static TALK: Shared<Talk> = Shared::new(Talk { orders: Vec::new(), opened: None, wanted: Vec::new(), doing: None, done: Vec::new() });
/// Ciò che si sta stampando non serve più.
static STOP: AtomicBool = AtomicBool::new(false);

/// Da chiamare una volta, quando l'app parte.
pub fn start() {
    aside::start(press);
}

pub fn order(it: Order) {
    TALK.with(|t| {
        if matches!(it, Order::Close) {
            STOP.store(true, Ordering::Relaxed);
            (t.opened, t.wanted, t.done) = (None, Vec::new(), Vec::new());
        }
        t.orders.push(it);
    });
    aside::ring();
}

pub fn opened() -> Option<Result<Vec<(f32, f32)>, Trouble>> {
    TALK.with(|t| t.opened.take())
}

pub fn done() -> Vec<Tile> {
    TALK.with(|t| core::mem::take(&mut t.done))
}

/// Le tessere che servono adesso, dalla più urgente: al posto di quelle chieste prima.
pub fn ask(mut keys: Vec<Key>) {
    TALK.with(|t| {
        if t.doing.is_some_and(|d| !keys.contains(&d)) {
            STOP.store(true, Ordering::Relaxed);
        }
        keys.retain(|k| t.doing != Some(*k) && t.done.iter().all(|d| d.key != *k));
        core::mem::swap(&mut t.wanted, &mut keys);
    });
    aside::ring();
}

/// Il prossimo ordine, aspettandolo.
fn next(side: &mut Side) -> Order {
    loop {
        match TALK.with(|t| (!t.orders.is_empty()).then(|| t.orders.remove(0))) {
            Some(it) => return it,
            None => side.rest(),
        }
    }
}

fn tell(side: &Side, opened: Result<Vec<(f32, f32)>, Trouble>) {
    TALK.with(|t| {
        // Se intanto si è chiuso, non interessa più a nessuno.
        if t.orders.iter().all(|o| !matches!(o, Order::Close)) {
            t.opened = Some(opened);
        }
    });
    side.ring();
}

fn press(side: &mut Side) {
    loop {
        if let Order::Open(bytes) = next(side) {
            read(side, bytes);
        }
    }
}

fn read(side: &mut Side, bytes: Vec<u8>) {
    let data = wrap(bytes);
    let mut password = String::new();
    let pdf = loop {
        match side.work(|| open(&data, &password)) {
            Ok(pdf) => break pdf,
            Err(e) => {
                tell(side, Err(e));
                match next(side) {
                    Order::Password(p) => password = p,
                    _ => return,
                }
            }
        }
    };
    let mut book = Book::new(&pdf);
    let sizes = side.work(|| (0..book.pages()).map(|n| book.size(n)).collect());
    tell(side, Ok(sizes));
    loop {
        // Dentro lo stesso `with`: una fermata che arriva dopo vale per questa tessera, una di prima no.
        let key = TALK.with(|t| {
            if !t.orders.is_empty() {
                return Err(());
            }
            if !t.wanted.is_empty() {
                STOP.store(false, Ordering::Relaxed);
                t.doing = Some(t.wanted.remove(0));
                return Ok(t.doing);
            }
            Ok(None)
        });
        match key {
            Err(()) => {
                if let Order::Close = next(side) {
                    return;
                }
            }
            Ok(None) => side.rest(),
            Ok(Some(key)) => {
                let dots = side.work(|| print(&mut book, key));
                TALK.with(|t| {
                    t.doing = None;
                    if !STOP.load(Ordering::Relaxed) {
                        t.done.push(Tile { key, dots });
                    }
                });
                side.ring();
            }
        }
    }
}

fn print(book: &mut Book, key: Key) -> Vec<u16> {
    let count = key.area.width() * key.area.height();
    let mut dots = Vec::new();
    if dots.try_reserve_exact(count).is_err() {
        book.forget();
        if dots.try_reserve_exact(count).is_err() {
            return vec![];
        }
    }
    dots.resize(count, 0);
    book.draw(key.page, key.scale, key.area, &mut dots, &STOP);
    dots
}
