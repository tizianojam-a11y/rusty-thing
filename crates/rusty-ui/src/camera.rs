//! La pagina della camera: l'anteprima dal vivo e le sue regolazioni.
//!
//! L'immagine non passa di qui: la pagina lascia libero il riquadro [`PREVIEW`], e chi ha la camera ce
//! la mette sopra dopo aver composto le fasce, a ogni quadro che mostra.

use crate::{
    Align, Bands, Painter, Rect,
    font::{BODY, SMALL},
    input::Gesture,
    strings::{Lang, Text},
    theme::Color,
    widgets::{Button, Line, Slider, Style, Toggle},
};
use core::fmt::Write;
use rusty_camera::{LOOK_MAX, Look};

/// Dove va l'immagine: metà esatta di 1288 × 728.
pub const PREVIEW: Rect = Rect::new(24, 96, 644, 364);

/// Che cosa sta facendo la camera.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Starting,
    Live {
        /// Tempo di posa in decimi di millisecondo.
        exposure: u16,
        /// Guadagno in decimi: 10 è 1x.
        gain: u16,
        /// La luce che c'è, in kelvin.
        light: u16,
    },
    Missing,
}

const COLUMN: i32 = 692;
const WIDE: i32 = 308;
const NAMES: [Text; 4] = [Text::CameraLight, Text::Contrast, Text::ColorAmount, Text::Warmth];
const FACTS: Rect = Rect::new(24, 468, 644, 40);
const NOTE: Rect = Rect::new(24, 508, 644, 40);

const fn row(i: usize) -> Rect {
    Rect::new(COLUMN, 92 + 88 * i as i32, WIDE, 84)
}

const fn slider(i: usize) -> Slider {
    let r = row(i);
    Slider::new(Rect::new(r.x - 8, r.y + 36, r.w + 16, 48), LOOK_MAX as i32, 2 * LOOK_MAX as i32)
}

pub struct CameraPage {
    sliders: [Slider; 4],
    mirror: Toggle,
    reset: Button,
    state: State,
}

impl CameraPage {
    pub const fn new() -> Self {
        Self {
            sliders: [slider(0), slider(1), slider(2), slider(3)],
            mirror: Toggle::new(Rect::new(COLUMN, 448, WIDE, 56), true),
            reset: Button::new(Rect::new(COLUMN, 516, WIDE, 60)),
            state: State::Starting,
        }
    }

    pub fn set_look(&mut self, look: Look) {
        for (s, v) in self.sliders.iter_mut().zip([look.light, look.contrast, look.color, look.warmth]) {
            s.value = (v.clamp(-LOOK_MAX, LOOK_MAX) + LOOK_MAX) as i32;
        }
        self.mirror.on = !look.straight;
    }

    pub fn look(&self) -> Look {
        let [light, contrast, color, warmth] = core::array::from_fn(|i| self.sliders[i].value as i8 - LOOK_MAX);
        Look { light, contrast, color, warmth, straight: !self.mirror.on }
    }

    /// Si può chiamare a ogni quadro: si ridisegna solo ciò che cambia.
    pub fn set_state(&mut self, state: State, dirty: &mut Bands) {
        let was = core::mem::replace(&mut self.state, state);
        if was == state {
            return;
        }
        dirty.mark(FACTS);
        if !matches!((was, state), (State::Live { .. }, State::Live { .. })) {
            dirty.mark(PREVIEW);
        }
    }

    /// Le regolazioni nuove, se il dito le ha cambiate.
    /// Il cursore che sta in `r`.
    pub fn slider(&self, r: Rect) -> Option<&Slider> {
        self.sliders.iter().find(|s| s.rect == r)
    }

