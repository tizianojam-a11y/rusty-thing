//! Le app della microSD, dal task che la legge alla schermata iniziale.
//!
//! La memoria è divisa in due metà. In una c'è ciò che la schermata usa; nell'altra il task della microSD scrive l'elenco
//! nuovo, e poi lo offre. La schermata lo prende quando le è comodo, e da quel momento la metà di prima è libera.

use core::cell::Cell;
use critical_section::Mutex;
use log::{info, warn};
use rusty_bundle::{Item, Manifest};
use rusty_catalog::{Arena, Catalog, scan};
use rusty_fs::{Desk, Parts, Volume, parts};
use rusty_rt as rt;
use rusty_sd::Sd;
use rusty_ui::home::{HomeScreen, SYSTEM};

/// Le prove non toccano la scheda di chi sviluppa fuori dalla loro cartella.
const FOLDER: &str = if cfg!(feature = "app-test") { "rusty-prova/App" } else { rusty_catalog::FOLDER };
/// Per ogni metà: un'icona sono 2 KB, e le schede sono corte.
pub const HALF: usize = 256 * 1024;

#[derive(Clone, Copy)]
enum Turn {
    /// La schermata usa la metà `used`, e non c'è niente di nuovo.
    Quiet { used: usize },
    /// Il task della microSD sta scrivendo nell'altra.
    Writing { used: usize },
    /// Nell'altra c'è un elenco da prendere.
    Offered { used: usize, catalog: Catalog<'static> },
    /// La schermata sta cambiando: nessuno tocca niente.
    Taking,
}

static TURN: Mutex<Cell<Turn>> = Mutex::new(Cell::new(Turn::Quiet { used: 0 }));

fn turn<T>(change: impl FnOnce(Turn) -> (Turn, T)) -> T {
    critical_section::with(|cs| {
        let cell = TURN.borrow(cs);
        let (next, out) = change(cell.get());
        cell.set(next);
        out
    })
}

/// Le due metà, del task della microSD.
pub struct Halves([*mut [u8]; 2]);

// SAFETY: la memoria è data per sempre a `Halves`, che ci scrive solo quando è il suo turno.
unsafe impl Send for Halves {}

impl Halves {
    pub fn new(room: &'static mut [u8; 2 * HALF]) -> Self {
        let (a, b) = room.split_at_mut(HALF);
        Self([a, b])
    }

    /// Prepara l'elenco con `fill`, nella metà che la schermata non usa, e lo offre.
    fn offer(&mut self, screen: rt::Task, fill: impl FnOnce(&mut Arena<'static>) -> Catalog<'static>) {
        let used = loop {
            let used = turn(|t| match t {
                Turn::Quiet { used } | Turn::Offered { used, .. } | Turn::Writing { used } => (Turn::Writing { used }, Some(used)),
                Turn::Taking => (t, None),
            });
            match used {
                Some(used) => break used,
                None => rt::sleep(1_000),
            }
        };
        // SAFETY: in `Writing` la schermata usa solo l'altra metà, e ciò che era stato offerto da qui è stato ritirato prima
        // che qualcuno lo prendesse.
        let room: &'static mut [u8] = unsafe { &mut *self.0[1 - used] };
        let catalog = fill(&mut Arena::new(room));
        turn(|_| (Turn::Offered { used, catalog }, ()));
        screen.unpark();
    }

    /// La scheda non c'è: nemmeno le sue app.
    pub fn clear(&mut self, screen: rt::Task) {
        self.offer(screen, |_| Catalog::EMPTY);
    }

    /// Cerca le app in tutti i volumi. Vale il primo che ne ha.
    #[inline(never)]
    pub fn look(&mut self, card: &mut Sd, desk: &mut Desk, screen: rt::Task) {
        let t = rt::now();
        self.offer(screen, |arena| {
            let parts = parts(card).unwrap_or(Parts::NONE);
            for (n, &part) in (1..).zip(parts.iter()) {
                let Ok(mut v) = Volume::open(&mut *card, part, &mut *desk) else { continue };
                match scan(&mut v, n, FOLDER, arena, &known) {
                    Ok(c) if c.suites.is_empty() && c.loose.is_empty() => {}
                    Ok(c) => return c,
                    Err(e) => warn!("app: {e:?}"),
                }
            }
            Catalog::EMPTY
        });
        info!("app: microSD guardata in {} us", rt::now() - t);
    }
}

/// La cartella di un'app installata da sola: `1/App/orologio.app`.
pub fn is_app(path: &str) -> bool {
    let name = path.split_once('/').and_then(|(_, p)| p.strip_prefix(FOLDER)?.strip_prefix('/'));
    name.is_some_and(|n| n.len() > 4 && n.ends_with(".app") && !n.contains('/'))
}

/// È di un'app del sistema: una copiata non può prenderne il posto.
fn known(id: &str) -> bool {
    let apps = SYSTEM.iter().flat_map(|i| match i {
        Item::App(p) => core::slice::from_ref(p),
        Item::Suite(s) => s.apps,
    });
    apps.filter_map(|p| Manifest::parse(p.manifest).ok()).any(|m| m.id == id)
}

/// La schermata prende l'elenco nuovo, se c'è. Dopo, di quello vecchio non le è rimasto niente in mano.
pub fn take(home: &mut HomeScreen) {
    let Some((used, catalog)) = turn(|t| match t {
        Turn::Offered { used, catalog } => (Turn::Taking, Some((1 - used, catalog))),
        _ => (t, None),
    }) else {
        return;
    };
    home.set_card(catalog.suites, catalog.loose);
    turn(|_| (Turn::Quiet { used }, ()));
}
