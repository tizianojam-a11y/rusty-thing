//! La schermata iniziale usata come farà la scheda.

use rusty_bundle::{File, Item, Package, Suite};
use rusty_hal::{Pad, SCREEN_H, SCREEN_W, TouchPoint, TouchState, button};
use rusty_time::DateTime;
use rusty_ui::{
    BAND, Buffers, Painter,
    bluetooth::Link,
    home::{At, HomeScreen, SYSTEM, View},
    settings::Page,
    strings::Lang,
    theme::DARK,
    wifi::Status,
};

const NOBODY: TouchState = TouchState { points: [TouchPoint { id: 0, x: 0, y: 0 }; rusty_hal::MAX_TOUCHES], count: 0 };
/// Ciò che sta nel fuoco, e i vicini di sotto.
const LEFT: (i32, i32) = (236, 300);
const RIGHT: (i32, i32) = (788, 300);
const LEFT_NEXT: (i32, i32) = (191, 457);
const RIGHT_NEXT: (i32, i32) = (833, 457);
const BACK: (i32, i32) = (48, 48);
const START: (i32, i32) = (200, 520);

fn finger((x, y): (i32, i32)) -> TouchState {
    let mut t = TouchState::default();
    t.points[0] = TouchPoint { id: 0, x: x as u16, y: y as u16 };
    t.count = 1;
    t
}

struct Rig {
    h: HomeScreen,
    now: u64,
}

impl Rig {
    fn new(items: &'static [Item<'static>]) -> Self {
        let mut h = HomeScreen::new(Lang::It, 80);
        h.set_items(items);
        Self { h, now: 1_000_000 }
    }

    fn step(&mut self, t: TouchState) -> Option<String> {
        self.now += 16_667;
        self.h.handle(&t, self.now).map(|a| format!("{a:?}"))
    }

    /// Lascia che tutto si fermi. Restituisce le azioni arrivate intanto.
    fn settle(&mut self) -> Option<String> {
        let mut action = None;
        for _ in 0..200 {
            if !self.h.animating() {
                return action;
            }
            action = action.or(self.step(NOBODY));
        }
        panic!("non si ferma mai");
    }

    fn tap(&mut self, at: (i32, i32)) -> Option<String> {
        let a = self.step(finger(at)).or(self.step(NOBODY));
        a.or(self.settle())
    }

    /// Tiene premuto finché la cartella si apre, poi lascia.
    fn hold(&mut self, at: (i32, i32)) {
        for _ in 0..40 {
            assert_eq!(self.step(finger(at)), None);
        }
        assert_eq!(self.step(NOBODY), None);
        self.settle();
    }

    /// Trascina in verticale, a velocità costante, e lascia.
    fn swipe(&mut self, x: i32, from: i32, to: i32, frames: i32) {
        for i in 0..=frames {
            self.step(finger((x, from + (to - from) * i / frames)));
        }
        self.step(NOBODY);
        self.settle();
    }

    fn pixels(&self) -> Vec<u16> {
        let mut px = vec![0xDEAD; SCREEN_W * SCREEN_H];
        self.h.paint(&mut Painter::new(&mut px, SCREEN_W, 0, &DARK));
        px
    }
}

#[test]
fn two_taps_reach_any_app_of_a_near_world() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    let start = r.pixels();
    // Nel fuoco ci sono le impostazioni, e a destra il Wi-Fi.
    assert_eq!(r.tap(RIGHT), None);
    assert_eq!(r.h.view(), View::Running(At::App(0)));
    assert_eq!(r.tap(BACK), None);
    assert!(r.h.view() == View::Space && start == r.pixels());
    // Il Bluetooth cerca solo a pagina aperta; al ritorno resta nel fuoco.
    assert_eq!(r.tap(RIGHT_NEXT).as_deref(), Some("SearchBluetooth(true)"));
    assert_eq!(r.h.view(), View::Running(At::App(1)));
    assert_eq!(r.tap(BACK).as_deref(), Some("SearchBluetooth(false)"));
    assert_eq!(r.h.view(), View::Space);
    // Il mondo nel fuoco apre il suo menu, qualunque app ci sia a destra.
    assert_eq!(r.tap(LEFT), None);
    assert_eq!(r.h.view(), View::Running(At::World(0)));
    let menu = r.pixels();
    // Dal menu al Bluetooth, e indietro: si resta nel menu.
    assert_eq!(r.tap((264, 195)).as_deref(), Some("SearchBluetooth(true)"));
    assert_eq!(r.tap(BACK).as_deref(), Some("SearchBluetooth(false)"));
    assert!(r.h.view() == View::Running(At::World(0)) && menu == r.pixels());
    r.tap(BACK);
    assert_eq!(r.h.view(), View::Space);
    // Il vicino prima si sceglie, poi si apre: è da costruire, quindi si vede la cartella.
    r.tap(LEFT_NEXT);
    assert_eq!(r.h.view(), View::Space);
    r.tap(LEFT);
    assert_eq!(r.h.view(), View::Folder(At::App(0)));
    let folder = r.pixels();
    r.tap(START);
    assert!(folder == r.pixels(), "il pulsante è spento");
    r.tap(BACK);
    assert_eq!(r.h.view(), View::Space);
}

