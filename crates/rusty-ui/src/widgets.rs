//! I pezzi delle schermate: pulsante, elenco, campo di testo, cursore, interruttore.
//!
//! Sono strutture con lo stato e basta. `touch` riceve un gesto, segna le fasce cambiate e dice cosa
//! è successo; `paint` disegna. L'etichetta non ha stato, quindi è solo [`Painter::label`].

use crate::{
    Align, Bands, Icon, Painter, R4, R12, R16, R20, Rect,
    font::{self, BODY, BULLET},
    input::Gesture,
    theme::Color,
};
use core::fmt::Write;

/// Di quanto il dito può uscire da un pulsante, o muoversi su un elenco, restando un tocco: 2 mm.
pub const SLOP: i32 = 14;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// L'azione principale, nel colore d'accento.
    Primary,
    Normal,
    /// Cancella qualcosa che non torna.
    Danger,
}

pub struct Button {
    pub rect: Rect,
    pressed: bool,
}

impl Button {
    pub const fn new(rect: Rect) -> Self {
        Self { rect, pressed: false }
    }

    /// `true` quando il dito si stacca senza essere mai uscito.
    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> bool {
        let (pressed, clicked) = match g {
            Gesture::Down { x, y } => (self.rect.contains(x, y), false),
            Gesture::Move { x, y } => (self.pressed && self.rect.inset(-SLOP).contains(x, y), false),
            Gesture::Up => (false, self.pressed),
        };
        if pressed != self.pressed {
            self.pressed = pressed;
            dirty.mark(self.rect);
        }
        if clicked {
            crate::clicks::tap();
        }
        clicked
    }

    /// Il dito è sopra: per chi disegna il pulsante a modo suo.
    pub fn pressed(&self) -> bool {
        self.pressed
    }

    pub fn cancel(&mut self, dirty: &mut Bands) {
        if core::mem::take(&mut self.pressed) {
            dirty.mark(self.rect);
        }
    }

    fn colors(&self, style: Style, enabled: bool) -> (Color, Color) {
        match (enabled, style, self.pressed) {
            (false, ..) => (Color::KeyAlt, Color::Dim),
            (_, Style::Primary, false) => (Color::Accent, Color::OnAccent),
            (_, Style::Primary, true) => (Color::AccentPressed, Color::OnAccent),
            (_, Style::Normal, false) => (Color::Key, Color::Text),
            (_, Style::Normal, true) => (Color::Pressed, Color::Text),
            (_, Style::Danger, false) => (Color::Key, Color::Error),
            (_, Style::Danger, true) => (Color::Pressed, Color::Text),
        }
    }

    pub fn paint(&self, p: &mut Painter, label: &str, icon: Option<Icon>, style: Style, enabled: bool, under: Color) {
        if !p.touches(self.rect) {
            return;
        }
        let (face, ink) = self.colors(style, enabled);
        p.round(self.rect, R12, face, under);
        let Some(icon) = icon else {
            return p.label(&BODY, self.rect.inset(8), Align::Center, label.chars(), ink, face);
        };
        // Icona e scritta si centrano insieme.
        let w = font::ICON + 12 + BODY.width(label.chars());
        let left = Rect::new(self.rect.x + (self.rect.w - w) / 2, self.rect.y, font::ICON, self.rect.h);
        p.icon(icon, left, ink, face);
        p.label(&BODY, Rect::new(left.right() + 12, left.y, w, left.h), Align::Left, label.chars(), ink, face);
    }

    pub fn paint_icon(&self, p: &mut Painter, icon: Icon, ink: Color, under: Color) {
        if !p.touches(self.rect) {
            return;
        }
        let face = if self.pressed { Color::Pressed } else { under };
        if self.pressed {
            p.round(self.rect, R12, face, under);
        }
        p.icon(icon, self.rect, ink, face);
    }
}

