//! La schermata iniziale: due orbite, una per pollice, e in mezzo ciò che si guarda.
//!
//! La scheda si tiene con due mani ai lati, quindi le dita arrivano ai bordi e il centro è degli occhi:
//! - a sinistra girano i **mondi**, le suite di [`rusty_bundle`]; quello all'altezza del pollice è scelto;
//! - a destra girano le **app** che contiene: un tocco ne avvia una;
//! - al centro si legge l'ora, dove ci si trova e a che punto è; lì non c'è niente da toccare.
//!
//! Dietro c'è il corridoio di una megafab ([`crate::fab`]). Attorno ai due corpi scelti il nero è
//! strappato e si vede il chip ([`crate::tear`]).
//!
//! Tenendo premuto un corpo si guarda dentro la sua cartella. I corpi accesi funzionano, quelli
//! spenti sono ancora da costruire.
//!
//! Le app di oggi sono pagine del sistema, tutte dentro [`SettingsScreen`]: [`HomeScreen`] decide quale
//! si vede, e torna qui quando si chiude.

use crate::{
    Align, Bands, Icon, Painter, R16, Rect,
    fab,
    font::{BODY, CLOCK, SMALL, TITLE, lossy},
    input::{Gesture, Pointer},
    orbit::{BODY as BODY_R, Body, ONE, Orbit, PIVOT, RADIUS, Side},
    settings::{Action, Page, SettingsScreen},
    steer::{Step, Steer},
    strings::{Lang, MONTHS, Text, WEEKDAYS},
    tear::{self, Tear},
    theme::{Color, blend, mix},
    widgets::{Button, Line, SLOP, Style},
};
use core::fmt::Write;
use rusty_bundle::{File, Flaw, ICON_BYTES, ICON_SIDE, Item, Launch, Main, Manifest, Package, Suite, SuiteManifest};
use rusty_hal::{SCREEN_H, SCREEN_W, TouchState, button};
use rusty_time::DateTime;

/// Ciò che fa parte del sistema. Le cartelle vere sono in `apps/`.
pub static SYSTEM: [Item; 7] = {
    macro_rules! suite {
        ($suite:literal, [$($app:literal),*]) => {{
            const CARD: &str = include_str!(concat!("../../../apps/", $suite, "/suite.toml"));
            static ICON: &[u8; ICON_BYTES] = include_bytes!(concat!("../../../apps/", $suite, "/icon.bin"));
            static FILES: [File; 2] = own("suite.toml", CARD);
            static APPS: &[Package] = &[$({
                const CARD: &str = include_str!(concat!("../../../apps/", $suite, "/", $app, "/app.toml"));
                static ICON: &[u8; ICON_BYTES] = include_bytes!(concat!("../../../apps/", $suite, "/", $app, "/icon.bin"));
                static FILES: [File; 2] = own("app.toml", CARD);
                Package { folder: $app, manifest: CARD, icon: ICON, files: &FILES, place: "", flaw: None }
            }),*];
            Item::Suite(Suite { folder: $suite, manifest: CARD, icon: ICON, files: &FILES, apps: APPS })
        }};
    }
    const fn own(name: &'static str, card: &str) -> [File<'static>; 2] {
        [File { path: name, bytes: card.len() as u32 }, File { path: "icon.bin", bytes: ICON_BYTES as u32 }]
    }
    [
        suite!("settings.suite", ["wifi.app", "bluetooth.app", "screen.app", "language.app", "system.app", "camera.app", "storage.app"]),
        suite!("house.suite", ["house.app"]),
        suite!("youtube.suite", ["tube.app"]),
        suite!("games.suite", ["troopers.app", "rusty-cat.app", "rustis.app"]),
        suite!("sd.suite", ["files.app"]),
        suite!("foto.suite", ["foto.app", "video.app", "rec.app"]),
        suite!("office.suite", ["mail.app", "pdf.app", "word.app", "xcel.app", "prez.app"]),
    ]
};

/// Il mondo dove vanno le app della microSD che non hanno una suite.
const LOOSE_IN: &str = "rusty.sd";

/// Quanti corpi può avere un'orbita.
pub const MAX_ITEMS: usize = 12;
/// Da qui in poi il dito non è più un tocco: apre la cartella.
const HOLD_US: u64 = 500_000;
/// Quanto ci mette ad accendersi il chip di destra quando cambia il mondo.
const POWER_US: u64 = 250_000;

const W: i32 = SCREEN_W as i32;
const H: i32 = SCREEN_H as i32;
/// Tra le due orbite, dove nessun pollice arriva.
const CENTER: Rect = Rect::new(318, 0, W - 636, H);
const CLOCK_AT: Rect = Rect::new(CENTER.x, 14, CENTER.w, 92);
const DATE_AT: Rect = Rect::new(CENTER.x, 106, CENTER.w, 34);
const WORLD_AT: Rect = Rect::new(CENTER.x, PIVOT.1 - 68, CENTER.w, 56);
const APP_AT: Rect = Rect::new(CENTER.x, PIVOT.1 + 14, CENTER.w, 44);
const STATE_AT: Rect = Rect::new(CENTER.x, PIVOT.1 + 54, CENTER.w, 34);
const RADIO_AT: Rect = Rect::new(CENTER.x, 144, CENTER.w, 40);

const CARD: Rect = Rect::new(24, 96, 352, 480);
const FILES: Rect = Rect::new(400, 96, W - 424, 480);
const FILE_ROW: i32 = 48;
/// Righe che si vedono: se sono di più, l'ultima sono i puntini.
const FILE_ROWS: usize = 8;

/// Un mondo, o un'app di quello scelto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum At {
    World(usize),
    App(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Space,
    /// Dentro la cartella.
    Folder(At),
    Running(At),
}

#[derive(Clone, Copy)]
struct App {
    package: &'static Package<'static>,
    manifest: Manifest<'static>,
}

impl App {
    fn read(package: &'static Package<'static>) -> Option<Self> {
        Some(Self { package, manifest: Manifest::parse(package.manifest).ok()? })
    }

    /// La pagina del sistema che apre, se è una di quelle.
    fn page(&self) -> Option<Page> {
        page(self.manifest.main)
    }

    /// Che cosa parte, se si può.
    fn target(&self, programs: &[&str]) -> Option<Target> {
        self.page().map(Target::Page).or_else(|| self.program(programs).map(Target::Program))
    }

    /// Il suo programma, se c'è: quello del sistema, o quello nella sua cartella sulla microSD.
    fn program(&self, programs: &[&str]) -> Option<Launch<'static>> {
        let (Manifest { id, quota, main: Main::File(file), .. }, Package { place, flaw: None, .. }) = (self.manifest, *self.package) else { return None };
        (!place.is_empty() || programs.contains(&id)).then_some(Launch { id, quota, place, file })
    }
}

