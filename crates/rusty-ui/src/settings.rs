//! Le impostazioni: la pagina da cui si parte, e il Wi-Fi e il Bluetooth che si aprono da lì.
//!
//! Come [`WifiScreen`] non conosce l'hardware: dice cosa ha scelto l'utente con [`Action`].

use crate::{
    Align, Bands, Icon, Painter, R16, Rect,
    bluetooth::{self, BluetoothScreen},
    font::{BODY, SMALL, TITLE, lossy},
    input::{Gesture, Pointer},
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, Slider, Style},
    wifi::{self, WifiScreen},
};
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
    Language(Lang),
}

/// Sotto, lo schermo sarebbe nero e non si potrebbe più rialzare.
pub const MIN_BRIGHTNESS: u8 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    /// L'elenco delle voci.
    Main,
    Wifi,
    Bluetooth,
}

const W: i32 = SCREEN_W as i32;

/// Una scheda della pagina, dall'alto.
const fn card(i: i32) -> Rect {
    Rect::new(24, 96 + 112 * i, W - 48, 96)
}

const BACK: Rect = Rect::new(16, 16, 64, 64);
const WIFI: Rect = card(0);
const BLUETOOTH: Rect = card(1);
const LIGHT: Rect = card(2);
const LANGUAGE: Rect = card(3);
/// Dove finiscono i nomi delle voci e cominciano i comandi.
const CONTROLS: i32 = 360;
const PERCENT: Rect = Rect::new(LIGHT.right() - 120, LIGHT.y, 96, LIGHT.h);

pub struct SettingsScreen {
    lang: Lang,
    view: Page,
    /// La pagina da cui si è entrati: chiudendola si esce.
    root: Page,
    dirty: Bands,
    pointer: Pointer,
    /// Il Wi-Fi riceve le notizie della rete anche quando non si vede.
    pub wifi: WifiScreen,
    pub bluetooth: BluetoothScreen,
    back: Button,
    open_wifi: Button,
    open_bluetooth: Button,
    /// Parte da zero: la luminosità è [`MIN_BRIGHTNESS`] più questo.
    light: Slider,
    languages: [Button; Lang::ALL.len()],
}

impl SettingsScreen {
    pub const fn new(lang: Lang, brightness: u8) -> Self {
        const fn language(i: i32) -> Button {
            Button::new(Rect::new(CONTROLS + 216 * i, LANGUAGE.y + 16, 200, 64))
        }
        let light = Rect::new(CONTROLS - 8, LIGHT.y + 16, PERCENT.x - CONTROLS, 64);
        let mut s = Self {
            lang,
            view: Page::Main,
            root: Page::Main,
            dirty: Bands::ALL,
            pointer: Pointer::new(),
            wifi: WifiScreen::new(lang),
            bluetooth: BluetoothScreen::new(lang),
            back: Button::new(BACK),
            open_wifi: Button::new(WIFI),
            open_bluetooth: Button::new(BLUETOOTH),
            light: Slider::new(light, 0, (100 - MIN_BRIGHTNESS) as i32),
            languages: [language(0), language(1)],
        };
        s.light.value = steps(brightness);
        s
    }

    /// I valori salvati. Se l'utente li cambia da qui non serve: la schermata si aggiorna da sola.
    pub fn set(&mut self, lang: Lang, brightness: u8) {
        self.light.value = steps(brightness);
        self.set_lang(lang);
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

    /// Si entra dalla pagina scelta: le dita già appoggiate non contano finché non si staccano.
    pub fn open(&mut self, page: Page, touch: &TouchState) {
        (self.view, self.root) = (page, page);
        self.enter(touch);
        self.wifi.enter(touch);
        self.bluetooth.enter(touch);
    }

    pub fn brightness(&self) -> u8 {
        self.light.value as u8 + MIN_BRIGHTNESS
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
            Page::Main => {
                if !wifi.is_empty() {
                    dirty.mark(WIFI);
                }
                if !bluetooth.is_empty() {
                    dirty.mark(BLUETOOTH);
                }
            }
        }
        dirty
    }

