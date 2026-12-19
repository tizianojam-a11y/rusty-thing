//! Le impostazioni: ogni componente ha la sua pagina. Si apre dal menu, o dritta dalla schermata iniziale;
//! "Indietro" torna da dove si è venuti.
//!
//! Come [`WifiScreen`] non conosce l'hardware: dice cosa ha scelto l'utente con [`Action`]. Quali
//! pagine mancano, e perché, sta in `docs/impostazioni.md`.

use crate::{
    Align, Bands, Icon, Painter, R12, R16, Rect,
    bluetooth::{self, BluetoothScreen},
    camera::{self, CameraPage},
    clock::{self, ClockPage},
    font::{BODY, SMALL, TITLE, lossy},
    input::{Gesture, Pointer},
    storage::{self, StoragePage},
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, Line, Slider, Style},
    wifi::{self, WifiScreen},
};
use core::fmt::Write;
use rusty_camera::Look;
use rusty_bundle::Launch;
use rusty_hal::{SCREEN_H, SCREEN_W, TouchState};
use rusty_time::{UnixMicros, Zone};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action<'a> {
    Wifi(wifi::Action<'a>),
    /// L'utente esce da qui. Dal Bluetooth arriva invece [`Action::SearchBluetooth`] con `false`.
    Close,
    /// Comincia o smette di cercare i dispositivi vicini: si cerca solo a pagina aperta.
    SearchBluetooth(bool),
    /// Collega il gamepad con questo `id`.
    ConnectGamepad(u64),
    ForgetGamepad,
    /// In percentuale, da [`MIN_BRIGHTNESS`] a 100. Arriva a ogni passo del dito.
    Brightness(u8),
    /// Dopo quanti secondi si spegne lo schermo; [`NEVER`] = mai.
    ScreenOff(u16),
    Language(Lang),
    /// Arriva a ogni passo del dito.
    Camera(Look),
    Storage(storage::Action),
    /// Il fuso orario scelto.
    Zone(Zone),
    /// Chiedere l'ora a internet adesso.
    AskTime,
    /// Già confermato.
    Restart,
    /// Apre il programma dell'app con questo `id`. Quando è finito va chiamata `HomeScreen::returned`.
    Launch(Launch<'static>),
}

/// Sotto, lo schermo sarebbe nero e non si potrebbe più rialzare.
pub const MIN_BRIGHTNESS: u8 = 5;
/// Lo schermo non si spegne da solo.
pub const NEVER: u16 = u16::MAX;
/// Le durate che si possono scegliere, in secondi.
pub const SCREEN_OFF: [u16; 5] = [30, 60, 120, 300, NEVER];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    /// Tutti i componenti, anche quelli da costruire.
    Menu,
    Wifi,
    Bluetooth,
    Screen,
    Language,
    System,
    Camera,
    Storage,
    Clock,
}

/// Com'è fatta la scheda: lo dice chi la conosce.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Info {
    pub version: &'static str,
    pub processor: &'static str,
    /// La revisione del processore.
    pub revision: (u8, u8),
    pub mhz: u16,
    /// In MB.
    pub flash: u16,
    pub psram: u16,
}

const W: i32 = SCREEN_W as i32;

/// Una scheda della pagina, dall'alto.
const fn card(i: i32) -> Rect {
    Rect::new(24, 96 + 112 * i, W - 48, 96)
}

/// Una voce del menu: la sua pagina, o che cosa le manca.
type Entry = (Icon, Text, Result<Page, Text>);

