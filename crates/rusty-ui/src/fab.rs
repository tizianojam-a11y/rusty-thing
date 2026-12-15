//! Lo sfondo: il corridoio di una megafab, coi macchinari ai lati e i carrelli dei wafer sui binari.
//!
//! Il corridoio è un'immagine ferma, disegnata da `tools/fabgen.py`: se ne tiene metà, l'altra è il suo
//! specchio. I carrelli avanzano con le orbite, il binario sinistro col pollice sinistro e il destro col
//! destro: da soli non si muovono mai.

use crate::{
    Painter, Rect,
    orbit::{ONE, Side},
    paint::fill_run,
    theme::{Color, mix},
};
use rusty_hal::{SCREEN_H, SCREEN_W};

/// A tratti di colore uguale: intera sarebbe 150 KB, più di mezza cache letta a ogni quadro.
static FAB: &[u8] = include_bytes!("../assets/fab.bin");

/// I tratti della riga `y`, da sinistra al centro: colore e lunghezza.
fn runs(y: usize) -> impl Iterator<Item = (usize, usize)> {
    let start = |i: usize| u16::from_le_bytes([FAB[2 * i], FAB[2 * i + 1]]) as usize + 2 * (SCREEN_H + 1);
    let mut bytes = FAB[start(y)..start(y + 1)].iter();
    core::iter::from_fn(move || {
        let b = *bytes.next()?;
        let long = if b & 15 == 0 { *bytes.next()? as usize + 16 } else { 0 };
        Some(((b >> 4) as usize, long + (b & 15) as usize))
    })
}

/// Il verde più acceso del corridoio: sotto le scritte deve restare sfondo.
const LIGHT: u16 = 0x2261;
const LAMP: usize = 15;

/// La prospettiva di `tools/fabgen.py`: punto di fuga, focale in pixel, e il binario in centimetri.
const EYE: (i32, i32) = (512, 300);
const FOCAL: i32 = 420;
const CARRIER: [i32; 4] = [128, 168, -208, -158];

/// Il corridoio. Copre tutta la larghezza, e lascia com'è ciò che è nero.
pub fn paint(p: &mut Painter) {
    let t = p.theme();
    let mut colors: [u16; 16] = core::array::from_fn(|i| mix(t.color(Color::Screen), LIGHT, i as u16));
    colors[LAMP] = mix(t.color(Color::Screen), t.color(Color::Accent), 8);
    p.rows(Rect::new(0, 0, SCREEN_W as i32, SCREEN_H as i32), |y, _, row| {
        let mut x = 0;
        for (color, n) in runs(y as usize) {
            if color != 0 {
                fill_run(&mut row[x..x + n], colors[color]);
                fill_run(&mut row[SCREEN_W - x - n..SCREEN_W - x], colors[color]);
            }
            x += n;
        }
    });
}

/// I carrelli di un binario; `at` è la posizione della sua orbita.
pub fn carriers(p: &mut Painter, side: Side, at: i32) {
    const EVERY: i32 = 420;
    const COUNT: i32 = 4;
    // Tutti stanno nella parte alta dello schermo.
    if !p.touches(Rect::new(0, 0, 1, EYE.1)) {
        return;
    }
    let t = p.theme();
    let forward = (at >> 8) * 260 / (ONE >> 8);
    let [x0, x1, y0, y1] = CARRIER;
    let mirror = |r: Rect| if side == Side::Left { Rect { x: SCREEN_W as i32 - r.right(), ..r } } else { r };
    // Dal più lontano: i vicini coprono.
    let mut far = [0; COUNT as usize];
    for (i, z) in far.iter_mut().enumerate() {
        *z = 190 + (i as i32 * EVERY - forward).rem_euclid(EVERY * COUNT);
    }
    far.sort_unstable_by(|a, b| b.cmp(a));
    for z in far {
        // La stessa nebbia del corridoio, e chi entra da dietro le spalle compare piano.
        let light = (8 - z / 220).min((z - 190) / 12).clamp(0, 8) as u16;
        if light == 0 {
            continue;
        }
        let tone = |part: u16| mix(t.color(Color::Screen), t.color(Color::Accent), light * part / 15);
        let px = |v: i32, z: i32| FOCAL * v / z;
        let (l, r) = (EYE.0 + px(x0, z), EYE.0 + px(x1, z));
        let (top, low) = (EYE.1 + px(y0, z), EYE.1 + px(y1, z));
        // Il fianco verso il centro del corridoio, a colonne che si accorciano.
        let back = EYE.0 + px(x0, z + 45);
        for x in back..l {
            let z = z + 45 * (l - x) / (l - back);
            let (a, b) = (EYE.1 + px(y0, z), EYE.1 + px(y1, z));
            p.paint(mirror(Rect::new(x, a, 1, b - a)), tone(4));
        }
        p.paint(mirror(Rect::new(l, top, r - l, low - top)), tone(7));
        // I wafer, impilati dietro la finestra.
        let (w, h) = (r - l, low - top);
        let step = (h / 9).max(2);
        for k in 2..7 {
            p.paint(mirror(Rect::new(l + w / 6, top + k * step, w * 2 / 3, (step / 2).max(1))), tone(14));
        }
        p.paint(mirror(Rect::new(l, low - (h / 14).max(1), w, (h / 14).max(1))), tone(12));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: usize = SCREEN_W / 2;

    #[test]
    fn the_black_stays_in_charge() {
        let (mut black, mut bright) = (0, 0);
        for y in 0..SCREEN_H {
            assert_eq!(runs(y).map(|(_, n)| n).sum::<usize>(), HALF, "riga {y}");
            black += runs(y).filter(|r| r.0 == 0).map(|r| r.1).sum::<usize>();
            bright += runs(y).filter(|r| r.0 > 8).map(|r| r.1).sum::<usize>();
        }
        let part = |n: usize| n * 100 / (HALF * SCREEN_H);
        assert!(part(black) >= 40, "nero {}%", part(black));
        assert!(part(bright) < 5, "luce {}%", part(bright));
    }
}