/// Elenco verticale che si trascina e continua per inerzia. Conosce solo quante righe ci sono.
pub struct List {
    pub rect: Rect,
    row: i32,
    count: usize,
    /// Scorrimento in 1/256 di pixel.
    pos: i32,
    /// Velocità in 1/65536 di pixel al millisecondo: con meno cifre la frenata di un quadro si arrotonda a zero, e un
    /// elenco lento non si ferma più.
    speed: i32,
    pressed: Option<usize>,
    /// Dito sull'elenco: dov'era all'ultimo gesto, e se sta già trascinando.
    finger: Option<(i32, bool)>,
    /// Istante dell'ultimo movimento, del dito o dell'inerzia.
    moved_at: u64,
    /// Istante in cui il dito si è appoggiato.
    down_at: u64,
}

/// Un dito fermo su una riga per questo tempo la tiene premuta.
const HOLD_US: u64 = 500_000;

/// Costante di tempo dell'inerzia: dopo questo intervallo la velocità è scesa a circa un terzo.
const GLIDE_US: i32 = 350_000;
/// Sotto questa velocità (circa 20 px/s) l'elenco si ferma.
const STILL: i32 = 5 << 8;
/// Velocità massima di un lancio, circa 8 schermi al secondo: oltre è un errore di lettura.
const FASTEST: i32 = 1_200 << 8;
/// Un dito fermo da tanto, quando si stacca, non lancia l'elenco.
const FLING_US: u64 = 60_000;

impl List {
    pub const fn new(rect: Rect, row: i32) -> Self {
        Self { rect, row, count: 0, pos: 0, speed: 0, pressed: None, finger: None, moved_at: 0, down_at: 0 }
    }

    /// Cambia il numero di righe. Il contenuto può essere un altro: un tocco a metà non vale più.
    pub fn set_count(&mut self, count: usize, dirty: &mut Bands) {
        self.count = count;
        self.pressed = None;
        self.pos = self.pos.clamp(0, self.limit());
        dirty.mark(self.rect);
    }

    /// Scorrimento massimo.
    fn limit(&self) -> i32 {
        (self.count as i32 * self.row - self.rect.h).max(0) << 8
    }

    pub fn row_rect(&self, i: usize) -> Rect {
        Rect::new(self.rect.x, self.rect.y + i as i32 * self.row - (self.pos >> 8), self.rect.w, self.row)
    }

    fn press(&mut self, row: Option<usize>, dirty: &mut Bands) {
        if row != self.pressed {
            for i in [self.pressed, row].into_iter().flatten() {
                dirty.mark(self.row_rect(i));
            }
            self.pressed = row;
        }
    }

    fn scroll_to(&mut self, pos: i32, dirty: &mut Bands) {
        let to = pos.clamp(0, self.limit());
        if to != pos {
            self.speed = 0;
        }
        if to >> 8 != self.pos >> 8 {
            dirty.mark(self.rect);
        }
        self.pos = to;
    }

    /// La riga toccata, se il gesto era un tocco e non un trascinamento.
    pub fn touch(&mut self, g: Gesture, now: u64, dirty: &mut Bands) -> Option<usize> {
        match g {
            Gesture::Down { x, y } if self.rect.contains(x, y) => {
                // Il tocco che ferma un elenco in corsa non sceglie una riga.
                let was_moving = core::mem::take(&mut self.speed) != 0;
                self.finger = Some((y, was_moving));
                (self.moved_at, self.down_at) = (now, now);
                let i = ((y - self.rect.y + (self.pos >> 8)) / self.row) as usize;
                self.press((!was_moving && i < self.count).then_some(i), dirty);
                None
            }
            Gesture::Down { .. } => None,
            Gesture::Move { y, .. } => {
                let (from, dragging) = self.finger?;
                let dy = from - y;
                if !dragging && dy.abs() < SLOP {
                    return None;
                }
                self.press(None, dirty);
                self.finger = Some((y, true));
                let us = (now.saturating_sub(self.moved_at)).clamp(1_000, 100_000) as i32;
                self.moved_at = now;
                // La soglia iniziale non è velocità: si entra nel trascinamento da fermi.
                let speed = if dragging { (dy as i64 * 65_536_000 / us as i64) as i32 } else { 0 };
                self.speed = ((self.speed as i64 + speed as i64 * 3) / 4).clamp(-FASTEST as i64, FASTEST as i64) as i32;
                self.scroll_to(self.pos + (dy << 8), dirty);
                None
            }
            Gesture::Up => {
                self.finger.take()?;
                if now.saturating_sub(self.moved_at) > FLING_US {
                    self.speed = 0;
                }
                self.moved_at = now;
                let tapped = self.pressed;
                self.press(None, dirty);
                if tapped.is_some() {
                    crate::clicks::tap();
                }
                tapped
            }
        }
    }