/// Le voci, a coppie: sinistra e destra.
const MENU: [Entry; 14] = [
    (Icon::Sun, Text::Screen, Ok(Page::Screen)),
    (Icon::Wifi, Text::Wifi, Ok(Page::Wifi)),
    (Icon::Bluetooth, Text::Bluetooth, Ok(Page::Bluetooth)),
    (Icon::Globe, Text::Language, Ok(Page::Language)),
    (Icon::Chip, Text::System, Ok(Page::System)),
    (Icon::Camera, Text::Camera, Ok(Page::Camera)),
    (Icon::Card, Text::Storage, Ok(Page::Storage)),
    (Icon::Clock, Text::Clock, Ok(Page::Clock)),
    (Icon::Gamepad, Text::Controls, Err(Text::ToBuild)),
    (Icon::Speaker, Text::Sound, Err(Text::NeedsSpeaker)),
    (Icon::Lock, Text::Privacy, Err(Text::ToBuild)),
    (Icon::Battery, Text::Power, Err(Text::NeedsBattery)),
    (Icon::Code, Text::Developer, Err(Text::ToBuild)),
    (Icon::Cable, Text::Wired, Err(Text::NeedsDriver)),
];

const fn entry(i: usize) -> Rect {
    Rect::new(24 + 496 * (i as i32 % 2), 92 + 71 * (i as i32 / 2), 480, 64)
}

/// Dove sta una pagina nel menu.
fn place(page: Page) -> Rect {
    entry(MENU.iter().position(|e| e.2 == Ok(page)).unwrap_or(0))
}

const BACK: Rect = Rect::new(16, 16, 64, 64);
const LIGHT: Rect = card(0);
const OFF: Rect = card(1);
/// Dove finiscono i nomi delle voci e cominciano i comandi.
const CONTROLS: i32 = 360;
const PERCENT: Rect = Rect::new(LIGHT.right() - 120, LIGHT.y, 96, LIGHT.h);
const FACTS: Rect = Rect::new(24, 96, W - 48, 5 * FACT + 32);
const FACT: i32 = 64;
const RESTART: Rect = Rect::new(W - 24 - 480, 512, 480, 64);

const fn fact(i: i32) -> Rect {
    Rect::new(FACTS.x + 28, FACTS.y + 16 + i * FACT, FACTS.w - 56, FACT)
}

/// Il riavvio: si chiede due volte.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Restart {
    No,
    Asked,
    Going,
}

pub struct SettingsScreen {
    lang: Lang,
    view: Page,
    /// Da dove si è entrati: uscendo da qui si lasciano le impostazioni.
    root: Page,
    entries: [Button; MENU.len()],
    /// Il gamepad è collegato, come si vede nel menu.
    gamepad: bool,
    dirty: Bands,
    pointer: Pointer,
    /// Il Wi-Fi riceve le notizie della rete anche quando non si vede.
    pub wifi: WifiScreen,
    pub bluetooth: BluetoothScreen,
    camera: CameraPage,
    storage: StoragePage,
    clock: ClockPage,
    back: Button,
    /// Parte da zero: la luminosità è [`MIN_BRIGHTNESS`] più questo.
    light: Slider,
    screen_off: u16,
    durations: [Button; SCREEN_OFF.len()],
    languages: [Button; Lang::READY.len()],
    info: Info,
    minutes: u32,
    /// L'ultimo avvio è venuto da un errore.
    fell: bool,
    restart: Restart,
    again: Button,
}

impl SettingsScreen {
    pub const fn new(lang: Lang, brightness: u8) -> Self {
        const fn duration(i: i32) -> Button {
            Button::new(Rect::new(CONTROLS + 120 * i, OFF.y + 16, 112, 64))
        }
        const fn language(i: i32) -> Button {
            Button::new(card(i))
        }
        let light = Rect::new(CONTROLS - 8, LIGHT.y + 16, PERCENT.x - CONTROLS, 64);
        let mut s = Self {
            lang,
            view: Page::Menu,
            root: Page::Menu,
            entries: {
                let mut all = [const { Button::new(entry(0)) }; MENU.len()];
                let mut i = 0;
                while i < MENU.len() {
                    all[i].rect = entry(i);
                    i += 1;
                }
                all
            },
            gamepad: false,
            dirty: Bands::ALL,
            pointer: Pointer::new(),
            wifi: WifiScreen::new(lang),
            bluetooth: BluetoothScreen::new(lang),
            camera: CameraPage::new(),
            storage: StoragePage::new(),
            clock: ClockPage::new(),
            back: Button::new(BACK),
            light: Slider::new(light, 0, (100 - MIN_BRIGHTNESS) as i32),
            screen_off: 120,
            durations: [duration(0), duration(1), duration(2), duration(3), duration(4)],
            languages: [language(0), language(1)],
            info: Info { version: "-", processor: "-", revision: (0, 0), mhz: 0, flash: 0, psram: 0 },
            minutes: 0,
            fell: false,
            restart: Restart::No,
            again: Button::new(RESTART),
        };
        s.light.value = steps(brightness);
        s
    }