/// Ciò che parte toccando un'app.
#[derive(Clone, Copy)]
enum Target {
    Page(Page),
    Program(Launch<'static>),
}

/// La pagina del sistema con questo nome.
fn page(main: Main) -> Option<Page> {
    match main {
        Main::System("settings") => Some(Page::Menu),
        Main::System("wifi") => Some(Page::Wifi),
        Main::System("bluetooth") => Some(Page::Bluetooth),
        Main::System("screen") => Some(Page::Screen),
        Main::System("language") => Some(Page::Language),
        Main::System("system") => Some(Page::System),
        Main::System("camera") => Some(Page::Camera),
        Main::System("storage") => Some(Page::Storage),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Shown {
    App(App),
    Suite(&'static Suite<'static>, SuiteManifest<'static>),
}

impl Shown {
    fn read(item: &'static Item<'static>) -> Option<Self> {
        match item {
            Item::App(p) => App::read(p).map(Self::App),
            Item::Suite(s) => Some(Self::Suite(s, SuiteManifest::parse(s.manifest).ok()?)),
        }
    }

    fn name(&self, lang: Lang) -> &'static str {
        let (name, en) = match self {
            Self::App(a) => (a.manifest.name, a.manifest.name_en),
            Self::Suite(_, m) => (m.name, m.name_en),
        };
        en.filter(|_| lang.words() == Lang::En).unwrap_or(name)
    }

    fn id(&self) -> &'static str {
        match self {
            Self::App(a) => a.manifest.id,
            Self::Suite(_, m) => m.id,
        }
    }

    fn icon(&self) -> &'static [u8; ICON_BYTES] {
        match self {
            Self::App(a) => a.package.icon,
            Self::Suite(s, _) => s.icon,
        }
    }

    /// Si può usare: ciò che non lo è si vede spento.
    fn ready(&self, programs: &[&str]) -> bool {
        match self {
            Self::App(a) => a.target(programs).is_some(),
            Self::Suite(_, m) => m.needs.is_none(),
        }
    }
}

type Grid = [Option<Shown>; MAX_ITEMS];

/// Il dito appoggiato su un lato.
#[derive(Clone, Copy)]
struct Thumb {
    side: Side,
    /// Il corpo toccato, finché il dito sta fermo.
    on: Option<usize>,
    from: (i32, i32),
    since: u64,
    dragging: bool,
}

/// Che cosa ha fatto un dito sulle orbite: il sistema lo scrive nel registro, per capire i tocchi che non prendono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    /// Appoggiato in `(x, y)`, su un lato: sul corpo `on`, o su nessuno; `moving`, l'orbita girava ancora.
    Down { x: i32, y: i32, left: bool, on: Option<usize>, moving: bool },
    /// Staccato: `opened` il corpo scelto o aperto, `dragged` se ha girato l'orbita.
    Up { opened: Option<usize>, dragged: bool },
}

/// Quanto può ballare il dito di un tocco prima che diventi un trascinamento. Il pollice che preme si schiaccia e si
/// sposta di qualche pixel: 14, come nei pulsanti, ne perdeva.
const TAP_SLOP: i32 = 28;

pub struct HomeScreen {
    /// L'ultimo tocco sulle orbite, per il registro.
    taps: [Option<Tap>; 2],
    view: View,
    dirty: Bands,
    pointer: Pointer,
    /// Il gamepad: levetta sinistra (o frecce) i mondi, destra le app; A apre l'app, X il mondo, Y la cartella, B indietro.
    steer: Steer,
    worlds: Grid,
    /// Quanti mondi sono del sistema: gli altri vengono dalla microSD.
    own: usize,
    /// Le app della microSD senza una suite.
    loose: &'static [Package<'static>],
    /// Le app del mondo scelto, e quale è.
    apps: Grid,
    world: usize,
    left: Orbit,
    right: Orbit,
    /// Uno per lato: ognuno segue solo la sua orbita.
    tears: [Tear; 2],
    /// Da quando si accende il chip di destra, e a che punto è: 256 è acceso.
    switched: u64,
    power: i32,
    thumb: Option<Thumb>,
    /// L'app da aprire, appena finito coi gesti di questo passo.
    opening: Option<(At, Target)>,
    /// L'ultimo comando è venuto dal gamepad, non dal dito: le impostazioni si aprono col segno del fuoco.
    by_pad: bool,
    /// L'icona dell'ultimo programma avviato, centro e raggio in pixel: da lì parte il lampo dell'apertura.
    launched: Option<(i32, i32, i32)>,
    /// Gli `id` delle app di cui c'è il programma.
    programs: &'static [&'static str],
    /// L'app che si è appena chiusa per un errore: si dice finché non si tocca qualcosa.
    fell: Option<&'static str>,
    back: Button,
    start: Button,
    /// `None` finché la rete non ha detto l'ora.
    clock: Option<DateTime>,
    /// Il gamepad è collegato, come si vede ora.
    gamepad: bool,
    pub settings: SettingsScreen,
}

impl HomeScreen {
    pub const fn new(lang: Lang, brightness: u8) -> Self {
        Self {
            taps: [None; 2],
            view: View::Space,
            dirty: Bands::ALL,
            pointer: Pointer::new(),
            worlds: [None; MAX_ITEMS],
            own: 0,
            loose: &[],
            apps: [None; MAX_ITEMS],
            world: 0,
            left: Orbit::new(Side::Left),
            right: Orbit::new(Side::Right),
            tears: [Tear::new(Side::Left), Tear::new(Side::Right)],
            switched: 0,
            power: 256,
            thumb: None,
            opening: None,
            by_pad: false,
            launched: None,
            programs: &[],
            fell: None,
            back: Button::new(Rect::new(16, 16, 64, 64)),
            start: Button::new(Rect::new(CARD.x + 24, CARD.bottom() - 88, CARD.w - 48, 64)),
            clock: None,
            gamepad: false,
            steer: Steer::new(),
            settings: SettingsScreen::new(lang, brightness),
        }
    }