    /// Qualcosa si muove da solo: `handle` va chiamata a ogni quadro anche se il touch tace.
    pub fn animating(&self) -> bool {
        match self.view {
            Page::Main => false,
            Page::Wifi => self.wifi.animating(),
            Page::Bluetooth => self.bluetooth.animating(),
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
            Page::Main => {}
            Page::Wifi => {
                return match self.wifi.handle(touch, now)? {
                    wifi::Action::Close if self.root == Page::Wifi => Some(Action::Close),
                    wifi::Action::Close => {
                        self.pointer.ignore(touch);
                        (self.view, self.dirty) = (Page::Main, Bands::ALL);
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
                        self.view = Page::Main;
                        self.enter(touch);
                        Action::SearchBluetooth(false)
                    }
                });
            }
        }
        let mut action = None;
        for g in self.pointer.update(touch, false).into_iter().flatten() {
            action = action.or(self.touch_home(g));
            match self.view {
                Page::Main => continue,
                Page::Wifi => self.wifi.enter(touch),
                Page::Bluetooth => self.bluetooth.enter(touch),
            }
            break;
        }
        action
    }

    fn touch_home(&mut self, g: Gesture) -> Option<Action<'static>> {
        if self.back.touch(g, &mut self.dirty) {
            return Some(Action::Close);
        }
        if self.open_wifi.touch(g, &mut self.dirty) {
            self.view = Page::Wifi;
            return None;
        }
        if self.open_bluetooth.touch(g, &mut self.dirty) {
            self.view = Page::Bluetooth;
            return Some(Action::SearchBluetooth(true));
        }
        if self.light.touch(g, &mut self.dirty).is_some() {
            self.dirty.mark(PERCENT);
            return Some(Action::Brightness(self.brightness()));
        }
        for (b, lang) in self.languages.iter_mut().zip(Lang::ALL) {
            if b.touch(g, &mut self.dirty) && lang != self.lang {
                self.set_lang(lang);
                return Some(Action::Language(lang));
            }
        }
        None
    }

    /// Disegna la parte di schermata che cade nella fascia di `p`.
    pub fn paint(&self, p: &mut Painter) {
        match self.view {
            Page::Main => {}
            Page::Wifi => return self.wifi.paint(p),
            Page::Bluetooth => return self.bluetooth.paint(p),
        }
        p.fill(Rect::new(0, 0, W, SCREEN_H as i32), Color::Screen);
        p.label(&TITLE, Rect::new(96, 16, W - 128, 64), Align::Left, Text::Settings.get(self.lang).chars(), Color::Text, Color::Screen);

        self.back.paint_icon(p, Icon::Back, Color::Text, Color::Screen);

        let face = if self.open_wifi.pressed() { Color::Pressed } else { Color::Panel };
        self.paint_card(p, WIFI, Icon::Wifi, Text::Wifi, face);
        p.icon(Icon::Next, Rect::new(WIFI.right() - 56, WIFI.y, 32, WIFI.h), Color::Dim, face);
        let value = Rect::new(CONTROLS, WIFI.y, WIFI.right() - 72 - CONTROLS, WIFI.h);
        match self.wifi.summary() {
            Ok(name) => p.label(&BODY, value, Align::Right, lossy(name), Color::Text, face),
            // Sotto il dito lo sfondo è chiaro, e il rosa dell'errore ci si legge male.
            Err((text, ink)) => {
                let ink = if self.open_wifi.pressed() { Color::Text } else { ink };
                p.label(&SMALL, value, Align::Right, text.get(self.lang).chars(), ink, face);
            }
        }

        let face = if self.open_bluetooth.pressed() { Color::Pressed } else { Color::Panel };
        self.paint_card(p, BLUETOOTH, Icon::Bluetooth, Text::Bluetooth, face);
        p.icon(Icon::Next, Rect::new(BLUETOOTH.right() - 56, BLUETOOTH.y, 32, BLUETOOTH.h), Color::Dim, face);
        let value = Rect { y: BLUETOOTH.y, ..value };
        let text = if self.bluetooth.connected() { Text::Connected } else { Text::Nearby };
        p.label(&SMALL, value, Align::Right, text.get(self.lang).chars(), Color::Dim, face);

        self.paint_card(p, LIGHT, Icon::Sun, Text::Brightness, Color::Panel);
        self.light.paint(p, Color::Panel);
        let n = self.brightness();
        let digits = [(n / 100, n >= 100), (n / 10 % 10, n >= 10), (n % 10, true)];
        let digits = digits.into_iter().filter(|d| d.1).map(|d| (b'0' + d.0) as char);
        p.label(&BODY, PERCENT, Align::Right, digits.chain(['%']), Color::Text, Color::Panel);

        self.paint_card(p, LANGUAGE, Icon::Globe, Text::Language, Color::Panel);
        for (b, lang) in self.languages.iter().zip(Lang::ALL) {
            let style = if lang == self.lang { Style::Primary } else { Style::Normal };
            b.paint(p, lang.name(), None, style, true, Color::Panel);
        }
    }

    fn paint_card(&self, p: &mut Painter, r: Rect, icon: Icon, name: Text, face: Color) {
        p.round(r, R16, face, Color::Screen);
        p.icon(icon, Rect::new(r.x + 24, r.y, 32, r.h), Color::Accent, face);
        let at = Rect::new(r.x + 76, r.y, CONTROLS - r.x - 92, r.h);
        p.label(&BODY, at, Align::Left, name.get(self.lang).chars(), Color::Text, face);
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
    fn names_fit_beside_their_controls() {
        for lang in Lang::ALL {
            for t in [Text::Wifi, Text::Bluetooth, Text::Brightness, Text::Language] {
                assert!(BODY.width(t.get(lang).chars()) <= CONTROLS - WIFI.x - 92, "{t:?} {lang:?}");
            }
            assert!(BODY.width(lang.name().chars()) <= 200 - 16);
        }
        assert!(BODY.width("100%".chars()) <= PERCENT.w);
    }
}
