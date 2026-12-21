//! fontgen: trasforma il carattere Inter nelle immagini a 4 bit di `crates/rusty-ui/assets`,
//! e disegna le icone del sistema e delle sue app (`apps/**/icon.bin`).
//!
//!     cargo run --release --manifest-path tools/fontgen/Cargo.toml
//!
//! Scrive un `.bin` di coperture per corpo, `glyphs.rs` con le misure e la licenza del carattere.
//! Il contrasto tra le lettere dipende da due scelte:
//! - i corpi sono multipli di 5,5 px: lì l'altezza delle minuscole (0,546 em) e delle maiuscole
//!   (0,727 em) cade su pixel interi, e i bordi orizzontali restano netti senza hinting;
//! - gli avanzamenti sono interi, e ogni glifo è centrato nel suo: il ritmo resta uniforme.

mod icons;

use ab_glyph::{Font, FontRef, GlyphId, VariableFont, point};
use std::fmt::Write as _;
use std::path::Path;

/// Un'immagine di copertura, 0..=15 per pixel.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// Un glifo pronto: immagine ritagliata, posizione rispetto alla penna, avanzamento.
struct Glyph {
    image: Image,
    dx: i32,
    dy: i32,
    advance: u32,
}

struct Size {
    name: &'static str,
    doc: &'static str,
    em: f32,
    weight: f32,
    optical: f32,
}

const SIZES: [Size; 3] = [
    Size { name: "SMALL", doc: "22 px: testo secondario, suggerimenti.", em: 22.0, weight: 460.0, optical: 18.0 },
    Size { name: "BODY", doc: "27,5 px: righe, pulsanti, tasti.", em: 27.5, weight: 480.0, optical: 22.0 },
    Size { name: "TITLE", doc: "38,5 px: titoli.", em: 38.5, weight: 620.0, optical: 30.0 },
];

/// Solo cifre e due punti.
const CLOCK: Size = Size { name: "CLOCK", doc: "110 px: l'ora nella schermata iniziale. Solo cifre e due punti.", em: 110.0, weight: 500.0, optical: 32.0 };

/// Dopo ASCII, Latin-1, Latin Extended-A e cirillico, nell'ordine in cui `font.rs` li cerca. Gli ultimi tre stanno
/// nell'area privata: sono le forme non ambigue di `I`, `l` e `0`, per leggere le password. Dopo di loro le virgolette
/// basse del tedesco e quelle singole del francese.
const EXTRA: &str = "€•–—‘’“”…\u{FFFD}\u{E000}\u{E001}\u{E002}„‚‹›";

/// I caratteri del testo, nell'ordine in cui `font.rs` li cerca.
fn text_chars() -> impl Iterator<Item = char> {
    (' '..='~').chain('\u{A0}'..='\u{17F}').chain('\u{400}'..='\u{45F}').chain(EXTRA.chars())
}

fn glyph_id(font: &FontRef, c: char) -> GlyphId {
    match c {
        // Varianti `ss02` di Inter 4.001, che la tabella dei caratteri non raggiunge.
        '\u{E000}' => GlyphId(234),
        '\u{E001}' => GlyphId(751),
        '\u{E002}' => GlyphId(1353),
        _ => font.glyph_id(c),
    }
}

fn rasterize(font: &FontRef, size: &Size, c: char) -> Glyph {
    if c == '\u{FFFD}' {
        return replacement(size);
    }
    if c == '\u{AD}' {
        // Trattino facoltativo: non si vede mai, perché qui nessuno spezza le parole.
        return Glyph { image: Image { w: 0, h: 0, px: vec![] }, dx: 0, dy: 0, advance: 0 };
    }
    let units = font.units_per_em().expect("carattere senza unità per em");
    let id = glyph_id(font, c);
    if id.0 == 0 {
        // Inter non ha qualche lettera dei blocchi interi, rara o fuori uso (come ŉ): al suo posto il segno di sostituzione.
        assert!(c >= '\u{100}' && !EXTRA.contains(c), "{c:?} manca nel carattere");
        println!("{c:?} ({:04X}) manca: segno di sostituzione", c as u32);
        return replacement(size);
    }
    let advance = font.h_advance_unscaled(id) * size.em / units;
    let whole = advance.round();
    let scale = size.em * font.height_unscaled() / units;
    let glyph = id.with_scale_and_position(scale, point((whole - advance) / 2.0, 0.0));
    let Some(outline) = font.outline_glyph(glyph) else {
        return Glyph { image: Image { w: 0, h: 0, px: vec![] }, dx: 0, dy: 0, advance: whole as u32 };
    };
    let b = outline.px_bounds();
    let (w, h) = (b.width() as usize, b.height() as usize);
    let mut px = vec![0u8; w * h];
    outline.draw(|x, y, v| {
        let (x, y) = (x as usize, y as usize);
        if x < w && y < h {
            px[y * w + x] = (v.clamp(0.0, 1.0) * 15.0).round() as u8;
        }
    });
    crop(Image { w, h, px }, b.min.x as i32, b.min.y as i32, whole as u32)
}

/// Il simbolo di ciò che non si può leggere: un riquadro vuoto alto come una maiuscola.
fn replacement(size: &Size) -> Glyph {
    let h = (size.em * 0.727).round() as usize;
    let (w, t) = (h * 2 / 3, (h / 9).max(2));
    let px = (0..w * h)
        .map(|i| (i % w, i / w))
        .map(|(x, y)| if x < t || y < t || x >= w - t || y >= h - t { 11 } else { 0 })
        .collect();
    Glyph { image: Image { w, h, px }, dx: 3, dy: -(h as i32), advance: w as u32 + 5 }
}