#[test]
fn the_gamepad_alone_reaches_every_app() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    let start = r.pixels();
    // Un tasto o una levetta per un quadro, poi tutto lasciato.
    let press = |r: &mut Rig, pad: Pad| {
        r.h.settings.bluetooth.set_pad(pad);
        let a = r.step(NOBODY);
        r.h.settings.bluetooth.set_pad(Pad::IDLE);
        a.or(r.step(NOBODY)).or(r.settle())
    };
    let key = |bit| Pad { buttons: bit, ..Pad::IDLE };
    // A apre l'app nel fuoco, B torna, e tutto è com'era.
    assert_eq!(press(&mut r, key(button::A)), None);
    assert_eq!(r.h.view(), View::Running(At::App(0)));
    assert_eq!(press(&mut r, key(button::B)), None);
    assert!(r.h.view() == View::Space && start == r.pixels());
    // Levetta destra giù: il Bluetooth, che cerca finché è aperto.
    assert_eq!(press(&mut r, Pad { right: (0, 30_000), ..Pad::IDLE }), None);
    assert_eq!(press(&mut r, key(button::A)).as_deref(), Some("SearchBluetooth(true)"));
    assert_eq!(r.h.view(), View::Running(At::App(1)));
    assert_eq!(press(&mut r, key(button::B)).as_deref(), Some("SearchBluetooth(false)"));
    assert_eq!(r.h.view(), View::Space);
    // X apre il menu del mondo; dentro, B torna alla schermata iniziale.
    assert_eq!(press(&mut r, key(button::X)), None);
    assert_eq!(r.h.view(), View::Running(At::World(0)));
    assert_eq!(press(&mut r, key(button::B)), None);
    assert_eq!(r.h.view(), View::Space);
    // Su, al primo mondo, non si va oltre; giù con le frecce, il mondo dopo, e Y ne mostra la cartella.
    press(&mut r, key(button::UP));
    assert!(r.pixels() != start, "le app a destra sono di nuovo quelle delle impostazioni, ma il Bluetooth è nel fuoco");
    press(&mut r, key(button::DOWN));
    let other = r.pixels();
    assert_eq!(press(&mut r, key(button::Y)), None);
    assert_eq!(r.h.view(), View::Folder(At::App(0)));
    // A sul pulsante spento non fa niente; B chiude.
    assert_eq!(press(&mut r, key(button::A)), None);
    assert_eq!(r.h.view(), View::Folder(At::App(0)));
    assert_eq!(press(&mut r, key(button::B)), None);
    assert!(r.h.view() == View::Space && other == r.pixels());
}