    /// I controlli, per il gamepad: i quattro cursori (i primi quattro), lo specchio, il ripristino.
    pub fn controls(&self) -> [Rect; 6] {
        let s = &self.sliders;
        [s[0].rect, s[1].rect, s[2].rect, s[3].rect, self.mirror.rect, self.reset.rect]
    }

    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> Option<Look> {
        let before = self.look();
        for (i, s) in self.sliders.iter_mut().enumerate() {
            if s.touch(g, dirty).is_some() {
                dirty.mark(row(i));
            }
        }
        self.mirror.touch(g, dirty);
        if self.reset.touch(g, dirty) {
            self.set_look(Look::default());
            (0..self.sliders.len()).for_each(|i| dirty.mark(row(i)));
            dirty.mark(self.mirror.rect);
        }
        let look = self.look();
        // Si può ripristinare solo ciò che è stato spostato.
        if (look == Look::default()) != (before == Look::default()) {
            dirty.mark(self.reset.rect);
        }
        Some(look).filter(|l| *l != before)
    }

    pub fn paint(&self, p: &mut Painter, lang: Lang) {
        let words = match self.state {
            State::Starting => Some(Text::CameraStarting),
            State::Missing => Some(Text::CameraMissing),
            State::Live { .. } => None,
        };
        if p.touches(PREVIEW) {
            p.fill(PREVIEW, Color::Panel);
            if let Some(t) = words {
                p.label(&BODY, PREVIEW, Align::Center, t.get(lang).chars(), Color::Dim, Color::Panel);
            }
        }
        if let State::Live { exposure, gain, light } = self.state {
            let mut line = Line::<80>::new();
            let comma = if lang.comma() { ',' } else { '.' };
            let _ = write!(
                line,
                "{} {}{comma}{} ms   {} {}{comma}{}x   {} {light} K",
                Text::Exposure.get(lang), exposure / 10, exposure % 10, Text::Gain.get(lang), gain / 10, gain % 10, Text::LightSeen.get(lang)
            );
            p.label(&SMALL, FACTS, Align::Left, line.chars(), Color::Text, Color::Screen);
        }
        p.label(&SMALL, NOTE, Align::Left, Text::CameraNote.get(lang).chars(), Color::Dim, Color::Screen);
        for (i, (s, name)) in self.sliders.iter().zip(NAMES).enumerate() {
            let r = row(i);
            if !p.touches(r) {
                continue;
            }
            let top = Rect::new(r.x, r.y, r.w, 36);
            p.label(&SMALL, top, Align::Left, name.get(lang).chars(), Color::Text, Color::Screen);
            let mut line = Line::<8>::new();
            let _ = match s.value - LOOK_MAX as i32 {
                0 => write!(line, "0"),
                v => write!(line, "{v:+}"),
            };
            p.label(&SMALL, top, Align::Right, line.chars(), Color::Dim, Color::Screen);
            s.paint(p, Color::Screen);
        }
        let m = self.mirror.rect;
        p.label(&SMALL, m, Align::Left, Text::Mirror.get(lang).chars(), Color::Text, Color::Screen);
        self.mirror.paint(p, Color::Screen);
        self.reset.paint(p, Text::Restore.get(lang), None, Style::Normal, self.look() != Look::default(), Color::Screen);
    }
}

impl Default for CameraPage {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_fit_where_they_go() {
        for lang in Lang::ALL {
            let w = |t: Text| SMALL.width(t.get(lang).chars());
            assert!(w(Text::CameraNote) <= NOTE.w, "{lang:?}");
            assert!(NAMES.iter().all(|&n| w(n) <= WIDE - 60) && w(Text::Mirror) <= WIDE - 90);
            let numbers = SMALL.width(" 41,0 ms    62,0x    7810 K".chars());
            assert!(w(Text::Exposure) + w(Text::Gain) + w(Text::LightSeen) + numbers <= FACTS.w, "{lang:?}");
        }
        let last = CameraPage::new().reset.rect;
        assert!(last.bottom() <= 600 && NOTE.bottom() <= 600 && PREVIEW.right() < COLUMN - 8);
    }
}