    /// Quando la riga sotto il dito risulterà tenuta premuta, se nessuno si muove.
    pub fn hold_at(&self) -> Option<u64> {
        self.pressed.map(|_| self.down_at + HOLD_US)
    }

    /// La riga tenuta premuta. Da lì il dito non conta più, finché non si stacca: non sceglie e non trascina.
    pub fn hold(&mut self, now: u64, dirty: &mut Bands) -> Option<usize> {
        let held = self.pressed.filter(|_| self.hold_at().is_some_and(|at| now >= at))?;
        self.cancel(dirty);
        Some(held)
    }

    /// Dov'è lo scorrimento, da rimettere poi con [`List::jump`].
    pub fn place(&self) -> i32 {
        self.pos
    }

    /// Va dritto a un punto, o al più vicino che esiste.
    pub fn jump(&mut self, place: i32, dirty: &mut Bands) {
        self.speed = 0;
        self.scroll_to(place, dirty);
    }

    /// Scorre quel che basta perché la riga `i` si veda tutta.
    pub fn reveal(&mut self, i: usize, dirty: &mut Bands) {
        let top = (i as i32 * self.row) << 8;
        let least = top + ((self.row - self.rect.h) << 8);
        self.jump(if self.pos > top { top } else { self.pos.max(least) }, dirty);
    }

    /// Fa avanzare l'inerzia.
    pub fn tick(&mut self, now: u64, dirty: &mut Bands) {
        if !self.gliding() {
            return;
        }
        let us = now.saturating_sub(self.moved_at).min(50_000) as i32;
        if us < 1_000 {
            // Troppo poco per contare: chi richiama di continuo non deve fermare il tempo.
            return;
        }
        self.moved_at = now;
        let step = (self.speed as i64 * us as i64 / 256_000) as i32;
        self.speed -= (self.speed as i64 * us as i64 / GLIDE_US as i64) as i32;
        if self.speed.abs() < STILL {
            self.speed = 0;
        }
        self.scroll_to(self.pos + step, dirty);
    }

    pub fn gliding(&self) -> bool {
        self.finger.is_none() && self.speed != 0
    }

    pub fn cancel(&mut self, dirty: &mut Bands) {
        self.press(None, dirty);
        self.finger = None;
        self.speed = 0;
    }

    /// Disegna le righe visibili in questa fascia con `row(pennello, indice, riquadro, sfondo)`.
    pub fn paint(&self, p: &mut Painter, mut row: impl FnMut(&mut Painter, usize, Rect, Color)) {
        if !p.touches(self.rect) {
            return;
        }
        let mut p = p.clipped(self.rect);
        let first = (self.pos >> 8) / self.row;
        let last = first + self.rect.h / self.row + 1;
        for i in first as usize..self.count.min(last as usize + 1) {
            let r = self.row_rect(i);
            if p.touches(r) {
                let pressed = self.pressed == Some(i);
                if pressed {
                    p.round(r.inset(2), R12, Color::Pressed, Color::Screen);
                }
                row(&mut p, i, r, if pressed { Color::Pressed } else { Color::Screen });
            }
        }
    }

    /// Posizione del contenuto, a destra dell'elenco; niente se entra tutto.
    pub fn paint_bar(&self, p: &mut Painter, x: i32) {
        let content = self.count as i32 * self.row;
        if content > self.rect.h {
            let h = (self.rect.h * self.rect.h / content).max(32);
            let y = self.rect.y + ((self.pos >> 8) * (self.rect.h - h)) / (content - self.rect.h);
            p.round(Rect::new(x, y, 8, h), R4, Color::Key, Color::Screen);
        }
    }
}