    /// I mondi, nell'ordine dato. Chi ha la scheda illeggibile resta fuori: restituisce quanti non sono
    /// entrati. Va chiamata prima di usare la schermata.
    pub fn set_items(&mut self, items: &'static [Item<'static>]) -> usize {
        let mut good = items.iter().filter_map(Shown::read);
        self.worlds = core::array::from_fn(|_| good.next());
        let count = self.worlds.iter().flatten().count();
        (self.own, self.loose) = (count, &[]);
        self.left.load(count, 0);
        self.load_world(0);
        self.show(View::Space);
        self.tears.iter_mut().for_each(|t| t.follow(0, 0));
        items.len() - count
    }

    /// Le app trovate sulla microSD, al posto di quelle di prima: di quelle, quando torna, qui non c'è più traccia. Le suite
    /// diventano mondi in fondo agli altri, le app sole stanno nel mondo SD.
    pub fn set_card(&mut self, suites: &'static [Item<'static>], loose: &'static [Package<'static>]) {
        self.worlds[self.own..].fill(None);
        for (to, it) in self.worlds[self.own..].iter_mut().zip(suites.iter().filter_map(Shown::read)) {
            *to = Some(it);
        }
        (self.loose, self.fell, self.opening) = (loose, None, None);
        let count = self.worlds.iter().flatten().count();
        // Si resta dov'era, se c'è ancora: i mondi del sistema non cambiano posto.
        let (world, app) = if self.world < count { (self.world, self.right.focus()) } else { (0, 0) };
        self.left.load(count, world);
        self.load_world(world);
        let apps = self.apps.iter().flatten().count();
        self.right.load(apps, app.min(apps.saturating_sub(1)));
        // Una pagina del sistema resta aperta; la cartella che si guardava può non esserci più.
        if !matches!(self.view, View::Running(_)) {
            self.show(View::Space);
        }
    }

    /// Come si chiama l'app con questo `id`.
    fn called(&self, id: &str) -> Option<&'static str> {
        self.packages().filter_map(App::read).find(|a| a.manifest.id == id).map(|a| Shown::App(a).name(self.settings.lang()))
    }

    fn packages(&self) -> impl Iterator<Item = &'static Package<'static>> {
        let inside = self.worlds.iter().flatten().flat_map(|w| match w {
            Shown::Suite(s, _) => s.apps,
            Shown::App(a) => core::slice::from_ref(a.package),
        });
        inside.chain(self.loose)
    }

    /// L'app che apre il file con questo nome, e come si chiama. Prima quelle del sistema.
    pub fn opener(&self, name: &str) -> Option<(Launch<'static>, &'static str)> {
        let lang = self.settings.lang();
        self.packages().filter_map(App::read).filter(|a| a.manifest.opens.file(name)).find_map(|a| Some((a.program(self.programs)?, Shown::App(a).name(lang))))
    }

    /// L'app installata in questa cartella della microSD.
    pub fn installed(&self, place: &str) -> Option<Launch<'static>> {
        self.packages().filter(|p| p.place == place).filter_map(App::read).find_map(|a| a.program(self.programs))
    }

    /// Gli `id` delle app di cui il sistema ha il programma: le altre si vedono spente.
    pub fn set_programs(&mut self, programs: &'static [&'static str]) {
        self.programs = programs;
        self.invalidate();
    }

    /// Il programma chiesto con [`Action::Launch`] è finito, bene o male.
    pub fn returned(&mut self, id: &'static str, fell: bool, touch: &TouchState) {
        self.fell = fell.then_some(id);
        self.pointer.ignore(touch);
        // Sullo schermo c'è ancora roba sua.
        self.invalidate();
    }

    fn load_world(&mut self, i: usize) {
        self.world = i;
        self.apps = [None; MAX_ITEMS];
        if let Some(Shown::Suite(suite, m)) = self.worlds[i] {
            let guests = if m.id == LOOSE_IN && i < self.own { self.loose } else { &[] };
            let mut good = suite.apps.iter().chain(guests).filter_map(App::read).map(Shown::App);
            self.apps = core::array::from_fn(|_| good.next());
        }
        self.right.load(self.apps.iter().flatten().count(), 0);
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// L'ora locale. I secondi non si vedono: si può chiamare a ogni quadro.
    pub fn set_clock(&mut self, now: Option<DateTime>) {
        let minute = now.map(|t| DateTime { second: 0, ..t });
        if minute == self.clock {
            return;
        }
        let day = |t: Option<DateTime>| t.map(|t| (t.year, t.month, t.day));
        // Altrove non si vede, e tornando si ridisegna tutto.
        if self.view == View::Space {
            self.dirty.mark(CLOCK_AT);
            if day(minute) != day(self.clock) {
                self.dirty.mark(DATE_AT);
            }
        }
        self.clock = minute;
    }

    pub fn invalidate(&mut self) {
        self.dirty = Bands::ALL;
        self.settings.invalidate();
    }

    /// Le fasce cambiate dall'ultima chiamata, da passare a [`crate::Buffers::plan`].
    /// I tocchi sulle orbite dall'ultima volta, per il registro.
    pub fn take_taps(&mut self) -> [Option<Tap>; 2] {
        core::mem::take(&mut self.taps)
    }

    fn note(&mut self, tap: Tap) {
        match self.taps.iter_mut().find(|t| t.is_none()) {
            Some(free) => *free = Some(tap),
            None => self.taps = [self.taps[1], Some(tap)],
        }
    }

    pub fn take_dirty(&mut self) -> Bands {
        if matches!(self.view, View::Running(_)) {
            return self.settings.take_dirty();
        }
        // Le levette del gamepad cambiano a ogni quadro, ma qui si vede solo se è collegato.
        self.settings.bluetooth.take_dirty();
        let gamepad = self.settings.bluetooth.connected();
        let news = !self.settings.wifi.take_dirty().is_empty() || gamepad != self.gamepad;
        self.gamepad = gamepad;
        if news && self.view == View::Space {
            self.dirty.mark(RADIO_AT);
            self.dirty.mark(STATE_AT);
        }
        self.dirty.take()
    }

    /// Dove mettere l'immagine della camera, se la sua pagina è quella a schermo.
    pub fn preview(&self) -> Option<Rect> {
        matches!(self.view, View::Running(_)).then(|| self.settings.preview()).flatten()
    }

    /// La pagina del suono è quella a schermo: il microfono va acceso, per la barra del livello.
    pub fn listening(&self) -> bool {
        matches!(self.view, View::Running(_)) && self.settings.listening()
    }

    /// La pagina della memoria è quella a schermo.
    pub fn shows_storage(&self) -> bool {
        matches!(self.view, View::Running(_)) && self.settings.shows_storage()
    }

    /// Qualcosa cambia da solo: `handle` va chiamata a ogni quadro anche se il touch tace.
    pub fn animating(&self) -> bool {
        match self.view {
            View::Space => self.power < 256 || self.thumb.is_some() || self.left.moving() || self.right.moving() || self.steer.holding_up_down(),
            View::Folder(_) => false,
            View::Running(_) => self.settings.animating() || self.steer.holding(),
        }
    }

    /// Si arriva da un'altra schermata: le orbite entrano dai lati, e le dita già appoggiate non contano
    /// finché non si staccano.
    pub fn enter(&mut self, touch: &TouchState) {
        self.pointer.ignore(touch);
        // Il tasto che ha chiuso l'app è ancora giù: qui non conta.
        self.steer.ignore(&self.settings.bluetooth.pad());
        self.dirty = Bands::ALL;
    }

    fn get(&self, at: At) -> Option<&Shown> {
        match at {
            At::World(i) => self.worlds[i].as_ref(),
            At::App(i) => self.apps[i].as_ref(),
        }
    }

    /// Un passo: lo stato del touch e l'istante in microsecondi. Restituisce al massimo un'azione.
    pub fn handle(&mut self, touch: &TouchState, now: u64) -> Option<Action<'_>> {
        let (pad, mut steer) = (self.settings.bluetooth.pad(), core::mem::take(&mut self.steer));
        let (mut steps, mut count) = ([Step::Press(0); 8], 0);
        steer.update(&pad, now, |step| {
            if let Some(s) = steps.get_mut(count) {
                (*s, count) = (step, count + 1);
            }
        });
        self.steer = steer;
        let steps = &steps[..count];
        if let View::Running(at) = self.view {
            // Entrando dal Bluetooth, la fine della ricerca è anche la chiusura della pagina.
            let bluetooth = matches!(self.get(at), Some(Shown::App(a)) if a.page() == Some(Page::Bluetooth));
            let mut action = None;
            for &step in steps {
                let a = match step {
                    Step::Press(button::B) => self.settings.back(touch),
                    step => self.settings.steer(step, touch, now),
                };
                action = action.or(a);
            }
            let action = match action {
                Some(action) => action,
                None => self.settings.handle(touch, now)?,
            };
            if action == Action::Close || bluetooth && action == Action::SearchBluetooth(false) {
                self.pointer.ignore(touch);
                (self.view, self.dirty) = (View::Space, Bands::ALL);
            }
            return (action != Action::Close).then_some(action);
        }
        for &step in steps {
            self.press(step);
        }
        if self.left.advance(now) | self.right.advance(now) && self.view == View::Space {
            self.dirty = Bands::ALL;
        }
        for g in self.pointer.update(touch, false).into_iter().flatten() {
            if matches!(g, Gesture::Down { .. }) {
                self.by_pad = false;
            }
            match self.view {
                View::Folder(at) => self.touch_folder(g, at),
                _ => self.touch_space(g, now),
            }
        }
        if let Some(Thumb { side, on: Some(i), since, dragging: false, .. }) = self.thumb
            && now.saturating_sub(since) >= HOLD_US
        {
            self.orbit(side).release(now);
            let at = if side == Side::Left { At::World(i) } else { At::App(i) };
            // Mentre il dito era giù il gamepad può aver cambiato mondo, e lì sotto non c'è più niente.
            if self.get(at).is_some() {
                self.show(View::Folder(at));
            }
            // Il dito che ha aperto la cartella non deve toccarne i pulsanti.
            self.pointer.ignore(touch);
        }
        let world = self.left.focus();
        if world != self.world {
            self.load_world(world);
            (self.switched, self.power) = (now, 0);
            self.dirty = Bands::ALL;
            // Il gamepad ha cambiato mondo mentre il dito apriva una cartella: le sue app non ci sono più.
            if let View::Folder(at) = self.view
                && self.get(at).is_none()
            {
                self.show(View::Space);
            }
        } else if self.power < 256 {
            self.power = (now.saturating_sub(self.switched).min(POWER_US) * 256 / POWER_US) as i32;
            self.dirty = Bands::ALL;
        }
        // Si muove solo il lato che un pollice gira. A destra, cambiando mondo, passa la corrente.
        for (tear, orbit, pulse) in [(0, &self.left, 0), (1, &self.right, self.power)] {
            self.tears[tear].follow(orbit.travel(), pulse);
        }
        // Si entra e basta: nessun effetto, il dito vede subito la pagina.
        let (at, page) = match self.opening.take()? {
            (at, Target::Page(page)) => (at, page),
            (at, Target::Program(launch)) => {
                let c = match at {
                    At::World(i) => self.left.body(i).circle,
                    At::App(i) => self.right.body(i).circle,
                };
                self.launched = Some((c.x / 16, c.y / 16, c.r / 16));
                return Some(Action::Launch(launch));
            }
        };
        self.show(View::Running(at));
        self.settings.open(page, touch);
        if self.by_pad {
            self.settings.use_pad(now);
        }
        (page == Page::Bluetooth).then_some(Action::SearchBluetooth(true))
    }

    /// Un passo del gamepad nella schermata iniziale o in una cartella. Le impostazioni aperte li hanno già avuti.
    fn press(&mut self, step: Step) {
        self.by_pad = true;
        match (self.view, step) {
            (View::Folder(_), Step::Press(button::B)) => self.show(View::Space),
            (View::Folder(at), Step::Press(button::A)) => self.start_folder(at),
            (View::Space, Step::Left(by)) => self.left.step(by),
            (View::Space, Step::Right(by)) => self.right.step(by),
            (View::Space, Step::Press(button::A)) => self.launch(At::App(self.right.focus())),
            (View::Space, Step::Press(button::X)) => self.launch(At::World(self.left.focus())),
            (View::Space, Step::Press(button::Y)) if self.apps[self.right.focus()].is_some() => self.show(View::Folder(At::App(self.right.focus()))),
            _ => return,
        }
        self.dirty = Bands::ALL;
    }

    fn show(&mut self, view: View) {
        (self.view, self.dirty, self.thumb) = (view, Bands::ALL, None);
    }

    fn orbit(&mut self, side: Side) -> &mut Orbit {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    fn touch_space(&mut self, g: Gesture, now: u64) {
        match g {
            Gesture::Down { x, y } => {
                if self.fell.take().is_some() {
                    self.dirty = Bands::ALL;
                }
                let side = match x {
                    _ if x < CENTER.x + SLOP => Side::Left,
                    _ if x >= CENTER.right() - SLOP => Side::Right,
                    _ => return,
                };
                let orbit = self.orbit(side);
                // Un dito su un'orbita che corre la ferma, e basta. Ma quella che si sta solo posando sul suo corpo
                // si lascia toccare: dopo un tocco ci mette mezzo secondo, e il secondo tocco andava perso.
                let moving = orbit.spinning();
                let on = if moving { None } else { orbit.hit(x, y) };
                orbit.grab(y, now);
                self.thumb = Some(Thumb { side, on, from: (x, y), since: now, dragging: false });
                self.note(Tap::Down { x, y, left: side == Side::Left, on, moving });
                self.dirty = Bands::ALL;
            }
            Gesture::Move { x, y } => {
                let Some(mut t) = self.thumb else { return };
                if !t.dragging && (y - t.from.1).abs().max((x - t.from.0).abs()) > TAP_SLOP {
                    // Riparte da qui, così il corpo non salta.
                    (t.dragging, t.on) = (true, None);
                    self.orbit(t.side).grab(y, now);
                }
                if t.dragging {
                    self.orbit(t.side).drag(y, now);
                }
                self.thumb = Some(t);
                self.dirty = Bands::ALL;
            }
            Gesture::Up => {
                let Some(t) = self.thumb.take() else { return };
                self.orbit(t.side).release(now);
                self.dirty = Bands::ALL;
                self.note(Tap::Up { opened: t.on, dragged: t.dragging });
                if let Some(i) = t.on {
                    let chosen = self.orbit(t.side).focus() == i;
                    self.orbit(t.side).turn_to(i);
                    match t.side {
                        // Il primo tocco sceglie il mondo, il secondo ci entra.
                        Side::Left if chosen => self.launch(At::World(i)),
                        Side::Left => {}
                        Side::Right => self.launch(At::App(i)),
                    }
                }
            }
        }
    }

    /// L'icona dell'ultimo programma avviato: centro e raggio, in pixel.
    /// Porta nel fuoco il mondo `world` (il nome italiano) e l'app `id`, e dice dove toccarla. Per le prove col dito finto.
    pub fn aim(&mut self, world: &str, id: &str) -> Option<(i32, i32)> {
        let w = self.worlds.iter().position(|w| w.as_ref().is_some_and(|w| w.name(Lang::It) == world))?;
        self.left.load(self.worlds.iter().flatten().count(), w);
        self.load_world(w);
        let app = self.apps.iter().position(|a| matches!(a, Some(Shown::App(a)) if a.manifest.id == id))?;
        self.right.load(self.apps.iter().flatten().count(), app);
        self.invalidate();
        let at = self.right.point(0, RADIUS);
        Some((at.0 >> 4, at.1 >> 4))
    }

    pub fn launched_from(&self) -> Option<(i32, i32, i32)> {
        self.launched
    }

    /// Avvia l'app, se si può: altrimenti mostra la sua cartella. Un mondo apre il suo menu, se ce l'ha, o
    /// l'app nel fuoco.
    fn launch(&mut self, at: At) {
        let Some(&it) = self.get(at) else { return };
        let target = match it {
            Shown::App(app) => app.target(self.programs),
            Shown::Suite(_, m) => match m.main {
                Some(main) => page(main).map(Target::Page),
                None => return self.launch(At::App(self.right.focus())),
            },
        };
        match target {
            Some(target) => {
                // Tornando, ciò che si è aperto si trova già nel fuoco.
                self.left.settle();
                self.right.settle();
                self.opening = Some((at, target));
            }
            None => self.show(View::Folder(at)),
        }
    }

    fn touch_folder(&mut self, g: Gesture, at: At) {
        if self.back.touch(g, &mut self.dirty) {
            self.show(View::Space);
        } else if self.start.touch(g, &mut self.dirty) {
            self.start_folder(at);
        }
    }

    /// "Avvia", dalla cartella.
    fn start_folder(&mut self, at: At) {
        if !self.get(at).is_some_and(|s| s.ready(self.programs)) {
            return;
        }
        self.show(View::Space);
        // La cartella di un mondo che non era quello scelto.
        if let At::World(i) = at
            && i != self.world
        {
            self.left.turn_to(i);
            self.load_world(i);
        }
        self.launch(at);
    }

    /// Disegna la parte di schermata che cade nella fascia di `p`.
    pub fn paint(&self, p: &mut Painter) {
        let lang = self.settings.lang();
        match self.view {
            View::Running(_) => return self.settings.paint(p),
            View::Folder(at) => {
                if let Some(it) = self.get(at) {
                    self.paint_folder(p, it, lang);
                }
                return;
            }
            View::Space => {}
        }
        p.fill(Rect::new(0, 0, W, H), Color::Screen);
        let sides = [(&self.left, &self.worlds, Side::Left), (&self.right, &self.apps, Side::Right)];
        fab::paint(p);
        for (orbit, _, side) in sides {
            fab::carriers(p, side, orbit.travel());
        }
        for (orbit, bodies, side) in sides {
            if bodies[orbit.focus()].is_some() {
                let (x, y) = orbit.point(0, RADIUS);
                self.tears[side as usize].paint(p, (x >> 4, y >> 4));
            }
        }
        self.paint_center(p, lang);
        for (orbit, bodies, side) in sides {
            for (i, it) in bodies.iter().enumerate() {
                let Some(it) = it else { break };
                // Oltre i due vicini i corpi sono fuori dallo schermo, ma il loro nome no.
                if (i as i32 * ONE - orbit.position()).abs() > 5 * ONE / 2 {
                    continue;
                }
                let pressed = self.thumb.is_some_and(|t| t.side == side && t.on == Some(i));
                let power = if side == Side::Right { self.power } else { 256 };
                // La riga incisa dice la famiglia: il mondo, per i mondi e per le app che vi stanno.
                let world = if side == Side::Left { bodies[i].as_ref() } else { self.worlds[self.world].as_ref() };
                let kin = world.map_or(0, |w| family(w.id()));
                paint_body(p, orbit.body(i), power, it, it.ready(self.programs), side, pressed, kin, lang);
            }
        }
    }

    fn paint_center(&self, p: &mut Painter, lang: Lang) {
        let label = |p: &mut Painter, font, at, text: &Line<48>, ink| p.label(font, at, Align::Center, text.chars(), ink, Color::Screen);
        match self.clock {
            Some(t) => {
                let mut line = Line::new();
                let _ = write!(line, "{:02}:{:02}", t.hour, t.minute);
                label(p, &CLOCK, CLOCK_AT, &line, Color::Text);
                let mut line = Line::new();
                let (weekday, month) = (WEEKDAYS[lang.words() as usize][t.weekday as usize % 7], MONTHS[lang.words() as usize][(t.month as usize + 11) % 12]);
                let _ = write!(line, "{weekday} {} {month}", t.day);
                label(p, &SMALL, DATE_AT, &line, Color::Dim);
            }
            None => p.label(&TITLE, CLOCK_AT, Align::Center, "Rusty Thing".chars(), Color::Text, Color::Screen),
        }
        // Dal mondo all'app: la linea unisce i due corpi nel fuoco.
        let (world, app) = (self.worlds[self.world].as_ref(), self.apps[self.right.focus()].as_ref());
        if let Some(world) = world {
            p.label(&TITLE, WORLD_AT, Align::Center, world.name(lang).chars(), Color::Text, Color::Screen);
        }
        if let Some(app) = app {
            let edge = |o: &Orbit| o.point(0, RADIUS).0 >> 4;
            let (x0, x1) = (edge(&self.left) + tear::REACH + 8, edge(&self.right) - tear::REACH - 8);
            p.fill(Rect::new(x0, PIVOT.1 - 1, x1 - x0, 2), Color::Key);
            let ink = if app.ready(self.programs) { Color::AccentPressed } else { Color::Dim };
            p.label(&BODY, APP_AT, Align::Center, app.name(lang).chars(), ink, Color::Screen);
        }
        self.paint_state(p, world, app, lang);

        let mut x = W / 2 - if self.gamepad { 40 } else { 16 };
        p.icon(Icon::Wifi, Rect { x, w: 32, ..RADIO_AT }, self.settings.wifi.summary().map_or_else(|(_, ink)| ink, |_| Color::Dim), Color::Screen);
        if self.gamepad {
            x += 48;
            p.icon(Icon::Gamepad, Rect { x, w: 32, ..RADIO_AT }, Color::Dim, Color::Screen);
        }
    }

    /// A che punto è ciò che si guarda: dal vivo se funziona, altrimenti che cosa manca.
    fn paint_state(&self, p: &mut Painter, world: Option<&Shown>, app: Option<&Shown>, lang: Lang) {
        if let Some(Shown::App(app)) = app
            && self.fell.is_some_and(|id| id == app.manifest.id || self.called(id).is_none())
        {
            return p.label(&SMALL, STATE_AT, Align::Center, Text::Fell.get(lang).chars(), Color::Error, Color::Screen);
        }
        // Un'altra app, aperta da quella che si guarda.
        if let Some(name) = self.fell.and_then(|id| self.called(id)) {
            let text = name.chars().chain(": ".chars()).chain(Text::Fell.get(lang).chars().flat_map(char::to_lowercase));
            return p.label(&SMALL, STATE_AT, Align::Center, text, Color::Error, Color::Screen);
        }
        if let Some(Shown::App(App { package: Package { flaw: Some(flaw), .. }, .. })) = app {
            return p.label(&SMALL, STATE_AT, Align::Center, tell(*flaw).get(lang).chars(), Color::Error, Color::Screen);
        }
        // Ciò che manca alla suite, se manca anche all'app.
        if !app.is_some_and(|a| a.ready(self.programs))
            && let Some(Shown::Suite(_, m)) = world
            && let Some(needs) = m.needs_en.filter(|_| lang.words() == Lang::En).or(m.needs)
        {
            return p.label(&SMALL, STATE_AT, Align::Center, needs.chars(), Color::Dim, Color::Screen);
        }
        let Some(Shown::App(app)) = app else { return };
        match app.page() {
            Some(Page::Wifi) => match self.settings.wifi.summary() {
                Ok(name) => p.label(&SMALL, STATE_AT, Align::Center, lossy(name), Color::Text, Color::Screen),
                Err((text, ink)) => p.label(&SMALL, STATE_AT, Align::Center, text.get(lang).chars(), ink, Color::Screen),
            },
            Some(Page::Bluetooth) => {
                let text = if self.gamepad { Text::Connected } else { Text::NotConnected };
                p.label(&SMALL, STATE_AT, Align::Center, text.get(lang).chars(), Color::Dim, Color::Screen);
            }
            Some(page) => {
                let mut line = Line::<48>::new();
                let _ = match page {
                    Page::Screen => write!(line, "{} {}%", Text::Brightness.get(lang), self.settings.brightness()),
                    Page::Language => line.write_str(lang.name()),
                    _ => write!(line, "{} {}", Text::Version.get(lang), self.settings.version()),
                };
                p.label(&SMALL, STATE_AT, Align::Center, line.chars(), Color::Dim, Color::Screen);
            }
            None if app.target(self.programs).is_some() => {
                let text = Text::Version.get(lang).chars().chain([' ']).chain(app.manifest.version.chars());
                p.label(&SMALL, STATE_AT, Align::Center, text, Color::Dim, Color::Screen);
            }
            None => {}
        }
    }

    fn paint_folder(&self, p: &mut Painter, it: &Shown, lang: Lang) {
        // Che cosa parte, se è pronto, e chi è.
        let (folder, files, inside, id, version, what, ready): (_, _, &[Package], _, _, _, _) = match it {
            Shown::App(a) => {
                let ready = it.ready(self.programs);
                let what = match a.manifest.main {
                    _ if let Some(flaw) = a.package.flaw => tell(flaw).get(lang),
                    _ if !ready => Text::NotYet.get(lang),
                    Main::System(_) => Text::InSystem.get(lang),
                    Main::File(path) => path,
                };
                (a.package.folder, a.package.files, &[], a.manifest.id, Some(a.manifest.version), what, ready)
            }
            Shown::Suite(s, m) => {
                let ready = it.ready(self.programs);
                let what = if ready { Text::Suite } else { Text::NotYet };
                (s.folder, s.files, s.apps, m.id, None, what.get(lang), ready)
            }
        };
        p.fill(Rect::new(0, 0, W, SCREEN_H as i32), Color::Screen);
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        p.label(&TITLE, Rect::new(96, 16, W - 128, 64), Align::Left, folder.chars(), Color::Text, Color::Screen);

        p.round(CARD, R16, Color::Panel, Color::Screen);
        let kin = self.worlds[self.world].as_ref().map_or(family(it.id()), |w| family(w.id()));
        let mut look = Look::new(p.theme(), 0, ready, false, kin);
        look.ink = p.theme().color(Color::Accent);
        paint_chip(p, (CARD.x + CARD.w / 2, CARD.y + 80), it.icon(), &look);
        let mut row = Rect::new(CARD.x + 16, CARD.y + 144, CARD.w - 32, 44);
        p.label(&BODY, row, Align::Center, it.name(lang).chars(), Color::Text, Color::Panel);
        row = Rect { y: row.bottom(), h: 32, ..row };
        p.label(&SMALL, row, Align::Center, id.chars(), Color::Dim, Color::Panel);
        row.y += 32;
        if let Some(v) = version {
            p.label(&SMALL, row, Align::Center, Text::Version.get(lang).chars().chain([' ']).chain(v.chars()), Color::Dim, Color::Panel);
        }
        p.label(&SMALL, Rect { y: self.start.rect.y - 44, ..row }, Align::Center, what.chars(), Color::Dim, Color::Panel);
        self.start.paint(p, Text::Open.get(lang), None, Style::Primary, ready, Color::Panel);

        p.round(FILES, R16, Color::Panel, Color::Screen);
        let mut row = Rect::new(FILES.x + 24, FILES.y + 16, FILES.w - 48, 40);
        p.label(&SMALL, row, Align::Left, Text::Contents.get(lang).chars(), Color::Dim, Color::Panel);
        row = Rect { y: row.bottom() + 8, h: FILE_ROW, ..row };
        let total = inside.len() + files.len();
        let shown = if total > FILE_ROWS { FILE_ROWS - 1 } else { total };
        // Prima le cartelle delle app, poi i file.
        let rows = inside.iter().map(|a| (a.folder, a.bytes())).chain(files.iter().map(|f| (f.path, f.bytes)));
        for (name, bytes) in rows.take(shown) {
            p.fill(Rect::new(row.x, row.y, row.w, 1), Color::Line);
            p.label(&BODY, Rect { w: row.w - 140, ..row }, Align::Left, name.chars(), Color::Text, Color::Panel);
            let mut size = Line::<16>::new();
            let _ = match bytes {
                b @ 0..1000 => write!(size, "{b} B"),
                b @ 1000..999_500 => write!(size, "{} kB", (b + 500) / 1000),
                b => write!(size, "{} MB", (b / 1000 + 500) / 1000),
            };
            p.label(&SMALL, Rect::new(row.right() - 130, row.y, 130, row.h), Align::Right, size.chars(), Color::Dim, Color::Panel);
            row.y += FILE_ROW;
        }
        if shown < total {
            p.label(&BODY, row, Align::Left, "…".chars(), Color::Dim, Color::Panel);
        }
    }
}

