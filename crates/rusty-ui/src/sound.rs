//! La pagina del suono: dove va, quanto forte, quale microfono ascolta e quanto sente, e i suoni del sistema.
//!
//! Come le altre pagine non conosce l'hardware: chi la usa le dà lo stato a ogni quadro ([`State`]) e riceve ciò che
//! l'utente sceglie ([`Action`]). Con le cuffie USB collegate, volume e microfono sono i loro; senza, quelli del tablet.

use crate::{
    Align, Bands, Icon, Painter, R4, R16, Rect,
    font::{BODY, SMALL, lossy},
    input::Gesture,
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, Line, Slider, Style, Toggle},
};
use core::fmt::Write;

/// Le cuffie collegate, come le dice il sistema.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Phones {
    /// Il nome del prodotto, in ASCII.
    pub name: [u8; 24],
    pub name_len: u8,
    /// Suonano, e il volume in percentuale se si regola.
    pub output: bool,
    pub volume: Option<u8>,
    /// Hanno il microfono, e il suo guadagno: percentuale della scala e decimi di dB.
    pub mic: bool,
    pub gain: Option<(u8, i16)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    pub phones: Option<Phones>,
    /// Il volume della cassa in percentuale.
    pub speaker: u8,
    pub muted: bool,
    pub clicks: bool,
    /// Il guadagno del microfono del tablet, in gradini da 6 dB: da 0 a [`MIC_STEPS`].
    pub mic_step: u8,
    /// Il picco dell'ultimo blocco del microfono che ascolta, da 0 a 32767.
    pub level: u32,
}

impl State {
    pub const START: Self = Self { phones: None, speaker: 80, muted: false, clicks: true, mic_step: 4, level: 0 };
}

/// Il gradino più alto del microfono del tablet: 42 dB.
pub const MIC_STEPS: u8 = 7;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Il volume della cassa, in percentuale. Arriva a ogni passo del dito.
    Speaker(u8),
    /// Il volume delle cuffie, in percentuale della loro scala.
    PhonesVolume(u8),
    Mute(bool),
    /// Il gradino del microfono del tablet.
    TabletMic(u8),
    /// Il guadagno del microfono delle cuffie, in percentuale della sua scala.
    PhonesMic(u8),
    /// I suoni dei tocchi e degli avvisi.
    Clicks(bool),
}

const W: i32 = rusty_hal::SCREEN_W as i32;
/// Dove finiscono i nomi delle voci e cominciano i comandi: come nelle altre pagine.
const CONTROLS: i32 = 360;

const fn card(i: i32) -> Rect {
    Rect::new(24, 96 + 112 * i, W - 48, 96)
}

const OUTPUT: Rect = card(0);
const VOLUME: Rect = card(1);
const MIC: Rect = card(2);
const CLICKS: Rect = card(3);
const MUTE: Rect = Rect::new(VOLUME.right() - 24 - 140, VOLUME.y + 18, 140, 60);
const PERCENT: Rect = Rect::new(MUTE.x - 24 - 96, VOLUME.y, 96, VOLUME.h);
const GAIN_VALUE: Rect = Rect::new(MIC.right() - 24 - 120, MIC.y, 120, 72);
/// Il livello dal vivo, sotto il cursore del guadagno.
const METER: Rect = Rect::new(CONTROLS + 12, MIC.y + 72, GAIN_VALUE.right() - CONTROLS - 12, 10);
const NOTE: Rect = Rect::new(CLICKS.x + 8, CLICKS.bottom() + 8, CLICKS.w - 16, 40);

const fn volume_slider() -> Slider {
    Slider::new(Rect::new(CONTROLS - 8, VOLUME.y + 16, PERCENT.x - CONTROLS, 64), 80, 100)
}

const fn gain_slider(value: i32, max: i32) -> Slider {
    Slider::new(Rect::new(CONTROLS - 8, MIC.y + 8, GAIN_VALUE.x - CONTROLS, 60), value, max)
}

/// Il microfono che ascolta: quello delle cuffie, se ce l'hanno.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ear {
    Tablet,
    Phones,
}

pub struct SoundPage {
    state: State,
    volume: Slider,
    gain: Slider,
    ear: Ear,
    mute: Button,
    clicks: Toggle,
    /// Il livello mostrato, in sedicesimi di raddoppio (6 dB): sale subito, scende piano.
    shown: i32,
}

impl SoundPage {
    pub const fn new() -> Self {
        Self {
            state: State::START,
            volume: volume_slider(),
            gain: gain_slider(4, MIC_STEPS as i32),
            ear: Ear::Tablet,
            mute: Button::new(MUTE),
            clicks: Toggle::new(Rect::new(CONTROLS, CLICKS.y + 12, CLICKS.right() - 24 - CONTROLS, 72), true),
            shown: 0,
        }
    }