/// Le impostazioni col solo gamepad (J4): dal menu si apre ogni pagina, B torna al menu con la scelta sulla voce da cui si
/// era entrati; la luminosità e la lingua si cambiano senza dito.
#[test]
fn the_gamepad_alone_walks_every_settings_page() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    let press = |r: &mut Rig, pad: Pad| {
        r.h.settings.bluetooth.set_pad(pad);
        let a = r.step(NOBODY);
        r.h.settings.bluetooth.set_pad(Pad::IDLE);
        a.or(r.step(NOBODY)).or(r.settle())
    };
    let key = |bit| Pad { buttons: bit, ..Pad::IDLE };
    // X apre il menu del mondo delle impostazioni, già con una voce scelta.
    press(&mut r, key(button::X));
    assert_eq!(r.h.settings.page(), Page::Menu);
    let first = r.h.settings.chosen().expect("col gamepad si entra con una voce scelta");
    // A zig-zag sulle due colonne: destra, giù, sinistra, giù. Ogni voce che apre una pagina si apre e si chiude. Ci si
    // ferma all'ultima pagina: oltre ci sono solo voci da costruire, e il segno salterebbe su "Indietro".
    let all = ["Screen", "Wifi", "Bluetooth", "Language", "System", "Camera", "Storage", "Clock", "Cast"];
    let mut seen = std::collections::HashSet::new();
    for i in 0..16 {
        if seen.len() == all.len() {
            break;
        }
        let here = r.h.settings.chosen();
        let a = press(&mut r, key(button::A));
        let page = r.h.settings.page();
        if page != Page::Menu {
            seen.insert(format!("{page:?}"));
            let lists = matches!(page, Page::Wifi | Page::Bluetooth);
            assert!(lists || r.h.settings.chosen().is_some(), "{page:?}: nessun controllo scelto");
            let b = press(&mut r, key(button::B));
            assert_eq!((r.h.settings.page(), r.h.settings.chosen()), (Page::Menu, here), "{page:?}: {a:?} {b:?}");
        }
        press(&mut r, key([button::RIGHT, button::DOWN, button::LEFT, button::DOWN][i % 4]));
    }
    assert!(all.iter().all(|p| seen.contains(*p)), "aperte solo {seen:?}");
    // Su fino in cima, otto righe: la freccia "Indietro"; A chiude il menu.
    for _ in 0..9 {
        press(&mut r, key(button::UP));
    }
    assert_eq!(r.h.settings.chosen(), Some(rusty_ui::Rect::new(16, 16, 64, 64)));
    press(&mut r, key(button::A));
    assert_eq!(r.h.view(), View::Space);
    // Di nuovo dentro: la prima voce è "Schermo". Il cursore della luminosità si sposta di lato.
    press(&mut r, key(button::X));
    assert_eq!(r.h.settings.chosen(), Some(first));
    press(&mut r, key(button::A));
    assert_eq!(r.h.settings.page(), Page::Screen);
    let before = r.h.settings.brightness();
    assert_eq!(press(&mut r, key(button::RIGHT)).as_deref(), Some(format!("Brightness({})", before + 1).as_str()));
    assert_eq!(press(&mut r, key(button::LEFT)).as_deref(), Some(format!("Brightness({before})").as_str()));
    // Giù sulle durate (sotto il centro del cursore c'è quella già scelta), una a destra: A la sceglie.
    press(&mut r, key(button::DOWN));
    press(&mut r, key(button::RIGHT));
    assert!(press(&mut r, key(button::A)).is_some_and(|a| a.starts_with("ScreenOff")));
    press(&mut r, key(button::B));
    // La lingua: giù e a destra fino a "Lingua", A, giù sull'inglese, A.
    press(&mut r, key(button::RIGHT));
    press(&mut r, key(button::DOWN));
    press(&mut r, key(button::A));
    assert_eq!(r.h.settings.page(), Page::Language);
    press(&mut r, key(button::DOWN));
    assert_eq!(press(&mut r, key(button::A)).as_deref(), Some("Language(En)"));
    // Il dito: il segno sparisce.
    r.tap((700, 560));
    assert_eq!(r.h.settings.chosen(), None);
}

#[test]
fn a_button_still_down_from_an_app_does_not_count() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    // Si torna da un'app chiusa con A ancora giù: non deve riaprire niente.
    r.h.settings.bluetooth.set_pad(Pad { buttons: button::A, ..Pad::IDLE });
    r.h.enter(&NOBODY);
    assert_eq!(r.step(NOBODY), None);
    r.settle();
    assert_eq!(r.h.view(), View::Space);
}

#[test]
fn the_thumbs_turn_the_orbits() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    let start = r.pixels();
    r.swipe(200, 450, 300, 30);
    assert!(start != r.pixels());
    r.swipe(200, 300, 450, 30);
    assert!(start == r.pixels(), "avanti e indietro riporta allo stesso posto");
    // Un colpo deciso arriva in fondo, e oltre non si va.
    for _ in 0..4 {
        r.swipe(200, 560, 60, 5);
    }
    let end = r.pixels();
    r.swipe(200, 560, 60, 5);
    assert!(end == r.pixels());
    // Trascinare non apre niente, nemmeno partendo da un corpo e fermandosi a lungo.
    for _ in 0..60 {
        r.step(finger((230, 300)));
        r.step(finger((230, 340)));
    }
    r.step(NOBODY);
    r.settle();
    assert_eq!(r.h.view(), View::Space);
    // Al centro non c'è niente da toccare.
    assert_eq!(r.tap((512, 300)), None);
    assert_eq!(r.h.view(), View::Space);
}

