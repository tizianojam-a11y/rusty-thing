//! La pagina Data e ora: l'ora la dà internet, qui si vede da quando, si può chiedere di nuovo, e si sceglie il fuso.
//!
//! A mano non si regola: senza internet un'ora sbagliata farebbe più danni (posta, file, certificati) di nessuna ora.
//! L'ora legale cambia da sola, nello stesso istante in tutta l'Unione: lo sa [`Zone`].

use crate::{
    Align, Bands, Icon, Painter, R16, Rect,
    font::{BODY, CLOCK, SMALL, TITLE},
    input::Gesture,
    strings::{Lang, MONTHS, Text, WEEKDAYS},
    theme::Color,
    widgets::{Button, Line, Style},
};
use core::fmt::Write;
use rusty_time::{DateTime, UnixMicros, Zone};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Zone(Zone),
    /// Chiedere l'ora a internet adesso.
    Again,
}

/// Quanto si aspetta la risposta di internet prima di dire che non è arrivata.
const PATIENCE: u64 = 10_000_000;
const MINUTE: UnixMicros = 60_000_000;

/// L'ora, a sinistra.
pub(crate) const FACE: Rect = Rect::new(24, 96, 480, 480);
const TIME: Rect = Rect::new(FACE.x, FACE.y + 64, FACE.w, 100);
const DATE: Rect = Rect::new(FACE.x + 24, TIME.bottom() + 8, FACE.w - 48, 44);
const SOURCE: Rect = Rect::new(FACE.x + 24, DATE.bottom() + 40, FACE.w - 48, 40);
const AGAIN: Rect = Rect::new(FACE.x + 40, FACE.bottom() - 104, FACE.w - 80, 64);
/// I fusi, a destra.
const fn zone(i: i32) -> Rect {
    Rect::new(520, 96 + 104 * i, 480, 92)
}
const NOTE: Rect = Rect::new(zone(0).x + 8, zone(3).bottom() + 12, zone(0).w - 16, 40);

/// Il nome di un fuso, per chi lo sceglie.
pub fn name(zone: Zone) -> Text {
    match zone {
        Zone::Central => Text::ZoneCentral,
        Zone::Western => Text::ZoneWestern,
        Zone::Eastern => Text::ZoneEastern,
        Zone::Utc => Text::ZoneUtc,
    }
}

/// Che cosa si sa della domanda fatta da qui.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    No,
    /// L'istante della domanda, e quando internet aveva risposto prima.
    Waiting { at: u64, before: Option<UnixMicros> },
    Unanswered,
}

pub struct ClockPage {
    zone: Zone,
    /// L'ora universale, se internet l'ha data.
    now: Option<UnixMicros>,
    /// Quando internet ha risposto l'ultima volta.
    synced: Option<UnixMicros>,
    online: bool,
    asked: Asked,
    again: Button,
    zones: [Button; Zone::ALL.len()],
}

impl ClockPage {
    pub const fn new() -> Self {
        Self {
            zone: Zone::Central,
            now: None,
            synced: None,
            online: false,
            asked: Asked::No,
            again: Button::new(AGAIN),
            zones: [Button::new(zone(0)), Button::new(zone(1)), Button::new(zone(2)), Button::new(zone(3))],
        }
    }

    pub fn zone(&self) -> Zone {
        self.zone
    }

    pub fn set_zone(&mut self, zone: Zone, dirty: &mut Bands) {
        if core::mem::replace(&mut self.zone, zone) != zone {
            *dirty = Bands::ALL;
        }
    }

    /// L'ora universale e quando è arrivata da internet. I secondi non si vedono: si può chiamare a ogni quadro.
    pub fn set_time(&mut self, now: Option<UnixMicros>, synced: Option<UnixMicros>, online: bool, dirty: &mut Bands) {
        let minute = |t: Option<UnixMicros>| t.map(|t| t.div_euclid(MINUTE));
        if minute(now) != minute(self.now) {
            dirty.mark(Rect::new(FACE.x, FACE.y, FACE.w, DATE.bottom() - FACE.y));
            // Le ore dei fusi cambiano con l'ora legale, e il primo quadro con l'ora le scrive.
            if now.map(|t| self.zone.offset(t)) != self.now.map(|t| self.zone.offset(t)) {
                dirty.mark(Rect::new(zone(0).x, zone(0).y, zone(0).w, zone(3).bottom() - zone(0).y));
            }
        }
        if let Asked::Waiting { before, .. } = self.asked
            && synced != before
        {
            self.asked = Asked::No;
        }
        if synced != self.synced || online != self.online {
            dirty.mark(Rect::new(SOURCE.x, SOURCE.y, SOURCE.w, AGAIN.bottom() - SOURCE.y));
        }
        (self.now, self.synced, self.online) = (now, synced, online);
    }

    /// Si aspetta internet: `tick` va chiamata a ogni quadro.
    pub fn animating(&self) -> bool {
        matches!(self.asked, Asked::Waiting { .. })
    }