    fn ear_of(state: &State) -> Ear {
        match state.phones {
            Some(p) if p.mic => Ear::Phones,
            _ => Ear::Tablet,
        }
    }

    /// Il volume dell'uscita che suona, se si regola.
    fn volume_of(state: &State) -> Option<u8> {
        match state.phones {
            Some(p) if p.output => p.volume,
            _ => Some(state.speaker),
        }
    }

    /// Il guadagno del microfono che ascolta, sul suo cursore, se si regola.
    fn gain_of(state: &State) -> Option<i32> {
        match (Self::ear_of(state), state.phones) {
            (Ear::Phones, Some(p)) => p.gain.map(|(percent, _)| percent as i32),
            _ => Some(state.mic_step.min(MIC_STEPS) as i32),
        }
    }

    /// Lo stato del sistema. Si può chiamare a ogni quadro: si ridisegna solo ciò che cambia, e un cursore sotto il dito
    /// non torna indietro.
    pub fn set_state(&mut self, state: State, dirty: &mut Bands) {
        let was = core::mem::replace(&mut self.state, state);
        let level = loudness(state.level);
        let shown = if level >= self.shown { level } else { self.shown - (self.shown - level + 5) / 6 };
        if core::mem::replace(&mut self.shown, shown) != shown {
            dirty.mark(METER);
        }
        if was == (State { level: was.level, ..state }) {
            return;
        }
        if was.phones.map(|p| (p.name, p.output)) != state.phones.map(|p| (p.name, p.output)) {
            dirty.mark(OUTPUT);
        }
        if let Some(v) = Self::volume_of(&state)
            && !self.volume.held()
            && self.volume.value != v as i32
        {
            self.volume.value = v as i32;
            dirty.mark(VOLUME);
        }
        if Self::volume_of(&was).is_some() != Self::volume_of(&state).is_some() || was.muted != state.muted {
            dirty.mark(VOLUME);
        }
        let ear = Self::ear_of(&state);
        if ear != self.ear {
            self.ear = ear;
            let max = if ear == Ear::Phones { 100 } else { MIC_STEPS as i32 };
            self.gain = gain_slider(Self::gain_of(&state).unwrap_or(0), max);
            dirty.mark(MIC);
        } else if let Some(g) = Self::gain_of(&state)
            && !self.gain.held()
            && self.gain.value != g
        {
            self.gain.value = g;
            dirty.mark(MIC);
        }
        if Self::gain_of(&was).is_some() != Self::gain_of(&state).is_some() || was.phones.map(|p| p.gain) != state.phones.map(|p| p.gain) {
            dirty.mark(GAIN_VALUE);
        }
        if self.clicks.on != state.clicks {
            self.clicks.on = state.clicks;
            dirty.mark(self.clicks.rect);
        }
    }

    /// I controlli, per il gamepad: i due cursori (i primi due), il muto, l'interruttore.
    pub fn controls(&self) -> [Rect; 4] {
        [self.volume.rect, self.gain.rect, self.mute.rect, self.clicks.rect]
    }

    /// Il cursore che sta in `r`.
    pub fn slider(&self, r: Rect) -> Option<&Slider> {
        [&self.volume, &self.gain].into_iter().find(|s| s.rect == r)
    }

    /// Una voce del menu: ciò che si vede accanto a "Suono".
    pub fn summary(&self, line: &mut Line<24>, lang: Lang) {
        match self.state.phones {
            Some(p) if p.output => {
                let _ = write!(line, "{}", Text::PhonesUsb.get(lang));
            }
            _ if self.state.muted => {
                let _ = write!(line, "{}", Text::Mute.get(lang));
            }
            _ => {
                let _ = write!(line, "{}%", self.state.speaker);
            }
        }
    }

    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> Option<Action> {
        if Self::volume_of(&self.state).is_some()
            && let Some(v) = self.volume.touch(g, dirty)
        {
            dirty.mark(PERCENT);
            let v = v as u8;
            return Some(match self.state.phones {
                Some(p) if p.output => {
                    self.state.phones = Some(Phones { volume: Some(v), ..p });
                    Action::PhonesVolume(v)
                }
                _ => {
                    self.state.speaker = v;
                    Action::Speaker(v)
                }
            });
        }
        if Self::gain_of(&self.state).is_some()
            && let Some(v) = self.gain.touch(g, dirty)
        {
            dirty.mark(GAIN_VALUE);
            return Some(match self.ear {
                Ear::Phones => Action::PhonesMic(v as u8),
                Ear::Tablet => {
                    self.state.mic_step = v as u8;
                    Action::TabletMic(v as u8)
                }
            });
        }
        if self.mute.touch(g, dirty) {
            self.state.muted = !self.state.muted;
            dirty.mark(VOLUME);
            return Some(Action::Mute(self.state.muted));
        }
        if let Some(on) = self.clicks.touch(g, dirty) {
            self.state.clicks = on;
            return Some(Action::Clicks(on));
        }
        None
    }