#[test]
fn the_other_tear_stays_still() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    let start = r.pixels();
    // Le fibre del bordo, lontano dai corpi vicini.
    let fibers = |x0: usize| -> Vec<usize> {
        let fiber = [0x887C70u32, 0xC0B4A0].map(|c| (c >> 8 & 0xF800 | c >> 5 & 0x07E0 | c >> 3 & 0x001F) as u16);
        (230..370).flat_map(|y| (x0..x0 + 240).map(move |x| y * SCREEN_W + x)).filter(|&i| fiber.contains(&start[i])).collect()
    };
    let right = fibers(668);
    assert!(right.len() > 500);
    for i in 0..30 {
        r.step(finger((200, 450 - 8 * i)));
        let now = r.pixels();
        assert!(right.iter().all(|&i| now[i] == start[i]), "quadro {i}: si muove anche il lato fermo");
    }
}

#[test]
fn every_settings_page_opens_and_closes() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    assert_eq!(r.tap(RIGHT_NEXT).as_deref(), Some("SearchBluetooth(true)"));
    assert_eq!(r.tap(BACK).as_deref(), Some("SearchBluetooth(false)"));
    r.tap(RIGHT_NEXT);
    assert_eq!(r.h.view(), View::Running(At::App(2)));
    r.tap(BACK);
    assert_eq!(r.h.view(), View::Space);
}

#[test]
fn holding_shows_the_folder() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    let start = r.pixels();
    r.hold(RIGHT);
    assert_eq!(r.h.view(), View::Folder(At::App(0)));
    r.tap(BACK);
    assert!(start == r.pixels());
    r.hold(RIGHT);
    r.tap(START);
    assert_eq!(r.h.view(), View::Running(At::App(0)));
    r.tap(BACK);
    r.hold(LEFT);
    assert_eq!(r.h.view(), View::Folder(At::World(0)));
    r.tap(START);
    assert_eq!(r.h.view(), View::Running(At::World(0)));
    r.tap(BACK);
    // Anche la cartella di un mondo vicino.
    r.hold(LEFT_NEXT);
    assert_eq!(r.h.view(), View::Folder(At::World(1)));
    r.tap(BACK);
    assert!(start == r.pixels());
}

static ICON: [u8; rusty_bundle::ICON_BYTES] = [0x5A; rusty_bundle::ICON_BYTES];
static MANY: [File; 12] = [File { path: "res/un nome di file davvero molto lungo che non ci sta.png", bytes: 1_234_567 }; 12];
const APP: Package = Package { folder: "a.app", manifest: "id=a\nname=Un nome troppo lungo\nversion=1\nmain=bin/a", icon: &ICON, files: &MANY, place: "", flaw: None };
const BROKEN: Package = Package { manifest: "id=a", ..APP };
static APPS: [Package; 20] = [APP; 20];
static ODD: [Item; 4] = [
    Item::App(BROKEN),
    Item::App(APP),
    Item::Suite(Suite { folder: "b.suite", manifest: "id=b\nname=B", icon: &ICON, files: &MANY, apps: &APPS }),
    Item::Suite(Suite { folder: "c.suite", manifest: "id=c\nname=C", icon: &ICON, files: &[], apps: &[BROKEN] }),
];