    pub fn tick(&mut self, now: u64, dirty: &mut Bands) {
        if let Asked::Waiting { at, .. } = self.asked
            && now >= at + PATIENCE
        {
            self.asked = Asked::Unanswered;
            dirty.mark(SOURCE);
            dirty.mark(AGAIN);
        }
    }

    /// Si entra nella pagina: una vecchia domanda senza risposta non conta più.
    pub fn enter(&mut self) {
        if self.asked == Asked::Unanswered {
            self.asked = Asked::No;
        }
    }

    /// I pulsanti che si possono premere ora, per il gamepad: i fusi, e "di nuovo" se si può chiedere l'ora.
    pub fn controls(&self) -> [Rect; 5] {
        let again = self.online && !matches!(self.asked, Asked::Waiting { .. });
        let z = &self.zones;
        [z[0].rect, z[1].rect, z[2].rect, z[3].rect, if again { self.again.rect } else { Rect::new(0, 0, 0, 0) }]
    }

    pub fn touch(&mut self, g: Gesture, now: u64, dirty: &mut Bands) -> Option<Action> {
        let waiting = matches!(self.asked, Asked::Waiting { .. });
        if self.online && !waiting && self.again.touch(g, dirty) {
            self.asked = Asked::Waiting { at: now, before: self.synced };
            dirty.mark(SOURCE);
            dirty.mark(AGAIN);
            return Some(Action::Again);
        }
        for (b, zone) in self.zones.iter_mut().zip(Zone::ALL) {
            if b.touch(g, dirty) && zone != self.zone {
                self.set_zone(zone, dirty);
                return Some(Action::Zone(zone));
            }
        }
        None
    }

    pub fn paint(&self, p: &mut Painter, lang: Lang) {
        p.round(FACE, R16, Color::Panel, Color::Screen);
        match self.now.map(|t| self.zone.local(t)) {
            Some(t) => {
                let mut line = Line::<8>::new();
                let _ = write!(line, "{:02}:{:02}", t.hour, t.minute);
                p.label(&CLOCK, TIME, Align::Center, line.chars(), Color::Text, Color::Panel);
                let mut line = Line::<48>::new();
                let _ = write!(line, "{} {} {} {}", WEEKDAYS[lang.words() as usize][t.weekday as usize % 7], t.day, month(&t, lang), t.year);
                p.label(&BODY, DATE, Align::Center, line.chars(), Color::Dim, Color::Panel);
            }
            None => p.label(&TITLE, TIME, Align::Center, Text::TimeUnknown.get(lang).chars(), Color::Dim, Color::Panel),
        }

        let mut line = Line::<64>::new();
        let (source, ink) = match (self.asked, self.synced) {
            (Asked::Waiting { .. }, _) => (Text::TimeAsking.get(lang), Color::Dim),
            (Asked::Unanswered, _) => (Text::TimeNoAnswer.get(lang), Color::Error),
            (_, None) if !self.online => (Text::TimeNeedsWifi.get(lang), Color::Dim),
            (_, None) => (Text::TimeAsking.get(lang), Color::Dim),
            (_, Some(at)) => {
                self.since(&mut line, at, lang);
                (line.as_str(), Color::Dim)
            }
        };
        p.label(&SMALL, SOURCE, Align::Center, source.chars(), ink, Color::Panel);
        let enabled = self.online && !matches!(self.asked, Asked::Waiting { .. });
        self.again.paint(p, Text::TimeAgain.get(lang), Some(Icon::Refresh), Style::Normal, enabled, Color::Panel);

        for (b, zone) in self.zones.iter().zip(Zone::ALL) {
            let r = b.rect;
            if !p.touches(r) {
                continue;
            }
            let chosen = zone == self.zone;
            let face = if b.pressed() { Color::Pressed } else { Color::Panel };
            p.round(r, R16, face, Color::Screen);
            if chosen {
                p.icon(Icon::Check, Rect::new(r.x + 20, r.y, 32, r.h), Color::Accent, face);
            }
            let text = Rect::new(r.x + 68, r.y + 14, r.w - 88, 36);
            p.label(&BODY, text, Align::Left, name(zone).get(lang).chars(), Color::Text, face);
            let mut line = Line::<48>::new();
            self.describe(&mut line, zone, lang);
            p.label(&SMALL, Rect { y: text.bottom(), h: 28, ..text }, Align::Left, line.chars(), Color::Dim, face);
        }
        p.label(&SMALL, NOTE, Align::Left, Text::ZoneNote.get(lang).chars(), Color::Dim, Color::Screen);
    }

    /// "Presa da internet alle 14:32", o con il giorno se non è oggi.
    fn since(&self, line: &mut Line<64>, at: UnixMicros, lang: Lang) {
        let (then, today) = (self.zone.local(at), self.now.map(|t| self.zone.local(t)));
        let same_day = today.is_some_and(|t| (t.year, t.month, t.day) == (then.year, then.month, then.day));
        let _ = match (lang.words(), same_day) {
            (Lang::It, true) => write!(line, "Presa da internet alle {}:{:02}", then.hour, then.minute),
            (Lang::It, false) => write!(line, "Presa da internet il {} {}, {}:{:02}", then.day, month(&then, lang), then.hour, then.minute),
            (_, true) => write!(line, "From the internet at {}:{:02}", then.hour, then.minute),
            (_, false) => write!(line, "From the internet on {} {}, {}:{:02}", month(&then, lang), then.day, then.hour, then.minute),
        };
    }