    pub fn paint(&self, p: &mut Painter, lang: Lang) {
        let state = &self.state;
        let phones = state.phones.filter(|p| p.output);

        card_head(p, OUTPUT, if phones.is_some() { Icon::Headphones } else { Icon::Speaker }, Text::Output, lang);
        let value = Rect::new(CONTROLS, OUTPUT.y, OUTPUT.right() - 24 - CONTROLS, OUTPUT.h);
        if p.touches(value) {
            let mut line = Line::<64>::new();
            match phones {
                Some(ph) => {
                    let _ = write!(line, "{}: ", Text::PhonesUsb.get(lang));
                    for c in lossy(&ph.name[..ph.name_len as usize]) {
                        let _ = line.write_char(c);
                    }
                }
                None => {
                    let _ = write!(line, "{}", Text::SpeakerBuiltIn.get(lang));
                }
            }
            p.label(&BODY, value, Align::Right, line.chars(), Color::Text, Color::Panel);
        }

        card_head(p, VOLUME, Icon::Speaker, Text::Volume, lang);
        let volume = Self::volume_of(state);
        if volume.is_some() {
            self.volume.paint(p, Color::Panel);
        }
        let mut line = Line::<8>::new();
        let _ = match volume {
            Some(v) => write!(line, "{v}%"),
            None => write!(line, "-"),
        };
        p.label(&BODY, PERCENT, Align::Right, line.chars(), if state.muted { Color::Dim } else { Color::Text }, Color::Panel);
        let style = if state.muted { Style::Primary } else { Style::Normal };
        self.mute.paint(p, Text::Mute.get(lang), None, style, true, Color::Panel);

        card_head(p, MIC, Icon::Mic, Text::Microphone, lang);
        let whose = Rect::new(MIC.x + 76, MIC.y + 58, CONTROLS - MIC.x - 92, 30);
        let source = if self.ear == Ear::Phones { Text::MicPhones } else { Text::MicTablet };
        p.label(&SMALL, whose, Align::Left, source.get(lang).chars(), Color::Dim, Color::Panel);
        let gain = Self::gain_of(state);
        if gain.is_some() {
            self.gain.paint(p, Color::Panel);
        }
        let mut line = Line::<16>::new();
        let comma = if lang.comma() { ',' } else { '.' };
        let _ = match (self.ear, state.phones.and_then(|p| p.gain)) {
            (Ear::Phones, Some((_, tenths))) => {
                let sign = if tenths < 0 { "-" } else { "+" };
                let t = tenths.unsigned_abs();
                write!(line, "{sign}{}{comma}{} dB", t / 10, t % 10)
            }
            (Ear::Phones, None) => write!(line, "-"),
            (Ear::Tablet, _) => write!(line, "+{} dB", 6 * self.gain.value),
        };
        p.label(&BODY, GAIN_VALUE, Align::Right, line.chars(), Color::Text, Color::Panel);
        if p.touches(METER) {
            p.round(METER, R4, Color::Key, Color::Panel);
            // Da −60 dB (10 raddoppi sotto il pieno) al pieno.
            let lit = ((self.shown - 5 * 16).clamp(0, 160) * METER.w / 160).max(0);
            if lit > 0 {
                let ink = if self.shown >= 15 * 16 - 4 { Color::Error } else { Color::Accent };
                p.round(Rect { w: lit.max(8), ..METER }, R4, ink, Color::Key);
            }
        }

        card_head(p, CLICKS, Icon::Bell, Text::SystemSounds, lang);
        self.clicks.paint(p, Color::Panel);
        p.label(&SMALL, NOTE, Align::Left, Text::SoundNote.get(lang).chars(), Color::Dim, Color::Screen);
    }
}

impl Default for SoundPage {
    fn default() -> Self {
        Self::new()
    }
}

/// Il riquadro di una voce, con l'icona e il nome.
fn card_head(p: &mut Painter, r: Rect, icon: Icon, name: Text, lang: Lang) {
    if !p.touches(r) {
        return;
    }
    p.round(r, R16, Color::Panel, Color::Screen);
    p.icon(icon, Rect::new(r.x + 24, r.y, 32, r.h), Color::Accent, Color::Panel);
    let at = Rect::new(r.x + 76, r.y, CONTROLS - r.x - 92, if r == MIC { 64 } else { r.h });
    p.label(&BODY, at, Align::Left, name.get(lang).chars(), Color::Text, Color::Panel);
}