/// Perché un'app copiata sulla microSD non parte.
const fn tell(flaw: Flaw) -> Text {
    match flaw {
        Flaw::NoCard => Text::FlawNoCard,
        Flaw::Card => Text::FlawCard,
        Flaw::NoProgram => Text::FlawNoProgram,
        Flaw::Twin => Text::FlawTwin,
    }
}

/// Lato delle icone sui corpi, in sedicesimi di pixel: quello con cui sono disegnate, così restano nitide.
const ICON: i32 = ICON_SIDE as i32 * 16;

/// Un corpo è un chip, e prende corrente man mano che arriva nel fuoco. Di lato, chi è da costruire è più
/// spento di chi funziona.
#[allow(clippy::too_many_arguments)]
fn paint_body(p: &mut Painter, body: Body, power: i32, it: &Shown, ready: bool, side: Side, pressed: bool, kin: usize, lang: Lang) {
    let c = body.circle;
    let look = Look::new(p.theme(), (body.focus * power / 256 * 15 / 256) as u16, ready, pressed, kin);
    paint_chip(p, (c.x >> 4, (c.y >> 4) + pressed as i32), it.icon(), &look);
    // Il nome del fuoco sta al centro, grande: qui solo quello degli altri.
    if body.focus < 64 {
        let (gap, w) = ((c.r >> 4) + 12, 190);
        let x = c.x >> 4;
        let (x, align) = if side == Side::Left { (x + gap, Align::Left) } else { (x - gap - w, Align::Right) };
        p.label(&SMALL, Rect::new(x, (c.y >> 4) - 16, w, 32), align, it.name(lang).chars(), Color::Dim, Color::Screen);
    }
}