/// Toglie righe e colonne vuote dai bordi.
fn crop(i: Image, dx: i32, dy: i32, advance: u32) -> Glyph {
    let ink = |x: usize, y: usize| i.px[y * i.w + x] != 0;
    let cols: Vec<_> = (0..i.w).filter(|&x| (0..i.h).any(|y| ink(x, y))).collect();
    let rows: Vec<_> = (0..i.h).filter(|&y| (0..i.w).any(|x| ink(x, y))).collect();
    let (Some(&x0), Some(&x1), Some(&y0), Some(&y1)) = (cols.first(), cols.last(), rows.first(), rows.last()) else {
        return Glyph { image: Image { w: 0, h: 0, px: vec![] }, dx: 0, dy: 0, advance };
    };
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let px = (0..w * h).map(|k| i.px[(y0 + k / w) * i.w + x0 + k % w]).collect();
    Glyph { image: Image { w, h, px }, dx: dx + x0 as i32, dy: dy + y0 as i32, advance }
}

/// Accoda i glifi al file binario (due pixel per byte, ogni riga comincia su un byte) e alla tabella.
fn emit(out: &mut String, dir: &Path, name: &str, doc: &str, cap: i32, first: char, glyphs: &[Glyph]) -> std::io::Result<()> {
    let file = format!("{}.bin", name.to_lowercase());
    let mut bits = Vec::new();
    writeln!(out, "\n/// {doc}").unwrap();
    writeln!(out, "pub static {name}: Font = Font {{\n    cap: {cap},\n    first: {first:?},\n    bits: include_bytes!(\"{file}\"),\n    glyphs: &[").unwrap();
    for g in glyphs {
        let at = bits.len();
        for row in g.image.px.chunks(g.image.w.max(1)) {
            bits.extend(row.chunks(2).map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0)));
        }
        writeln!(out, "        g({at}, {}, {}, {}, {}, {}),", g.image.w, g.image.h, g.dx, g.dy, g.advance).unwrap();
    }
    writeln!(out, "    ],\n}};").unwrap();
    println!("{name:<6} {} glifi, {} byte di immagini, {} di tabella", glyphs.len(), bits.len(), glyphs.len() * 8);
    std::fs::write(dir.join(file), bits)
}

fn main() -> std::io::Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rusty-ui/assets");
    let mut font = FontRef::try_from_slice(damascene_fonts_inter::INTER_VARIABLE).expect("Inter illeggibile");
    let mut out = String::from(
        "// Generato da tools/fontgen: non modificare a mano.\n\
         // Immagini ricavate dal carattere Inter 4.001, licenza SIL OFL 1.1 (OFL-Inter.txt).\n",
    );
    for size in &SIZES {
        assert!(font.set_variation(b"wght", size.weight) && font.set_variation(b"opsz", size.optical));
        let glyphs: Vec<_> = text_chars().map(|c| rasterize(&font, size, c)).collect();
        // 'H' e 'x' devono occupare righe intere: se non succede, il corpo scelto è sbagliato.
        for c in ['H', 'x'] {
            let g = &glyphs[c as usize - 32];
            println!("{} {c}: alto {} px, bordo inferiore a {}", size.name, g.image.h, g.dy + g.image.h as i32);
        }
        let cap = -glyphs['H' as usize - 32].dy;
        emit(&mut out, &dir, size.name, size.doc, cap, ' ', &glyphs)?;
    }
    assert!(font.set_variation(b"wght", CLOCK.weight) && font.set_variation(b"opsz", CLOCK.optical));
    let mut glyphs: Vec<_> = ('0'..=':').map(|c| rasterize(&font, &CLOCK, c)).collect();
    let cap = -glyphs[1].dy;
    // I due punti del testo stanno in basso; tra le cifre di un orologio vanno a metà altezza.
    let colon = &mut glyphs[10];
    colon.dy = -(cap + colon.image.h as i32) / 2;
    emit(&mut out, &dir, CLOCK.name, CLOCK.doc, cap, '0', &glyphs)?;
    let icons: Vec<_> = icons::all()
        .into_iter()
        .map(|i| {
            let (w, h) = (i.w, i.h);
            // Penna nell'angolo in alto a sinistra del riquadro, così l'icona si centra da sola.
            let mut g = crop(i, 0, 0, w as u32);
            g.dy -= h as i32;
            g
        })
        .collect();
    emit(&mut out, &dir, "ICONS", "Le icone, nell'ordine di [`Icon`]. Disegni di questo progetto.", icons::SIZE as i32, ' ', &icons)?;
    std::fs::write(dir.join("glyphs.rs"), out)?;
    // Le icone delle app stanno ognuna nella sua cartella, intere: 64 × 64, due pixel per byte.
    for (folder, image) in icons::apps() {
        let bits: Vec<u8> = image.px.chunks(2).map(|p| p[0] << 4 | p[1]).collect();
        std::fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps").join(folder).join("icon.bin"), bits)?;
    }
    for (file, image) in icons::in_apps() {
        let bits: Vec<u8> = image.px.chunks(2).map(|p| p[0] << 4 | p[1]).collect();
        std::fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/src").join(file), bits)?;
    }
    Ok(())
}