#[test]
fn odd_folders_do_no_harm() {
    let mut h = HomeScreen::new(Lang::It, 80);
    assert_eq!(h.set_items(&ODD), 1, "solo quella illeggibile resta fuori");
    let mut r = Rig { h, now: 0 };
    r.settle();
    // Un'app sola, senza suite: a destra non c'è niente.
    r.pixels();
    r.tap(RIGHT);
    assert_eq!(r.h.view(), View::Space);
    r.tap(LEFT);
    assert_eq!(r.h.view(), View::Folder(At::World(0)));
    r.pixels();
    r.tap(BACK);
    for world in [1, 2] {
        r.tap(LEFT_NEXT);
        r.pixels();
        r.tap(LEFT);
        r.pixels();
        if r.h.view() != View::Space {
            r.tap(BACK);
        }
        r.hold(LEFT);
        assert_eq!(r.h.view(), View::Folder(At::World(world)));
        r.pixels();
        r.tap(BACK);
    }
    // Nessun mondo: resta l'ora.
    let mut r = Rig::new(&[]);
    r.settle();
    for at in [LEFT, RIGHT, LEFT_NEXT, (512, 300)] {
        r.tap(at);
        r.pixels();
    }
    r.swipe(200, 500, 100, 5);
    assert_eq!(r.h.view(), View::Space);
}

/// Generatore minimo (xorshift): le prove devono ripetersi uguali.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }
}

#[test]
fn dirty_bands_never_miss_a_pixel() {
    for seed in 1..=8u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut r = Rig::new(if seed % 2 == 0 { &ODD } else { &SYSTEM });
        let mut fbs = vec![vec![0xBEEF; SCREEN_W * SCREEN_H]; 3];
        let mut buffers = Buffers::<3>::new();
        let (mut back, mut front, mut at) = (0, 0, None::<(i32, i32)>);
        let mut views = std::collections::HashSet::new();
        for step in 0..2500 {
            match rng.below(30) {
                0 => r.h.settings.wifi.set_status(Status::Idle),
                1 => r.h.settings.wifi.set_status(Status::Connected { ip: [10, 0, 0, 1] }),
                2 => r.h.settings.bluetooth.set_link([Link::Off, Link::Connected][rng.below(2) as usize], 1),
                3 => r.h.set_clock(None),
                4..7 => {
                    let at = rng.below(4_000_000_000) as i64 * 1_000_000;
                    r.h.set_clock(Some(DateTime::utc(at)));
                }
                // Il gamepad: frecce e tasti, a volte tenuti, così la scintilla corre e si ripete.
                7..11 => {
                    let keys = [0, button::UP, button::DOWN, button::LEFT, button::RIGHT, button::A, button::B, button::X];
                    let buttons = keys[rng.below(keys.len() as u64) as usize];
                    r.h.settings.bluetooth.set_pad(Pad { buttons, ..Pad::IDLE });
                }
                _ => {}
            }
            let spots = [LEFT, RIGHT, LEFT_NEXT, RIGHT_NEXT, BACK, START, (191, 143), (700, 100)];
            at = match at {
                Some(_) if rng.below(8) == 0 => None,
                Some((x, y)) if step / 100 % 2 == 0 => Some((x, (y + rng.below(90) as i32 - 45).clamp(0, 599))),
                Some(at) => Some(at),
                None => Some(spots[rng.below(spots.len() as u64) as usize]),
            };
            // A volte passa più tempo: la pressione lunga deve scattare.
            r.now += [0, 200_000][(rng.below(4) == 0) as usize];
            r.step(at.map_or(NOBODY, finger));
            views.insert(format!("{:?}", r.h.view()));
            let bands = buffers.plan(r.h.take_dirty(), back);
            for b in bands.iter() {
                let band = &mut fbs[back][b * BAND * SCREEN_W..][..BAND * SCREEN_W];
                r.h.paint(&mut Painter::new(band, SCREEN_W, (b * BAND) as i32, &DARK));
            }
            if !bands.is_empty() {
                (front, back) = (back, (back + 1) % 3);
            }
            let want = r.pixels();
            if let Some(i) = (0..want.len()).find(|&i| want[i] != fbs[front][i]) {
                panic!("seme {seed}, passo {step}: pixel ({}, {}) vecchio", i % SCREEN_W, i / SCREEN_W);
            }
        }
        assert!(views.len() >= 4, "seme {seed}: viste solo {views:?}");
    }
}

#[test]
fn stick_movements_cost_nothing_here() {
    let mut r = Rig::new(&SYSTEM);
    r.settle();
    r.h.settings.bluetooth.set_link(Link::Connected, 1);
    r.h.take_dirty();
    for i in 0..50 {
        r.h.settings.bluetooth.set_pad(rusty_hal::Pad { left: (i * 500, 0), ..Default::default() });
        r.step(NOBODY);
        assert!(r.h.take_dirty().is_empty() && !r.h.animating());
    }
}
