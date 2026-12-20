//! Colori, e sfumature già calcolate tra ogni coppia.
//!
//! Ogni elemento sa su quale tinta unita è disegnato. Così i bordi sfumati di testo e angoli si
//! leggono da una tabella di 16 pixel pronti, senza moltiplicazioni e senza rileggere lo sfondo.

/// Cosa rappresenta un colore, non quale colore è: quello lo decide il [`Theme`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Color {
    Screen,
    /// Riquadri sopra lo sfondo.
    Panel,
    /// Tasti e pulsanti normali.
    Key,
    /// Tasti di servizio.
    KeyAlt,
    /// Qualunque cosa sotto il dito.
    Pressed,
    Line,
    Text,
    /// Testo secondario e icone spente.
    Dim,
    Accent,
    AccentPressed,
    OnAccent,
    Error,
}

const COLORS: usize = 12;

pub type Ramp = [u16; 16];

/// La sfumatura tra due colori qualsiasi. Per quelli del tema è già pronta: [`Theme::ramp`].
pub const fn blend(bg: u16, fg: u16) -> Ramp {
    let mut r = [0; 16];
    let mut i = 0;
    while i < 16 {
        r[i] = mix(bg, fg, i as u16);
        i += 1;
    }
    r
}

pub struct Theme {
    colors: [u16; COLORS],
    /// `ramps[sfondo][inchiostro][copertura]`.
    ramps: [[Ramp; COLORS]; COLORS],
}

/// Un colore `0xRRGGBB` in RGB565.
pub const fn rgb(hex: u32) -> u16 {
    rgb565(hex)
}

const fn rgb565(hex: u32) -> u16 {
    ((hex >> 8 & 0xF800) | (hex >> 5 & 0x07E0) | (hex >> 3 & 0x001F)) as u16
}

/// `bg` coperto da `fg` per `cover` quindicesimi.
pub const fn mix(bg: u16, fg: u16, cover: u16) -> u16 {
    const fn channel(bg: u16, fg: u16, shift: u32, mask: u16, cover: u16) -> u16 {
        let (b, f) = (bg >> shift & mask, fg >> shift & mask);
        ((b * (15 - cover) + f * cover + 7) / 15) << shift
    }
    channel(bg, fg, 11, 31, cover) | channel(bg, fg, 5, 63, cover) | channel(bg, fg, 0, 31, cover)
}

impl Theme {
    /// Dai colori `0xRRGGBB`, nell'ordine di [`Color`]. In un `static` costa solo flash (4,6 KB).
    pub const fn new(hex: [u32; COLORS]) -> Self {
        let mut t = Self { colors: [0; COLORS], ramps: [[[0; 16]; COLORS]; COLORS] };
        let mut i = 0;
        while i < COLORS {
            t.colors[i] = rgb565(hex[i]);
            i += 1;
        }
        let mut i = 0;
        while i < COLORS * COLORS * 16 {
            let (bg, fg, cover) = (i / 16 / COLORS, i / 16 % COLORS, i % 16);
            t.ramps[bg][fg][cover] = mix(t.colors[bg], t.colors[fg], cover as u16);
            i += 1;
        }
        t
    }

    #[inline]
    pub fn color(&self, c: Color) -> u16 {
        self.colors[c as usize]
    }

    #[inline]
    pub fn ramp(&self, bg: Color, fg: Color) -> &Ramp {
        &self.ramps[bg as usize][fg as usize]
    }
}

/// Il tema di partenza, con i colori del logo: arancio ruggine, scritte avorio, grigio azzurro.
/// Sull'arancio il testo è scuro, perché il bianco si legge meno. L'errore è rosa per staccarsi
/// dall'accento, e comunque lo dicono sempre le parole.
///
/// I canali hanno 5, 6 e 5 bit: un grigio resta neutro se è multiplo di 8, e se è chiaro vuole 4 in
/// più di verde, altrimenti tira al rosa.
pub static DARK: Theme = Theme::new([
    0x101010, // Screen
    0x181818, // Panel
    0x303030, // Key
    0x202020, // KeyAlt
    0x585858, // Pressed
    0x282828, // Line
    0xFBEBD3, // Text
    0xA9B8D8, // Dim
    0xE8501A, // Accent
    0xF9A03F, // AccentPressed
    0x100800, // OnAccent
    0xF880A0, // Error
]);

pub static LIGHT: Theme = Theme::new([
    0xF0F4E8, // Screen
    0xFFFFFF, // Panel
    0xE0E4E0, // Key
    0xD0D4D0, // KeyAlt
    0xB0B4B0, // Pressed
    0xD8DCD8, // Line
    0x181008, // Text
    0x485470, // Dim
    0xB23A12, // Accent
    0x882808, // AccentPressed
    0xFFFFFF, // OnAccent
    0xA80048, // Error
]);

#[cfg(test)]
mod tests {
    use super::*;

    /// Contrasto WCAG tra due colori così come li mostra il pannello, da 1 a 21.
    fn contrast(a: u16, b: u16) -> f64 {
        let light = |p: u16| {
            let channel = |v: u16, max: f64| {
                let v = v as f64 / max;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(p >> 11, 31.0) + 0.7152 * channel(p >> 5 & 63, 63.0) + 0.0722 * channel(p & 31, 31.0) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    /// 4,5 è la soglia WCAG AA per il testo normale; sotto il dito e sui tasti spenti basta 3.
    #[test]
    fn text_is_readable_on_every_background_it_uses() {
        use Color::*;
        let pairs = [
            (Text, Screen, 7.0),
            (Text, Panel, 7.0),
            (Text, Key, 7.0),
            (Text, KeyAlt, 7.0),
            (Text, Pressed, 4.5),
            (Dim, Screen, 4.5),
            (Dim, Panel, 4.5),
            (Dim, Key, 4.5),
            (Dim, KeyAlt, 4.5),
            (Dim, Pressed, 3.0),
            (Accent, Screen, 4.5),
            (Accent, Panel, 4.5),
            (Accent, KeyAlt, 3.0),
            (OnAccent, Accent, 4.5),
            (OnAccent, AccentPressed, 4.5),
            (Error, Screen, 4.5),
            (Error, Panel, 4.5),
            (Error, Key, 4.5),
        ];
        for (name, t) in [("scuro", &DARK), ("chiaro", &LIGHT)] {
            for (ink, bg, least) in pairs {
                let c = contrast(t.color(ink), t.color(bg));
                std::println!("{name}: {ink:?} su {bg:?} {c:.1}");
                assert!(c >= least, "{name}: {ink:?} su {bg:?} ha contrasto {c:.2}, serve {least}");
            }
        }
    }

    #[test]
    fn ramps_go_from_background_to_ink() {
        for t in [&DARK, &LIGHT] {
            for bg in 0..COLORS {
                for fg in 0..COLORS {
                    let r = &t.ramps[bg][fg];
                    assert_eq!((r[0], r[15]), (t.colors[bg], t.colors[fg]));
                    let green = |p: u16| p >> 5 & 63;
                    let up = green(r[15]) >= green(r[0]);
                    assert!(r.windows(2).all(|w| green(w[0]) == green(w[1]) || (green(w[0]) < green(w[1])) == up));
                }
            }
        }
    }
}