    /// I valori salvati. Se l'utente li cambia da qui non serve: la schermata si aggiorna da sola.
    pub fn set(&mut self, lang: Lang, brightness: u8, screen_off: u16) {
        self.light.value = steps(brightness);
        self.screen_off = if SCREEN_OFF.contains(&screen_off) { screen_off } else { 120 };
        self.set_lang(lang);
    }

    /// Le regolazioni salvate della camera.
    pub fn set_look(&mut self, look: Look) {
        self.camera.set_look(look);
        self.dirty = Bands::ALL;
    }

    pub fn look(&self) -> Look {
        self.camera.look()
    }

    /// Che cosa fa la camera. Si può chiamare a ogni quadro.
    pub fn set_camera(&mut self, state: camera::State) {
        let mut dirty = Bands::NONE;
        self.camera.set_state(state, &mut dirty);
        if self.view == Page::Camera {
            self.dirty.add(dirty);
        }
    }

    /// Dove mettere l'immagine della camera, se la pagina è aperta: fuori di lì va tenuta spenta.
    pub fn preview(&self) -> Option<Rect> {
        (self.view == Page::Camera).then_some(camera::PREVIEW)
    }

    /// Che cosa c'è nella microSD.
    pub fn set_storage(&mut self, state: storage::State) {
        let mut dirty = Bands::NONE;
        self.storage.set_state(state, &mut dirty);
        match self.view {
            Page::Storage => self.dirty.add(dirty),
            Page::Menu if !dirty.is_empty() => self.dirty.mark(place(Page::Storage)),
            _ => {}
        }
    }

    /// Il fuso orario salvato.
    pub fn set_zone(&mut self, zone: Zone) {
        let mut dirty = Bands::NONE;
        self.clock.set_zone(zone, &mut dirty);
        self.dirty.add(dirty);
    }

    pub fn zone(&self) -> Zone {
        self.clock.zone()
    }

    /// L'ora universale, e quando l'ha data internet l'ultima volta. Si può chiamare a ogni quadro.
    pub fn set_time(&mut self, now: Option<UnixMicros>, synced: Option<UnixMicros>) {
        let mut dirty = Bands::NONE;
        self.clock.set_time(now, synced, self.wifi.address().is_some(), &mut dirty);
        if self.view == Page::Clock {
            self.dirty.add(dirty);
        }
    }

    /// La pagina della memoria è aperta: solo allora vale la pena di controllare se la scheda c'è.
    pub fn shows_storage(&self) -> bool {
        self.view == Page::Storage
    }

    pub fn set_info(&mut self, info: Info) {
        (self.info, self.dirty) = (info, Bands::ALL);
    }

    /// È ripartita da sola dopo un errore: si dice accanto a da quanto è accesa.
    pub fn set_fell(&mut self, fell: bool) {
        self.fell = fell;
        self.dirty.mark(fact(4));
    }

    /// Da quanti minuti è accesa. Si può chiamare a ogni quadro.
    pub fn set_minutes(&mut self, minutes: u32) {
        if core::mem::replace(&mut self.minutes, minutes) != minutes && self.view == Page::System {
            self.dirty.mark(fact(4));
        }
    }

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
        self.wifi.set_lang(lang);
        self.bluetooth.set_lang(lang);
        self.dirty = Bands::ALL;
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Si entra da questa pagina: le dita già appoggiate non contano finché non si staccano.
    pub fn open(&mut self, page: Page, touch: &TouchState) {
        self.root = page;
        self.go(page, touch);
    }