/// Quanto è forte un picco, in sedicesimi di raddoppio: 16 per ogni bit, coi quattro bit dopo il primo acceso.
fn loudness(peak: u32) -> i32 {
    let peak = peak.min(32767);
    if peak == 0 {
        return 0;
    }
    let top = 31 - peak.leading_zeros();
    let frac = if top >= 4 { (peak >> (top - 4)) & 15 } else { (peak << (4 - top)) & 15 };
    (top * 16 + frac) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_fit_where_they_go() {
        for lang in Lang::ALL {
            let name = |t: Text| BODY.width(t.get(lang).chars());
            for t in [Text::Output, Text::Volume, Text::Microphone, Text::SystemSounds] {
                assert!(name(t) <= CONTROLS - OUTPUT.x - 92, "{t:?} {lang:?}");
            }
            for t in [Text::MicTablet, Text::MicPhones] {
                assert!(SMALL.width(t.get(lang).chars()) <= CONTROLS - MIC.x - 92, "{t:?} {lang:?}");
            }
            assert!(BODY.width(Text::Mute.get(lang).chars()) <= MUTE.w - 24, "{lang:?}");
            let output = OUTPUT.right() - 24 - CONTROLS;
            let longest = BODY.width(Text::PhonesUsb.get(lang).chars()) + BODY.width(": USB Audio Headphones12".chars());
            assert!(longest <= output && BODY.width(Text::SpeakerBuiltIn.get(lang).chars()) <= output, "{lang:?}");
            assert!(SMALL.width(Text::SoundNote.get(lang).chars()) <= NOTE.w, "{lang:?}");
        }
        assert!(BODY.width("100%".chars()) <= PERCENT.w && BODY.width("-30,5 dB".chars()) <= GAIN_VALUE.w);
        assert!(NOTE.bottom() <= 600 && METER.bottom() <= MIC.bottom() - 8);
        let s = SoundPage::new();
        assert!(s.volume.rect.right() < PERCENT.x + 8 && s.gain.rect.right() <= GAIN_VALUE.x + 8);
    }

    #[test]
    fn loudness_counts_doublings() {
        assert_eq!(loudness(0), 0);
        assert_eq!(loudness(1), 0);
        assert_eq!(loudness(32767), 14 * 16 + 15);
        assert_eq!(loudness(16384), 14 * 16);
        assert_eq!(loudness(24576), 14 * 16 + 8);
        // −60 dB sotto il pieno: dieci raddoppi.
        assert_eq!(loudness(32), 5 * 16);
    }

    #[test]
    fn the_page_follows_the_plugged_phones() {
        let mut page = SoundPage::new();
        let mut dirty = Bands::NONE;
        page.set_state(State::START, &mut dirty);
        assert_eq!(page.ear, Ear::Tablet);
        assert_eq!(page.volume.value, 80);
        let mut name = [0; 24];
        name[..7].copy_from_slice(b"EarPods");
        let phones = Phones { name, name_len: 7, output: true, volume: Some(87), mic: true, gain: Some((91, 290)) };
        dirty = Bands::NONE;
        page.set_state(State { phones: Some(phones), ..State::START }, &mut dirty);
        assert!(!dirty.is_empty());
        assert_eq!((page.ear, page.volume.value, page.gain.value, page.gain.max()), (Ear::Phones, 87, 91, 100));
        // Il dito sul cursore del volume: l'azione è per le cuffie.
        let x = page.volume.x_of(50);
        let y = page.volume.rect.y + 30;
        assert_eq!(page.touch(Gesture::Down { x, y }, &mut dirty), Some(Action::PhonesVolume(50)));
        // Mentre il dito tiene, lo stato vecchio non lo riporta indietro.
        page.set_state(State { phones: Some(phones), ..State::START }, &mut dirty);
        assert_eq!(page.volume.value, 50);
        page.touch(Gesture::Up, &mut dirty);
        // Staccate: si torna alla cassa e al microfono del tablet.
        page.set_state(State::START, &mut dirty);
        assert_eq!((page.ear, page.volume.value, page.gain.max()), (Ear::Tablet, 80, MIC_STEPS as i32));
        let x = page.gain.x_of(7);
        let y = page.gain.rect.y + 30;
        assert_eq!(page.touch(Gesture::Down { x, y }, &mut dirty), Some(Action::TabletMic(7)));
    }
}
