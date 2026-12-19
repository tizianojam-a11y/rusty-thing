//! La scintilla: il segno del controllo scelto col gamepad. Sotto il controllo corre una pista sottile, verde come il lampo
//! dell'apertura, e lungo la pista scorre una scintilla di corrente. Quando la scelta passa a un altro controllo la scintilla
//! corre lungo un filo fino alla pista nuova, che si accende da sinistra; la vecchia si spegne.
//!
//! Costa poco: si disegnano solo la pista e il filo, poche righe, e dopo qualche giro la scintilla si ferma e non si
//! ridisegna più niente finché la scelta non cambia.

use crate::geom::Rect;
use crate::paint::Painter;
use crate::theme::mix;

/// Lo spazio fra il controllo e la sua pista, e quanto la pista rientra dagli angoli del controllo.
const GAP: i32 = 2;
const INDENT: i32 = 10;
/// Quanto è alta la pista, e quanto attorno a lei la scintilla illumina.
const THICK: i32 = 2;
const HALO: i32 = 2;
/// Quanto è lunga la coda della scintilla.
const TAIL: i32 = 56;
/// La corsa sul filo da un controllo all'altro, e la pista che si accende dopo.
const TRAVEL: u64 = 170_000;
const CHARGE: u64 = 110_000;
/// Un giro della scintilla sulla pista, con la pausa che lo segue; e per quanto gira prima di fermarsi.
const RUN: u64 = 900_000;
const LAP: u64 = 1_500_000;
const LAPS: u64 = 2;

/// I colori del lampo: il verde della pista e il bianco caldo della scintilla.
const GREEN: u16 = rgb(0x6CCB12);
const HOT: u16 = rgb(0xE6FFA0);
/// Verso dove si schiarisce il controllo scelto, e di quanti quindicesimi al più.
const LIGHT: u16 = rgb(0xFFFFFF);
const LIFT: u64 = 1;

const fn rgb(hex: u32) -> u16 {
    ((hex >> 8 & 0xF800) | (hex >> 5 & 0x07E0) | (hex >> 3 & 0x001F)) as u16
}

/// La luce di un pixel, da 0 (spento) a 15 (pieno): `mix` ne fa il colore.
fn shade(under: u16, light: i32) -> u16 {
    match light {
        ..=0 => under,
        1..=15 => mix(under, GREEN, light as u16),
        // Oltre il verde pieno si va verso il bianco della scintilla.
        _ => mix(GREEN, HOT, (light - 15).min(15) as u16),
    }
}

/// Il segno del controllo scelto. Si chiama [`Spark::to`] quando la scelta cambia, [`Spark::tick`] a ogni quadro; si
/// ridisegna [`Spark::area`] quando `tick` dice che è cambiato qualcosa.
#[derive(Clone, Copy, Default, Debug)]
pub struct Spark {
    at: Option<Rect>,
    from: Option<Rect>,
    /// Quando è cambiata la scelta.
    since: u64,
    now: u64,
    /// L'ultima zona disegnata: va ridisegnata anche lei, per spegnere ciò che non c'è più.
    drawn: Option<Rect>,
    /// La scelta è cambiata e non si è ancora ridisegnato: la zona può essere la stessa di prima, il contenuto no.
    moved: bool,
}

/// La pista di un controllo: dove sta, da dove a dove.
fn track(r: Rect) -> Rect {
    Rect::new(r.x + INDENT, r.bottom() + GAP, (r.w - 2 * INDENT).max(THICK), THICK)
}

