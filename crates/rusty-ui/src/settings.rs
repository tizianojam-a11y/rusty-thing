//! Le impostazioni: ogni componente ha la sua pagina, e si apre dalla schermata iniziale.
//!
//! Come [`WifiScreen`] non conosce l'hardware: dice cosa ha scelto l'utente con [`Action`]. Quali
//! pagine mancano, e perché, sta in `docs/impostazioni.md`.

use crate::{
    Align, Bands, Icon, Painter, R16, Rect,
    bluetooth::{self, BluetoothScreen},
    font::{BODY, SMALL, TITLE},
    input::{Gesture, Pointer},
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, Line, Slider, Style},
    wifi::{self, WifiScreen},
};
use core::fmt::Write;
use rusty_hal::{SCREEN_H, SCREEN_W, TouchState};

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
    /// Già confermato.
    Restart,
}

/// Sotto, lo schermo sarebbe nero e non si potrebbe più rialzare.
pub const MIN_BRIGHTNESS: u8 = 5;
/// Lo schermo non si spegne da solo.
pub const NEVER: u16 = u16::MAX;
/// Le durate che si possono scegliere, in secondi.
pub const SCREEN_OFF: [u16; 5] = [30, 60, 120, 300, NEVER];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Wifi,
    Bluetooth,
    Screen,
    Language,
    System,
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
    dirty: Bands,
    pointer: Pointer,
    /// Il Wi-Fi riceve le notizie della rete anche quando non si vede.
    pub wifi: WifiScreen,
    pub bluetooth: BluetoothScreen,
    back: Button,
    /// Parte da zero: la luminosità è [`MIN_BRIGHTNESS`] più questo.
    light: Slider,
    screen_off: u16,
    durations: [Button; SCREEN_OFF.len()],
    languages: [Button; Lang::ALL.len()],
    info: Info,
    minutes: u32,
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
            view: Page::Screen,
            dirty: Bands::ALL,
            pointer: Pointer::new(),
            wifi: WifiScreen::new(lang),
            bluetooth: BluetoothScreen::new(lang),
            back: Button::new(BACK),
            light: Slider::new(light, 0, (100 - MIN_BRIGHTNESS) as i32),
            screen_off: 120,
            durations: [duration(0), duration(1), duration(2), duration(3), duration(4)],
            languages: [language(0), language(1)],
            info: Info { version: "-", processor: "-", revision: (0, 0), mhz: 0, flash: 0, psram: 0 },
            minutes: 0,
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

    pub fn set_info(&mut self, info: Info) {
        (self.info, self.dirty) = (info, Bands::ALL);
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

    /// Si apre una pagina: le dita già appoggiate non contano finché non si staccano.
    pub fn open(&mut self, page: Page, touch: &TouchState) {
        (self.view, self.restart) = (page, Restart::No);
        self.enter(touch);
        self.wifi.enter(touch);
        self.bluetooth.enter(touch);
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
            _ => false,
        }
    }

    /// Si arriva da un'altra schermata: le dita già appoggiate non contano finché non si staccano.
    pub fn enter(&mut self, touch: &TouchState) {
        self.pointer.ignore(touch);
        self.dirty = Bands::ALL;
    }

    /// Un passo: lo stato del touch e l'istante in microsecondi. Restituisce al massimo un'azione.
    pub fn handle(&mut self, touch: &TouchState, now: u64) -> Option<Action<'_>> {
        match self.view {
            Page::Wifi => {
                return Some(match self.wifi.handle(touch, now)? {
                    wifi::Action::Close => Action::Close,
                    other => Action::Wifi(other),
                });
            }
            Page::Bluetooth => {
                return Some(match self.bluetooth.handle(touch, now)? {
                    bluetooth::Action::Search(on) => Action::SearchBluetooth(on),
                    bluetooth::Action::Connect(id) => Action::ConnectGamepad(id),
                    bluetooth::Action::Forget => Action::ForgetGamepad,
                    bluetooth::Action::Close => Action::SearchBluetooth(false),
                });
            }
            _ => {}
        }
        let mut action = None;
        for g in self.pointer.update(touch, false).into_iter().flatten() {
            action = action.or(self.touch(g));
        }
        action
    }

    fn touch(&mut self, g: Gesture) -> Option<Action<'static>> {
        if self.back.touch(g, &mut self.dirty) {
            return Some(Action::Close);
        }
        match self.view {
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
            Page::Language => {
                for (b, lang) in self.languages.iter_mut().zip(Lang::ALL) {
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
            Page::Screen => Text::Screen,
            Page::Language => Text::Language,
            Page::System => Text::System,
        };
        p.fill(Rect::new(0, 0, W, SCREEN_H as i32), Color::Screen);
        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);
        p.label(&TITLE, Rect::new(96, 16, W - 128, 64), Align::Left, title.get(self.lang).chars(), Color::Text, Color::Screen);
        match self.view {
            Page::Screen => self.paint_screen(p),
            Page::Language => {
                for (b, lang) in self.languages.iter().zip(Lang::ALL) {
                    b.paint(p, lang.name(), (lang == self.lang).then_some(Icon::Check), Style::Normal, true, Color::Screen);
                }
            }
            _ => self.paint_system(p),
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
        let mut time = Line::<24>::new();
        let (days, hours, minutes) = (self.minutes / 1440, self.minutes / 60 % 24, self.minutes % 60);
        let _ = match (days, hours) {
            (0, 0) => write!(time, "{minutes} min"),
            (0, _) => write!(time, "{hours} h {minutes} min"),
            _ => write!(time, "{days} {} {hours} h", if self.lang == Lang::It { "g" } else { "d" }),
        };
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
            assert!(SMALL.width(Text::ScreenOffNote.get(lang).chars()) <= OFF.w - 16);
        }
        for s in ["30 s", "5 min"] {
            assert!(BODY.width(s.chars()) <= 96, "{s}");
        }
        assert!(BODY.width("100%".chars()) <= PERCENT.w);
        assert!(FACTS.bottom() < RESTART.y);
    }
}