    fn go(&mut self, page: Page, touch: &TouchState) {
        (self.view, self.restart) = (page, Restart::No);
        self.enter(touch);
        self.wifi.enter(touch);
        self.bluetooth.enter(touch);
        self.storage.enter();
        self.clock.enter();
    }

    pub fn brightness(&self) -> u8 {
        self.light.value as u8 + MIN_BRIGHTNESS
    }

    /// In secondi; [`NEVER`] = mai.
    pub fn screen_off(&self) -> u16 {
        self.screen_off
    }

    pub fn version(&self) -> &'static str {
        self.info.version
    }

    /// Tutto lo schermo va ridisegnato.
    pub fn invalidate(&mut self) {
        self.dirty = Bands::ALL;
    }

    /// Le fasce cambiate dall'ultima chiamata, da passare a [`crate::Buffers::plan`].
    pub fn take_dirty(&mut self) -> Bands {
        let (wifi, bluetooth) = (self.wifi.take_dirty(), self.bluetooth.take_dirty());
        let mut dirty = self.dirty.take();
        match self.view {
            Page::Wifi => dirty.add(wifi),
            Page::Bluetooth => dirty.add(bluetooth),
            Page::Menu => {
                // Le levette si muovono di continuo: qui conta solo se il gamepad è collegato.
                if core::mem::replace(&mut self.gamepad, self.bluetooth.connected()) != self.bluetooth.connected() {
                    dirty.mark(place(Page::Bluetooth));
                }
                if !wifi.is_empty() {
                    dirty.mark(place(Page::Wifi));
                }
            }
            // Qualunque novità della rete, qui, è una riga sola.
            Page::System if !wifi.is_empty() => dirty.mark(fact(3)),
            _ => {}
        }
        dirty
    }

    /// Qualcosa si muove da solo: `handle` va chiamata a ogni quadro anche se il touch tace.
    pub fn animating(&self) -> bool {
        match self.view {
            Page::Wifi => self.wifi.animating(),
            Page::Bluetooth => self.bluetooth.animating(),
            Page::Clock => self.clock.animating(),
            _ => false,
        }
    }

    /// Si arriva da un'altra schermata: le dita già appoggiate non contano finché non si staccano.
    pub fn enter(&mut self, touch: &TouchState) {
        self.pointer.ignore(touch);
        self.dirty = Bands::ALL;
    }

    /// Il tasto B del gamepad: come "Indietro".
    pub fn back(&mut self, touch: &TouchState) -> Option<Action<'static>> {
        match self.view {
            Page::Bluetooth => {
                if self.root != Page::Bluetooth {
                    self.go(Page::Menu, touch);
                }
                Some(Action::SearchBluetooth(false))
            }
            page if page == self.root => Some(Action::Close),
            _ => {
                self.go(Page::Menu, touch);
                None
            }
        }
    }

    /// Un passo: lo stato del touch e l'istante in microsecondi. Restituisce al massimo un'azione.
    pub fn handle(&mut self, touch: &TouchState, now: u64) -> Option<Action<'_>> {
        match self.view {
            Page::Wifi => {
                return match self.wifi.handle(touch, now)? {
                    wifi::Action::Close if self.root == Page::Wifi => Some(Action::Close),
                    wifi::Action::Close => {
                        self.pointer.ignore(touch);
                        (self.view, self.dirty) = (Page::Menu, Bands::ALL);
                        None
                    }
                    other => Some(Action::Wifi(other)),
                };
            }
            Page::Bluetooth => {
                return Some(match self.bluetooth.handle(touch, now)? {
                    bluetooth::Action::Search(on) => Action::SearchBluetooth(on),
                    bluetooth::Action::Connect(id) => Action::ConnectGamepad(id),
                    bluetooth::Action::Forget => Action::ForgetGamepad,
                    bluetooth::Action::Close => {
                        if self.root != Page::Bluetooth {
                            self.go(Page::Menu, touch);
                        }
                        Action::SearchBluetooth(false)
                    }
                });
            }
            Page::Clock => self.clock.tick(now, &mut self.dirty),
            _ => {}
        }
        let mut action = None;
        for g in self.pointer.update(touch, false).into_iter().flatten() {
            let page = self.view;
            action = action.or(self.touch(g, now));
            if self.view != page {
                // Un'altra pagina: ciò che resta del dito non è per lei.
                self.go(self.view, touch);
                break;
            }
        }
        action
    }

    fn touch(&mut self, g: Gesture, now: u64) -> Option<Action<'static>> {
        if self.back.touch(g, &mut self.dirty) {
            if self.view == self.root {
                return Some(Action::Close);
            }
            self.view = Page::Menu;
            return None;
        }
        match self.view {
            Page::Menu => {
                for (b, entry) in self.entries.iter_mut().zip(&MENU) {
                    if let Ok(page) = entry.2
                        && b.touch(g, &mut self.dirty)
                    {
                        self.view = page;
                        return (page == Page::Bluetooth).then_some(Action::SearchBluetooth(true));
                    }
                }
            }
            Page::Screen => {
                if self.light.touch(g, &mut self.dirty).is_some() {
                    self.dirty.mark(PERCENT);
                    return Some(Action::Brightness(self.brightness()));
                }
                for (b, seconds) in self.durations.iter_mut().zip(SCREEN_OFF) {
                    if b.touch(g, &mut self.dirty) && seconds != self.screen_off {
                        self.screen_off = seconds;
                        self.dirty.mark(OFF);
                        return Some(Action::ScreenOff(seconds));
                    }
                }
            }
            Page::Camera => return self.camera.touch(g, &mut self.dirty).map(Action::Camera),
            Page::Storage => return self.storage.touch(g, &mut self.dirty).map(Action::Storage),
            Page::Clock => {
                return self.clock.touch(g, now, &mut self.dirty).map(|a| match a {
                    clock::Action::Zone(z) => Action::Zone(z),
                    clock::Action::Again => Action::AskTime,
                });
            }
            Page::Language => {
                for (b, lang) in self.languages.iter_mut().zip(Lang::READY) {
                    if b.touch(g, &mut self.dirty) && lang != self.lang {
                        self.set_lang(lang);
                        return Some(Action::Language(lang));
                    }
                }
            }
            Page::System if self.restart != Restart::Going => {
                let outside = matches!(g, Gesture::Down { x, y } if !RESTART.contains(x, y));
                if self.again.touch(g, &mut self.dirty) {
                    self.dirty.mark(RESTART);
                    if self.restart == Restart::Asked {
                        self.restart = Restart::Going;
                        return Some(Action::Restart);
                    }
                    self.restart = Restart::Asked;
                } else if outside && self.restart == Restart::Asked {
                    // Toccare altrove è un ripensamento.
                    self.restart = Restart::No;
                    self.dirty.mark(RESTART);
                }
            }
            _ => {}
        }
        None
    }

    /// Disegna la parte di schermata che cade nella fascia di `p`.
    pub fn paint(&self, p: &mut Painter) {
        let title = match self.view {
            Page::Wifi => return self.wifi.paint(p),
            Page::Bluetooth => return self.bluetooth.paint(p),
            Page::Menu => Text::Settings,
            Page::Screen => Text::Screen,
            Page::Language => Text::Language,
            Page::System => Text::System,
            Page::Camera => Text::Camera,
            Page::Storage => Text::Storage,
            Page::Clock => Text::Clock,
        };
        p.fill(Rect::new(0, 0, W, SCREEN_H as i32), Color::Screen);
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        p.label(&TITLE, Rect::new(96, 16, W - 128, 64), Align::Left, title.get(self.lang).chars(), Color::Text, Color::Screen);
        match self.view {
            Page::Menu => self.paint_menu(p),
            Page::Screen => self.paint_screen(p),
            Page::Camera => self.camera.paint(p, self.lang),
            Page::Storage => self.storage.paint(p, self.lang),
            Page::Clock => self.clock.paint(p, self.lang),
            Page::Language => {
                for (b, lang) in self.languages.iter().zip(Lang::READY) {
                    b.paint(p, lang.name(), (lang == self.lang).then_some(Icon::Check), Style::Normal, true, Color::Screen);
                }
            }
            _ => self.paint_system(p),
        }
    }

    fn paint_menu(&self, p: &mut Painter) {
        for (b, &(icon, name, page)) in self.entries.iter().zip(&MENU) {
            let r = b.rect;
            if !p.touches(r) {
                continue;
            }
            // Ciò che funziona è un tasto acceso; il resto è scritto sullo sfondo, e non si preme.
            let (face, ink, text) = match page {
                Ok(_) => (if b.pressed() { Color::Pressed } else { Color::Panel }, Color::Accent, Color::Text),
                Err(_) => (Color::Screen, Color::Pressed, Color::Dim),
            };
            if page.is_ok() {
                p.round(r, R12, face, Color::Screen);
            }
            p.icon(icon, Rect::new(r.x + 18, r.y, 32, r.h), ink, face);
            let name = name.get(self.lang);
            p.label(&BODY, Rect::new(r.x + 66, r.y, r.w - 84, r.h), Align::Left, name.chars(), text, face);
            let x = r.x + 66 + BODY.width(name.chars()) + 16;
            let value = Rect::new(x, r.y, r.right() - 18 - x, r.h);
            let mut line = Line::<24>::new();
            let shown = match page {
                Err(why) => why.get(self.lang),
                Ok(Page::Wifi) => match self.wifi.summary() {
                    Ok(name) => {
                        p.label(&SMALL, value, Align::Right, lossy(name), Color::Dim, face);
                        continue;
                    }
                    Err((text, _)) => text.get(self.lang),
                },
                Ok(Page::Bluetooth) => if self.gamepad { Text::Connected } else { Text::NotConnected }.get(self.lang),
                Ok(Page::Screen) => {
                    let _ = write!(line, "{}%", self.brightness());
                    line.as_str()
                }
                Ok(Page::Language) => self.lang.name(),
                Ok(Page::Camera) => Text::Ready.get(self.lang),
                Ok(Page::Clock) => clock::name(self.clock.zone()).get(self.lang),
                Ok(Page::Storage) => {
                    self.storage.summary(&mut line, self.lang);
                    line.as_str()
                }
                Ok(_) => self.info.version,
            };
            p.label(&SMALL, value, Align::Right, shown.chars(), Color::Dim, face);
        }
    }

    fn paint_screen(&self, p: &mut Painter) {
        self.paint_card(p, LIGHT, Icon::Sun, Text::Brightness);
        self.light.paint(p, Color::Panel);
        let mut line = Line::<8>::new();
        let _ = write!(line, "{}%", self.brightness());
        p.label(&BODY, PERCENT, Align::Right, line.chars(), Color::Text, Color::Panel);

        self.paint_card(p, OFF, Icon::EyeOff, Text::ScreenOff);
        for (b, seconds) in self.durations.iter().zip(SCREEN_OFF) {
            let style = if seconds == self.screen_off { Style::Primary } else { Style::Normal };
            let mut line = Line::<8>::new();
            let _ = match seconds {
                NEVER => write!(line, "{}", Text::Never.get(self.lang)),
                s @ 0..60 => write!(line, "{s} s"),
                s => write!(line, "{} min", s / 60),
            };
            b.paint(p, line.as_str(), None, style, true, Color::Panel);
        }
        let note = Rect::new(OFF.x + 8, OFF.bottom() + 8, OFF.w - 16, 40);
        p.label(&SMALL, note, Align::Left, Text::ScreenOffNote.get(self.lang).chars(), Color::Dim, Color::Screen);
    }

    fn paint_system(&self, p: &mut Painter) {
        p.round(FACTS, R16, Color::Panel, Color::Screen);
        let mut address = Line::<24>::new();
        let _ = match self.wifi.address() {
            Some([a, b, c, d]) => write!(address, "{a}.{b}.{c}.{d}"),
            None => write!(address, "{}", Text::NotConnected.get(self.lang)),
        };
        let mut time = Line::<48>::new();
        let (days, hours, minutes) = (self.minutes / 1440, self.minutes / 60 % 24, self.minutes % 60);
        let _ = match (days, hours) {
            (0, 0) => write!(time, "{minutes} min"),
            (0, _) => write!(time, "{hours} h {minutes} min"),
            _ => write!(time, "{days} {} {hours} h", if self.lang.words() == Lang::It { "g" } else { "d" }),
        };
        if self.fell {
            let _ = write!(time, ", {}", Text::AfterError.get(self.lang));
        }
        let Info { version, processor, revision: (major, minor), mhz, flash, psram } = self.info;
        let mut chip = Line::<48>::new();
        let _ = write!(chip, "{processor} v{major}.{minor}, 2 x {mhz} MHz");
        let mut memory = Line::<48>::new();
        let _ = write!(memory, "flash {flash} MB, RAM {psram} MB");
        let facts = [
            (Text::Version, version),
            (Text::Processor, chip.as_str()),
            (Text::Memory, memory.as_str()),
            (Text::Address, address.as_str()),
            (Text::UpTime, time.as_str()),
        ];
        for (i, (name, value)) in facts.into_iter().enumerate() {
            let r = fact(i as i32);
            if i > 0 {
                p.fill(Rect::new(r.x, r.y, r.w, 1), Color::Line);
            }
            p.label(&BODY, Rect { w: CONTROLS - r.x, ..r }, Align::Left, name.get(self.lang).chars(), Color::Dim, Color::Panel);
            p.label(&BODY, Rect::new(CONTROLS, r.y, r.right() - CONTROLS, r.h), Align::Right, value.chars(), Color::Text, Color::Panel);
        }
        let (text, style) = match self.restart {
            Restart::No => (Text::Restart, Style::Normal),
            Restart::Asked => (Text::RestartSure, Style::Primary),
            Restart::Going => (Text::Restarting, Style::Normal),
        };
        self.again.paint(p, text.get(self.lang), None, style, self.restart != Restart::Going, Color::Screen);
    }

    fn paint_card(&self, p: &mut Painter, r: Rect, icon: Icon, name: Text) {
        p.round(r, R16, Color::Panel, Color::Screen);
        p.icon(icon, Rect::new(r.x + 24, r.y, 32, r.h), Color::Accent, Color::Panel);
        let at = Rect::new(r.x + 76, r.y, CONTROLS - r.x - 92, r.h);
        p.label(&BODY, at, Align::Left, name.get(self.lang).chars(), Color::Text, Color::Panel);
    }
}