/// La strada del filo da una pista all'altra: lungo la pista vecchia fino al suo inizio, poi su o giù nel margine a sinistra
/// dei controlli, dove non passa sopra a niente, poi lungo la nuova. Tre tratti dritti, come su un circuito stampato.
fn route(a: Rect, b: Rect) -> [(i32, i32); 4] {
    let x = a.x.min(b.x) - INDENT - 8;
    [(a.right(), a.y), (x, a.y), (x, b.y), (b.x, b.y)]
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

impl Spark {
    pub const fn new() -> Self {
        Self { at: None, from: None, since: 0, now: 0, drawn: None, moved: false }
    }

    /// La scelta passa a `r` (`None`: nessun controllo scelto, per esempio quando si torna al dito).
    pub fn to(&mut self, r: Option<Rect>, now: u64) {
        if r == self.at {
            return;
        }
        // Se il filo stava ancora correndo, riparte dalla pista a cui stava arrivando.
        self.from = self.at;
        self.at = r;
        self.since = now;
        self.now = now;
        self.moved = true;
    }

    pub fn chosen(&self) -> Option<Rect> {
        self.at
    }

    fn age(&self) -> u64 {
        self.now.saturating_sub(self.since)
    }

    /// Il tempo passa: `true` se c'è da ridisegnare [`Spark::area`].
    pub fn tick(&mut self, now: u64) -> bool {
        self.now = now;
        self.animating()
    }

    /// Ancora in movimento, o c'è un segno vecchio da cancellare: chi disegna deve chiamare [`Spark::tick`] anche se
    /// nient'altro cambia.
    pub fn animating(&self) -> bool {
        self.moved || (self.at.is_some() && self.age() < TRAVEL + CHARGE + LAPS * LAP) || self.drawn != self.area_now()
    }

    /// Quanto il controllo `r` si schiarisce, in quindicesimi: il controllo scelto si accende appena, quando arriva la
    /// scintilla.
    pub fn lift(&self, r: Rect) -> u16 {
        if self.at != Some(r) {
            return 0;
        }
        let t = self.age().saturating_sub(TRAVEL).min(CHARGE);
        (LIFT * t / CHARGE) as u16
    }

    /// La zona del segno in questo istante: la pista; e mentre la scelta cambia, anche il filo e i due controlli, che si
    /// schiariscono e si spengono. Fermo il segno, solo la pista: il controllo scelto non si ridisegna a ogni giro.
    fn area_now(&self) -> Option<Rect> {
        let grow = |r: Rect| r.inset(-HALO - THICK);
        let fresh = self.age() < TRAVEL + CHARGE;
        let mut a = self.at.map(|at| grow(track(at)));
        let mut add = |r: Rect| a = Some(a.map_or(r, |a| union(a, r)));
        if fresh {
            if let Some(at) = self.at {
                add(at);
            }
            if let Some(from) = self.from {
                add(from);
                add(grow(track(from)));
                if let Some(at) = self.at {
                    let [p, q, r, s] = route(track(from), track(at));
                    let lo = [p, q, r, s].iter().fold(Rect::new(p.0, p.1, 1, 1), |u, &(x, y)| union(u, Rect::new(x, y, 1, 1)));
                    add(grow(lo));
                }
            }
        }
        a
    }

    /// Ciò che va ridisegnato in questo quadro: la zona di ora e quella del quadro prima.
    pub fn area(&self) -> Option<Rect> {
        match (self.area_now(), self.drawn) {
            (Some(a), Some(b)) => Some(union(a, b)),
            (a, b) => a.or(b),
        }
    }

    /// Da chiamare dopo aver ridisegnato [`Spark::area`] con [`Spark::paint`] sopra.
    pub fn painted(&mut self) {
        self.moved = false;
        self.drawn = self.area_now();
    }

    /// Disegna sopra lo sfondo `under` già dipinto.
    pub fn paint(&self, p: &mut Painter, under: u16) {
        let Some(chosen) = self.at else { return };
        // Il controllo scelto si schiarisce appena: tutto ciò che non è sfondo, testo compreso.
        let lift = self.lift(chosen);
        if lift > 0 {
            p.rows(chosen, |_, _, row| {
                for px in row.iter_mut().filter(|px| **px != under) {
                    *px = mix(*px, LIGHT, lift);
                }
            });
        }
        let at = track(chosen);
        let age = self.age();
        let from = self.from.map(track).filter(|_| age < TRAVEL + CHARGE);
        if let Some(from) = from {
            // La pista vecchia si spegne mentre il filo corre.
            let fade = 15 - (15 * age.min(TRAVEL) / TRAVEL) as i32;
            line(p, from, under, |_| fade * 2 / 3);
            // Il filo: una scintilla con la coda, lungo i tre tratti.
            let path = route(from, at);
            let len: i32 = path.windows(2).map(|w| (w[1].0 - w[0].0).abs() + (w[1].1 - w[0].1).abs()).sum();
            let head = (len as u64 * age.min(TRAVEL) / TRAVEL) as i32;
            let mut walked = 0;
            for w in path.windows(2) {
                let (a, b) = (w[0], w[1]);
                let seg = (b.0 - a.0).abs() + (b.1 - a.1).abs();
                let r = union(Rect::new(a.0, a.1, THICK, THICK), Rect::new(b.0, b.1, THICK, THICK));
                let start = walked;
                p.rows(r, |y, x0, row| {
                    for (i, px) in row.iter_mut().enumerate() {
                        let (x, y) = (x0 + i as i32, y);
                        // La distanza lungo il filo di questo pixel.
                        let d = start + (x - a.0).abs().max((y - a.1).abs()).min(seg);
                        let behind = head - d;
                        if (0..TAIL * 2).contains(&behind) && age < TRAVEL + CHARGE / 2 {
                            *px = shade(*px, 30 - 30 * behind / (TAIL * 2));
                        }
                    }
                });
                walked += seg;
            }
        }
        // La pista nuova: si accende da sinistra quando arriva il filo, poi la scintilla gira.
        let lit = if from.is_some() {
            let t = age.saturating_sub(TRAVEL);
            (at.w as u64 * t.min(CHARGE) / CHARGE) as i32
        } else {
            at.w
        };
        let lap = age.saturating_sub(TRAVEL + CHARGE);
        // La scintilla parte quando la pista è tutta accesa.
        let running = age >= TRAVEL + CHARGE && lap < LAPS * LAP && lap % LAP < RUN;
        let head = (at.w + TAIL) as u64 * (lap % LAP) / RUN;
        line(p, at, under, |x| {
            if x - at.x >= lit {
                return 0;
            }
            let behind = head as i32 - (x - at.x);
            if running && (0..TAIL).contains(&behind) { 10 + 20 * (TAIL - behind) / TAIL } else { 10 }
        });
        if running && (head as i32) < at.w + HALO {
            // L'alone attorno alla testa della scintilla.
            let (hx, hy) = (at.x + head as i32, at.y + THICK / 2);
            let r = Rect::new(hx - 8, at.y - HALO, 9, THICK + 2 * HALO);
            p.rows(r, |y, x0, row| {
                for (i, px) in row.iter_mut().enumerate() {
                    let x = x0 + i as i32;
                    if x >= at.x && x < at.right() && !(at.y..at.bottom()).contains(&y) {
                        let d = (hx - x).abs() + (hy - y).abs() * 2;
                        *px = shade(*px, 9 - d);
                    }
                }
            });
        }
    }
}

/// La pista `t`, con la luce di ogni colonna data da `light`, sopra `under`.
fn line(p: &mut Painter, t: Rect, under: u16, light: impl Fn(i32) -> i32) {
    // Le due piazzole alle estremità, come sui circuiti stampati.
    for x in [t.x - 2, t.right()] {
        let pad = light(x.clamp(t.x, t.right() - 1)).min(15);
        if pad > 0 {
            p.paint(Rect::new(x, t.y - 1, 2, THICK + 2), shade(under, pad));
        }
    }
    p.rows(t, |_, x0, row| {
        for (i, px) in row.iter_mut().enumerate() {
            *px = shade(*px, light(x0 + i as i32));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DARK;

    fn frame(s: &Spark) -> std::vec::Vec<u16> {
        let mut fb = std::vec![0u16; 1024 * 200];
        let mut p = Painter::new(&mut fb, 1024, 0, &DARK);
        s.paint(&mut p, 0);
        fb
    }

    /// Ciò che si disegna resta dentro la zona che si dichiara: niente avanzi sullo schermo.
    #[test]
    fn disegna_solo_dove_dice() {
        let (a, b) = (Rect::new(100, 20, 300, 48), Rect::new(160, 120, 400, 48));
        let mut s = Spark::new();
        s.to(Some(a), 0);
        for t in (0..8_000_000).step_by(7_919) {
            if t == 2_000_000 {
                s.to(Some(b), t);
            }
            s.tick(t);
            let Some(area) = s.area() else { continue };
            for (i, &px) in frame(&s).iter().enumerate() {
                let (x, y) = ((i % 1024) as i32, (i / 1024) as i32);
                assert!(px == 0 || area.contains(x, y), "{t}: ({x}, {y}) fuori da {area:?}");
            }
            s.painted();
        }
    }

    /// Dopo qualche giro la scintilla si ferma: la pista resta accesa e non si ridisegna più niente.
    #[test]
    fn poi_si_ferma() {
        let mut s = Spark::new();
        s.to(Some(Rect::new(100, 20, 300, 48)), 0);
        s.tick(1);
        s.painted();
        s.tick(20_000_000);
        s.painted();
        assert!(!s.tick(20_100_000) && !s.animating());
        let lit = frame(&s).iter().filter(|&&p| p != 0).count();
        assert!(lit >= 280 * THICK as usize);
    }

    #[test]
    fn si_accende_solo_il_controllo_scelto() {
        let (a, b) = (Rect::new(100, 20, 300, 48), Rect::new(100, 120, 300, 48));
        let mut s = Spark::new();
        s.to(Some(a), 0);
        s.to(Some(b), 1_000_000);
        s.tick(1_000_000 + TRAVEL + CHARGE);
        assert_eq!((s.lift(a), s.lift(b)), (0, LIFT as u16));
    }
}