/// Testo scritto dall'utente: al massimo 64 byte, la più lunga chiave WPA.
///
/// Si scrive e si cancella solo in fondo: con una tastiera a schermo basta, e non serve un cursore.
/// Non implementa `Debug` di proposito: può contenere una password.
pub struct TextField {
    pub rect: Rect,
    buf: [u8; Self::CAPACITY],
    len: usize,
    visible: bool,
    /// Non è un segreto: niente pallini e niente occhio.
    open: bool,
    eye: Button,
}

impl TextField {
    pub const CAPACITY: usize = 64;

    pub const fn new(rect: Rect) -> Self {
        let eye = Rect::new(rect.right() - 76, rect.y + 4, 72, rect.h - 8);
        Self { rect, buf: [0; Self::CAPACITY], len: 0, visible: false, open: false, eye: Button::new(eye) }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    /// Ciò che si scrive non è un segreto, fino al prossimo [`Self::wipe`].
    pub fn reveal(&mut self) {
        self.open = true;
    }

    pub fn text(&self) -> &str {
        // `push` aggiunge caratteri interi e `pop` li toglie interi: è sempre UTF-8.
        core::str::from_utf8(self.as_bytes()).unwrap_or_default()
    }

    /// Aggiunge un carattere; se non c'è posto non succede nulla.
    pub fn push(&mut self, c: char, dirty: &mut Bands) {
        let n = c.len_utf8();
        if self.len + n <= Self::CAPACITY {
            c.encode_utf8(&mut self.buf[self.len..]);
            self.len += n;
            dirty.mark(self.rect);
        }
    }

    pub fn pop(&mut self, dirty: &mut Bands) {
        if let Some(c) = self.text().chars().next_back() {
            let end = self.len - c.len_utf8();
            erase(&mut self.buf[end..self.len]);
            self.len = end;
            dirty.mark(self.rect);
        }
    }

    /// Cancella il contenuto dalla memoria, non solo dallo schermo, e torna a nasconderlo.
    pub fn wipe(&mut self, dirty: &mut Bands) {
        erase(&mut self.buf);
        self.len = 0;
        (self.visible, self.open) = (false, false);
        dirty.mark(self.rect);
    }

    /// L'occhio mostra o nasconde il testo.
    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) {
        if !self.open && self.eye.touch(g, dirty) {
            self.visible = !self.visible;
            dirty.mark(self.rect);
        }
    }

    pub fn cancel(&mut self, dirty: &mut Bands) {
        self.eye.cancel(dirty);
    }

    pub fn paint(&self, p: &mut Painter) {
        if !p.touches(self.rect) {
            return;
        }
        p.round(self.rect, R12, Color::Accent, Color::Screen);
        p.round(self.rect.inset(2), R12, Color::Panel, Color::Accent);
        if !self.open {
            let icon = if self.visible { Icon::EyeOff } else { Icon::Eye };
            self.eye.paint_icon(p, icon, Color::Text, Color::Panel);
        }

        let right = if self.open { self.rect.right() - 14 } else { self.eye.rect.x - 8 };
        let room = Rect::new(self.rect.x + 22, self.rect.y + 2, right - self.rect.x - 22, self.rect.h - 4);
        let visible = self.visible || self.open;
        let shown = self.text().chars().map(move |c| if visible { font::unambiguous(c) } else { BULLET });
        // Se non ci sta tutto si vede la fine, che è ciò che si sta scrivendo.
        let w = BODY.width(shown.clone());
        let x = room.x + (room.w - 4 - w).min(0);
        let mut p = p.clipped(room);
        let end = p.text(&BODY, x, room.y + (room.h + BODY.cap) / 2, shown, Color::Text, Color::Panel);
        p.fill(Rect::new(end + 1, room.y + room.h / 2 - 16, 2, 32), Color::Accent);
    }
}

impl Drop for TextField {
    fn drop(&mut self) {
        erase(&mut self.buf);
    }
}

/// Azzera davvero: una scrittura normale, se nessuno rilegge, il compilatore può toglierla.
fn erase(bytes: &mut [u8]) {
    for b in bytes {
        // SAFETY: `b` è un riferimento esclusivo e valido.
        unsafe { core::ptr::write_volatile(b, 0) };
    }
}