/// Il posto di una luminosità sul cursore.
const fn steps(brightness: u8) -> i32 {
    let b = if brightness > 100 { 100 } else { brightness };
    b.saturating_sub(MIN_BRIGHTNESS) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_fit_where_they_go() {
        for lang in Lang::ALL {
            let fits = |t: Text, w: i32| assert!(BODY.width(t.get(lang).chars()) <= w, "{t:?} {lang:?}");
            for t in [Text::Brightness, Text::ScreenOff] {
                fits(t, CONTROLS - LIGHT.x - 92);
            }
            for t in [Text::Version, Text::Processor, Text::Memory, Text::Address, Text::UpTime] {
                fits(t, CONTROLS - fact(0).x);
            }
            for t in [Text::Restart, Text::RestartSure, Text::Restarting] {
                fits(t, RESTART.w - 16);
            }
            fits(Text::Never, 96);
            for (i, (_, name, page)) in MENU.into_iter().enumerate() {
                let room = entry(i).w - 100 - BODY.width(name.get(lang).chars());
                let why = page.err().unwrap_or(Text::NotConnected).get(lang);
                assert!(SMALL.width(why.chars()) <= room, "{name:?} {lang:?}");
                assert!(entry(i).bottom() <= SCREEN_H as i32 && entry(i).right() <= W);
            }
            assert!(SMALL.width(Text::ScreenOffNote.get(lang).chars()) <= OFF.w - 16);
        }
        for s in ["30 s", "5 min"] {
            assert!(BODY.width(s.chars()) <= 96, "{s}");
        }
        assert!(BODY.width("100%".chars()) <= PERCENT.w);
        assert!(FACTS.bottom() < RESTART.y);
    }
}
