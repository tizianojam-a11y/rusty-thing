//! I colori di un foglio, pensati per la carta bianca, sul fondo scuro.
//!
//! Un fondo chiaro diventa scuro tenendo la sua tinta; uno già scuro resta com'è. Così sotto c'è sempre qualcosa di scuro, e
//! basta che ogni scritta sia abbastanza più chiara del suo fondo.

use rusty_ui::theme::{Color, DARK, mix};

type Rgb = [i32; 3];

fn split(rgb: u32) -> Rgb {
    [16, 8, 0].map(|s| (rgb >> s & 255) as i32)
}

fn luma(c: Rgb) -> i32 {
    (c[0] * 54 + c[1] * 183 + c[2] * 19) / 256
}

fn join(c: Rgb) -> u16 {
    ((c[0] as u16 & 0xF8) << 8) | ((c[1] as u16 & 0xFC) << 3) | (c[2] as u16 >> 3)
}

fn apart(p: u16) -> Rgb {
    [(p >> 8 & 0xF8) as i32, (p >> 3 & 0xFC) as i32, (p << 3 & 0xF8) as i32]
}

fn vivid(c: Rgb) -> i32 {
    c.iter().max().unwrap_or(&0) - c.iter().min().unwrap_or(&0)
}

/// Il fondo di una cella.
pub fn fill(rgb: u32) -> u16 {
    let c = split(rgb);
    let (l, vivid) = (luma(c), vivid(c));
    if vivid < 8 && l >= 250 {
        return DARK.color(Color::Screen);
    }
    if l < 115 {
        // Un nero pieno sul nostro fondo non si vedrebbe.
        return join(if l < 40 { c.map(|v| v + (40 - l)) } else { c });
    }
    let to = 16 + (255 - l) / 2 + vivid / 5;
    // La tinta resta, finché il colore esiste.
    let most = c.iter().map(|v| if *v < l { to * 256 / (l - v) } else { 512 }).min().unwrap_or(256).min(256);
    join(c.map(|v| (to + (v - l) * most / 256).clamp(0, 255)))
}

/// Una scritta o un bordo su un fondo.
pub fn ink(rgb: Option<u32>, under: u16) -> u16 {
    let text = DARK.color(Color::Text);
    let Some(mut c) = rgb.map(split) else { return text };
    if vivid(c) < 24 {
        // Nero e bianco sono tutti e due «la scritta»; i grigi restano smorzati.
        return if (0x60..0xD0).contains(&luma(c)) { mix(under, text, 9) } else { text };
    }
    let least = (luma(apart(under)) + 95).max(110);
    while luma(c) < least {
        c = c.map(|v| v + (255 - v) / 8 + 1);
    }
    join(c.map(|v| v.min(255)))
}

/// Lo stesso fondo, in un pezzo scelto.
pub fn lit(under: u16) -> u16 {
    mix(under, DARK.color(Color::Accent), 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_can_be_read() {
        let screen = DARK.color(Color::Screen);
        assert_eq!((fill(0xFFFFFF), ink(None, screen), ink(Some(0), screen)), (screen, DARK.color(Color::Text), DARK.color(Color::Text)));
        let all = [0u32, 0x3F, 0x7F, 0xC0, 0xFF];
        for f in 0..125 {
            let rgb = |n: usize| all[n / 25] << 16 | all[n / 5 % 5] << 8 | all[n % 5];
            let under = fill(rgb(f));
            assert!(luma(apart(under)) < 150, "{:06x} {:?}", rgb(f), apart(under));
            for c in 0..125 {
                let gap = luma(apart(ink(Some(rgb(c)), under))) - luma(apart(under));
                assert!(gap > 50, "{:06x} su {:06x}: {gap}", rgb(c), rgb(f));
            }
        }
    }
}