/// Cursore orizzontale da 0 a `max`.
pub struct Slider {
    pub rect: Rect,
    pub value: i32,
    max: i32,
    active: bool,
}

/// Raggio della manopola più il suo margine: gli estremi della corsa.
const KNOB: i32 = 20;

impl Slider {
    /// Alto almeno 40 px. `max` deve essere positivo.
    pub const fn new(rect: Rect, value: i32, max: i32) -> Self {
        Self { rect, value, max, active: false }
    }

    pub fn max(&self) -> i32 {
        self.max
    }

    /// Il dito lo tiene: chi lo aggiorna da fuori aspetta che lo lasci.
    pub fn held(&self) -> bool {
        self.active
    }

    /// Dove toccare per avere `value`: il contrario del conto in [`Slider::touch`].
    pub fn x_of(&self, value: i32) -> i32 {
        let run = self.rect.w - 2 * KNOB;
        self.rect.x + KNOB + value.clamp(0, self.max) * run / self.max
    }

    /// Il valore nuovo, se cambia. Il dito può uscire in alto e in basso senza perdere la presa.
    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> Option<i32> {
        let x = match g {
            Gesture::Down { x, y } if self.rect.contains(x, y) => x,
            Gesture::Move { x, .. } if self.active => x,
            Gesture::Up if self.active => {
                self.active = false;
                dirty.mark(self.rect);
                return None;
            }
            _ => return None,
        };
        if !self.active {
            self.active = true;
            dirty.mark(self.rect);
        }
        let run = self.rect.w - 2 * KNOB;
        let value = ((x - self.rect.x - KNOB).clamp(0, run) * self.max + run / 2) / run;
        if value == self.value {
            return None;
        }
        self.value = value;
        dirty.mark(self.rect);
        Some(value)
    }

    pub fn paint(&self, p: &mut Painter, under: Color) {
        let r = self.rect;
        if !p.touches(r) {
            return;
        }
        let (cy, x) = (r.y + r.h / 2, r.x + (r.w - 2 * KNOB) * self.value / self.max);
        let track = |from: i32, to: i32| Rect::new(from, cy - 4, to - from, 8);
        p.round(track(r.x + 4, r.right() - 4), R4, Color::Key, under);
        p.round(track(r.x + 4, x + KNOB), R4, Color::Accent, under);
        // L'anello vuoto stacca la manopola dalla barra, e le dà uno sfondo in tinta unita.
        let knob = Rect::new(x, cy - KNOB, 2 * KNOB, 2 * KNOB);
        p.round(knob, R20, under, under);
        p.round(knob.inset(4), R16, if self.active { Color::AccentPressed } else { Color::Accent }, under);
    }
}

/// Tacche accese per un segnale in dBm, da 1 a 4.
pub fn bars(signal: i8) -> i32 {
    match signal {
        -55.. => 4,
        -67.. => 3,
        -78.. => 2,
        _ => 1,
    }
}

/// Le tacche all'inizio di una riga di elenco, centrate in altezza.
pub fn paint_bars(p: &mut Painter, row: Rect, lit: i32) {
    for k in 0..4 {
        let h = 8 + 6 * k;
        let color = if k < lit { Color::Text } else { Color::Key };
        p.fill(Rect::new(row.x + 18 + 8 * k, row.y + row.h / 2 + 13 - h, 5, h), color);
    }
}

/// Interruttore acceso/spento, 72×40 px. Tutto `rect` si può toccare.
pub struct Toggle {
    pub rect: Rect,
    pub on: bool,
    pressed: bool,
}

impl Toggle {
    pub const fn new(rect: Rect, on: bool) -> Self {
        Self { rect, on, pressed: false }
    }

    /// Il nuovo stato, quando cambia.
    pub fn touch(&mut self, g: Gesture, dirty: &mut Bands) -> Option<bool> {
        match g {
            Gesture::Down { x, y } => self.pressed = self.rect.contains(x, y),
            Gesture::Move { x, y } => self.pressed &= self.rect.inset(-SLOP).contains(x, y),
            Gesture::Up if core::mem::take(&mut self.pressed) => {
                self.on = !self.on;
                dirty.mark(self.rect);
                crate::clicks::toggle();
                return Some(self.on);
            }
            Gesture::Up => {}
        }
        None
    }