/// I colori delle famiglie, uno per mondo: la riga incisa sotto ogni chip.
const FAMILIES: [u32; 6] = [0x5AA0FF, 0xF0AA3C, 0x6ED2AA, 0xD07CF0, 0xF07070, 0xC8D860];

/// La famiglia di un mondo, sempre la stessa per lo stesso nome.
fn family(id: &str) -> usize {
    id.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32) as usize % FAMILIES.len()
}

/// I colori di un chip, calcolati una volta da tema, fuoco e stato.
struct Look {
    /// La resina, chiara sopra e scura sotto: la luce viene dall'alto.
    top: u16,
    bottom: u16,
    ink: u16,
    /// Piedini: il metallo e la punta che prende luce.
    pin: u16,
    tip: u16,
    /// Lunghezza dei piedini: chi è da costruire li ha corti, come un chip non ancora saldato.
    leg: i32,
    /// L'alone di chi ha corrente, in quindicesimi.
    glow: u16,
    hot: u16,
    stripe: u16,
}

impl Look {
    /// `focus` in quindicesimi: quanto il chip è nel fuoco.
    fn new(t: &crate::theme::Theme, focus: u16, ready: bool, pressed: bool, kin: usize) -> Self {
        let [screen, key, dim, text, accent, lit] = [Color::Screen, Color::Key, Color::Dim, Color::Text, Color::Accent, Color::AccentPressed].map(|i| t.color(i));
        let on = |from: u16, to: u16| mix(from, to, focus);
        let (top, bottom) = if ready { (mix(key, text, 3), mix(screen, key, 10)) } else { (mix(screen, key, 12), mix(screen, key, 6)) };
        let (top, bottom) = (on(top, mix(screen, accent, 4)), on(bottom, mix(screen, accent, 1)));
        let (top, bottom) = if pressed { (mix(top, text, 3), mix(bottom, text, 2)) } else { (top, bottom) };
        let (pin, tip) = if ready { (mix(screen, text, 9), mix(screen, text, 13)) } else { (mix(screen, text, 4), mix(screen, text, 5)) };
        let stripe = crate::theme::rgb(FAMILIES[kin % FAMILIES.len()]);
        Self {
            top,
            bottom,
            ink: on(mix(screen, dim, if ready { 13 } else { 6 }), lit),
            pin: on(pin, lit),
            tip: on(tip, mix(lit, text, 8)),
            leg: if ready { 7 } else { 3 },
            glow: if ready { focus * 5 / 15 } else { 0 },
            hot: accent,
            stripe: if ready { stripe } else { mix(bottom, stripe, 5) },
        }
    }
}