    /// Lo scarto da UTC adesso, e l'ora che fa lì.
    fn describe(&self, line: &mut Line<48>, zone: Zone, lang: Lang) {
        let offset = zone.offset(self.now.unwrap_or(0));
        let _ = match offset {
            0 => write!(line, "UTC"),
            h => write!(line, "UTC{h:+}"),
        };
        if zone != Zone::Utc && offset != zone.offset(0) {
            let _ = write!(line, ", {}", Text::SummerTime.get(lang));
        }
        if let Some(t) = self.now.map(|t| zone.local(t)) {
            let _ = write!(line, ", {}:{:02}", t.hour, t.minute);
        }
    }
}

fn month(t: &DateTime, lang: Lang) -> &'static str {
    MONTHS[lang.words() as usize][(t.month as usize + 11) % 12]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMMER: UnixMicros = 1_784_000_000 * 1_000_000; // luglio 2026

    fn tap(page: &mut ClockPage, r: Rect, now: u64) -> Option<Action> {
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        let mut dirty = Bands::NONE;
        page.touch(Gesture::Down { x, y }, now, &mut dirty);
        page.touch(Gesture::Up, now, &mut dirty)
    }

    #[test]
    fn words_fit_where_they_go() {
        for lang in Lang::ALL {
            for z in Zone::ALL {
                assert!(BODY.width(name(z).get(lang).chars()) <= zone(0).w - 88, "{z:?} {lang:?}");
                let page = ClockPage { now: Some(SUMMER), ..ClockPage::new() };
                let mut line = Line::<48>::new();
                page.describe(&mut line, z, lang);
                assert!(SMALL.width(line.chars()) <= zone(0).w - 88, "{}", line.as_str());
            }
            for t in [Text::TimeAsking, Text::TimeNoAnswer, Text::TimeNeedsWifi] {
                assert!(SMALL.width(t.get(lang).chars()) <= SOURCE.w, "{t:?} {lang:?}");
            }
            assert!(SMALL.width(Text::ZoneNote.get(lang).chars()) <= NOTE.w);
            assert!(BODY.width(Text::TimeAgain.get(lang).chars()) + 44 <= AGAIN.w);
            assert!(TITLE.width(Text::TimeUnknown.get(lang).chars()) <= TIME.w);
            // Il giorno più lungo, e la fonte con il giorno.
            let mut line = Line::<48>::new();
            let _ = write!(line, "{} 30 {} 2026", WEEKDAYS[lang.words() as usize][2], MONTHS[lang.words() as usize][8]);
            assert!(BODY.width(line.chars()) <= DATE.w, "{}", line.as_str());
            let page = ClockPage { now: Some(SUMMER), ..ClockPage::new() };
            let mut line = Line::<64>::new();
            page.since(&mut line, SUMMER - 30 * 86_400 * 1_000_000, lang);
            assert!(SMALL.width(line.chars()) <= SOURCE.w, "{}", line.as_str());
        }
        assert!(NOTE.bottom() <= rusty_hal::SCREEN_H as i32 && AGAIN.y > SOURCE.bottom());
    }

    #[test]
    fn asking_again_waits_for_the_answer_or_gives_up() {
        let mut page = ClockPage::new();
        let mut dirty = Bands::NONE;
        // Senza rete non si chiede.
        assert_eq!(tap(&mut page, AGAIN, 0), None);
        page.set_time(Some(SUMMER), Some(SUMMER - MINUTE), true, &mut dirty);
        assert_eq!(tap(&mut page, AGAIN, 1_000), Some(Action::Again));
        assert!(page.animating());
        // Una seconda volta no, finché si aspetta.
        assert_eq!(tap(&mut page, AGAIN, 2_000), None);
        page.set_time(Some(SUMMER + 1), Some(SUMMER), true, &mut dirty);
        assert!(!page.animating());
        // E se non risponde, lo si dice.
        assert_eq!(tap(&mut page, AGAIN, 5_000_000), Some(Action::Again));
        page.tick(5_000_000 + PATIENCE, &mut dirty);
        assert!(page.asked == Asked::Unanswered && !page.animating());
    }

    #[test]
    fn choosing_a_zone_moves_the_clock() {
        let mut page = ClockPage::new();
        let mut dirty = Bands::NONE;
        page.set_time(Some(SUMMER), None, true, &mut dirty);
        let hour = |p: &ClockPage| p.zone.local(p.now.unwrap()).hour;
        let central = hour(&page);
        assert_eq!(tap(&mut page, zone(1), 0), Some(Action::Zone(Zone::Western)));
        assert_eq!(hour(&page) + 1, central);
        assert_eq!(tap(&mut page, zone(1), 0), None);
        let mut line = Line::<48>::new();
        page.describe(&mut line, Zone::Central, Lang::It);
        assert!(line.as_str().starts_with("UTC+2, ora legale"), "{}", line.as_str());
    }
}