    /// L'interruttore sta a destra di `rect`, centrato in altezza.
    pub fn paint(&self, p: &mut Painter, under: Color) {
        let r = self.rect;
        let body = Rect::new(r.right() - 72, r.y + (r.h - 40) / 2, 72, 40);
        let (face, knob, x) = if self.on { (Color::Accent, Color::OnAccent, 36) } else { (Color::Key, Color::Dim, 4) };
        p.round(body, R20, face, under);
        p.round(Rect::new(body.x + x, body.y + 4, 32, 32), R16, knob, face);
    }
}

/// Una riga di testo composta sul posto. Ciò che non ci sta si perde.
pub struct Line<const N: usize> {
    text: [u8; N],
    len: usize,
}

impl<const N: usize> Line<N> {
    pub const fn new() -> Self {
        Self { text: [0; N], len: 0 }
    }

    pub fn as_str(&self) -> &str {
        str::from_utf8(&self.text[..self.len]).unwrap_or_default()
    }

    pub fn chars(&self) -> core::str::Chars<'_> {
        self.as_str().chars()
    }
}

impl<const N: usize> Write for Line<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let room = self.text.get_mut(self.len..self.len + s.len()).ok_or(core::fmt::Error)?;
        room.copy_from_slice(s.as_bytes());
        self.len += s.len();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    const BOX: Rect = Rect::new(100, 100, 200, 64);

    fn down(x: i32, y: i32) -> Gesture {
        Gesture::Down { x, y }
    }
    fn to(x: i32, y: i32) -> Gesture {
        Gesture::Move { x, y }
    }

    #[test]
    fn button_clicks_only_if_the_finger_stays() {
        let clicks = |gestures: &[Gesture]| {
            let mut b = Button::new(BOX);
            let mut d = Bands::NONE;
            gestures.iter().filter(|&&g| b.touch(g, &mut d)).count()
        };
        assert_eq!(clicks(&[down(150, 120), Gesture::Up]), 1);
        assert_eq!(clicks(&[down(150, 120), to(150, 95), Gesture::Up]), 1, "un filo fuori è ancora dentro");
        assert_eq!(clicks(&[down(150, 120), to(150, 60), to(150, 120), Gesture::Up]), 0);
        assert_eq!(clicks(&[down(50, 120), to(150, 120), Gesture::Up]), 0);
    }

    #[test]
    fn toggle_flips_once_per_tap() {
        let mut t = Toggle::new(BOX, false);
        let mut d = Bands::NONE;
        assert_eq!((t.touch(down(150, 120), &mut d), t.touch(Gesture::Up, &mut d)), (None, Some(true)));
        t.touch(down(150, 120), &mut d);
        t.touch(to(400, 120), &mut d);
        assert_eq!((t.touch(Gesture::Up, &mut d), t.on), (None, true));
    }

    #[test]
    fn slider_reaches_both_ends_and_reports_changes_only() {
        let mut s = Slider::new(BOX, 50, 100);
        let mut d = Bands::NONE;
        assert_eq!(s.touch(to(120, 120), &mut d), None, "senza presa non si muove");
        s.touch(down(150, 120), &mut d);
        let seen: Vec<_> = (0..400).rev().filter_map(|x| s.touch(to(x, 900), &mut d)).collect();
        assert_eq!((seen[0], seen[seen.len() - 1], seen.len()), (100, 0, 101));
        assert!(seen.windows(2).all(|w| w[0] == w[1] + 1));
        assert_eq!((s.touch(Gesture::Up, &mut d), s.touch(to(250, 120), &mut d)), (None, None));
    }

    #[test]
    fn a_finger_stops_a_gliding_list_without_choosing() {
        let mut l = List::new(Rect::new(0, 0, 100, 100), 20);
        let mut d = Bands::NONE;
        l.set_count(100, &mut d);
        for (t, y) in [(0, 90), (16, 70), (32, 50)] {
            l.touch(if t == 0 { down(5, y) } else { to(5, y) }, t * 1000, &mut d);
        }
        l.touch(Gesture::Up, 33_000, &mut d);
        let at = l.pos;
        l.tick(50_000, &mut d);
        assert!(l.gliding() && l.pos > at);
        l.touch(down(5, 50), 60_000, &mut d);
        assert!(!l.gliding());
        assert_eq!(l.touch(Gesture::Up, 70_000, &mut d), None);
        l.touch(down(5, 50), 80_000, &mut d);
        assert!(l.touch(Gesture::Up, 90_000, &mut d).is_some());
        // Fermarsi prima di staccare il dito non lancia.
        l.touch(down(5, 90), 100_000, &mut d);
        l.touch(to(5, 60), 116_000, &mut d);
        l.touch(to(5, 40), 132_000, &mut d);
        l.touch(Gesture::Up, 400_000, &mut d);
        assert!(!l.gliding());
    }

    #[test]
    fn a_flung_list_always_stops() {
        // Dal quadro più corto al più lungo che si incontra, e per ogni lancio.
        for frame in [11, 1_000, 8_000, 16_934, 33_000] {
            for push in [1, 3, 10, 60] {
                let mut l = List::new(Rect::new(0, 0, 100, 600), 60);
                let mut d = Bands::NONE;
                l.set_count(100_000, &mut d);
                l.touch(down(5, 590), 0, &mut d);
                let mut now = 0;
                for n in 1..9 {
                    now += 10_000;
                    l.touch(to(5, 590 - 20 - n * push), now, &mut d);
                }
                l.touch(Gesture::Up, now, &mut d);
                let up = now;
                while l.gliding() {
                    now += frame;
                    l.tick(now, &mut d);
                    assert!(now - up < 2_200_000, "quadro da {frame} us, {push} punti per volta: ancora a {}", l.speed);
                }
            }
        }
    }

    #[test]
    fn a_still_finger_holds_a_row_and_then_does_nothing_else() {
        let mut l = List::new(Rect::new(0, 0, 100, 100), 20);
        let mut d = Bands::NONE;
        l.set_count(100, &mut d);
        l.touch(down(5, 50), 0, &mut d);
        assert_eq!((l.hold_at(), l.hold(499_999, &mut d)), (Some(500_000), None));
        assert_eq!((l.hold(500_000, &mut d), l.hold(900_000, &mut d), l.hold_at()), (Some(2), None, None));
        l.touch(to(5, 5), 910_000, &mut d);
        assert_eq!((l.touch(Gesture::Up, 920_000, &mut d), l.place()), (None, 0));
        // Chi trascina non tiene premuto.
        l.touch(down(5, 50), 1_000_000, &mut d);
        l.touch(to(5, 20), 1_010_000, &mut d);
        assert_eq!(l.hold(2_000_000, &mut d), None);
    }

    #[test]
    fn a_row_can_be_brought_into_view() {
        let mut l = List::new(Rect::new(0, 0, 100, 100), 20);
        let mut d = Bands::NONE;
        l.set_count(10, &mut d);
        for (i, top) in [(0, 0), (4, 0), (5, 20), (9, 100), (6, 100), (2, 40)] {
            l.reveal(i, &mut d);
            assert_eq!(l.place() >> 8, top, "riga {i}");
        }
        l.jump(i32::MAX, &mut d);
        assert_eq!(l.place() >> 8, 100);
    }

    #[test]
    fn field_keeps_whole_characters_and_stops_when_full() {
        let mut f = TextField::new(Rect::new(0, 0, 400, 64));
        let mut d = Bands::NONE;
        for _ in 0..40 {
            f.push('è', &mut d);
        }
        assert_eq!((f.len, f.text().chars().count()), (64, 32));
        f.pop(&mut d);
        f.push('€', &mut d);
        assert_eq!(f.len, 62, "tre byte non entrano negli ultimi due");
        f.wipe(&mut d);
        f.pop(&mut d);
        assert_eq!((f.len, f.buf), (0, [0; 64]));
    }

    #[test]
    fn a_line_never_overflows() {
        let mut l = Line::<8>::new();
        assert!(write!(l, "{} abc", 12).is_ok());
        assert!(write!(l, "troppo").is_err());
        assert_eq!(l.as_str(), "12 abc");
    }
}
