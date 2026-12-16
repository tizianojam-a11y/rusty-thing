//! Le immagini dentro ai documenti: le scioglie il secondo filo, una alla volta, mentre si continua a scrivere.

use alloc::vec::Vec;
use rusty_image::{Picture, Want};
use rusty_sdk::{
    aside::{self, Shared},
    jpeg,
};
use rusty_ui::{Painter, Rect, theme::Color};

struct Talk {
    asked: Option<(u32, Vec<u8>, Want)>,
    done: Option<(u32, Option<Picture>)>,
}

static TALK: Shared<Talk> = Shared::new(Talk { asked: None, done: None });

/// Da chiamare una volta, quando l'app parte.
pub fn start() {
    aside::start(|side| {
        loop {
            match TALK.with(|t| t.asked.take()) {
                Some((n, data, want)) => {
                    let got = side.work(|| jpeg::decode(&data, want));
                    drop(data);
                    TALK.with(|t| t.done = Some((n, got)));
                    side.ring();
                }
                None => side.rest(),
            }
        }
    });
}

/// Byte di immagini sciolte che si tengono: un paio di schermi.
const MOST: usize = 3 << 20;

#[derive(Default)]
pub struct Album {
    /// Numero, grandezza chiesta, e l'immagine, o niente se non si legge. Per ultime quelle viste da poco.
    known: Vec<(u32, (i32, i32), Option<Picture>)>,
    busy: Option<(u32, (i32, i32))>,
}

/// Grande quanto serve, senza superare uno schermo e mezzo.
fn measure((w, h): (i32, i32)) -> (u32, u32) {
    (w.clamp(1, 1024) as u32, h.clamp(1, 900) as u32)
}

impl Album {
    /// Un documento nuovo: le immagini di prima non valgono più.
    pub fn clear(&mut self) {
        self.known.clear();
        // Se ce n'è una in lavorazione arriverà, e non sarà di nessuno.
        if let Some(b) = &mut self.busy {
            b.0 = u32::MAX;
        }
    }

    /// Serve l'immagine `n`, grande così. `data` dà il file, se occorre scioglierlo. `true`: c'è, e si può disegnare.
    pub fn want(&mut self, n: u32, size: (i32, i32), data: impl FnOnce() -> Option<Vec<u8>>) -> bool {
        if let Some(i) = self.known.iter().position(|k| k.0 == n) {
            let it = self.known.remove(i);
            let there = it.1 == size || it.2.is_none();
            self.known.push(it);
            if there {
                return true;
            }
        }
        if self.busy.is_none() {
            let (width, height) = measure(size);
            match data() {
                Some(data) => {
                    self.busy = Some((n, size));
                    TALK.with(|t| t.asked = Some((n, data, Want { width, height, under: [255; 3], as_is: true })));
                    aside::ring();
                }
                None => self.put(n, size, None),
            }
        }
        false
    }

    fn put(&mut self, n: u32, size: (i32, i32), it: Option<Picture>) {
        self.known.retain(|k| k.0 != n);
        self.known.push((n, size, it));
        let weight = |k: &(u32, (i32, i32), Option<Picture>)| k.2.as_ref().map_or(0, |p| p.pixels.len() * 2);
        let mut all: usize = self.known.iter().map(weight).sum();
        while all > MOST && self.known.len() > 1 {
            all -= weight(&self.known.remove(0));
        }
    }

    /// Ritira ciò che è pronto. `true`: c'è un'immagine nuova, o il filo è di nuovo libero.
    pub fn tick(&mut self) -> bool {
        let Some((n, got)) = TALK.with(|t| t.done.take()) else { return false };
        match self.busy.take() {
            Some((mine, size)) if mine == n => self.put(n, size, got),
            _ => {}
        }
        true
    }

    /// Disegna l'immagine in un riquadro, o il suo posto se non c'è ancora.
    pub fn paint(&self, p: &mut Painter, n: u32, r: Rect) {
        let Some(it) = self.known.iter().find(|k| k.0 == n).and_then(|k| k.2.as_ref()) else {
            return p.fill(r, Color::Panel);
        };
        let (w, h) = (it.width, it.height);
        if r.w <= 0 || r.h <= 0 || w == 0 || h == 0 {
            return;
        }
        // Di solito è grande giusta; se no si avvicina prendendo il punto più vicino.
        let exact = w == r.w as usize;
        p.rows(r, |y, x, row| {
            let line = &it.pixels[((y - r.y) as usize * h / r.h as usize).min(h - 1) * w..][..w];
            let from = (x - r.x) as usize;
            if exact {
                row.copy_from_slice(&line[from..][..row.len()]);
            } else {
                row.iter_mut().enumerate().for_each(|(i, d)| *d = line[((from + i) * w / r.w as usize).min(w - 1)]);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn old_pictures_leave_room() {
        let mut a = Album::default();
        let one = || Some(Picture { width: 1000, height: 500, pixels: vec![0; 500_000], full: (1, 1) });
        (0..6).for_each(|n| a.put(n, (1000, 500), one()));
        assert_eq!(a.known.iter().map(|k| k.0).collect::<Vec<_>>(), [3, 4, 5]);
        assert!(a.want(3, (1000, 500), || None));
        a.put(9, (1000, 500), one());
        assert_eq!(a.known.iter().map(|k| k.0).collect::<Vec<_>>(), [5, 3, 9]);
    }
}