/// Un quadrato dagli angoli smussati: `cut[k]` pixel tolti alla riga `k` dall'alto e dal basso.
fn slab(p: &mut Painter, r: Rect, cut: &[i32], color: u16) {
    let n = cut.len() as i32;
    for (k, c) in cut.iter().enumerate() {
        p.paint(Rect::new(r.x + c, r.y + k as i32, r.w - 2 * c, 1), color);
        p.paint(Rect::new(r.x + c, r.bottom() - 1 - k as i32, r.w - 2 * c, 1), color);
    }
    p.paint(Rect::new(r.x, r.y + n, r.w, r.h - 2 * n), color);
}

/// Un chip visto da sopra, largo due volte [`BODY_R`] coi piedini: è questa la forma di ogni icona. Resina in rilievo,
/// piedini di metallo con la punta in luce, l'icona nella finestrella del die, il segno del piedino 1, la riga della
/// famiglia; col fuoco prende corrente e manda un alone.
fn paint_chip(p: &mut Painter, (x, y): (i32, i32), icon: &[u8], look: &Look) {
    const LEG: i32 = 7;
    const HALF: i32 = BODY_R - LEG;
    const DIE: i32 = 32;
    const GLOW: i32 = 12;
    if !p.touches(Rect::new(x - BODY_R - GLOW, y - BODY_R - GLOW, 2 * (BODY_R + GLOW), 2 * (BODY_R + GLOW))) {
        return;
    }
    // L'alone: dal bordo del corpo in fuori, una cornice di un pixel alla volta, sempre più tenue; gli angoli
    // rientrano man mano, così l'alone è tondo e non una scatola.
    if look.glow > 0 {
        let far = BODY_R + GLOW - HALF;
        for k in 0..far {
            let cover = (look.glow as i32 * 2 * (far - k) / far).min(15) as u16 / 2;
            if cover == 0 {
                continue;
            }
            let (d, cut) = (HALF + k, 2 + k * 2 / 5);
            let o = Rect::new(x - d - 1, y - d - 1, 2 * d + 2, 2 * d + 2);
            p.shade(Rect::new(o.x + cut, o.y, o.w - 2 * cut, 1), look.hot, cover);
            p.shade(Rect::new(o.x + cut, o.bottom() - 1, o.w - 2 * cut, 1), look.hot, cover);
            p.shade(Rect::new(o.x, o.y + cut, 1, o.h - 2 * cut), look.hot, cover);
            p.shade(Rect::new(o.right() - 1, o.y + cut, 1, o.h - 2 * cut), look.hot, cover);
        }
    }
    // L'ombra, appena sotto il corpo, che si perde in quattro righe.
    for k in 0..4 {
        p.shade(Rect::new(x - HALF + 2 + k, y + HALF + k, 2 * (HALF - 2 - k), 1), 0, 6 - k as u16 * 3 / 2);
    }
    // I piedini: metallo, con la punta e il bordo che prendono luce.
    let leg = look.leg;
    for k in -3..=3 {
        let at = k * 10 - 2;
        for (out, near) in [(x - HALF - leg, x - HALF - leg), (x + HALF, x + HALF + leg - 1)] {
            p.paint(Rect::new(out, y + at, leg, 4), look.pin);
            p.paint(Rect::new(near, y + at, 1, 4), look.tip);
            p.paint(Rect::new(out, y + at, leg, 1), look.tip);
        }
        for (out, near) in [(y - HALF - leg, y - HALF - leg), (y + HALF, y + HALF + leg - 1)] {
            p.paint(Rect::new(x + at, out, 4, leg), look.pin);
            p.paint(Rect::new(x + at, near, 4, 1), look.tip);
            p.paint(Rect::new(x + at, out, 1, leg), look.tip);
        }
    }
    // Il corpo: sei fasce dal chiaro allo scuro (in RGB565 non ci sono più tinte di così fra i due), angoli smussati.
    let body = Rect::new(x - HALF, y - HALF, 2 * HALF, 2 * HALF);
    const CUT: [i32; 4] = [4, 2, 1, 1];
    const BANDS: i32 = 6;
    let band = |b: i32| mix(look.top, look.bottom, (b * 15 / (BANDS - 1)) as u16);
    for b in 0..BANDS {
        let (y0, y1) = (body.y + body.h * b / BANDS, body.y + body.h * (b + 1) / BANDS);
        let (y0, y1) = (y0.max(body.y + 4), y1.min(body.bottom() - 4));
        if y1 > y0 {
            p.paint(Rect::new(body.x, y0, body.w, y1 - y0), band(b));
        }
    }
    for (k, c) in CUT.iter().enumerate() {
        let k = k as i32;
        p.paint(Rect::new(body.x + c, body.y + k, body.w - 2 * c, 1), band(0));
        p.paint(Rect::new(body.x + c, body.bottom() - 1 - k, body.w - 2 * c, 1), band(BANDS - 1));
    }
    p.paint(Rect::new(body.x + 5, body.y, body.w - 10, 1), mix(look.top, 0xFFFF, 4));
    p.paint(Rect::new(body.x + 5, body.bottom() - 1, body.w - 10, 1), mix(look.bottom, 0, 8));
    // La finestrella del die, incassata: bordo scuro, luce sul labbro di sotto.
    let die = Rect::new(x - DIE, y - DIE, 2 * DIE, 2 * DIE);
    let well = mix(look.bottom, 0, 6);
    slab(p, die, &[3, 1, 1], mix(look.bottom, 0, 10));
    slab(p, Rect::new(die.x + 1, die.y + 1, die.w - 2, die.h - 2), &[2, 1], well);
    p.paint(Rect::new(die.x + 4, die.bottom() - 1, die.w - 8, 1), mix(look.top, 0xFFFF, 2));
    // Il segno del piedino 1, inciso nell'angolo.
    slab(p, Rect::new(body.x + 3, body.y + 3, 3, 3), &[], mix(look.bottom, 0, 8));
    // La riga della famiglia, sotto la finestrella.
    p.paint(Rect::new(x - 12, body.bottom() - 4, 24, 2), look.stripe);
    p.sprite(icon, ICON_SIDE as i32, (x * 16, y * 16), ICON, &blend(well, look.ink));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(home: &mut HomeScreen, (x, y): (i32, i32), now: &mut u64) -> Option<Launch<'static>> {
        let mut down = TouchState { count: 1, ..TouchState::default() };
        down.points[0] = rusty_hal::TouchPoint { id: 0, x: x as u16, y: y as u16 };
        let mut asked = None;
        for touch in [down, down, TouchState::default(), TouchState::default()] {
            *now += 17_000;
            if let Some(Action::Launch(it)) = home.handle(&touch, *now) {
                asked = Some(it);
            }
        }
        // Il tempo di finire di girare.
        for _ in 0..200 {
            *now += 17_000;
            home.handle(&TouchState::default(), *now);
        }
        asked
    }

    /// La schermata iniziale in un'immagine PPM, per guardarla sul PC: `RUSTY_FOTO=<file> cargo test -p rusty-ui foto`.
    #[test]
    fn foto() {
        let Ok(path) = std::env::var("RUSTY_FOTO") else { return };
        let mut home = HomeScreen::new(Lang::It, 80);
        home.set_items(&SYSTEM);
        let mut now = 0;
        for _ in 0..200 {
            now += 17_000;
            home.handle(&TouchState::default(), now);
        }
        let mut fb = std::vec![0u16; (W * H) as usize];
        home.paint(&mut Painter::new(&mut fb, W as usize, 0, &crate::theme::DARK));
        let mut out = std::format!("P6 {W} {H} 255\n").into_bytes();
        for px in fb {
            out.extend([(px >> 11) << 3, (px >> 5 & 63) << 2, (px & 31) << 3].map(|c| c as u8));
        }
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn a_program_is_asked_for_and_its_fall_is_told_once() {
        const TRY: &str = "rusty.games.rustis";
        let mut home = HomeScreen::new(Lang::It, 80);
        home.set_items(&SYSTEM);
        let mut now = 0;
        let at = home.aim("Giochi", TRY).expect("Rustis nei Giochi");
        // Senza il programma si guarda la cartella.
        assert_eq!(tap(&mut home, at, &mut now), None);
        assert!(matches!(home.view(), View::Folder(_)));
        home.show(View::Space);
        home.set_programs(&[TRY]);
        let it = tap(&mut home, at, &mut now).expect("non chiede di aprire");
        assert_eq!((it.id, it.place, home.view()), (TRY, "", View::Space));
        assert!(it.quota.stack >= 16);
        home.returned(TRY, true, &TouchState::default());
        assert_eq!((home.fell, home.take_dirty().is_empty()), (Some(TRY), false));
        tap(&mut home, (W / 2, 300), &mut now);
        assert_eq!(home.fell, None);
    }

    #[test]
    fn apps_on_the_card_come_and_go() {
        static ICON: [u8; ICON_BYTES] = [0; ICON_BYTES];
        const PDF: Package = Package { folder: "pdf.app", manifest: "id = a\nname = Lettore\nversion = 1\nmain = bin/a\nopens = pdf", icon: &ICON, files: &[], place: "1/App/pdf.app", flaw: None };
        static LOOSE: [Package; 2] = [PDF, Package { flaw: Some(Flaw::NoProgram), manifest: "id = b\nname = Rotta\nversion = 1\nmain = bin/b\nopens = txt", ..PDF }];
        static WORLDS: [Item; 1] = [Item::Suite(Suite { folder: "u.suite", manifest: "id = u\nname = Ufficio", icon: &ICON, files: &[], apps: &[PDF] })];
        let mut home = HomeScreen::new(Lang::It, 80);
        home.set_items(&SYSTEM);
        assert!(home.opener("1/a.pdf").is_none());
        let sd = home.worlds.iter().position(|w| w.as_ref().is_some_and(|w| w.name(Lang::It) == "SD")).unwrap();
        home.left.load(SYSTEM.len(), sd);
        home.load_world(sd);
        let before = home.apps.iter().flatten().count();
        home.set_card(&WORLDS, &LOOSE);
        assert_eq!((home.world, home.apps.iter().flatten().count()), (sd, before + 2));
        let (launch, name) = home.opener("1/Libri/a.PDF").unwrap();
        assert_eq!((launch.place, launch.file, name), ("1/App/pdf.app", "bin/a", "Lettore"));
        assert!(home.opener("1/a.txt").is_none(), "chi è rotto non apre niente");
        // Guardando il mondo della scheda, la si toglie.
        home.left.load(SYSTEM.len() + 1, SYSTEM.len());
        home.load_world(SYSTEM.len());
        home.show(View::Folder(At::World(SYSTEM.len())));
        home.set_card(&[], &[]);
        assert_eq!((home.world, home.view(), home.worlds.iter().flatten().count()), (0, View::Space, SYSTEM.len()));
        assert!(home.opener("1/a.pdf").is_none());
    }

    #[test]
    fn everything_fits() {
        let mut home = HomeScreen::new(Lang::It, 80);
        assert_eq!(home.set_items(&SYSTEM), 0, "una scheda non si legge");
        for i in 0..SYSTEM.len() {
            home.load_world(i);
            let world = home.worlds[i].unwrap();
            let Shown::Suite(suite, m) = world else { panic!() };
            assert_eq!(home.apps.iter().flatten().count(), suite.apps.len(), "{}", suite.folder);
            // Una suite accesa ha almeno un'app che si apre.
            let opens = home.apps.iter().flatten().any(|a| a.ready(&["rusty.sd.files", "rusty.games.troopers", "rusty.office.mail", "rusty.office.pdf", "rusty.office.word", "rusty.office.xcel", "rusty.office.prez", "rusty.foto.photo", "rusty.foto.video", "rusty.youtube.tube", "rusty.house.house"]));
            assert_eq!(opens, world.ready(&[]), "{}", suite.folder);
            for lang in Lang::ALL {
                assert!(TITLE.width(world.name(lang).chars()) <= WORLD_AT.w);
                for app in home.apps.iter().flatten() {
                    assert!(BODY.width(app.name(lang).chars()) <= APP_AT.w && SMALL.width(app.name(lang).chars()) <= 190);
                }
                assert!(SMALL.width(world.name(lang).chars()) <= 190);
            }
            for needs in [m.needs, m.needs_en].into_iter().flatten() {
                assert!(SMALL.width(needs.chars()) <= STATE_AT.w, "{needs}: {}", SMALL.width(needs.chars()));
            }
        }
        for lang in Lang::ALL {
            assert!(SMALL.width(Text::Fell.get(lang).chars()) <= STATE_AT.w);
            for t in [Text::NotYet, Text::InSystem, Text::FlawNoCard, Text::FlawCard, Text::FlawNoProgram, Text::FlawTwin] {
                assert!(SMALL.width(t.get(lang).chars()) <= CARD.w - 32, "{t:?} {lang:?}");
            }
            let longest = |names: &[&str]| names.iter().map(|n| SMALL.width(n.chars())).max().unwrap();
            let date = longest(&WEEKDAYS[lang.words() as usize]) + longest(&MONTHS[lang.words() as usize]) + SMALL.width(" 30 ".chars());
            assert!(date <= DATE_AT.w, "{lang:?}: {date}");
        }
        assert!(CLOCK.width("00:00".chars()) <= CLOCK_AT.w && CLOCK.cap <= CLOCK_AT.h);
    }
}
